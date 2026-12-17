use crate::document::{Section, Source};
use anyhow::{Context, Result, bail, ensure};
use rig::{completion::ToolDefinition, tool::Tool};
use serde::Deserialize;
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};
pub struct DataTools(pub Arc<Vec<Source>>);
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Args {
    op: String,
    source: usize,
    part: usize,
    other: usize,
    other_part: usize,
    column: usize,
    other_column: usize,
    key: usize,
    other_key: usize,
    filter_column: usize,
    operator: String,
    value: String,
    offset: usize,
    a: String,
    b: String,
}
const SCALE: i128 = 1_000_000;
pub(crate) fn decimal(s: &str) -> Result<i128> {
    let clean = s
        .trim()
        .trim_start_matches(['¥', '￥', '$'])
        .replace('，', ",");
    let (neg, val) = if let Some(inner) = clean.strip_prefix('(').and_then(|v| v.strip_suffix(')'))
    {
        (true, inner)
    } else {
        (
            clean.starts_with('-'),
            clean.strip_prefix(['-', '+']).unwrap_or(&clean),
        )
    };
    let (whole, frac) = val.split_once('.').unwrap_or((val, ""));
    let mut groups = whole.split(',');
    let lead = groups.next().unwrap();
    if whole.contains(',') {
        ensure!(
            (1..=3).contains(&lead.len()) && groups.all(|g| g.len() == 3),
            "千位分隔符错误"
        );
    }
    let integer = whole.replace(',', "");
    ensure!(
        frac.len() <= 6
            && !integer.is_empty()
            && integer
                .bytes()
                .chain(frac.bytes())
                .all(|b| b.is_ascii_digit()),
        "数值格式错误，最多 6 位小数"
    );
    let num = format!("{integer}{frac:0<6}").parse::<i128>()?;
    ensure!(num <= i128::MAX / 1_000_000, "数值过大");
    Ok(if neg { -num } else { num })
}
#[test]
fn validate_financial_values() {
    assert_eq!(decimal("￥1,250.20").unwrap(), 1250200000);
    assert_eq!(decimal("(32.50)").unwrap(), -32500000);
    for invalid in ["--5", "12,34", "5)", "(40", "1,0,000", "1.2,0"] {
        assert!(decimal(invalid).is_err());
    }
}
pub(crate) fn fmt(x: i128) -> String {
    let n = x.unsigned_abs();
    format!(
        "{}{}.{:06}",
        if x < 0 { "-" } else { "" },
        n / 1_000_000,
        n % 1_000_000
    )
    .trim_end_matches('0')
    .trim_end_matches('.')
    .into()
}
fn cell(line: &str, col: usize) -> &str {
    line.split('\t')
        .nth(col.saturating_sub(1))
        .unwrap_or("")
        .trim()
}
fn table(data: &[Source], s: usize, p: usize) -> Result<&Section> {
    data.get(s.max(1) - 1)
        .and_then(|d| d.sections.get(p.max(1) - 1))
        .context("文件或片段编号无效")
}
fn records(part: &Section, key: usize, col: usize) -> Result<BTreeMap<String, Vec<String>>> {
    let mut m = BTreeMap::new();
    for (i, row) in part.text.lines().enumerate().skip(1) {
        if row.trim().is_empty() {
            continue;
        }
        let k = cell(row, key);
        ensure!(
            !k.is_empty() && row.split('\t').count() >= col,
            "第 {} 行缺少关键列或核对列",
            i + 1
        );
        m.entry(k.to_owned())
            .or_insert_with(Vec::new)
            .push(cell(row, col).to_string());
    }
    for v in m.values_mut() {
        v.sort()
    }
    Ok(m)
}
fn matches(line: &str, q: &Args) -> Result<bool> {
    if q.filter_column == 0 {
        return Ok(true);
    }
    let c = cell(line, q.filter_column);
    Ok(match q.operator.as_str() {
        "contains" => c.contains(&q.value),
        "eq" | "" => c == q.value,
        "gt" => decimal(c)? > decimal(&q.value)?,
        "lt" => decimal(c)? < decimal(&q.value)?,
        "ge" => decimal(c)? >= decimal(&q.value)?,
        "le" => decimal(c)? <= decimal(&q.value)?,
        _ => bail!("不支持的筛选方式"),
    })
}
fn execute(data: &[Source], q: Args) -> Result<String> {
    let overflow = "数值超出精确范围";
    match q.op.as_str() {
        "list" => {
            return Ok(data
                .iter()
                .enumerate()
                .flat_map(|(i, f)| {
                    f.sections.iter().enumerate().map(move |(j, p)| {
                        format!(
                            "{}.{} {} / {} 共{}行：{}",
                            i + 1,
                            j + 1,
                            f.name,
                            p.label,
                            p.text.lines().count(),
                            p.text
                                .lines()
                                .next()
                                .unwrap_or("")
                                .chars()
                                .take(140)
                                .collect::<String>()
                        )
                    })
                })
                .skip(q.offset)
                .take(12)
                .collect::<Vec<_>>()
                .join("\n"));
        }
        "days" => {
            let parse = |v: &str| chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d");
            return Ok((parse(&q.b)? - parse(&q.a)?).num_days().to_string());
        }
        "add" | "sub" | "mul" | "div" => {
            let (a, b) = (decimal(&q.a)?, decimal(&q.b)?);
            let n = match q.op.as_str() {
                "add" => a.checked_add(b),
                "sub" => a.checked_sub(b),
                "mul" => a.checked_mul(b).map(|v| v / SCALE),
                _ => a.checked_mul(SCALE).and_then(|v| v.checked_div(b)),
            };
            return Ok(fmt(n.context("超出范围或除数为零")?));
        }
        _ => {}
    }
    let p = table(data, q.source, q.part)?;
    ensure!(!p.text.is_empty(), "此片段无文字");
    match q.op.as_str() {
        "read" | "verify" => Ok(p
            .text
            .lines()
            .enumerate()
            .filter(|(_, l)| l.contains(&q.value))
            .skip(q.offset)
            .take(12)
            .map(|(i, l)| format!("{}: {}", i + 1, l))
            .collect::<Vec<_>>()
            .join("\n")),
        "compare" => {
            ensure!(
                q.key > 0 && q.column > 0 && q.other > 0,
                "请指定文件、匹配键和核对列"
            );
            let a = records(p, q.key, q.column)?;
            let b = records(
                table(data, q.other, q.other_part)?,
                if q.other_key == 0 { q.key } else { q.other_key },
                if q.other_column == 0 {
                    q.column
                } else {
                    q.other_column
                },
            )?;
            let mut diff = vec![];
            let mut total = 0;
            for k in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
                if a.get(k) != b.get(k) {
                    if total >= q.offset && diff.len() < 12 {
                        diff.push(format!("{k}：左 {:?} 右 {:?}", a.get(k), b.get(k)))
                    }
                    total += 1;
                }
            }
            Ok(format!(
                "左侧 {} 个键，右侧 {} 个键，差异 {total} 个（按原文精确匹配，重复键保留全部值）\n{}",
                a.len(),
                b.len(),
                diff.join("\n")
            ))
        }
        "rows" | "sum" | "group" | "count" => {
            let mut groups = BTreeMap::<String, i128>::new();
            let mut count = 0;
            let mut rows = vec![];
            let mut skipped = 0;
            if matches!(q.op.as_str(), "sum" | "group") {
                ensure!(q.column > 0, "缺少数值列号")
            }
            if q.op == "group" {
                ensure!(q.key > 0, "缺少分组列号")
            }
            for (i, line) in p.text.lines().enumerate().skip(1) {
                if line.trim().is_empty() {
                    continue;
                }
                match matches(line, &q) {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(_) => {
                        skipped += 1;
                        continue;
                    }
                }
                if q.op == "rows" && count >= q.offset && rows.len() < 12 {
                    rows.push(format!("行{} {line}", i + 1))
                }
                if matches!(q.op.as_str(), "group" | "sum") {
                    let k = if q.op == "group" {
                        cell(line, q.key)
                    } else {
                        "合计"
                    };
                    let Ok(v) = decimal(cell(line, q.column)) else {
                        skipped += 1;
                        continue;
                    };
                    let n = groups.entry(k.to_owned()).or_default();
                    *n = n.checked_add(v).context(overflow)?;
                }
                count += 1;
            }
            let ng = groups.len();
            rows.extend(
                groups
                    .into_iter()
                    .skip(q.offset)
                    .take(12)
                    .map(|(k, n)| format!("{k}: {}", fmt(n))),
            );
            Ok(format!(
                "首行作表头，有效 {count} 行，数值异常跳过 {skipped} 行，{ng} 组\n{}",
                rows.join("\n")
            ))
        }
        _ => bail!("未知工具操作"),
    }
}
impl Tool for DataTools {
    const NAME: &'static str = "document_data";
    type Args = Args;
    type Output = String;
    type Error = std::io::Error;
    async fn definition(&self, _: String) -> ToolDefinition {
        let mut props = json!({"op":{"type":"string","enum":["list","read","verify","rows","count","sum","group","compare","days","add","sub","mul","div"]}});
        for k in [
            "source",
            "part",
            "column",
            "key",
            "other",
            "other_part",
            "other_column",
            "other_key",
            "filter_column",
            "offset",
        ] {
            props[k] = json!({"type":"integer","minimum":0})
        }
        for k in ["operator", "value", "a", "b"] {
            props[k] = json!({"type":"string"})
        }
        ToolDefinition{name:Self::NAME.into(),description:"list 文件与片段。source 文件号、part 片段号、column 数值列、key 分组或关联列均从1起。read 查看原文；verify 用 value 查证。表格首行为表头，rows/count/sum/group 可用 filter_column、operator (eq/contains/gt/ge/lt/le)、value 筛选。compare 按键比对另一表 other 文件号、other_part 片段号、other_key、other_column。offset 从0起分页，每次最多12条。add/sub/mul/div 计算字符串 a 和 b，最多6位小数，乘除截断。days 返回日期 b 减 a 的天数，格式 YYYY-MM-DD。".into(),parameters:json!({"type":"object","properties":props,"required":["op"]})}
    }
    async fn call(&self, q: Args) -> std::io::Result<String> {
        let answer = execute(&self.0, q).unwrap_or_else(|e| format!("查询失败：{e}"));
        Ok(if answer.chars().count() > 1200 {
            format!(
                "{}…（显示截断，请缩小范围）",
                answer.chars().take(1200).collect::<String>()
            )
        } else {
            answer
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reconcile() -> Result<()> {
        let docs: Vec<_> = [
            "客户\t金额\n甲\t100.02\n甲\t-0.01\n乙\t50",
            "客户\t金额\n甲\t100.02\n甲\t-0.01\n乙\t20",
        ]
        .into_iter()
        .map(|t| Source {
            name: "s".into(),
            key: String::new(),
            sections: vec![Section {
                label: "p".into(),
                kind: "表格".into(),
                text: t.into(),
                warning: String::new(),
                ..Default::default()
            }],
        })
        .collect();
        let q = |op: &str| Args {
            op: op.into(),
            source: 1,
            part: 1,
            column: 2,
            key: 1,
            other: 2,
            ..Default::default()
        };
        assert!(execute(&docs, q("compare"))?.contains("差异 1 个"));
        assert!(execute(&docs, q("group"))?.contains("甲: 100.01"));
        assert!(
            execute(
                &docs,
                Args {
                    filter_column: 2,
                    value: "50".into(),
                    operator: "gt".into(),
                    ..q("sum")
                }
            )?
            .contains("合计: 100.02")
        );
        assert_eq!(
            execute(
                &docs,
                Args {
                    a: "0.1".into(),
                    b: "0.2".into(),
                    ..q("add")
                }
            )?,
            "0.3"
        );
        Ok(())
    }
}
