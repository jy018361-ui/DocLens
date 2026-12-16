use crate::{
    agent::{MODEL, Server},
    document,
    document::Source,
};
use anyhow::{Context, Result};
use rust_xlsxwriter::Workbook;
use std::path::{Path, PathBuf};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;
type Service = tokio::sync::Mutex<Option<Server>>;
pub fn root() -> PathBuf {
    std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned()
}
fn assets() -> PathBuf {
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
async fn recognize(app: tauri::AppHandle, path: PathBuf) -> Result<Source, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let c = crate::work::data().map_err(|e| e.to_string())?;
        document::recognize(&path, &assets(), c, Some(&app)).map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn read_source(name: String, key: String) -> Result<Source, String> {
    lookup(name, key).map_err(|e| e.to_string())
}
fn lookup(name: String, key: String) -> Result<Source> {
    anyhow::ensure!(key.starts_with("v2:"), "缓存标识无效");
    let raw = crate::work::get(&crate::work::data()?, &key).context("缓存已清理，请重新解析")?;
    Ok(Source {
        name,
        key,
        sections: serde_json::from_str(&raw)?,
    })
}
#[tauri::command]
async fn analyze(
    app: tauri::AppHandle,
    state: tauri::State<'_, Service>,
    sources: Vec<(String, String)>,
    task: String,
    past: String,
) -> Result<String, String> {
    let mut guard = state.lock().await;
    let result = async {
        let docs = sources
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
        if guard.is_none() {
            crate::work::progress(Some(&app), "加载 Qwen", 0, 0, "本机 CPU 推理");
            *guard = Some(Server::start(&root()).await?);
        }
        guard.as_ref().unwrap().run(&app, docs, &task, &past).await
    };
    let answer =
        tokio::select! {r=result=>r,_=crate::work::interrupt()=>Err(anyhow::anyhow!("已取消分析"))};
    guard.take();
    answer.map_err(|e| format!("{e:#}"))
}
#[tauri::command]
async fn release(state: tauri::State<'_, Service>) -> Result<(), String> {
    state.lock().await.take();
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
            crate::work::control,
            crate::work::history,
            crate::update::software_update,
            model_status,
            analyze,
            release,
            export,
            crate::install::model_progress,
            crate::install::test_source,
            crate::install::install_model,
            crate::install::pause_download
        ])
        .build(tauri::generate_context!())
        .expect("无法启动 DocLens");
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
