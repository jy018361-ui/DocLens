//! Derive bounded, extractive memory from the saved conversation, never another session.
//! No second copy of financial text, no extra inference, no delimiter-based role parsing.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Default, Debug)]
pub struct Memory {
    pub text: String,
    pub note: String,
    pub recent: usize,
    pub earlier: usize,
    pub omitted: usize,
}
pub fn load(session: &str, sources: &[(String, String)], question: &str) -> Result<Memory> {
    let raw: String =
        crate::work::data()?.query_row("SELECT body FROM chats WHERE id=?1", [session], |r| {
            r.get(0)
        })?;
    from_chat(&serde_json::from_str(&raw)?, sources, question)
}

fn excerpt(s: &str, n: usize) -> String {
    if s.chars().nth(n).is_none() {
        return s.to_owned();
    }
    let head = s.chars().take(n * 2 / 3).collect::<String>();
    let tail = s.chars().rev().take(n / 3).collect::<Vec<_>>();
    format!("{head}…{}", tail.iter().rev().collect::<String>())
}
fn pairs(s: &str) -> HashSet<(char, char)> {
    s.chars()
        .zip(s.chars().skip(1))
        .filter(|(a, b)| a.is_alphanumeric() && b.is_alphanumeric())
        .collect()
}
fn from_chat(chat: &Value, sources: &[(String, String)], question: &str) -> Result<Memory> {
    let turns = chat["turns"].as_array().context("会话记录无效")?;
    let offset = chat["memoryFrom"].as_u64().unwrap_or(0) as usize;
    let note = chat["memo"].as_str().unwrap_or("").trim();
    ensure!(note.chars().count() <= 800, "会话口径最多 800 字");
    let mut mem = Memory {
        note: note.to_string(),
        ..Default::default()
    };
    let valid: Vec<_> = turns
        .iter()
        .enumerate()
        .skip(offset)
        .filter_map(|(i, t)| {
            let files = t["files"].as_array()?;
            let keys = t["keys"].as_array()?;
            let q = t["q"].as_str()?;
            let a = t["a"].as_str()?;
            if a.trim().is_empty()
                || t["pending"] == true
                || t["error"].is_string()
                || files.is_empty()
                || keys.len() != files.len()
                || !files.iter().zip(keys).all(|(f, k)| {
                    sources.iter().any(|(name, key)| {
                        f.as_str() == Some(name.as_str()) && k.as_str() == Some(key.as_str())
                    })
                })
            {
                return None;
            }
            Some((i + 1, q, a))
        })
        .collect();
    // Keep recent turns whole. Long answers and older turns compete for space as excerpts.
    let mut remaining = 4800usize;
    let mut lines = Vec::new();
    for &(i, q, a) in valid.iter().rev().take(4) {
        let cost = q.chars().count() + a.chars().count() + 30;
        if cost > remaining {
            break;
        }
        remaining -= cost;
        lines.push((i, format!("第{i}轮 用户：{q}\n助手：{a}")));
        mem.recent += 1;
    }
    let old = &valid[..valid.len() - mem.recent];
    let terms = pairs(question);
    let mut ranked = vec![];
    for &(i, q, a) in old {
        let snippet = excerpt(a, 200);
        let overlap =
            pairs(q).intersection(&terms).count() + pairs(&snippet).intersection(&terms).count();
        let rule = [
            "口径",
            "仅限",
            "排除",
            "忽略",
            "一律",
            "以后",
            "不含税",
            "基准日",
            "只统计",
            "币种",
            "截止",
            "剔除",
        ]
        .iter()
        .any(|key| q.contains(key));
        let selected =
            question.contains(&format!("第{i}轮")) || (i == 1 && question.contains("第一轮"));
        let score = (
            selected,
            i == old.last().unwrap().0,
            rule,
            overlap,
            i == old[0].0,
            i,
        );
        ranked.push((score, q, snippet));
    }
    ranked.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    let mut left = 2600usize;
    for ((explicit, _, _, _, _, i), q, a) in ranked {
        let line = format!(
            "第{i}轮摘录 用户：{}\n助手：{}",
            excerpt(q, if explicit { 500 } else { 160 }),
            a
        );
        let cost = line.chars().count() + 1;
        if cost > left {
            continue;
        }
        left -= cost;
        mem.earlier += 1;
        lines.push((i, line));
    }
    mem.omitted = old.len() - mem.earlier;
    lines.sort_by_key(|(i, _)| *i);
    mem.text = lines
        .into_iter()
        .map(|(_, s)| s)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(mem)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn turn(q: &str, a: &str) -> Value {
        json!({"q":q,"a":a,"files":["合同"],"keys":["v3:x"]})
    }
    #[test]
    fn scoped_memory_survives_restart_and_respects_reset() -> Result<()> {
        let files = vec![("合同".to_string(), "v3:x".to_string())];
        let mut items = vec![turn("排除境外交易", "已确认范围")];
        for i in 2..=34 {
            items.push(turn(&format!("问题{i}"), &"答".repeat(300)))
        }
        items.push(json!({"files":["合同"],"keys":["v3:old"],"q":"合同","a":"旧版内容"}));
        items
            .push(json!({"files":["合同"],"keys":["v3:x"],"pending":true,"q":"中断","a":"半成品"}));
        let mut chat = json!({"turns":items,"memo":"按人民币列示"});
        let restored: Value = serde_json::from_str(&chat.to_string())?;
        let m = from_chat(&restored, &files, "对照第12轮")?;
        assert_eq!(m.note, "按人民币列示");
        assert!(
            m.text.contains("排除境外交易")
                && m.text.contains("问题12")
                && m.text.contains("问题34")
        );
        assert!(!m.text.contains("旧版内容") && !m.text.contains("半成品"));
        assert!(m.recent == 4 && m.earlier > 1 && m.omitted > 0 && m.text.chars().count() < 7500);
        assert!(from_chat(&chat, &[], "")?.text.is_empty());
        chat["memoryFrom"] = json!(36);
        assert!(from_chat(&chat, &files, "")?.text.is_empty());
        Ok(())
    }
    #[test]
    fn one_long_answer_does_not_evict_the_question() -> Result<()> {
        let t = turn("金额大于一千元", &"甲".repeat(12000));
        let mem = from_chat(
            &json!({"turns":[t]}),
            &[("合同".into(), "v3:x".into())],
            "再筛选",
        )?;
        assert!(mem.text.contains("金额大于一千元") && mem.earlier == 1 && mem.text.len() < 1000);
        Ok(())
    }
}
