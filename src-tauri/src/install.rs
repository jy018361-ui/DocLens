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
#[derive(Clone, Copy, serde::Deserialize, serde::Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    ModelScope,
    HuggingFace,
}
impl Source {
    fn url(self) -> &'static str {
        match self {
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
    let hop = if reqwest::Url::parse(origin)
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
            DONE.store(start + buf.len() as u64, SeqCst)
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
    segment(&client, source.url(), 0, 63, TOTAL, false).await?;
    segment(&client, source.url(), TOTAL - 64, TOTAL - 1, TOTAL, false).await?;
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
async fn download(client: &reqwest::Client, url: &str, path: &Path, total: u64) -> Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    let mut n = file.metadata()?.len();
    ensure!(n <= total, "临时文件异常，请移走 .part 后重试");
    DONE.store(n, SeqCst);
    while n < total {
        let end = (n + SEGMENT - 1).min(total - 1);
        let mut retries = 0;
        let buf = loop {
            if STOP.load(SeqCst) {
                bail!("已暂停，已完成的分段保留")
            }
            let result = tokio::select! {
                _=paused()=>bail!("已暂停，已完成的分段保留"),
                r=segment(client,url,n,end,total,true)=>r
            };
            match result {
                Ok(data) => break data,
                Err(e) if e.is::<Denied>() => bail!("{e} 已完成的分段保留。"),
                Err(e) if retries >= 2 => bail!("{e}。进度已保留，可重试或导入 GGUF"),
                Err(_) => {
                    DONE.store(n, SeqCst);
                    retries += 1;
                    tokio::select! {
                        _=paused()=>bail!("已暂停，已完成的分段保留"),
                        _=tokio::time::sleep(Duration::from_secs(retries))=>{}
                    }
                }
            }
        };
        file.write_all(&buf)
            .context("写入模型失败，请检查可用磁盘空间与目录权限")?;
        n = end + 1;
    }
    file.sync_all()?;
    Ok(())
}
async fn install(app: tauri::AppHandle, local: bool, route: Source) -> Result<()> {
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
        download(&route.client()?, route.url(), &part, TOTAL).await?;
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
) -> Result<(), String> {
    install(app, local, source.unwrap_or_default())
        .await
        .map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(Source::default().url(), MS_URL);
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
