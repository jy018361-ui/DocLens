use crate::{agent::MODEL, app::root};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
    time::Duration,
};
use tauri_plugin_dialog::DialogExt;
const TOTAL: u64 = 20542732576;
const HASH: &str = "f4ffe03c9139e6a905a5d346f77d9fabdd179367c3280dfd005d1e75ca5ed8c8";
const MS_URL: &str = "https://www.modelscope.cn/models/ggml-org/Qwen3.6-35B-A3B-GGUF/resolve/2cc386b763451028f778adcd444348831b7b9641/Qwen3.6-35B-A3B-Q4_K_M.gguf";
const HF_URL: &str = "https://huggingface.co/ggml-org/Qwen3.6-35B-A3B-GGUF/resolve/main/Qwen3.6-35B-A3B-Q4_K_M.gguf?download=true";
const GITCODE: &str =
    "https://gitcode.com/hf_mirrors/ggml-org/Qwen3.6-35B-A3B-GGUF.git/info/lfs/objects/batch";
const ATOMGIT: &str =
    "https://atomgit.com/hf_mirrors/ggml-org/Qwen3.6-35B-A3B-GGUF.git/info/lfs/objects/batch";
const CDN: &str = "lfs-ai-cdn.gitcode.com";
fn lfs_entry(url: &str) -> bool {
    matches!(url, GITCODE | ATOMGIT)
}

struct Ticket {
    url: String,
    renew_at: std::time::Instant,
}
fn parse_ticket(v: &serde_json::Value) -> Result<Ticket> {
    let object = &v["objects"][0];
    ensure!(
        object["oid"] == HASH && object["size"] == TOTAL,
        "镜像文件指纹或大小与指定模型不符"
    );
    ensure!(
        object["error"].is_null(),
        "镜像暂未提供指定的量化文件，请联系 IT 或导入 GGUF"
    );
    let action = &object["actions"]["download"];
    let href = action["href"].as_str().context("镜像未提供下载链接")?;
    let parsed = reqwest::Url::parse(href).context("下载链接格式无效")?;
    ensure!(
        parsed.scheme() == "https"
            && parsed.host_str() == Some(CDN)
            && parsed.port_or_known_default() == Some(443)
            && parsed.username().is_empty()
            && parsed.password().is_none(),
        "下载节点与已验证的节点不匹配"
    );
    let lifetime = action["expires_in"].as_u64().unwrap_or(300).min(600);
    ensure!(lifetime > 0, "临时链接已失效");
    Ok(Ticket {
        url: href.into(),
        renew_at: std::time::Instant::now() + Duration::from_secs(lifetime * 3 / 4),
    })
}
async fn issue(client: &reqwest::Client, origin: &str) -> Result<Ticket> {
    let mime = "application/vnd.git-lfs+json";
    let mut resp=client.post(origin)
        .header("Accept",mime).header("Content-Type",mime)
        .json(&serde_json::json!({"operation":"download","transfers":["basic"],"ref":{"name":"refs/heads/main"},"objects":[{"oid":HASH,"size":TOTAL}]}))
        .timeout(Duration::from_secs(25)).send().await.map_err(network_error)?;
    if resp.status() != 200 {
        return Err(http_problem(&resp, origin, "获取模型下载链接"));
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(network_error)? {
        ensure!(body.len() + chunk.len() <= 65536, "镜像返回的数据异常");
        body.extend_from_slice(&chunk);
    }
    let meta = serde_json::from_slice(&body)
        .map_err(|_| anyhow::anyhow!("镜像未返回 LFS 文件信息，请检查代理和访问权限"))?;
    parse_ticket(&meta)
}
async fn resolve(
    client: &reqwest::Client,
    origin: &str,
    ticket: &mut Option<Ticket>,
) -> Result<String> {
    if !lfs_entry(origin) {
        return Ok(origin.to_owned());
    }
    if ticket
        .as_ref()
        .is_none_or(|t| t.renew_at <= std::time::Instant::now())
    {
        *ticket = Some(issue(client, origin).await?);
    }
    Ok(ticket.as_ref().unwrap().url.clone())
}
#[derive(Clone, Copy, serde::Deserialize, serde::Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    GitCode,
    AtomGit,
    ModelScope,
    HuggingFace,
}
impl Source {
    fn url(self) -> &'static str {
        match self {
            Self::GitCode => GITCODE,
            Self::AtomGit => ATOMGIT,
            Self::ModelScope => MS_URL,
            Self::HuggingFace => HF_URL,
        }
    }
    fn client(self) -> Result<reqwest::Client> {
        Ok(reqwest::Client::builder()
            .user_agent(concat!(
                "DocLens/",
                env!("CARGO_PKG_VERSION"),
                " (Windows x64)"
            ))
            .https_only(true)
            .connect_timeout(Duration::from_secs(12))
            .read_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::custom(move |next| {
                let host = next.url().host_str().unwrap_or("");
                if next.previous().len() >= 8
                    || next.url().scheme() != "https"
                    || matches!(self, Self::GitCode | Self::AtomGit)
                    || matches!(self, Self::ModelScope)
                        && !(host == "modelscope.cn" || host.ends_with(".modelscope.cn"))
                {
                    return next.stop();
                }
                next.follow()
            }))
            .build()?)
    }
}
static CURRENT: std::sync::Mutex<Option<Source>> = std::sync::Mutex::new(None);
const SEGMENT: u64 = 16 * 1024 * 1024;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static VERIFY: AtomicBool = AtomicBool::new(false);
static DONE: AtomicU64 = AtomicU64::new(0);
struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        VERIFY.store(false, SeqCst);
        *CURRENT.lock().unwrap() = None;
        ACTIVE.store(false, SeqCst)
    }
}
#[tauri::command]
pub fn model_progress() -> (u64, u64, bool, bool, Option<Source>) {
    let active = ACTIVE.load(SeqCst);
    let n = if active {
        DONE.load(SeqCst)
    } else {
        root()
            .join("models")
            .join(format!("{MODEL}.part"))
            .metadata()
            .map_or(0, |m| m.len())
    };
    (
        n,
        TOTAL,
        active,
        VERIFY.load(SeqCst),
        *CURRENT.lock().unwrap(),
    )
}
#[tauri::command]
pub fn pause_download() {
    STOP.store(true, SeqCst);
}
fn copy_hash(src: &Path, dest: Option<&Path>) -> Result<String> {
    let mut file = File::open(src)?;
    let mut out = dest.map(File::create).transpose()?;
    let mut buf = vec![0; 4 * 1024 * 1024];
    let mut hash = Sha256::new();
    DONE.store(0, SeqCst);
    loop {
        if STOP.load(SeqCst) {
            bail!("已暂停")
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        if let Some(f) = &mut out {
            f.write_all(&buf[..n])?
        }
        DONE.fetch_add(n as u64, SeqCst);
    }
    if let Some(f) = out {
        f.sync_all()?
    }
    Ok(format!("{:x}", hash.finalize()))
}
// Only report the public host and stage. Signed redirect URLs and response
// bodies can contain access tokens or organization-specific information.
#[derive(Debug)]
struct Denied(String);
impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Denied {}
fn stage(start: u64, end: u64, total: u64, download: bool) -> String {
    if download {
        format!("下载分段 {start}–{end}")
    } else if end + 1 == total {
        "测试文件尾部".into()
    } else {
        "测试文件头部".into()
    }
}
fn http_problem(resp: &reqwest::Response, origin: &str, step: &str) -> anyhow::Error {
    let code = resp.status().as_u16();
    let host = resp.url().host_str().unwrap_or("未知域名");
    let hop = if host == CDN {
        "模型下载节点"
    } else if reqwest::Url::parse(origin)
        .ok()
        .is_some_and(|u| u.host_str() == Some(host))
    {
        "下载入口"
    } else {
        "重定向后的下载节点"
    };
    let kind = resp
        .headers()
        .get("content-type")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let format = if kind.starts_with("text/html") {
        "，响应为网页"
    } else if kind.contains("xml") {
        "，响应为 XML"
    } else {
        ""
    };
    let msg = format!("{step} · {hop} {host} · HTTP {code}{format}");
    if matches!(code, 401 | 403 | 407 | 451) {
        let tip = match code {
            407 => "代理要求身份验证，请联系 IT 核查系统代理。",
            _ => "请求被拒。请联系 IT 核查该域名的 HTTPS 下载权限，或从内网导入 GGUF。",
        };
        return Denied(format!("{msg}。{tip}")).into();
    }
    if lfs_entry(origin) {
        return anyhow::anyhow!("{msg}。镜像没有提供下载链接。");
    }
    anyhow::anyhow!("{msg}。服务器没有按要求返回分段。")
}
fn network_error(e: reqwest::Error) -> anyhow::Error {
    // Do not display signed CDN query strings or proxy credentials in errors.
    if e.is_timeout() {
        anyhow::anyhow!("连接超时，请检查网络或公司代理设置")
    } else if e.is_connect() {
        anyhow::anyhow!("无法连接下载站，请检查网络、系统代理和证书")
    } else {
        anyhow::anyhow!("网络传输中断，请检查网络后续传")
    }
}
async fn segment(
    client: &reqwest::Client,
    url: &str,
    start: u64,
    end: u64,
    total: u64,
    progress: bool,
) -> Result<Vec<u8>> {
    let step = stage(start, end, total, progress);
    let mut resp = client
        .get(url)
        .header("Accept-Encoding", "identity")
        .header("Range", format!("bytes={start}-{end}"))
        .send()
        .await
        .map_err(|e| {
            let host = e
                .url()
                .and_then(|u| u.host_str())
                .unwrap_or("下载站")
                .to_owned();
            anyhow::anyhow!("{step} · {host} · {}", network_error(e))
        })?;
    let range = format!("bytes {start}-{end}/{total}");
    if resp.status() != 206 {
        return Err(http_problem(&resp, url, &step));
    }
    ensure!(
        resp.headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            == Some(&range),
        "服务器分段或文件大小不匹配，未写入本段"
    );
    if let Some(tag) = resp.headers().get("x-linked-etag") {
        ensure!(
            tag.to_str().unwrap_or("").trim_matches('"') == HASH,
            "下载源的文件指纹与目标模型不符"
        );
    }
    let len = (end - start + 1) as usize;
    let mut buf = Vec::with_capacity(len);
    while let Some(data) = resp.chunk().await.map_err(network_error)? {
        ensure!(data.len() <= len - buf.len(), "下载分段长度异常");
        buf.extend_from_slice(&data);
        if progress {
            DONE.fetch_add(data.len() as u64, SeqCst);
        }
    }
    ensure!(buf.len() == len, "下载分段未完整接收");
    if total == TOTAL && start == 0 && len >= 4 {
        ensure!(
            buf.starts_with(b"GGUF"),
            "未收到 GGUF 模型，请检查网络登录或下载限制"
        )
    }
    Ok(buf)
}
async fn probe(source: Source) -> Result<()> {
    let client = source.client()?;
    let url = resolve(&client, source.url(), &mut None).await?;
    segment(&client, &url, 0, 63, TOTAL, false).await?;
    segment(&client, &url, TOTAL - 64, TOTAL - 1, TOTAL, false).await?;
    Ok(())
}
#[tauri::command]
pub async fn test_source(source: Source) -> Result<(), String> {
    tokio::time::timeout(Duration::from_secs(25), probe(source))
        .await
        .map_err(|_| "测试超时，请检查公司网络或使用离线导入".to_string())?
        .map_err(|e| e.to_string())
}
async fn paused() {
    while !STOP.load(SeqCst) {
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}
async fn block(
    client: &reqwest::Client,
    url: &str,
    start: u64,
    total: u64,
    width: u64,
) -> Result<Vec<u8>> {
    if start >= total {
        return Ok(Vec::new());
    }
    let end = (start + width - 1).min(total - 1);
    segment(client, url, start, end, total, true).await
}
// Bound the buffered data to four ranges. Commit in offset order so the
// length of the partial file is always a valid resume point.
async fn window(
    client: &reqwest::Client,
    url: &str,
    n: u64,
    total: u64,
    width: u64,
    lanes: u8,
) -> Result<[Vec<u8>; 4]> {
    if lanes == 1 {
        return Ok([
            block(client, url, n, total, width).await?,
            vec![],
            vec![],
            vec![],
        ]);
    }
    let (a, b, c, d) = tokio::try_join!(
        block(client, url, n, total, width),
        block(client, url, n + width, total, width),
        block(client, url, n + 2 * width, total, width),
        block(client, url, n + 3 * width, total, width)
    )?;
    Ok([a, b, c, d])
}
async fn download(
    client: &reqwest::Client,
    origin: &str,
    path: &Path,
    total: u64,
    lanes: u8,
) -> Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    let mut n = file.metadata()?.len();
    ensure!(n <= total, "临时文件异常，请移走 .part 后重试");
    DONE.store(n, SeqCst);
    let mut ticket = None;
    let mut lanes = if lanes == 4 && lfs_entry(origin) {
        4
    } else {
        1
    };
    while n < total {
        let mut retries = 0;
        let parts = loop {
            if STOP.load(SeqCst) {
                bail!("已暂停，已完成的分段保留")
            }
            let fetch = async {
                let url = resolve(client, origin, &mut ticket).await?;
                window(client, &url, n, total, SEGMENT, lanes).await
            };
            let result = tokio::select! {
                _=paused()=>bail!("已暂停，已完成的分段保留"),
                r=fetch=>r
            };
            match result {
                Ok(buf) => break buf,
                Err(e) if e.is::<Denied>() => bail!("{e} 已完成的分段保留。"),
                Err(e) if retries >= 2 => bail!("{e}。进度已保留，可重试或导入 GGUF"),
                Err(_) => {
                    DONE.store(n, SeqCst);
                    lanes = 1;
                    retries += 1;
                    tokio::select! {
                        _=paused()=>bail!("已暂停，已完成的分段保留"),
                        _=tokio::time::sleep(Duration::from_secs(retries))=>{}
                    }
                }
            }
        };
        for buf in parts {
            file.write_all(&buf)
                .context("写入模型失败，请检查可用磁盘空间与目录权限")?;
            n += buf.len() as u64;
        }
    }
    file.sync_all()?;
    Ok(())
}
async fn install(app: tauri::AppHandle, local: bool, route: Source, lanes: u8) -> Result<()> {
    ensure!(!ACTIVE.swap(true, SeqCst), "正在安装");
    let _guard = Guard;
    *CURRENT.lock().unwrap() = if local { None } else { Some(route) };
    STOP.store(false, SeqCst);
    DONE.store(0, SeqCst);
    let dir = root().join("models");
    fs::create_dir_all(&dir)?;
    let target = dir.join(MODEL);
    ensure!(!target.exists(), "已存在模型文件，请先移开旧文件");
    let part = dir.join(format!("{MODEL}.part"));
    let (source, tmp) = if local {
        let file = app
            .dialog()
            .file()
            .add_filter("Qwen3.6 Q4_K_M", &["gguf"])
            .blocking_pick_file()
            .context("已取消")?
            .into_path()?;
        ensure!(
            file.metadata()?.len() == TOTAL,
            "不是指定的 Qwen3.6-35B-A3B Q4_K_M 文件"
        );
        (file, Some(dir.join("importing.tmp")))
    } else {
        download(&route.client()?, route.url(), &part, TOTAL, lanes).await?;
        (part.clone(), None)
    };
    VERIFY.store(true, SeqCst);
    let staged = tmp.clone().unwrap_or(part);
    let hash =
        tauri::async_runtime::spawn_blocking(move || copy_hash(&source, tmp.as_deref())).await??;
    if hash != HASH {
        fs::remove_file(staged)?;
        bail!("模型校验失败，未启用，请重新下载")
    }
    ensure!(!target.exists(), "模型文件已存在");
    fs::rename(staged, target)?;
    Ok(())
}
#[tauri::command]
pub async fn install_model(
    app: tauri::AppHandle,
    local: bool,
    source: Option<Source>,
    lanes: Option<u8>,
) -> Result<(), String> {
    install(app, local, source.unwrap_or_default(), lanes.unwrap_or(1))
        .await
        .map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lfs_requires_exact_model_and_cdn() -> Result<()> {
        let mut v = serde_json::json!({"objects":[{"oid":HASH,"size":TOTAL,"actions":{"download":{
           "href":"https://lfs-ai-cdn.gitcode.com/file?temporary=abc","expires_in":600
        }}}]});
        let ticket = parse_ticket(&v)?;
        let remaining = ticket
            .renew_at
            .saturating_duration_since(std::time::Instant::now())
            .as_secs();
        assert!((440..=450).contains(&remaining));
        v["objects"][0]["oid"] = "other".into();
        assert!(parse_ticket(&v).is_err());
        v["objects"][0]["oid"] = HASH.into();
        v["objects"][0]["size"] = 123.into();
        assert!(parse_ticket(&v).is_err());
        v["objects"][0]["size"] = TOTAL.into();
        for url in [
            "https://lfs-ai-cdn.gitcode.com.example.org/file",
            "http://lfs-ai-cdn.gitcode.com/file",
            "https://example.org/file",
        ] {
            v["objects"][0]["actions"]["download"]["href"] = url.into();
            assert!(parse_ticket(&v).is_err());
        }
        Ok(())
    }
    #[tokio::test]
    async fn parallel_preserves_order_after_resume() -> Result<()> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        let t = std::thread::spawn(move || {
            let mut streams = vec![];
            for _ in 0..4 {
                let (mut s, _) = listener.accept().unwrap();
                let mut b = [0; 2048];
                let n = s.read(&mut b).unwrap();
                let req = String::from_utf8_lossy(&b[..n]).to_lowercase();
                let range = req
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes="))
                    .unwrap()
                    .to_string();
                streams.push((range, s))
            }
            streams.sort_by(|a, b| b.0.cmp(&a.0));
            for (range, mut s) in streams {
                let v = match range.as_str() {
                    "2-3" => "cd",
                    "4-5" => "ef",
                    "6-7" => "gh",
                    "8-8" => "i",
                    _ => panic!("unexpected range"),
                };
                write!(s,"HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {range}/9\r\nConnection: close\r\n\r\n{v}",v.len()).unwrap();
            }
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(4))
            .build()?;
        let data = window(&client, &url, 2, 9, 2, 4).await?;
        assert_eq!(data.concat(), b"cdefghi");
        t.join().unwrap();
        Ok(())
    }
    #[tokio::test]
    #[ignore = "手动联网验证 GitCode 和 AtomGit 权重分段"]
    async fn live_gitcode_ranges() -> Result<()> {
        for src in [Source::GitCode, Source::AtomGit] {
            test_source(src).await.map_err(anyhow::Error::msg)?;
            println!("{} first and last GGUF ranges OK", src.url());
        }
        let client = Source::GitCode.client()?;
        let mut ticket = None;
        let url = resolve(&client, GITCODE, &mut ticket).await?;
        let started = std::time::Instant::now();
        let data = window(&client, &url, 0, TOTAL, SEGMENT, 4).await?;
        println!(
            "4 lanes / 64 MiB in {:.1}s",
            started.elapsed().as_secs_f64()
        );
        for (i, expected) in [
            "162a11b8d8f34cfd58a82bd1990c8297f3d13a9b8e58391d06befb495fbfaf6c",
            "82e9d33fd07ba8f1e411729f84bb458b56801fd5fbbcb589f601df42700dfdba",
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(&format!("{:x}", Sha256::digest(&data[i])), expected);
        }
        ticket.as_mut().unwrap().renew_at = std::time::Instant::now();
        let new_url = resolve(&client, GITCODE, &mut ticket).await?;
        assert!(ticket.unwrap().renew_at > std::time::Instant::now());
        let resumed = segment(&client, &new_url, SEGMENT + 37, SEGMENT + 100, TOTAL, false).await?;
        assert_eq!(resumed.as_slice(), &data[1][37..101]);
        println!("matched original first 32 MiB; ticket renewal + unaligned resume OK");
        Ok(())
    }
    #[tokio::test]
    #[ignore = "仅手动执行，联网抽测魔搭的首尾和两个完整分段"]
    async fn live_ms_ranges() -> Result<()> {
        let route = Source::ModelScope;
        test_source(route).await.map_err(anyhow::Error::msg)?;
        println!("ModelScope: verified GGUF header + final range");
        let client = route.client()?;
        for start in [0, SEGMENT] {
            let buf = segment(
                &client,
                route.url(),
                start,
                start + SEGMENT - 1,
                TOTAL,
                false,
            )
            .await?;
            println!(
                "offset {start} len {} sha256 {:x}",
                buf.len(),
                Sha256::digest(&buf)
            );
        }
        Ok(())
    }
    #[tokio::test]
    async fn company_denial_keeps_progress_and_redacts_details() -> Result<()> {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let url = format!("http://localhost:{}/model", addr.port());
        let t = std::thread::spawn(move || {
            for i in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0; 2048];
                let _ = s.read(&mut buf).unwrap();
                if i == 0 {
                    write!(s,"HTTP/1.1 302 Found\r\nLocation: http://{addr}/data?signature=secret\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else {
                    s.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Type: text/html\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecret").unwrap();
                }
            }
        });
        let file = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::write(&file, b"a")?;
        let msg = download(
            &reqwest::Client::builder().no_proxy().build()?,
            &url,
            &file,
            3,
            1,
        )
        .await
        .unwrap_err()
        .to_string();
        t.join().unwrap();
        assert_eq!(fs::read(&file)?, b"a");
        fs::remove_file(file)?;
        assert!(
            msg.contains("HTTP 403")
                && msg.contains("重定向后的下载节点 127.0.0.1")
                && msg.contains("下载分段 1–2")
                && !msg.contains("secret")
        );
        assert_eq!(stage(0, 63, TOTAL, false), "测试文件头部");
        assert_eq!(stage(TOTAL - 64, TOTAL - 1, TOTAL, false), "测试文件尾部");
        Ok(())
    }
    #[tokio::test]
    async fn reject_wrong_segment() -> Result<()> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        let t = std::thread::spawn(move || {
            for headers in [
                "200 OK",
                "206 Partial Content\r\nContent-Range: bytes 0-1/4",
                "206 Partial Content\r\nContent-Range: bytes 0-1/3\r\nX-Linked-ETag: invalid",
            ] {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0; 2048];
                let _ = s.read(&mut buf).unwrap();
                write!(
                    s,
                    "HTTP/1.1 {headers}\r\nConnection: close\r\nContent-Length: 2\r\n\r\nab"
                )
                .unwrap();
            }
        });
        let client = reqwest::Client::builder().no_proxy().build()?;
        for _ in 0..3 {
            assert!(segment(&client, &url, 0, 1, 3, false).await.is_err());
        }
        t.join().unwrap();
        Ok(())
    }
    #[test]
    fn only_known_sources() {
        assert_eq!(Source::default().url(), GITCODE);
        assert_eq!(
            serde_json::to_string(&Source::GitCode).unwrap(),
            "\"gitcode\""
        );
        assert_eq!(
            serde_json::to_string(&Source::AtomGit).unwrap(),
            "\"atomgit\""
        );
        assert!(serde_json::from_str::<Source>("\"http://other.invalid\"").is_err());
        assert_eq!(
            serde_json::to_string(&Source::ModelScope).unwrap(),
            "\"modelscope\""
        );
        assert_eq!(
            serde_json::to_string(&Source::HuggingFace).unwrap(),
            "\"huggingface\""
        );
    }
    #[tokio::test]
    async fn resume() -> Result<()> {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        let t = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0; 2048];
            let n = s.read(&mut buf).unwrap();
            assert!(
                String::from_utf8_lossy(&buf[..n])
                    .to_lowercase()
                    .contains("range: bytes=1-2")
            );
            s.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 2\r\nContent-Range: bytes 1-2/3\r\n\r\nbc").unwrap();
        });
        let file = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::write(&file, "a")?;
        download(
            &reqwest::Client::builder().no_proxy().build()?,
            &url,
            &file,
            3,
            1,
        )
        .await?;
        t.join().unwrap();
        assert_eq!(
            copy_hash(&file, None)?,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        fs::remove_file(file)?;
        Ok(())
    }
}
