use crate::{
    ocr::{Engine, Page},
    work,
};
use anyhow::{Context, Result, bail, ensure};
use image::{ImageDecoder, RgbImage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::Cursor, path::Path};
use windows::{Data::Pdf::*, Storage::Streams::*};

pub const FORMATS: &[&str] = &[
    "png", "jpg", "jpeg", "bmp", "webp", "tif", "tiff", "pdf", "docx", "pptx", "xlsx", "xlsm",
    "xls", "xlsb", "ods", "txt", "md", "log", "csv", "tsv", "json", "xml", "zip",
];
#[derive(Debug, Default, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Index {
    pub row: usize,
    pub col: usize,
    pub rows: usize,
    pub types: Vec<String>,
    pub originals: std::collections::BTreeMap<String, String>,
    pub image: String,
    pub dimensions: [u32; 2],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<u64>,
}
#[derive(Debug, Default, Serialize, Deserialize, Clone)]
pub struct Section {
    pub label: String,
    pub kind: String,
    pub text: String,
    pub warning: String,
    #[serde(default)]
    pub index: Index,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Source {
    pub name: String,
    pub key: String,
    pub sections: Vec<Section>,
}
pub fn ext(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}
pub fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
pub struct Reader<'a> {
    pub parts: Vec<Section>,
    pub engine: Option<Engine>,
    pub base: &'a Path,
    pub app: Option<&'a tauri::AppHandle>,
    pub c: rusqlite::Connection,
    pub prefix: String,
    pub expanded: u64,
}
impl Reader<'_> {
    pub fn report(&self, stage: &str, n: usize, total: usize, detail: &str) -> Result<()> {
        work::check()?;
        work::progress(
            self.app,
            stage,
            n,
            total,
            &format!("{}{detail}", self.prefix),
        );
        Ok(())
    }
    pub fn add(&mut self, label: &str, kind: &str, text: String, warning: &str) {
        self.parts.push(Section {
            label: format!("{}{label}", self.prefix),
            kind: kind.into(),
            text,
            warning: warning.into(),
            index: Index::default(),
        })
    }
    fn picture(&mut self, img: RgbImage, label: &str, n: usize, total: usize) -> Result<()> {
        self.report("全量 OCR", n.saturating_sub(1), total, label)?;
        let mut hasher = Sha256::new();
        hasher.update(img.width().to_le_bytes());
        hasher.update(img.height().to_le_bytes());
        hasher.update(img.as_raw());
        let key = format!("img02:{:x}", hasher.finalize());
        let dims = [img.width(), img.height()];
        let thumb = format!("thumb:{key}");
        if work::get(&self.c, &thumb).is_none() {
            use base64::Engine as _;
            let small =
                image::imageops::thumbnail(&img, img.width().min(1100), img.height().min(1600));
            let mut buf = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 82)
                .encode_image(&small)?;
            work::put(
                &self.c,
                &thumb,
                &base64::engine::general_purpose::STANDARD.encode(buf),
            )?;
        }
        let saved = work::get(&self.c, &key);
        let p: Page = if let Some(saved) = saved {
            serde_json::from_str(&saved)?
        } else {
            if self.engine.is_none() {
                self.engine = Some(Engine::open(self.base)?);
            }
            let app = self.app;
            let tag = format!("{}{label}", self.prefix);
            let p = self.engine.as_mut().unwrap().page(img, |i, count| {
                work::check()?;
                let detail = if count == 0 {
                    tag.clone()
                } else {
                    format!("{tag} · 文字框 {i}/{count}")
                };
                work::progress(app, "全量 OCR", n.saturating_sub(1), total, &detail);
                Ok(())
            })?;
            work::put(&self.c, &key, &serde_json::to_string(&p)?)?;
            p
        };
        let mut rows = std::collections::BTreeMap::<usize, Vec<String>>::new();
        let mut low = 0;
        for line in p.lines {
            if line.score < 0.85 {
                low += 1
            }
            let row = rows.entry(line.row).or_default();
            if let Some([_, col]) = line.cell {
                if col > 0 && col <= 200 && row.len() < col - 1 {
                    row.resize(col - 1, String::new())
                }
            }
            row.push(line.text);
        }
        let text = rows
            .into_values()
            .map(|r| r.join("\t"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut note = p.warning;
        if low > 0 {
            note.push_str(&format!(" {low} 处低置信度"))
        }
        self.add(label, "OCR", text, note.trim());
        self.parts.last_mut().unwrap().index = Index {
            image: key,
            dimensions: dims,
            ..Default::default()
        };
        self.report("全量 OCR", n, total, label)
    }
    pub fn image(&mut self, data: &[u8], label: &str, n: usize, total: usize) -> Result<()> {
        if data.starts_with(b"II*\0") || data.starts_with(b"MM\0*") {
            return self.tiff(data, label);
        }
        let mut dec = image::ImageReader::new(Cursor::new(data))
            .with_guessed_format()?
            .into_decoder()?;
        let orientation = dec.orientation()?;
        let mut img = image::DynamicImage::from_decoder(dec)?;
        img.apply_orientation(orientation);
        self.picture(img.into_rgb8(), label, n, total)
    }
    fn tiff(&mut self, data: &[u8], label: &str) -> Result<()> {
        use tiff::{
            ColorType,
            decoder::{Decoder, DecodingResult},
        };
        let mut d = Decoder::new(Cursor::new(data))?;
        let mut count = 1;
        while d.more_images() {
            work::check()?;
            d.next_image()?;
            count += 1;
        }
        let mut d = Decoder::new(Cursor::new(data))?;
        for i in 1..=count {
            let (w, h) = d.dimensions()?;
            let color = d.colortype()?;
            let buf = match d.read_image()? {
                DecodingResult::U8(v) => v,
                DecodingResult::U16(v) => v.into_iter().map(|x| (x >> 8) as u8).collect(),
                _ => bail!("不支持的 TIFF 色深"),
            };
            let rgb = match color {
                ColorType::RGB(_) => buf,
                ColorType::RGBA(_) => buf
                    .chunks_exact(4)
                    .flat_map(|x| [x[0], x[1], x[2]])
                    .collect(),
                ColorType::Gray(1) => buf
                    .chunks_exact(w.div_ceil(8) as usize)
                    .flat_map(|r| {
                        (0..w as usize).flat_map(move |x| {
                            [if r[x / 8] & (128 >> (x % 8)) == 0 {
                                0
                            } else {
                                255
                            }; 3]
                        })
                    })
                    .collect(),
                ColorType::Gray(8 | 16) => buf.into_iter().flat_map(|v| [v; 3]).collect(),
                _ => bail!("不支持的 TIFF 颜色格式"),
            };
            self.picture(
                RgbImage::from_raw(w, h, rgb).context("TIFF 数据不完整")?,
                &format!("{label} · 第 {i} 页"),
                i,
                count,
            )?;
            if i < count {
                d.next_image()?
            }
        }
        Ok(())
    }
    fn pdf(&mut self, data: &[u8]) -> Result<()> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(data)?;
        writer.StoreAsync()?.get()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let pdf = PdfDocument::LoadFromStreamAsync(&stream)?
            .get()
            .context("PDF 读取失败，可能有打开密码")?;
        let native = pdfplumber::Pdf::open(data, None).ok();
        let count = pdf.PageCount()? as usize;
        for i in 0..count {
            let label = format!("第 {} 页", i + 1);
            self.report("解析 PDF", i, count, &label)?;
            let (txt, has_image) = native
                .as_ref()
                .and_then(|p| p.page(i).ok())
                .map(|p| (p.extract_text(&Default::default()), !p.images().is_empty()))
                .unwrap_or((String::new(), true));
            let good =
                txt.chars().any(|c| c.is_alphanumeric()) && !txt.contains(['\u{fffd}', '\0']);
            if good && !has_image {
                self.add(&label, "PDF", txt, "");
                self.report("提取文字", i + 1, count, &label)?;
                continue;
            }
            let page = pdf.GetPage(i as u32)?;
            let out = InMemoryRandomAccessStream::new()?;
            let opts = PdfPageRenderOptions::new()?;
            let size = page.Size()?;
            let zoom = (200.0_f32 / 96.).min(3600. / size.Width.max(size.Height));
            opts.SetDestinationWidth((size.Width * zoom) as u32)?;
            opts.SetDestinationHeight((size.Height * zoom) as u32)?;
            page.RenderWithOptionsToStreamAsync(&out, &opts)?.get()?;
            let reader = DataReader::CreateDataReader(&out.GetInputStreamAt(0)?)?;
            let mut bytes = vec![0; out.Size()? as usize];
            reader.LoadAsync(bytes.len() as u32)?.get()?;
            reader.ReadBytes(&mut bytes)?;
            page.Close()?;
            self.picture(
                image::load_from_memory(&bytes)?.into_rgb8(),
                &label,
                i + 1,
                count,
            )?;
            if good {
                let block = self.parts.last_mut().unwrap();
                let clean = |t: &str| t.split_whitespace().collect::<String>();
                let native_lines = txt
                    .lines()
                    .map(clean)
                    .collect::<std::collections::HashSet<_>>();
                let extra = block
                    .text
                    .lines()
                    .filter(|l| !native_lines.contains(&clean(l)))
                    .collect::<Vec<_>>()
                    .join("\n");
                block.text = txt;
                if !extra.is_empty() {
                    block.text.push_str("\n[整页 OCR 补充，可能含重复]\n");
                    block.text.push_str(&extra);
                }
                block.kind = "PDF + OCR".into();
            }
        }
        Ok(())
    }
    pub fn parse(&mut self, data: &[u8], suffix: &str) -> Result<()> {
        self.report("读取文件", 0, 0, suffix)?;
        match suffix {
            "pdf" => self.pdf(data),
            "png" | "jpg" | "jpeg" | "bmp" | "webp" | "tif" | "tiff" => {
                self.image(data, "图片", 1, 1)
            }
            "docx" | "pptx" | "xlsx" | "xlsm" | "xls" | "ods" | "xlsb" | "zip" => {
                crate::formats::archive(self, data, suffix)
            }
            "txt" | "md" | "log" | "csv" | "tsv" | "json" | "xml" => {
                crate::formats::text(self, data, suffix)
            }
            _ => bail!("暂不支持 .{suffix}，请先转换为 PDF 或现代 Office 格式"),
        }
    }
}
pub fn recognize(
    path: &Path,
    base: &Path,
    c: rusqlite::Connection,
    app: Option<&tauri::AppHandle>,
) -> Result<Source> {
    let suffix = ext(path);
    ensure!(
        path.metadata()?.len() <= 512 * 1024 * 1024,
        "单个文件超过 512 MB，请拆分后重试"
    );
    let data = std::fs::read(path)?;
    let key = format!("v3:{}:{}", suffix, hash(&data));
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    if let Some(s) = work::get(&c, &key)
        && let Ok(sections) = serde_json::from_str::<Vec<Section>>(&s)
        && !sections
            .iter()
            .any(|p| matches!(p.kind.as_str(), "失败" | "跳过"))
        && sections.iter().any(|p| !p.text.trim().is_empty())
    {
        work::progress(app, "读取缓存", 1, 1, &name);
        return Ok(Source {
            name,
            key,
            sections,
        });
    }
    let mut reader = Reader {
        parts: vec![],
        engine: None,
        base,
        c,
        app,
        prefix: String::new(),
        expanded: 0,
    };
    reader.parse(&data, &suffix)?;
    ensure!(!reader.parts.is_empty(), "没有可读取的内容");
    work::put(&reader.c, &key, &serde_json::to_string(&reader.parts)?)?;
    Ok(Source {
        name,
        key,
        sections: reader.parts,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample() -> Result<()> {
        let base = Path::new("../assets");
        for ext in ["png", "pdf"] {
            let s = recognize(
                &base.join(format!("sample.{ext}")),
                base,
                work::db(Path::new(":memory:"))?,
                None,
            )?;
            assert_eq!(s.sections.len(), if ext == "pdf" { 2 } else { 1 });
            for p in s.sections {
                assert!(
                    p.text.contains("备注") && p.text.contains("合同") && p.text.contains("12800")
                )
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod coverage {
    use super::*;
    #[test]
    #[ignore = "执行 packaging/fixtures.py 后运行"]
    fn formats_and_resume() -> Result<()> {
        let base = Path::new("../assets");
        let dir = base.join("fixtures");
        let temp = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        for (file, expected) in [
            ("two.tiff", "12800"),
            ("合同.docx", "合同条款 A & B"),
            ("票据.xlsx", "00123\t12800"),
            ("演示.pptx", "销售进度"),
            ("mixed.pdf", "MIXED-PAGE"),
            ("bundle.zip", "来自文件甲"),
        ] {
            let path = dir.join(file);
            let a = recognize(&path, base, work::db(&temp)?, None)?;
            assert!(
                a.sections.iter().any(|p| p.text.contains(expected)),
                "{file}: {a:?}"
            );
            if file != "bundle.zip" {
                assert!(
                    a.sections
                        .iter()
                        .any(|p| p.text.contains("12800") && p.kind.contains("OCR")),
                    "{file}: {a:?}"
                )
            }
            if file == "bundle.zip" {
                assert!(a.sections.iter().any(|p| p.kind == "跳过"));
                assert!(a.sections.iter().any(|p| p.text.contains("12500")))
            }
            if file == "two.tiff" {
                assert_eq!(a.sections.len(), 2)
            }
            if file == "mixed.pdf" {
                assert_eq!(a.sections[0].kind, "PDF");
                assert!(a.sections[0].text.contains("DIGITAL-PAGE"))
            }
            let loaded = recognize(&path, Path::new("not-present"), work::db(&temp)?, None)?;
            assert_eq!(a.sections.len(), loaded.sections.len());
        }
        std::fs::remove_file(temp)?;
        Ok(())
    }
}
