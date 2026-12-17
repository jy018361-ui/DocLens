use crate::{
    document::{FORMATS, Reader, ext},
    work,
};
use anyhow::{Context, Result, ensure};
use calamine::{Data, Reader as _};
use quick_xml::{Reader as Xml, events::Event};
use std::{
    io::{Cursor, Read},
    path::Path,
};
use zip::ZipArchive;

fn decode(bytes: &[u8]) -> Result<String> {
    if let Ok(v) = std::str::from_utf8(bytes) {
        return Ok(v.trim_start_matches('\u{feff}').to_owned());
    }
    let (enc, n) = encoding_rs::Encoding::for_bom(bytes).unwrap_or((encoding_rs::GB18030, 0));
    let (s, _, bad) = enc.decode(&bytes[n..]);
    ensure!(!bad, "无法识别文本编码，请另存为 UTF-8");
    Ok(s.into_owned())
}
fn flat(v: &str) -> String {
    v.replace(['\t', '\n', '\r'], " ")
}
pub fn text(r: &mut Reader, data: &[u8], kind: &str) -> Result<()> {
    let raw = decode(data)?;
    let mut meta = crate::document::Index::default();
    let text = match kind {
        "csv" | "tsv" => {
            let mut csv = csv::ReaderBuilder::new()
                .delimiter(if kind == "csv" { b',' } else { b'\t' })
                .flexible(true)
                .has_headers(false)
                .from_reader(raw.as_bytes());
            let mut rows = Vec::new();
            for (i, row) in csv.records().enumerate() {
                if i % 2000 == 0 {
                    r.report("读取表格", i, 0, "行")?
                }
                let rec = row?;
                meta.positions
                    .push(rec.position().map_or(i as u64 + 1, |p| p.line()));
                rows.push(
                    rec.iter()
                        .enumerate()
                        .map(|(j, v)| {
                            if v.contains(['\n', '\t', '\r']) {
                                meta.originals.insert(format!("{i}:{j}"), v.into());
                            }
                            flat(v)
                        })
                        .collect::<Vec<_>>()
                        .join("\t"),
                )
            }
            meta.row = 1;
            meta.col = 1;
            meta.rows = rows.len();
            rows.join("\n")
        }
        "json" => serde_json::to_string_pretty(&serde_json::from_str::<serde_json::Value>(&raw)?)?,
        _ => raw,
    };
    r.add(
        "全文",
        if matches!(kind, "csv" | "tsv") {
            "表格"
        } else {
            "文本"
        },
        text,
        "",
    );
    r.parts.last_mut().unwrap().index = meta;
    Ok(())
}
fn office_xml(bytes: &[u8]) -> Result<String> {
    let mut xml = Xml::from_reader(bytes);
    let mut out = String::new();
    let mut inside = false;
    let mut in_cell = false;
    loop {
        match xml.read_event()? {
            Event::Start(e) => match e.local_name().as_ref() {
                b"t" => inside = true,
                b"tc" => in_cell = true,
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                b"t" => inside = false,
                b"tc" => {
                    in_cell = false;
                    out.push('\t')
                }
                b"tr" => {
                    if out.ends_with('\t') {
                        out.pop();
                    }
                    out.push('\n')
                }
                b"p" if !in_cell => out.push('\n'),
                b"p" => out.push(' '),
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                b"tab" => out.push('\t'),
                b"br" => out.push('\n'),
                _ => {}
            },
            Event::Text(t) if inside => out.push_str(&t.decode()?),
            Event::CData(t) if inside => out.push_str(&t.decode()?),
            Event::GeneralRef(t) if inside => {
                if let Some(ch) = t.resolve_char_ref()? {
                    out.push(ch)
                } else {
                    out.push_str(&quick_xml::escape::unescape(&format!("&{};", t.decode()?))?)
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out.trim_matches('\n').to_string())
}
fn sheets(r: &mut Reader, data: &[u8]) -> Result<()> {
    let mut wb = calamine::open_workbook_auto_from_rs(Cursor::new(data))
        .context("无法打开工作簿，请检查是否加密")?;
    let names = wb.sheet_names();
    for (i, name) in names.iter().enumerate() {
        r.report("读取工作表", i, names.len(), name)?;
        let area = wb.worksheet_range(name)?;
        ensure!(
            area.get_size().0.saturating_mul(area.get_size().1) <= 10_000_000,
            "工作表 {name} 的占用范围过大"
        );
        let (y, x) = area.start().unwrap_or_default();
        let mut meta = crate::document::Index {
            row: y as usize + 1,
            col: x as usize + 1,
            rows: area.height(),
            ..Default::default()
        };
        let mut rows = Vec::new();
        for (j, row) in area.rows().enumerate() {
            if j % 2000 == 0 {
                work::check()?
            }
            meta.types.push(
                row.iter()
                    .enumerate()
                    .map(|(i, v)| {
                        if matches!(v, Data::DateTime(_))
                            || matches!(v,Data::String(s) if s.contains(['\t','\n','\r']))
                        {
                            meta.originals.insert(format!("{j}:{i}"), v.to_string());
                        }
                        match v {
                            Data::Int(_) | Data::Float(_) => 'N',
                            Data::DateTime(_) | Data::DateTimeIso(_) => 'D',
                            Data::Empty => '_',
                            Data::Error(_) => '!',
                            Data::Bool(_) => 'B',
                            _ => 'S',
                        }
                    })
                    .collect(),
            );
            rows.push(
                row.iter()
                    .map(|v| match v {
                        Data::DateTime(dt) => dt
                            .as_datetime()
                            .map(|d| d.to_string())
                            .unwrap_or_else(|| v.to_string()),
                        _ => flat(&v.to_string()),
                    })
                    .collect::<Vec<_>>()
                    .join("\t"),
            )
        }
        let note = if rows.is_empty() { "空工作表" } else { "" };
        r.add(name, "表格", rows.join("\n"), note);
        r.parts.last_mut().unwrap().index = meta;
        r.report("读取工作表", i + 1, names.len(), name)?;
    }
    Ok(())
}
fn number(s: &str) -> usize {
    s.chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}
pub fn archive(r: &mut Reader, data: &[u8], kind: &str) -> Result<()> {
    let sheet = matches!(kind, "xlsx" | "xls" | "xlsm" | "xlsb" | "ods");
    if kind == "xls" {
        sheets(r, data)?;
        if let Some(p) = r.parts.last_mut() {
            p.warning
                .push_str("旧版 XLS 仅提取单元格，请将含图片的工作簿另存为 XLSX")
        }
        return Ok(());
    }
    let mut zip =
        ZipArchive::new(Cursor::new(data)).context("文件损坏、加密或不符合 Office/ZIP 格式")?;
    ensure!(zip.len() <= 5000, "压缩包条目过多");
    let mut entries = vec![];
    for i in 0..zip.len() {
        let f = zip.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        r.expanded = r.expanded.saturating_add(f.size());
        ensure!(
            r.expanded <= 768 * 1024 * 1024 && f.size() <= 256 * 1024 * 1024,
            "压缩内容过大，请拆分文件"
        );
        let n = f.name().to_owned();
        let suffix = ext(Path::new(&n));
        let media = ["word/media/", "ppt/media/", "xl/media/", "Pictures/"]
            .iter()
            .any(|p| n.starts_with(p));
        let doc = kind == "docx"
            && (n == "word/document.xml"
                || n == "word/footnotes.xml"
                || n == "word/endnotes.xml"
                || n.starts_with("word/header")
                || n.starts_with("word/footer"))
            && n.ends_with(".xml");
        let slide = kind == "pptx" && n.starts_with("ppt/slides/slide") && n.ends_with(".xml");
        if kind == "zip" || media || doc || slide {
            entries.push((i, n, suffix, media))
        }
    }
    if sheet {
        sheets(r, data)?
    }
    if kind != "zip" {
        entries.sort_by_key(|(_, n, _, media)| (*media, n != "word/document.xml", number(n)))
    }
    let total = entries.len();
    let prefix = r.prefix.clone();
    for (j, (i, name, suffix, media)) in entries.into_iter().enumerate() {
        r.report("读取附件", j, total, &name)?;
        let mut bytes = Vec::new();
        let mut file = zip.by_index(i)?;
        let size = file.size();
        file.by_ref().take(size + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 == size, "压缩条目长度异常");
        if kind == "zip" {
            if suffix == "zip" || !FORMATS.contains(&suffix.as_str()) {
                r.add(
                    &name,
                    "跳过",
                    String::new(),
                    "未解析，不支持嵌套 ZIP 或此类型",
                );
                continue;
            }
            r.prefix = format!("{prefix}{name} / ");
            if let Err(e) = r.parse(&bytes, &suffix) {
                work::check()?;
                r.add("读取失败", "失败", String::new(), &e.to_string())
            }
            r.prefix = prefix.clone()
        } else if media {
            if let Err(e) = r.image(&bytes, &format!("内嵌图片 · {name}"), j + 1, total) {
                work::check()?;
                r.add(&name, "失败", String::new(), &format!("图片读取失败：{e}"))
            }
        } else {
            let body = office_xml(&bytes)?;
            let label = if kind == "pptx" {
                format!("幻灯片 {}", number(&name))
            } else if name == "word/document.xml" {
                "正文".into()
            } else {
                name.clone()
            };
            if !body.trim().is_empty() {
                r.add(
                    &label,
                    if kind == "pptx" { "PPT" } else { "Word" },
                    body,
                    "",
                )
            }
        }
        r.report("读取附件", j + 1, total, &name)?;
    }
    Ok(())
}
