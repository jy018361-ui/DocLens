use crate::{agent::MODEL, app::root, work};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
pub struct Score {
    threads: usize,
    prompt: f64,
    generation: f64,
}
const BATCHES: [usize; 3] = [512, 256, 128];
fn default_batch() -> usize {
    BATCHES[0]
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct BatchScore {
    size: usize,
    prompt: f64,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Profile {
    pub generation: usize,
    pub prompt: usize,
    pub warm: bool,
    scores: Vec<Score>,
    #[serde(default = "default_batch")]
    pub ubatch: usize,
    #[serde(default)]
    batches: Vec<BatchScore>,
}
fn capacity() -> usize {
    std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(4)
        .min(12)
}
fn choices(max: usize) -> Vec<usize> {
    let mut v = vec![2, 4, 6, 8, max];
    v.retain(|n| *n <= max);
    v.sort_unstable();
    v.dedup();
    v
}
fn slot(mask: Option<usize>) -> String {
    match mask {
        Some(m) => format!("cpu:13361:Q4KM:perf:{m:x}"),
        None => format!("cpu:13361:Q4KM:{}", capacity()),
    }
}
fn limit(mask: Option<usize>) -> usize {
    mask.map(|m| m.count_ones() as usize)
        .unwrap_or(usize::MAX)
        .min(capacity())
}
#[derive(Default, Debug, Copy, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Window {
    #[default]
    #[serde(rename = "64K")]
    K64,
    #[serde(rename = "128K")]
    K128,
    #[serde(rename = "256K")]
    K256,
}
impl Window {
    pub fn size(self) -> usize {
        match self {
            Self::K64 => 65536,
            Self::K128 => 131072,
            Self::K256 => 262144,
        }
    }
    pub fn kv_type(self, quantize: bool) -> &'static str {
        if quantize { "q8_0" } else { "f16" }
    }
}

#[derive(Default, Debug, Copy, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Residency {
    #[default]
    Smart,
    Always,
    Timed,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub window: Window,
    pub residency: Residency,
    pub q8: bool,
    pub skip_warmup: bool,
    pub stream: bool,
    pub ngram: bool,
    pub performance: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            window: Window::default(),
            residency: Residency::default(),
            q8: false,
            skip_warmup: true,
            stream: true,
            ngram: false,
            performance: false,
        }
    }
}
impl Options {
    pub fn read(available: Option<usize>) -> Self {
        let mut opts = work::data()
            .ok()
            .and_then(|c| work::get(&c, "inference:options:1"))
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .unwrap_or_default();
        opts.performance &= available.is_some();
        opts
    }
    pub fn save(&self) -> Result<()> {
        work::put(
            &work::data()?,
            "inference:options:1",
            &serde_json::to_string(self)?,
        )
    }
    pub fn mask(&self, available: Option<usize>) -> Option<usize> {
        available.filter(|_| self.performance)
    }
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            generation: capacity().min(4),
            prompt: capacity().min(4),
            warm: true,
            scores: vec![],
            ubatch: default_batch(),
            batches: vec![],
        }
    }
}
pub fn load(mask: Option<usize>) -> Profile {
    work::data()
        .ok()
        .and_then(|c| work::get(&c, &slot(mask)))
        .and_then(|s| serde_json::from_str::<Profile>(&s).ok())
        .filter(|p| {
            BATCHES.contains(&p.ubatch)
                && [p.prompt, p.generation]
                    .iter()
                    .all(|n| (1..=limit(mask)).contains(n))
        })
        .unwrap_or_else(|| Profile {
            generation: limit(mask).min(4),
            prompt: limit(mask).min(4),
            ..Default::default()
        })
}
pub fn save(profile: &Profile, mask: Option<usize>) -> Result<()> {
    work::put(
        &work::data()?,
        &slot(mask),
        &serde_json::to_string(profile)?,
    )
}
#[derive(Deserialize)]
struct Sample {
    n_ubatch: usize,
    n_threads: usize,
    n_prompt: usize,
    n_gen: usize,
    avg_ts: f64,
}
fn best(rows: &[Score], speed: impl Fn(&Score) -> f64) -> usize {
    let peak = rows.iter().map(&speed).fold(0., f64::max);
    // Prefer fewer threads when performance is close.
    rows.iter()
        .filter(|r| speed(r) >= peak * 0.97)
        .map(|r| r.threads)
        .min()
        .unwrap()
}
fn recommend(list: &[usize], samples: &[Sample], warm: bool) -> Result<Profile> {
    let mut rows = Vec::new();
    for &threads in list {
        let find = |p, g| {
            samples
                .iter()
                .find(|s| {
                    s.n_ubatch == default_batch()
                        && s.n_threads == threads
                        && s.n_prompt == p
                        && s.n_gen == g
                        && s.avg_ts.is_finite()
                        && s.avg_ts > 0.
                })
                .map(|s| s.avg_ts)
                .context("测速结果不完整，仍保留原设置")
        };
        rows.push(Score {
            threads,
            prompt: find(256, 0)?,
            generation: find(0, 64)?,
        });
    }
    ensure!(!rows.is_empty(), "没有可用的测速结果");
    Ok(Profile {
        generation: best(&rows, |r| r.generation),
        prompt: best(&rows, |r| r.prompt),
        warm,
        scores: rows,
        ..Profile::default()
    })
}
fn select_batch(mut profile: Profile, samples: &[Sample]) -> Result<Profile> {
    let mut rows = Vec::new();
    for size in BATCHES {
        let prompt = samples
            .iter()
            .find(|s| {
                s.n_threads == profile.prompt
                    && s.n_ubatch == size
                    && s.n_prompt == 1024
                    && s.n_gen == 0
                    && s.avg_ts.is_finite()
                    && s.avg_ts > 0.
            })
            .context("长文测速结果不完整，仍保留原设置")?
            .avg_ts;
        rows.push(BatchScore { size, prompt });
    }
    let current = rows
        .iter()
        .find(|row| row.size == profile.ubatch)
        .context("无效的读入批量")?;
    let best = rows
        .iter()
        .max_by(|a, b| a.prompt.total_cmp(&b.prompt))
        .unwrap();
    // Only switch on a clear improvement over this run's baseline.
    if best.prompt >= 1.05 * current.prompt {
        profile.ubatch = best.size;
    }
    profile.batches = rows;
    Ok(profile)
}
pub fn benchmark(
    app: tauri::AppHandle,
    profile: Profile,
    long: bool,
    mask: Option<usize>,
) -> Result<Profile> {
    let dir = root();
    let model = dir.join("models").join(MODEL);
    ensure!(
        model.metadata().is_ok_and(|m| m.len() == 20542732576),
        "请先安装完整的指定 GGUF 模型"
    );
    let list = if long {
        vec![profile.prompt]
    } else {
        choices(limit(mask))
    };
    let sizes = if long { &BATCHES[..] } else { &BATCHES[..1] };
    let batches = sizes
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let threads = list
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let total = if long { sizes.len() } else { list.len() * 2 };
    let (prompt, generation) = if long { ("1024", "0") } else { ("256", "64") };
    work::progress(
        Some(&app),
        "本机测速",
        0,
        total,
        "加载已安装的模型，不读取业务资料",
    );
    let mut proc = Command::new(dir.join("llama/llama-bench.exe"))
        .arg("-m")
        .arg(&model)
        .args([
            "--offline",
            "-ngl",
            "0",
            "-p",
            prompt,
            "-n",
            generation,
            "-r",
            "2",
            "-t",
            &threads,
            "-ub",
            &batches,
            "-o",
            "jsonl",
        ])
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("无法启动 llama-bench，请检查程序文件")?;
    crate::cpu::bind(&mut proc, mask)?;
    let stdout = proc.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut rows = vec![];
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(s) = serde_json::from_str::<Sample>(&line) {
                let kind = if s.n_gen > 0 { "生成" } else { "读入" };
                work::progress(
                    Some(&app),
                    "本机测速",
                    rows.len() + 1,
                    total,
                    &format!(
                        "{} 线程 · 批量 {} · {kind} {:.1} token/s",
                        s.n_threads, s.n_ubatch, s.avg_ts
                    ),
                );
                rows.push(s)
            }
        }
        rows
    });
    let begin = Instant::now();
    let status = loop {
        if work::cancelled() || begin.elapsed() > Duration::from_secs(1200) {
            let _ = proc.kill();
            let _ = proc.wait();
            let _ = reader.join();
            if work::cancelled() {
                bail!("已停止测速，原设置保留")
            }
            bail!("测速超时，原设置保留")
        }
        match proc.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(150)),
            Err(e) => {
                let _ = proc.kill();
                let _ = proc.wait();
                bail!("{e}")
            }
        }
    };
    let samples = reader
        .join()
        .map_err(|_| anyhow::anyhow!("读取测速结果失败"))?;
    ensure!(
        status.success(),
        "测速未完成，请检查内存和模型文件，原设置保留"
    );
    ensure!(!work::cancelled(), "已停止测速");
    if long {
        select_batch(profile, &samples)
    } else {
        let mut next = recommend(&list, &samples, profile.warm)?;
        if next.prompt == profile.prompt {
            next.ubatch = profile.ubatch;
            next.batches = profile.batches;
        }
        Ok(next)
    }
}

#[derive(Clone, Copy)]
pub struct Counters {
    prompt: f64,
    prompt_s: f64,
    gen_n: f64,
    gen_s: f64,
    draft: Option<u64>,
    accepted: Option<u64>,
}
#[derive(Serialize, Debug)]
pub struct Rates {
    prompt_s: f64,
    generation_s: f64,
    prompt_tokens: u64,
    generation_tokens: u64,
    draft: Option<u64>,
    accepted: Option<u64>,
}
impl Counters {
    pub fn parse(s: &str) -> Option<Self> {
        let get = |name: &str| {
            s.lines().find_map(|line| {
                let mut parts = line.split_ascii_whitespace();
                if parts.next()? != name {
                    return None;
                }
                parts
                    .next()?
                    .parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite() && *x >= 0.)
            })
        };
        Some(Self {
            prompt: get("llamacpp:prompt_tokens_total")?,
            prompt_s: get("llamacpp:prompt_seconds_total")?,
            gen_n: get("llamacpp:tokens_predicted_total")?,
            gen_s: get("llamacpp:tokens_predicted_seconds_total")?,
            draft: get("llamacpp:spec_decode_num_draft_tokens_total").map(|n| n as u64),
            accepted: get("llamacpp:spec_decode_num_accepted_tokens_total").map(|n| n as u64),
        })
    }
    pub fn delta(self, prev: Self) -> Option<Rates> {
        if self.prompt < prev.prompt
            || self.gen_n <= prev.gen_n
            || self.gen_s <= prev.gen_s
            || self.prompt_s < prev.prompt_s
        {
            return None;
        }
        let diff = |now: Option<u64>, old: Option<u64>| now?.checked_sub(old?);
        let draft = diff(self.draft, prev.draft);
        let accepted =
            diff(self.accepted, prev.accepted).filter(|&n| draft.is_some_and(|d| n <= d));
        Some(Rates {
            draft,
            accepted,
            prompt_s: self.prompt_s - prev.prompt_s,
            generation_s: self.gen_s - prev.gen_s,
            prompt_tokens: (self.prompt - prev.prompt) as u64,
            generation_tokens: (self.gen_n - prev.gen_n) as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_cpu_profiles() {
        let old: Options =
            serde_json::from_str(r#"{"stream":false,"performance":true,"ngram":true}"#).unwrap();
        assert!(old.window == Window::K64 && old.residency == Residency::Smart && !old.q8);
        for (w, n) in [
            (Window::K64, 65536),
            (Window::K128, 131072),
            (Window::K256, 262144),
        ] {
            let opt = Options {
                window: w,
                q8: true,
                residency: Residency::Timed,
                ..old
            };
            let saved: Options =
                serde_json::from_str(&serde_json::to_string(&opt).unwrap()).unwrap();
            assert_eq!(saved.window.size(), n);
            assert!(saved.q8 && saved.residency == Residency::Timed);
        }
        assert!(serde_json::from_str::<Window>(r#""1M""#).is_err());
        assert!(old.skip_warmup && old.performance && old.ngram && !old.stream);
        assert_ne!(slot(Some(3)), slot(None));
        assert!(choices(limit(Some(3))).iter().all(|n| *n <= 2));
        let opt = Options {
            performance: true,
            ..Default::default()
        };
        assert_eq!(opt.mask(None), None);
        assert_eq!(opt.mask(Some(3)), Some(3));
        assert!(Options::default().stream && !Options::default().ngram);
    }
    #[test]
    fn independent_threads_and_partial_results() -> Result<()> {
        assert_eq!(choices(8), vec![2, 4, 6, 8]);
        let mut samples = vec![];
        for (threads, pp, tg) in [(2, 10., 11.), (4, 18., 20.), (8, 32., 20.5)] {
            for (n_prompt, n_gen, avg_ts) in [(256, 0, pp), (0, 64, tg)] {
                samples.push(Sample {
                    n_ubatch: 512,
                    n_threads: threads,
                    n_prompt,
                    n_gen,
                    avg_ts,
                })
            }
        }
        let p = recommend(&[2, 4, 8], &samples, false)?;
        assert_eq!((p.prompt, p.generation, p.warm), (8, 4, false));
        samples.pop();
        assert!(recommend(&[2, 4, 8], &samples, false).is_err());
        Ok(())
    }
    #[test]
    fn long_prompt_benchmark_preserves_old_profiles_and_rejects_noise() -> Result<()> {
        let p: Profile =
            serde_json::from_str(r#"{"generation":2,"prompt":4,"warm":false,"scores":[]}"#)?;
        assert_eq!(p.ubatch, 512);
        let mut rows: Vec<_> = BATCHES
            .iter()
            .zip([100., 104., 89.])
            .map(|(&n_ubatch, avg_ts)| Sample {
                n_threads: 4,
                n_prompt: 1024,
                n_gen: 0,
                n_ubatch,
                avg_ts,
            })
            .collect();
        assert_eq!(select_batch(p.clone(), &rows)?.ubatch, 512);
        rows[1].avg_ts = 110.;
        let p = select_batch(p, &rows)?;
        assert_eq!(
            (p.ubatch, p.prompt, p.generation, p.warm),
            (256, 4, 2, false)
        );
        rows[0].avg_ts = 114.;
        assert_eq!(select_batch(p.clone(), &rows)?.ubatch, 256);
        assert!(select_batch(p.clone(), &rows[..2]).is_err());
        rows[2].n_threads = 8;
        assert!(select_batch(p, &rows).is_err());
        Ok(())
    }
    #[test]
    fn only_measure_current_turn() {
        let counters = |n| {
            Counters::parse(&format!("llamacpp:prompt_tokens_total {n}\nllamacpp:prompt_seconds_total 1.5\nllamacpp:tokens_predicted_total {n}\nllamacpp:tokens_predicted_seconds_total {}",n as f64/20.)).unwrap()
        };
        let rate = counters(90).delta(counters(30)).unwrap();
        assert_eq!(rate.generation_tokens, 60);
        assert_eq!(rate.generation_s, 3.);
        assert!(rate.draft.is_none());
        let mut before = counters(30);
        let mut after = counters(90);
        before.draft = Some(32);
        before.accepted = Some(20);
        after.draft = Some(48);
        after.accepted = Some(25);
        let delta = after.delta(before).unwrap();
        assert_eq!((delta.draft, delta.accepted), (Some(16), Some(5)));
        assert!(counters(30).delta(counters(90)).is_none());
        assert!(Counters::parse("unavailable").is_none());
    }
}
