use anyhow::{Context, Result, ensure};
use image::{
    RgbImage,
    imageops::{self, FilterType},
};
use ort::{session::Session, value::Tensor};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Line {
    pub text: String,
    pub score: f32,
    pub rect: [u32; 4],
    pub row: usize,
    pub cell: Option<[usize; 2]>,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct Page {
    pub lines: Vec<Line>,
    pub warning: String,
}
pub struct Engine {
    det: Session,
    rec: Session,
    table: Session,
    dict: Vec<String>,
    tags: Vec<String>,
}
fn load(base: &Path, name: &str) -> Result<Session> {
    let mut b = Session::builder()?
        .with_intra_threads(3)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(b.commit_from_file(base.join(name))?)
}
fn dictionary(s: &Session) -> Result<Vec<String>> {
    let mut chars = vec![String::new()];
    chars.extend(
        s.metadata()?
            .custom("character")
            .context("模型缺少词表")?
            .lines()
            .map(str::to_owned),
    );
    chars.push(" ".into());
    Ok(chars)
}
fn input(img: &RgbImage, w: usize, h: usize, rec: bool) -> Result<Tensor<f32>> {
    let mut data = vec![0.; 3 * w * h];
    for (x, y, p) in img.enumerate_pixels() {
        for c in 0..3 {
            let v = p[2 - c] as f32 / 255.;
            data[(c * h + y as usize) * w + x as usize] = if rec {
                2. * v - 1.
            } else {
                (v - [0.485, 0.456, 0.406][c]) / [0.229, 0.224, 0.225][c]
            };
        }
    }
    Ok(Tensor::from_array(([1, 3, h, w], data))?)
}
fn best(row: &[f32]) -> (usize, f32) {
    row.iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
}
// 检测图上分离连通文字块，扩展边缘后映射回原图。
fn regions(prob: &[f32], w: usize, h: usize, orig: (u32, u32)) -> Vec<[u32; 4]> {
    let mut seen = vec![false; w * h];
    let mut result = vec![];
    let mut stack = vec![];
    for i in 0..w * h {
        if seen[i] || prob[i] < 0.3 {
            continue;
        }
        stack.push(i);
        seen[i] = true;
        let (mut l, mut t, mut r, mut b, mut n, mut score) = (w, h, 0, 0, 0, 0.);
        while let Some(j) = stack.pop() {
            let (x, y) = (j % w, j / w);
            l = l.min(x);
            t = t.min(y);
            r = r.max(x + 1);
            b = b.max(y + 1);
            n += 1;
            score += prob[j];
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let k = yy * w + xx;
                    if !seen[k] && prob[k] >= 0.3 {
                        stack.push(k);
                        seen[k] = true;
                    }
                }
            }
        }
        let (dx, dy) = (r - l, b - t);
        if dx < 3 || dy < 3 || n < 12 || score / (n as f32) < 0.48 {
            continue;
        }
        let pad = (dx * dy * 15 / (20 * (dx + dy))).max(2);
        let sx = |x: usize| (x.min(w) * orig.0 as usize / w) as u32;
        let sy = |y: usize| (y.min(h) * orig.1 as usize / h) as u32;
        result.push([
            sx(l.saturating_sub(pad)),
            sy(t.saturating_sub(pad)),
            sx(r + pad),
            sy(b + pad),
        ]);
    }
    result
}
fn decode(v: &[f32], dict: &[String]) -> (String, f32) {
    let (mut prev, mut text, mut score, mut count) = (0, String::new(), 0., 0);
    for timestep in v.chunks_exact(dict.len()) {
        let (id, p) = best(timestep);
        if id != prev && id != 0 {
            text.push_str(&dict[id]);
            score += p;
            count += 1;
        }
        prev = id;
    }
    (text.trim().to_owned(), score / count.max(1) as f32)
}
impl Engine {
    pub fn open(base: &Path) -> Result<Self> {
        ort::init_from(base.join("onnxruntime.dll"))?
            .with_telemetry(false)
            .commit();
        let det = load(base, "PP-OCRv6_det_small.onnx")?;
        let rec = load(base, "PP-OCRv6_rec_small.onnx")?;
        let table = load(base, "slanet-plus.onnx")?;
        Ok(Self {
            dict: dictionary(&rec)?,
            tags: dictionary(&table)?,
            det,
            rec,
            table,
        })
    }
    fn boxes(&mut self, img: &RgbImage) -> Result<Vec<[u32; 4]>> {
        let scale = (1600. / img.width().max(img.height()) as f32).min(1.5);
        let dim = |x: u32| ((x as f32 * scale / 32.).round() as u32).max(1) * 32;
        let (w, h) = (dim(img.width()), dim(img.height()));
        let small = imageops::resize(img, w, h, FilterType::Triangle);
        let output = self
            .det
            .run(ort::inputs![input(&small, w as _, h as _, false)?])?;
        let (shape, data) = output[0].try_extract_tensor::<f32>()?;
        Ok(regions(
            data,
            shape[3] as _,
            shape[2] as _,
            img.dimensions(),
        ))
    }
    pub fn page(
        &mut self,
        img: RgbImage,
        mut on_box: impl FnMut(usize, usize) -> Result<()>,
    ) -> Result<Page> {
        ensure!(img.width() > 0 && img.height() > 0, "图片尺寸无效");
        let mut boxes = self.boxes(&img)?;
        boxes.sort_by_key(|p| p[1] + p[3]);
        let mut lines = vec![];
        let mut processed = 0;
        on_box(0, boxes.len())?;
        let mut start = 0;
        let mut row = 0;
        let mut empty = 0;
        while start < boxes.len() {
            let a = boxes[start];
            let mut end = start + 1;
            while end < boxes.len()
                && boxes[end][1] + boxes[end][3] - (a[1] + a[3]) < (a[3] - a[1]).max(2)
            {
                end += 1
            }
            boxes[start..end].sort_by_key(|p| p[0]);
            for &rect in &boxes[start..end] {
                processed += 1;
                if processed % 4 == 0 || processed == boxes.len() {
                    on_box(processed - 1, boxes.len())?;
                }
                let [l, t, r, b] = rect;
                if r <= l || b <= t {
                    continue;
                }
                let crop = imageops::crop_imm(&img, l, t, r - l, b - t).to_image();
                let width = ((48. * (r - l) as f32 / (b - t) as f32).ceil() as u32).clamp(8, 2304);
                let resized = imageops::resize(&crop, width, 48, FilterType::Triangle);
                let output = self.rec.run(ort::inputs![input(
                    &resized,
                    width.max(320) as usize,
                    48,
                    true
                )?])?;
                let (shape, data) = output[0].try_extract_tensor::<f32>()?;
                ensure!(shape[2] as usize == self.dict.len(), "识别字典与模型不匹配");
                let (text, score) = decode(data, &self.dict);
                if !text.is_empty() {
                    lines.push(Line {
                        text,
                        score,
                        rect,
                        row,
                        cell: None,
                    })
                } else {
                    empty += 1
                }
            }
            start = end;
            row += 1;
        }
        on_box(boxes.len(), boxes.len())?;
        let mut warning = if lines.is_empty() {
            "未识别到文字".into()
        } else if empty > 0 {
            format!("{empty} 个检测框无识别结果")
        } else {
            String::new()
        };
        if lines.len() >= 4 && self.cells(&img, &mut lines).is_err() {
            warning.push_str(" 表格分析失败，已保留原文");
        }
        Ok(Page { lines, warning })
    }
    // 表格坐标作为补充，不删除任何框外文字。
    fn cells(&mut self, img: &RgbImage, lines: &mut [Line]) -> Result<()> {
        let side = img.width().max(img.height()) as f32;
        let dim = |n: u32| ((488. * n as f32 / side) as u32).clamp(1, 488);
        let small = imageops::resize(
            img,
            dim(img.width()),
            dim(img.height()),
            FilterType::Triangle,
        );
        let out = self
            .table
            .run(ort::inputs![input(&small, 488, 488, false)?])?;
        let (_, xy) = out[0].try_extract_tensor::<f32>()?;
        let (shape, probs) = out[1].try_extract_tensor::<f32>()?;
        ensure!(shape[2] as usize == self.tags.len(), "表格字典不匹配");
        let (mut row, mut col) = (0, 0);
        let mut cells = vec![];
        for (p, points) in probs.chunks_exact(self.tags.len()).zip(xy.chunks_exact(8)) {
            let k = best(p).0;
            if k == self.tags.len() - 1 {
                break;
            }
            match self.tags[k].as_str() {
                "<tr>" => {
                    row += 1;
                    col = 0
                }
                "<td>" | "<td" | "<td></td>" => {
                    col += 1;
                    let mut bounds = [side, side, 0., 0.];
                    for pair in points.chunks_exact(2) {
                        for i in 0..2 {
                            bounds[i] = bounds[i].min(pair[i] * side);
                            bounds[i + 2] = bounds[i + 2].max(pair[i] * side)
                        }
                    }
                    cells.push(([row, col], bounds));
                }
                _ => {}
            }
        }
        if row < 2 || !cells.iter().any(|(rc, _)| rc[1] >= 2) {
            return Ok(());
        }
        for line in lines {
            let [l, t, r, b] = line.rect;
            let (x, y) = ((l + r) as f32 / 2., (t + b) as f32 / 2.);
            line.cell = cells
                .iter()
                .find(|(_, v)| x >= v[0] && x <= v[2] && y >= v[1] && y <= v[3])
                .map(|c| c.0);
        }
        Ok(())
    }
}
