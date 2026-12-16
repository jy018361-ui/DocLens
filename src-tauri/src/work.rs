use anyhow::{Result, bail};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::atomic::{AtomicU8, Ordering::SeqCst},
    time::Duration,
};
use tauri::Emitter;

static ACTION: AtomicU8 = AtomicU8::new(0);
#[tauri::command]
pub fn control(action: u8) {
    ACTION.store(action, SeqCst)
}
pub fn cancelled() -> bool {
    ACTION.load(SeqCst) == 2
}
pub fn check() -> Result<()> {
    while ACTION.load(SeqCst) == 1 {
        std::thread::sleep(Duration::from_millis(100));
    }
    if ACTION.load(SeqCst) == 2 {
        bail!("任务已取消，已完成的内容保留")
    }
    Ok(())
}
pub async fn gate() -> Result<()> {
    while ACTION.load(SeqCst) == 1 {
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    if ACTION.load(SeqCst) == 2 {
        bail!("任务已取消")
    }
    Ok(())
}
pub async fn interrupt() {
    while ACTION.load(SeqCst) != 2 {
        tokio::time::sleep(Duration::from_millis(200)).await
    }
}
pub fn progress(
    app: Option<&tauri::AppHandle>,
    stage: &str,
    current: usize,
    total: usize,
    detail: &str,
) {
    if let Some(app) = app {
        let _ = app.emit(
            "work-progress",
            json!({"stage":stage,"current":current,"total":total,"detail":detail}),
        );
    }
}
pub fn db(path: &Path) -> Result<Connection> {
    let c = Connection::open(path)?;
    c.busy_timeout(Duration::from_secs(8))?;
    c.execute_batch("CREATE TABLE IF NOT EXISTS cache(k TEXT PRIMARY KEY, body TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS chats(id TEXT PRIMARY KEY, title TEXT NOT NULL, updated INTEGER NOT NULL, body TEXT NOT NULL);")?;
    Ok(c)
}
pub fn data() -> Result<Connection> {
    let dir = crate::app::root().join("data");
    std::fs::create_dir_all(&dir)?;
    db(&dir.join("ocr.sqlite"))
}
pub fn get(c: &Connection, key: &str) -> Option<String> {
    c.query_row("SELECT body FROM cache WHERE k=?1", [key], |r| r.get(0))
        .ok()
}
pub fn put(c: &Connection, key: &str, body: &str) -> Result<()> {
    c.execute("INSERT OR REPLACE INTO cache VALUES(?1,?2)", [key, body])?;
    Ok(())
}
#[tauri::command]
pub async fn history(action: String, id: String, body: Option<Value>) -> Result<Value, String> {
    history_in(&data().map_err(|e| e.to_string())?, action, id, body).map_err(|e| e.to_string())
}
fn history_in(c: &Connection, action: String, id: String, body: Option<Value>) -> Result<Value> {
    match action.as_str() {
        "list" => {
            let mut stmt = c.prepare("SELECT id,title,updated FROM chats ORDER BY updated DESC")?;
            let v=stmt.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"updated":r.get::<_,i64>(2)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(json!(v))
        }
        "read" => {
            let s: String =
                c.query_row("SELECT body FROM chats WHERE id=?1", [id], |r| r.get(0))?;
            Ok(serde_json::from_str(&s)?)
        }
        "save" => {
            let b = body.unwrap_or_default();
            let name = b["title"].as_str().unwrap_or("新任务");
            c.execute(
                "INSERT OR REPLACE INTO chats VALUES(?1,?2,?3,?4)",
                rusqlite::params![
                    id,
                    name,
                    chrono::Utc::now().timestamp_millis(),
                    b.to_string()
                ],
            )?;
            Ok(Value::Null)
        }
        "delete" => {
            c.execute("DELETE FROM chats WHERE id=?1", [id])?;
            Ok(Value::Null)
        }
        _ => bail!("无效操作"),
    }
}
#[test]
fn restored_session_keeps_files_and_turns() -> Result<()> {
    let c = db(Path::new(":memory:"))?;
    let run = |op: &str, id: &str, body| history_in(&c, op.into(), id.into(), body);
    let chat = json!({"title":"审计","docs":[{"key":"v2:x"},{"key":"v2:y"}],"turns":[{"q":"核对","a":"一致","keys":["v2:x","v2:y"]}]});
    run("save", "first", Some(chat.clone()))?;
    run("save", "other", Some(json!({"title":"独立资料"})))?;
    assert_eq!(run("list", "", None)?.as_array().unwrap().len(), 2);
    assert_eq!(run("read", "first", None)?, chat);
    run("delete", "first", None)?;
    assert!(run("read", "first", None).is_err());
    assert_eq!(run("read", "other", None)?["title"], "独立资料");
    Ok(())
}
