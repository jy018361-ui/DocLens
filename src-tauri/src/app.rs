use crate::tuning::{self, Options};
use crate::{
    agent::{MODEL, Server},
    document,
    document::Source,
};
use anyhow::{Context, Result};
use rust_xlsxwriter::Workbook;
use std::path::{Path, PathBuf};
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
type Service = tokio::sync::Mutex<Option<Server>>;
pub fn root() -> PathBuf {
    std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned()
}
pub fn assets() -> PathBuf {
    if cfg!(debug_assertions) && !root().join("assets").exists() {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assets")
    } else {
        root().join("assets")
    }
}
#[tauri::command]
async fn pick(app: tauri::AppHandle) -> Vec<PathBuf> {
    app.dialog()
        .file()
        .add_filter("文档", document::FORMATS)
        .blocking_pick_files()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|x| x.into_path().ok())
        .collect()
}
#[tauri::command]
fn model_status() -> bool {
    root()
        .join("models")
        .join(MODEL)
        .metadata()
        .is_ok_and(|m| m.len() == 20542732576)
        && root().join("llama/llama-server.exe").is_file()
}
#[tauri::command]
async fn recognize(
    app: tauri::AppHandle,
    path: PathBuf,
    expected: Option<String>,
) -> Result<Source, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let c = crate::work::data().map_err(|e| e.to_string())?;
        let source =
            document::recognize(&path, &assets(), c, Some(&app)).map_err(|e| format!("{e:#}"))?;
        if let Some(old) = expected {
            if old.strip_prefix("v2:") != source.key.strip_prefix("v3:") {
                return Err("原件内容已变化，保留旧缓存。请作为新附件添加。".into());
            }
        }
        Ok(crate::evidence::overview(source))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn read_source(
    session: String,
    name: String,
    key: String,
    full: Option<bool>,
) -> Result<Source, String> {
    crate::evidence::scoped(&session, name, key)
        .map(|s| {
            if full == Some(true) {
                s
            } else {
                crate::evidence::overview(s)
            }
        })
        .map_err(|e| e.to_string())
}
pub fn lookup(name: String, key: String) -> Result<Source> {
    anyhow::ensure!(
        key.starts_with("v2:") || key.starts_with("v3:"),
        "缓存标识无效"
    );
    let raw = crate::work::get(&crate::work::data()?, &key).context("缓存已清理，请重新解析")?;
    Ok(Source {
        name,
        key,
        sections: serde_json::from_str(&raw)?,
    })
}
#[tauri::command]
async fn performance(
    app: tauri::AppHandle,
    state: tauri::State<'_, Service>,
    action: String,
    window: Option<tuning::Window>,
    residency: Option<tuning::Residency>,
) -> Result<serde_json::Value, String> {
    let result = async {
        let mut guard = state
            .try_lock()
            .map_err(|_| anyhow::anyhow!("当前正在推理或测速，请稍后再试"))?;
        let available = crate::cpu::performance_mask();
        let mut options = Options::read(available);
        let mask = options.mask(available);
        let mut p = tuning::load(mask);
        let mut preload_s = None;
        if action == "preload" {
            anyhow::ensure!(p.warm, "请先启用同一会话保留模型");
            let (_, seconds) = tokio::select! {
                r=ensure_loaded(&mut guard,&app,&p,options,mask,"")=>r,
                _=crate::work::interrupt()=>Err(anyhow::anyhow!("已停止提前加载"))
            }?;
            preload_s = Some(seconds);
            keep(&app, guard.as_mut().unwrap(), options.residency);
        } else if action == "window" {
            let next = window.context("请选择上下文大小")?;
            if options.window != next {
                guard.take();
                options.window = next;
            }
        } else if action == "q8" {
            guard.take();
            options.q8 = !options.q8;
        } else if action == "residency" {
            options.residency = residency.context("请选择常驻策略")?;
            p.warm = true;
            if let Some(server) = guard.as_mut() {
                keep(&app, server, options.residency);
            }
        } else if action == "warmup" {
            guard.take();
            options.skip_warmup = !options.skip_warmup;
        } else if action == "tune" || action == "batch" {
            guard.take();
            let long = action == "batch";
            p = tauri::async_runtime::spawn_blocking(move || tuning::benchmark(app, p, long, mask))
                .await??;
        } else if action == "reset" {
            guard.take();
            p = tuning::Profile::default();
            options = Options::default();
            if let Some(m) = available {
                let mut perf = p.clone();
                perf.generation = perf.generation.min(m.count_ones() as usize);
                perf.prompt = perf.generation;
                tuning::save(&perf, available)?;
            }
        } else if action == "stream" {
            options.stream = !options.stream;
        } else if action == "ngram" {
            guard.take();
            options.ngram = !options.ngram;
        } else if action == "cores" {
            anyhow::ensure!(available.is_some(), "未检测到可单独调度的性能核");
            guard.take();
            options.performance = !options.performance;
            let warm = p.warm;
            p = tuning::load(options.mask(available));
            p.warm = warm;
        } else if action == "toggle" {
            p.warm = !p.warm;
            if !p.warm {
                guard.take();
            }
        } else if action == "unload" {
            guard.take();
        } else {
            anyhow::ensure!(action == "status", "未知性能设置")
        }
        if matches!(
            action.as_str(),
            "tune" | "batch" | "reset" | "toggle" | "cores" | "residency"
        ) {
            tuning::save(&p, options.mask(available))?
        }
        if matches!(
            action.as_str(),
            "reset" | "stream" | "ngram" | "cores" | "warmup" | "window" | "q8" | "residency"
        ) {
            options.save()?;
        }
        Ok::<_, anyhow::Error>(serde_json::json!({
            "profile": p, "preload_s": preload_s,
            "loaded": guard.is_some(),
            "options": options,
            "fast_threads": available.map(usize::count_ones).unwrap_or(0)
        }))
    }
    .await;
    result.map_err(|e| format!("{e:#}"))
}

async fn ensure_loaded(
    guard: &mut Option<Server>,
    app: &tauri::AppHandle,
    profile: &tuning::Profile,
    options: Options,
    mask: Option<usize>,
    scope: &str,
) -> Result<(bool, f64)> {
    let start = std::time::Instant::now();
    if let Some(server) = guard.as_mut().filter(|s| profile.warm && s.mask == mask) {
        if server.reusable(options) && server.bind_scope(scope).await.is_ok() {
            crate::work::progress(Some(app), "复用本地模型", 0, 0, "准备资料");
            return Ok((true, 0.0));
        }
    }
    guard.take();
    crate::work::progress(
        Some(app),
        "加载 Qwen",
        0,
        0,
        &format!("本机 CPU 推理 · {}K", options.window.size() / 1024),
    );
    let initial = Server::start(
        &root(),
        profile,
        scope.to_owned(),
        options.ngram,
        options,
        mask,
    )
    .await;
    *guard = Some(match initial {
        Ok(s) => s,
        Err(_) if options.ngram => {
            crate::work::gate().await?;
            crate::work::progress(Some(app), "重试加载", 0, 0, "尝试关闭推测解码");
            Server::start(&root(), profile, scope.to_owned(), false, options, mask).await?
        }
        Err(e) => return Err(e),
    });
    Ok((false, start.elapsed().as_secs_f64()))
}

fn keep(app: &tauri::AppHandle, server: &mut Server, policy: tuning::Residency) {
    let app = app.clone();
    let last_used = std::time::Instant::now();
    server.last_used = last_used;
    if policy == tuning::Residency::Always {
        return;
    }
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            let state = app.state::<Service>();
            let mut guard = state.lock().await;
            if !guard.as_ref().is_some_and(|s| s.last_used == last_used) {
                break;
            }
            if crate::agent::release_idle(policy, last_used.elapsed(), crate::engine::free_mb()) {
                guard.take();
                break;
            }
        }
    });
}

#[tauri::command]
async fn analyze(
    app: tauri::AppHandle,
    state: tauri::State<'_, Service>,
    sources: Vec<(String, String)>,
    task: String,
    session: String,
    request_id: String,
    manual: Option<crate::audit::Plan>,
    parent: Option<String>,
) -> Result<serde_json::Value, String> {
    let mut guard = state.lock().await;
    let available = crate::cpu::performance_mask();
    let options = Options::read(available);
    let mask = options.mask(available);
    let profile = tuning::load(mask);
    let result = async {
        crate::work::progress(Some(&app), "读取资料", 0, sources.len(), "核验附件版本");
        anyhow::ensure!(
            sources == crate::evidence::files(&session)?,
            "附件版本已变化"
        );
        anyhow::ensure!(
            !task.trim().is_empty() && task.len() <= 2400,
            "请填写要求，最多约 800 个汉字"
        );
        let memory = crate::memory::load(&session, &sources, &task)?;
        let past = memory.text.as_str();
        let task = if memory.note.is_empty() {
            task
        } else {
            format!(
                "会话业务口径（本轮明确要求优先）：{}\n本轮任务：{}",
                memory.note, task
            )
        };
        let scope = document::hash(&serde_json::to_vec(&(&session, &sources))?);
        let docs = sources
            .clone()
            .into_iter()
            .map(|(name, key)| lookup(name, key))
            .collect::<Result<Vec<_>>>()?;
        anyhow::ensure!(
            !docs.is_empty()
                && docs
                    .iter()
                    .all(|d| d.sections.iter().any(|p| !p.text.trim().is_empty())
                        && !d
                            .sections
                            .iter()
                            .any(|p| matches!(p.kind.as_str(), "跳过" | "失败"))),
            "存在未读取的文件，请检查原文"
        );
        crate::work::gate().await?;
        let use_plan = manual.is_some()
            || docs
                .iter()
                .any(|d| d.sections.iter().any(|s| s.kind == "表格"))
                && (crate::audit::wants(&task)
                    || parent.is_some()
                    || task.contains("列出")
                    || task.contains("计算")
                    || task.contains("明细")
                    || docs.iter().any(|d| {
                        d.sections
                            .iter()
                            .any(|s| s.kind == "表格" && s.text.len() > 24000)
                    }));
        let job = if use_plan {
            Some(crate::audit::Job::open(
                &session,
                &sources,
                &task,
                past,
                &manual,
                parent.as_deref(),
            )?)
        } else {
            None
        };
        if let Some(job) = &job {
            if let Some(a) = &job.ready {
                return Ok(serde_json::json!({"answer":a["answer"],"audit":a,"reused":true}));
            }
            if let Some(p) = manual.or_else(|| job.saved.clone()) {
                if options.residency != tuning::Residency::Always && crate::engine::free_mb() < 4096
                {
                    guard.take();
                }
                return job.finish(&app, &docs, p);
            }
        }
        let (warm, load_s) =
            ensure_loaded(&mut guard, &app, &profile, options, mask, &scope).await?;
        if let Some(job) = job {
            let plan = tokio::time::timeout(
                std::time::Duration::from_secs(1800),
                job.automatic(guard.as_ref().unwrap(), &app, &docs, &task, past),
            )
            .await
            .map_err(|_| anyhow::anyhow!("规划超时，已保存完成的提取步骤"))??;
            if let Some(p) = plan {
                if options.residency != tuning::Residency::Always && crate::engine::free_mb() < 4096
                {
                    guard.take();
                }
                return job.finish(&app, &docs, p);
            }
        }
        let server = guard.as_mut().unwrap();
        let before = server.counters().await;
        let preview = |text: &str| {
            let _ = app.emit_to(
                "main",
                "answer-preview",
                serde_json::json!({"id":request_id,"text":text}),
            );
        };
        let crate::agent::Analysis {
            answer,
            evidence,
            segments,
            compact,
            source_chars,
            input,
            cached,
            count_hits,
            focused,
            summaries,
            reused,
        } = server
            .run(
                &app,
                docs,
                &task,
                past,
                if options.stream { Some(&preview) } else { None },
            )
            .await?;
        crate::work::gate().await?;
        let output_tokens = server.output_tokens(&answer).await;
        let rates = if let Some(prev) = before {
            server.counters().await.and_then(|v| v.delta(prev))
        } else {
            None
        };
        Ok::<_, anyhow::Error>(serde_json::json!({
            "answer": answer,"evidence":evidence,
            "stats": {
                "stream": options.stream, "compact": compact, "source_chars": source_chars, "skip_warmup": options.skip_warmup,
                "window": server.window.size(), "q8":server.q8,
                "input":input, "cached":cached, "count_hits":count_hits,"focused":focused,
                "recent": memory.recent,"earlier":memory.earlier,"omitted":memory.omitted,"pinned":!memory.note.is_empty(),
                "ngram": server.ngram,
                "fallback": options.ngram && !server.ngram,
                "performance": server.mask.is_some(),
                "segments": segments, "summaries": summaries, "reused": reused,
                "ubatch": profile.ubatch, "output_tokens": output_tokens,
                "load_s": load_s, "warm": warm, "rates": rates,
                "threads": profile.generation, "batch": profile.prompt
            }
        }))
    };
    let answer =
        tokio::select! {r=result=>r,_=crate::work::interrupt()=>Err(anyhow::anyhow!("已取消分析"))};
    if let Some(server) = guard.as_mut() {
        if !profile.warm
            || crate::work::cancelled()
            || (answer.is_err() && server.bind_scope("").await.is_err())
        {
            guard.take();
        } else {
            keep(&app, server, options.residency);
        }
    }
    answer.map_err(|e| format!("{e:#}"))
}
#[tauri::command]
async fn clear_context(state: tauri::State<'_, Service>) -> Result<(), String> {
    let mut guard = state.lock().await;
    if let Some(s) = guard.as_mut() {
        if s.bind_scope("").await.is_err() {
            guard.take();
        }
    }
    Ok(())
}
fn excel(path: &Path, content: &str) -> Result<()> {
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    let mut widths = Vec::<usize>::new();
    let mut row = 0;
    for line in content.lines() {
        let t = line.trim();
        let cols: Vec<&str> = if t.starts_with('|') && t.ends_with('|') && t.len() > 1 {
            let v: Vec<_> = t[1..t.len() - 1].split('|').map(str::trim).collect();
            if v.iter()
                .all(|x| x.contains('-') && x.chars().all(|c| c == '-' || c == ':'))
            {
                continue;
            }
            v
        } else {
            line.split('\t').collect()
        };
        for (i, col) in cols.into_iter().enumerate() {
            if i >= widths.len() {
                widths.push(12)
            }
            widths[i] = widths[i].max(
                col.chars()
                    .map(|c| if c.is_ascii() { 1 } else { 2 })
                    .sum::<usize>()
                    + 3,
            );
            sheet.write_string(row, u16::try_from(i)?, col)?;
        }
        row += 1;
    }
    for (i, w) in widths.iter().enumerate() {
        sheet.set_column_width(i as u16, (*w).min(100) as f64)?;
    }
    book.save(path)?;
    Ok(())
}
fn word(path: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default();
    zip.start_file("[Content_Types].xml", opts)?;
    zip.write_all(br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#)?;
    zip.start_file("_rels/.rels", opts)?;
    zip.write_all(br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#)?;
    zip.start_file("word/document.xml", opts)?;
    zip.write_all(br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#)?;
    for line in text.lines() {
        let clean: String = line
            .chars()
            .filter(|c| !c.is_control() || *c == '\t')
            .collect();
        write!(
            zip,
            "<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
            quick_xml::escape::escape(&clean)
        )?
    }
    zip.write_all(b"</w:body></w:document>")?;
    std::fs::write(path, zip.finish()?.into_inner())?;
    Ok(())
}
#[tauri::command]
async fn export(app: tauri::AppHandle, name: String, content: String) -> Result<bool, String> {
    let (label, extension) = if name.ends_with(".docx") {
        ("Word", "docx")
    } else {
        ("Excel", "xlsx")
    };
    let file = app
        .dialog()
        .file()
        .add_filter(label, &[extension])
        .set_file_name(name)
        .blocking_save_file();
    let Some(file) = file else { return Ok(false) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
    {
        return Err(format!("请保存为 .{extension} 文件"));
    }
    if extension == "docx" {
        word(&path, &content)
    } else {
        excel(&path, &content)
    }
    .context("导出失败")
    .map_err(|e| format!("{e:#}"))?;
    Ok(true)
}
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Service::default())
        .invoke_handler(tauri::generate_handler![
            pick,
            recognize,
            read_source,
            crate::evidence::inspect_source,
            crate::evidence::startup_times,
            crate::audit::results,
            crate::audit::deliver,
            crate::work::control,
            crate::work::history,
            crate::update::software_update,
            model_status,
            analyze,
            performance,
            clear_context,
            export,
            crate::install::model_progress,
            crate::install::test_source,
            crate::install::install_model,
            crate::install::pause_download
        ])
        .build(tauri::generate_context!())
        .expect("无法启动 DocLens");
    crate::evidence::mark("窗口创建");
    app.run(|handle, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            let service = handle.state::<Service>();
            // Interrupt an in-flight call so its local model process is also reaped.
            crate::work::control(2);
            tauri::async_runtime::block_on(async {
                if let Ok(mut guard) =
                    tokio::time::timeout(std::time::Duration::from_secs(3), service.lock()).await
                {
                    guard.take();
                }
            });
        }
    });
}
#[cfg(test)]
mod tests {
    #[test]
    fn xlsx() {
        let dir = std::path::Path::new("../assets");
        super::word(&dir.join("sample.docx"), "文档输出 A & B").unwrap();
        super::excel(
            &dir.join("sample.xlsx"),
            "|合同号|金额|备注|\n|---|---|---|\n|000123|12800.00|=1+2|",
        )
        .unwrap()
    }
}
