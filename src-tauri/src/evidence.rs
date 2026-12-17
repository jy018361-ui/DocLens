use crate::{
    app,
    document::{Section, Source},
    work,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    sync::{LazyLock, Mutex},
    time::Instant,
};

static BEFORE: std::sync::OnceLock<Option<i64>> = std::sync::OnceLock::new();
pub fn start() {
    mark("进程入口");
    let now = chrono::Utc::now().timestamp_millis();
    let _ = BEFORE.set(
        std::env::var("DOCLENS_START_MS")
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .and_then(|n| now.checked_sub(n))
            .filter(|n| (0..600000).contains(n)),
    );
}
static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static MARKS: Mutex<Vec<(String, u128)>> = Mutex::new(Vec::new());
pub fn mark(name: &str) {
    let mut list = MARKS.lock().unwrap();
    if !list.iter().any(|(s, _)| s == name) {
        list.push((name.into(), START.elapsed().as_millis()));
    }
}
#[tauri::command]
pub fn startup_times(app: tauri::AppHandle, stage: String) -> Value {
    if stage == "paint" {
        mark("前端首屏")
    } else if stage == "ready" {
        mark("可交互")
    }
    let info = json!({"version":env!("CARGO_PKG_VERSION"),"before":BEFORE.get(),"stages":*MARKS.lock().unwrap()});
    if stage == "ready"
        && std::env::var("DOCLENS_BENCH").as_deref() == Ok("1")
        && app::root().join("test-only.marker").is_file()
    {
        let _ = std::fs::write(app::root().join("startup.json"), info.to_string());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            app.exit(0)
        });
    }
    info
}
pub fn overview(mut d: Source) -> Source {
    for p in &mut d.sections {
        let m = &mut p.index;
        m.types.clear();
        m.originals.clear();
        m.positions.clear();
        if p.kind == "表格" {
            m.rows = p.text.split('\n').count();
            if m.rows > 60 {
                p.text = p.text.split('\n').take(60).collect::<Vec<_>>().join("\n");
            }
        }
    }
    d
}
pub fn row(p: &Section, r: usize) -> usize {
    p.index
        .positions
        .get(r)
        .copied()
        .map(|x| x as usize)
        .unwrap_or(p.index.row.max(1) + r)
}
pub fn column(mut n: usize) -> String {
    let mut s = String::new();
    while n > 0 {
        n -= 1;
        s.insert(0, (b'A' + (n % 26) as u8) as char);
        n /= 26
    }
    s
}
pub fn files(session: &str) -> Result<Vec<(String, String)>> {
    let c = work::data()?;
    let s: String = c.query_row("SELECT body FROM chats WHERE id=?1", [session], |r| {
        r.get(0)
    })?;
    let v: Value = serde_json::from_str(&s)?;
    v["docs"]
        .as_array()
        .context("无附件")?
        .iter()
        .map(|d| {
            Ok((
                d["name"].as_str().context("附件无名称")?.into(),
                d["key"].as_str().unwrap_or("").into(),
            ))
        })
        .collect()
}
pub fn scoped(session: &str, name: String, key: String) -> Result<Source> {
    ensure!(
        files(session)?.contains(&(name.clone(), key.clone())),
        "附件已移出"
    );
    app::lookup(name, key)
}
#[tauri::command]
pub async fn inspect_source(
    session: String,
    name: String,
    key: String,
    part: usize,
    page: usize,
    query: String,
) -> Result<Value, String> {
    (||->Result<_>{
 let d=scoped(&session,name,key)?;
 let p=d.sections.get(part).context("片段已失效")?;
 if !p.index.image.is_empty(){
 let c=work::data()?;
 let boxes=serde_json::from_str::<crate::ocr::Page>(&work::get(&c,&p.index.image).context("识别框已清理")?)?;
 return Ok(json!({"jpg":work::get(&c,&format!("thumb:{}",p.index.image)),"lines":boxes.lines,"size":p.index.dimensions}))
 }
 let mut n=0;let mut out=vec![];
 for (i,s) in p.text.split('\n').enumerate(){
 if !s.contains(&query){continue}
 if n/60==page{
 let mut cells=Vec::new();
 for (j,v) in s.split('\t').enumerate(){
 let t=p.index.types.get(i).and_then(|a|a.as_bytes().get(j)).map_or('S',|b|*b as char);
 let original=p.index.originals.get(&format!("{i}:{j}"));
 cells.push(json!([column(p.index.col.max(1)+j),v,t,original]));
 }
 out.push(json!([row(p,i),cells]));
 }
 n+=1;
 }
 Ok(json!({"rows":out,"count":n}))
 })().map_err(|e|e.to_string())
}
pub fn citations(docs: &[Source], answer: &str) -> Value {
    let mut coverage = Vec::new();
    let mut refs = Vec::new();
    for (i, d) in docs.iter().enumerate() {
        for (j, p) in d.sections.iter().enumerate() {
            let id = format!("{}.{}", i + 1, j + 1);
            let sample = p.kind == "表格" && p.text.len() > 24000;
            let state = if p.text.trim().is_empty() {
                "无文本"
            } else if sample {
                "仅样例"
            } else if !p.warning.is_empty() {
                "有警告"
            } else {
                "已送审"
            };
            coverage.push(json!([id, state]));
        }
    }
    for line in answer.lines().filter(|s| !s.trim().is_empty()) {
        let mut found = false;
        for part in line.split('[').skip(1) {
            let Some((id, tail)) = part.split_once(']') else {
                continue;
            };
            let Some((a, b)) = id.split_once('.') else {
                continue;
            };
            let Ok(i) = a.parse::<usize>() else { continue };
            let Ok(j) = b.parse::<usize>() else { continue };
            let Some(p) = i
                .checked_sub(1)
                .and_then(|i| docs.get(i))
                .and_then(|d| j.checked_sub(1).and_then(|j| d.sections.get(j)))
            else {
                continue;
            };
            let quote = tail
                .trim_start()
                .strip_prefix('「')
                .and_then(|t| t.split_once('」'))
                .map_or("", |(s, _)| s);
            let ok = quote.chars().count() >= 3 && p.text.contains(quote);
            refs.push(json!([id, if ok { "原文命中" } else { "待复核" }, quote]));
            found = true;
        }
        if !found {
            refs.push(json!([
                "",
                "未附出处",
                line.chars().take(66).collect::<String>()
            ]))
        }
    }
    json!({"coverage":coverage,"refs":refs})
}
