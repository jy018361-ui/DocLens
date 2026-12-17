use crate::app::root;
use anyhow::{Context, Result, bail, ensure};
use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};
use tauri_plugin_dialog::DialogExt;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const PUBLIC: &str = include_str!("../update.pub");

const CI_PUBLIC: &str = include_str!("../update-ci.pub");
const LIMIT: u64 = 256 * 1024 * 1024;
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static START_ERROR: std::sync::OnceLock<String> = std::sync::OnceLock::new();
#[derive(Serialize, Deserialize, Clone)]
struct Release {
    version: String,
    size: u64,
    sha256: String,
    signature: String,
}
fn hex(s: &str) -> Result<Vec<u8>> {
    ensure!(s.is_ascii() && s.len() % 2 == 0, "签名编码异常");
    (0..s.len())
        .step_by(2)
        .map(|i| Ok(u8::from_str_radix(&s[i..i + 2], 16)?))
        .collect()
}
impl Release {
    fn verify(&self, key: &str) -> Result<()> {
        let version = semver::Version::parse(&self.version)?;
        ensure!(
            version.pre.is_empty()
                && version.build.is_empty()
                && self.size > 0
                && self.size <= LIMIT
                && self.sha256.len() == 64
                && self.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "更新清单不合法"
        );
        let msg = format!(
            "DocLens/windows-x64/v{}/{}/{}",
            self.version, self.size, self.sha256
        );
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, hex(key.trim())?)
            .verify(msg.as_bytes(), &hex(&self.signature)?)
            .map_err(|_| anyhow::anyhow!("更新清单签名无效，已停止更新"))
    }
    fn newer(&self, installed: &str) -> Result<bool> {
        Ok(semver::Version::parse(&self.version)? > semver::Version::parse(installed)?)
    }
    fn validate(&self, data: &[u8]) -> Result<()> {
        ensure!(
            data.len() as u64 == self.size && crate::document::hash(data) == self.sha256,
            "更新包不完整或已被修改，已停止安装"
        );
        Ok(())
    }
    fn file(&self) -> String {
        format!("DocLens-{}-Windows-x64-Portable.zip", self.version)
    }
}
fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut buf)?;
    ensure!(buf.len() as u64 <= limit, "文件超出预期大小");
    Ok(buf)
}
const GITHUB: &str = "github";
const REPO: &str = "https://github.com/jy018361-ui/DocLens/releases";
fn current_source(dir: &Path) -> String {
    match fs::read_to_string(dir.join("updates.path")) {
        Ok(v) => v.trim_start_matches('\u{feff}').trim().to_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => GITHUB.to_owned(),
        Err(_) => String::new(),
    }
}
fn trusted(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}
fn endpoint(release: Option<&Release>) -> String {
    match release {
        None => format!("{REPO}/latest/download/latest.json"),
        Some(v) => format!("{REPO}/download/v{}/{}", v.version, v.file()),
    }
}
async fn github(
    release: Option<&Release>,
    limit: u64,
    app: Option<&tauri::AppHandle>,
) -> Result<Vec<u8>> {
    use std::time::Duration;
    use tauri::Emitter;
    let client = reqwest::Client::builder()
        .user_agent(concat!("DocLens/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(if release.is_some() {
            900
        } else {
            30
        }))
        .read_timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::custom(|r| {
            if r.previous().len() < 5 && trusted(r.url()) {
                r.follow()
            } else {
                r.stop()
            }
        }))
        .build()?;
    let mut resp = client
        .get(endpoint(release))
        .header("Cache-Control", "no-cache")
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("无法连接 GitHub Releases，请检查网络或改用离线更新目录"))?;
    ensure!(
        resp.status() == reqwest::StatusCode::OK,
        "GitHub 更新请求失败（HTTP {}），请检查网络或改用离线更新目录",
        resp.status().as_u16()
    );
    ensure!(
        resp.content_length().is_none_or(|len| len <= limit),
        "下载内容超出更新清单限制"
    );
    let mut buf = Vec::new();
    let mut next = 0;
    while let Some(bytes) = resp
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("更新下载中断，请重新检查"))?
    {
        ensure!(
            bytes.len() <= limit as usize - buf.len(),
            "下载内容超出更新清单限制"
        );
        buf.extend_from_slice(&bytes);
        if let Some(app) = app
            && release.is_some()
            && (buf.len() >= next || buf.len() == limit as usize)
        {
            let _ = app.emit_to("main", "update-bytes", (buf.len(), limit));
            next = buf.len() + 512 * 1024;
        }
    }
    Ok(buf)
}
async fn fetch(
    source: &str,
    release: Option<&Release>,
    app: Option<&tauri::AppHandle>,
) -> Result<Vec<u8>> {
    let (file, limit) = match release {
        Some(v) => (v.file(), v.size),
        None => ("latest.json".to_string(), 16384),
    };
    if source == GITHUB {
        return github(release, limit, app).await;
    }
    let path = Path::new(source).join(file);
    ensure!(path.is_absolute(), "请先选择更新目录");
    tokio::time::timeout(
        std::time::Duration::from_secs(120),
        tauri::async_runtime::spawn_blocking(move || read_limited(&path, limit)),
    )
    .await
    .context("共享目录连接超时")??
    .context("无法读取更新文件，请检查目录、共享盘权限和 latest.json")
}
fn pending(dir: &Path) -> PathBuf {
    dir.join(".doclens-update")
}
fn parse(raw: &[u8]) -> Result<Release> {
    let m: Release = serde_json::from_slice(raw).context("无法识别更新清单")?;
    m.verify(PUBLIC).or_else(|_| m.verify(CI_PUBLIC))?;
    Ok(m)
}
fn prepare(dir: &Path, m: &Release, data: &[u8]) -> Result<()> {
    m.validate(data)?;
    let tmp = dir.join(format!(".doclens-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&tmp)?;
    let result = (|| -> Result<()> {
        fs::write(tmp.join("payload.zip"), data)?;
        fs::write(tmp.join("latest.json"), serde_json::to_vec(m)?)?;
        fs::rename(&tmp, pending(dir))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    result
}
fn staged(dir: &Path) -> Result<Option<Release>> {
    let path = pending(dir);
    if !path.exists() {
        return Ok(None);
    }
    let raw = read_limited(&path.join("latest.json"), 16384)
        .context("待安装清单无法读取，可清除后重试")?;
    let m = parse(&raw).context("待安装清单签名无效，请清除后重试")?;
    Ok(Some(m))
}
#[derive(Serialize)]
pub struct Status {
    version: &'static str,
    source: String,
    message: String,
    ready: bool,
}
#[tauri::command]
pub async fn software_update(app: tauri::AppHandle, action: String) -> Result<Status, String> {
    let _lock = LOCK.lock().await;
    let result = async {
        let dir = root();
        let mut source = current_source(&dir);
        let mut message = START_ERROR.get().cloned().unwrap_or_default();
        let mut ready = false;
        let mut check = false;
        match action.as_str() {
            "github" => {
                fs::write(dir.join("updates.path"), GITHUB)?;
                source = GITHUB.to_owned();
                check = true;
            }
            "folder" => {
                if let Some(p) = app.dialog().file().blocking_pick_folder() {
                    source = p.into_path()?.to_string_lossy().to_string();
                    fs::write(dir.join("updates.path"), &source)?;
                    check = true;
                }
            }
            "restart" => {
                ensure!(staged(&dir)?.is_some(), "尚无待安装版本");
                ensure!(
                    !crate::install::model_progress().2,
                    "模型安装进行中，请稍后重启"
                );
                app.restart()
            }
            "discard" => {
                discard_pending(&dir);
                message = "已清除待安装包".into();
            }
            "off" => {
                fs::write(dir.join("updates.path"), "")?;
                source.clear();
                message = "已关闭后续自动检查".into();
            }
            "check" => check = !source.is_empty(),
            "startup" => check = message.is_empty(),
            "status" => {}
            _ => bail!("不支持的更新操作"),
        }
        if let Some(m) = staged(&dir)? {
            ready = true;
            if message.is_empty() || action != "startup" {
                message = format!("v{} 已就绪，退出后再次启动即可安装", m.version);
            }
        } else if check && !source.is_empty() {
            let raw = fetch(&source, None, Some(&app)).await?;
            let m = parse(&raw)?;
            if m.newer(CURRENT)? {
                let bytes = fetch(&source, Some(&m), Some(&app)).await?;
                let base = dir.clone();
                let rel = m.clone();
                tauri::async_runtime::spawn_blocking(move || prepare(&base, &rel, &bytes))
                    .await??;
                ready = true;
                message = format!("v{} 已校验，下次启动时安装", m.version);
            } else {
                message = "已是最新版本".into()
            }
        }
        Ok::<Status, anyhow::Error>(Status {
            version: CURRENT,
            source,
            message,
            ready,
        })
    }
    .await;
    result.map_err(|e| format!("{e:#}"))
}

// Limit each update to application files, even if a future packager accidentally
// includes a runtime cache or a configuration directory in a signed archive.
fn allowed(rel: &Path) -> bool {
    let components = rel.iter().filter_map(|v| v.to_str()).collect::<Vec<_>>();
    if components
        .iter()
        .any(|s| s.contains([':', '\\', '/']) || s.ends_with(['.', ' ']))
    {
        return false;
    }
    match &components[..] {
        ["assets" | "llama" | "notices", _] => true,
        [name] => *name == "DocLens.exe" || name.ends_with(".dll") || name.ends_with(".txt"),
        _ => false,
    }
}
fn swap(dir: &Path, work: &Path, data: &[u8]) -> Result<Vec<PathBuf>> {
    let fresh = work.join("fresh");
    let backup = work.join("old");
    let mut ar = zip::ZipArchive::new(Cursor::new(data))?;
    let mut total = 0u64;
    let mut names = std::collections::BTreeSet::new();
    let mut files = vec![];
    for i in 0..ar.len() {
        let mut f = ar.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        let name = f.enclosed_name().context("更新包含非法路径")?;
        let rel = name.strip_prefix("DocLens")?.to_owned();
        ensure!(
            allowed(&rel) && names.insert(rel.to_string_lossy().to_lowercase()),
            "更新包包含非程序文件或重复项"
        );
        total = total.saturating_add(f.size());
        ensure!(total < 768 * 1024 * 1024, "更新解压大小超限");
        let dst = dir.join(&rel);
        let parent = dst.parent().context("路径无效")?;
        if parent.exists() {
            ensure!(
                parent.canonicalize()?.starts_with(dir.canonicalize()?),
                "目标目录指向程序外部"
            )
        }
        ensure!(!dst.exists() || dst.is_file(), "文件路径已被占用");
        let tmp = fresh.join(&rel);
        fs::create_dir_all(tmp.parent().unwrap())?;
        fs::create_dir_all(backup.join(&rel).parent().unwrap())?;
        let mut out = fs::File::create_new(&tmp)?;
        std::io::copy(&mut f, &mut out)?;
        out.sync_all()?;
        files.push(rel);
    }
    ensure!(
        files.contains(&PathBuf::from("DocLens.exe")),
        "更新包中缺少主程序"
    );
    files.sort_by_key(|p| p == Path::new("DocLens.exe"));
    let mut installed = Vec::<PathBuf>::new();
    let result = (|| -> Result<()> {
        for rel in &files {
            let dst = dir.join(rel);
            fs::create_dir_all(dst.parent().unwrap())?;
            if dst.exists() {
                fs::rename(&dst, backup.join(rel))?;
            }
            installed.push(rel.clone());
            fs::rename(fresh.join(rel), dst)?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        rollback(dir, work, &installed)?;
        return Err(e.context("更新未完成，已回退，请关闭其他实例后重试"));
    }
    Ok(installed)
}
fn rollback(dir: &Path, work: &Path, installed: &[PathBuf]) -> Result<()> {
    for rel in installed.iter().rev() {
        let path = dir.join(rel);
        let saved = work.join("old").join(rel);
        if path.exists() {
            fs::rename(&path, work.join("fresh").join(rel))?;
        }
        if saved.exists() {
            fs::rename(saved, path)?;
        }
    }
    Ok(())
}
fn discard_pending(dir: &Path) {
    let p = pending(dir);
    for file in ["latest.json", "payload.zip"] {
        let _ = fs::remove_file(p.join(file));
    }
    let _ = fs::remove_dir(p);
}
fn apply(dir: &Path) -> Result<bool> {
    let Some(m) = staged(dir)? else {
        return Ok(false);
    };
    if !m.newer(CURRENT)? {
        discard_pending(dir);
        return Ok(false);
    }
    let data = read_limited(&pending(dir).join("payload.zip"), m.size)?;
    m.validate(&data)?;
    let work = dir.join(format!(".doclens-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&work)?;
    let files = match swap(dir, &work, &data) {
        Ok(files) => files,
        Err(err) => {
            // Retain any un-restored backup if rollback itself failed.
            if !work.join("old/DocLens.exe").exists() && !work.join("old").exists() {
                let _ = fs::remove_dir_all(&work);
            }
            return Err(err);
        }
    };
    // The new binary removes the verified pending package when its own version
    // matches. Retain the previous executable until the old process has exited.
    if let Err(err) = std::process::Command::new(dir.join("DocLens.exe"))
        .current_dir(dir)
        .spawn()
    {
        rollback(dir, &work, &files)?;
        return Err(err.into());
    }
    let _ = fs::remove_dir_all(work);
    Ok(true)
}
pub fn startup() -> bool {
    match apply(&root()) {
        Ok(b) => b,
        Err(e) => {
            let _ = START_ERROR.set(format!("更新失败，保留当前版本。{e:#}"));
            false
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    #[ignore = "在独立验收目录运行，校验真实更新包和正在运行的程序替换"]
    fn release_update_smoke() -> Result<()> {
        let dir = root();
        ensure!(
            dir.file_name().is_some_and(|f| f == "update-test")
                && dir.join("test-only.marker").is_file(),
            "独立验收目录缺失"
        );
        let src = PathBuf::from(std::env::var_os("DOCLENS_TEST_FEED").context("缺少签名包目录")?);
        let m = parse(&read_limited(&src.join("latest.json"), 16384)?)?;
        ensure!(m.version == CURRENT && m.newer("0.2.2")?, "版本错误");
        let bytes = read_limited(&src.join(m.file()), m.size)?;
        prepare(&dir, &m, &bytes)?;
        assert_eq!(staged(&dir)?.unwrap().version, CURRENT);
        let work = dir.join("update-work");
        let files = swap(&dir, &work, &bytes)?;
        assert!(dir.join("DocLens.exe").is_file() && dir.join("assets/onnxruntime.dll").is_file());
        assert!(dir.join("models/dummy.gguf").is_file() && dir.join("data/keep.txt").is_file());
        rollback(&dir, &work, &files)?;
        discard_pending(&dir);
        Ok(())
    }
    #[test]
    fn release_locations_and_existing_settings() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        assert_eq!(current_source(dir), "github");
        fs::write(dir.join("updates.path"), "")?;
        assert!(current_source(dir).is_empty());
        fs::write(dir.join("updates.path"), "\u{feff}D:\\updates\n")?;
        assert_eq!(current_source(dir), "D:\\updates");
        assert_eq!(
            endpoint(None),
            "https://github.com/jy018361-ui/DocLens/releases/latest/download/latest.json"
        );
        for bad in [
            "http://github.com/a",
            "https://github.com.example.net/",
            "https://someone@github.com/",
            "https://127.0.0.1/",
            "https://github.com:8443/",
        ] {
            assert!(!trusted(&reqwest::Url::parse(bad)?))
        }
        assert!(trusted(&reqwest::Url::parse(
            "https://release-assets.githubusercontent.com/a"
        )?));
        Ok(())
    }
    #[tokio::test]
    #[ignore = "真实 GitHub 下载，单独运行"]
    async fn live_github_release() -> Result<()> {
        let raw = fetch(GITHUB, None, None).await?;
        let m = parse(&raw)?;
        let body = fetch(GITHUB, Some(&m), None).await?;
        m.validate(&body)?;
        println!(
            "Verified public GitHub release {} ({} bytes)",
            m.version, m.size
        );
        Ok(())
    }
    #[test]
    fn signature_and_version() -> Result<()> {
        use ring::{
            rand::SystemRandom,
            signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
        };
        let rng = SystemRandom::new();
        let alg = &ECDSA_P256_SHA256_FIXED_SIGNING;
        let pk = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        let key = EcdsaKeyPair::from_pkcs8(alg, pk.as_ref(), &rng).unwrap();
        let as_hex = |v: &[u8]| v.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let mut m = Release {
            version: "0.10.0".into(),
            size: 3,
            sha256: crate::document::hash(b"abc"),
            signature: String::new(),
        };
        let msg = format!("DocLens/windows-x64/v0.10.0/3/{}", m.sha256);
        m.signature = as_hex(key.sign(&rng, msg.as_bytes()).unwrap().as_ref());
        let public = as_hex(key.public_key().as_ref());
        m.verify(&public)?;
        assert!(m.newer("0.9.9")? && !m.newer("0.10.0")? && !m.newer("1.0.0")?);
        assert!(m.validate(b"abc").is_ok() && m.validate(b"abd").is_err());
        assert!(m.verify(PUBLIC).is_err());
        m.version = "1.0.0".into();
        assert!(m.verify(&public).is_err());
        Ok(())
    }
    #[test]
    fn update_and_rollback() -> Result<()> {
        let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let work = base.join("stage");
        fs::create_dir_all(base.join("models"))?;
        fs::write(base.join("models/a.gguf"), b"untouched")?;
        fs::write(base.join("DocLens.exe"), b"before")?;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            "DocLens/DocLens.exe",
            zip::write::SimpleFileOptions::default(),
        )?;
        zip.write_all(b"after")?;
        let files = swap(&base, &work, &zip.finish()?.into_inner())?;
        assert_eq!(fs::read(base.join("DocLens.exe"))?, b"after");
        rollback(&base, &work, &files)?;
        assert_eq!(fs::read(base.join("DocLens.exe"))?, b"before");
        assert_eq!(fs::read(base.join("models/a.gguf"))?, b"untouched");
        for p in [
            "models/m.gguf",
            "data/ocr.sqlite",
            "updates.path",
            "../x.dll",
            "assets/../a.dll",
        ] {
            assert!(!allowed(Path::new(p)))
        }
        fs::remove_dir_all(base)?;
        Ok(())
    }
}
