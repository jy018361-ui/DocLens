//! Offline integration check. Build a single-layer synthetic GGUF with zero weights.
//! Tests the bundled server's actual protocol, never the quality or speed of Qwen.
use super::*;
use std::io::Write;

fn string(b: &mut Vec<u8>, s: &str) {
    b.extend((s.len() as u64).to_le_bytes());
    b.extend(s.as_bytes())
}
fn scalar(b: &mut Vec<u8>, name: &str, kind: u32, value: u32) {
    string(b, name);
    b.extend(kind.to_le_bytes());
    b.extend(value.to_le_bytes())
}
fn fixture(path: &Path) -> Result<()> {
    let mut b = b"GGUF".to_vec();
    b.extend(3u32.to_le_bytes());
    let mut meta = vec![];
    for (k, s) in [
        ("general.architecture", "llama"),
        ("tokenizer.ggml.model", "llama"),
    ] {
        string(&mut meta, k);
        meta.extend(8u32.to_le_bytes());
        string(&mut meta, s);
    }
    for (k, n) in [
        ("context_length", 262144),
        ("embedding_length", 64),
        ("block_count", 1),
        ("feed_forward_length", 128),
        ("attention.head_count", 1),
        ("attention.head_count_kv", 1),
    ] {
        scalar(&mut meta, &format!("llama.{k}"), 4, n);
    }
    scalar(
        &mut meta,
        "llama.attention.layer_norm_rms_epsilon",
        6,
        1e-5_f32.to_bits(),
    );
    let mut words = vec!["<unk>".to_string(), "<s>".into(), "</s>".into(), "▁".into()];
    words.extend((0..256).map(|i| format!("<0x{i:02X}>")));
    let vocab = words.len() as u64;
    for (field, kind) in [("tokens", 8u32), ("scores", 6), ("token_type", 5)] {
        string(&mut meta, &format!("tokenizer.ggml.{field}"));
        meta.extend(9u32.to_le_bytes());
        meta.extend(kind.to_le_bytes());
        meta.extend(vocab.to_le_bytes());
        for (i, w) in words.iter().enumerate() {
            match kind {
                8 => string(&mut meta, w),
                6 => meta.extend(0f32.to_le_bytes()),
                _ => meta.extend(
                    (match i {
                        0 => 2u32,
                        1 | 2 => 3,
                        3 => 1,
                        _ => 6,
                    })
                    .to_le_bytes(),
                ),
            }
        }
    }
    let tensors = [
        ("token_embd.weight", 64, vocab),
        ("output_norm.weight", 64, 0),
        ("output.weight", 64, vocab),
        ("blk.0.attn_norm.weight", 64, 0),
        ("blk.0.ffn_norm.weight", 64, 0),
        ("blk.0.attn_q.weight", 64, 64),
        ("blk.0.attn_k.weight", 64, 64),
        ("blk.0.attn_v.weight", 64, 64),
        ("blk.0.attn_output.weight", 64, 64),
        ("blk.0.ffn_gate.weight", 64, 128),
        ("blk.0.ffn_down.weight", 128, 64),
        ("blk.0.ffn_up.weight", 64, 128),
    ];
    b.extend((tensors.len() as u64).to_le_bytes());
    b.extend(12u64.to_le_bytes());
    b.extend(meta);
    let mut offset = 0u64;
    for (k, x, y) in tensors {
        string(&mut b, k);
        b.extend(if y > 0 { 2u32 } else { 1u32 }.to_le_bytes());
        b.extend((x as u64).to_le_bytes());
        if y > 0 {
            b.extend(y.to_le_bytes())
        }
        b.extend(0u32.to_le_bytes());
        b.extend(offset.to_le_bytes());
        offset += x * y.max(1) * 4;
    }
    b.resize(b.len().next_multiple_of(32) + offset as usize, 0);
    std::fs::File::create(path)?.write_all(&b)?;
    Ok(())
}

async fn request(server: &Server) -> Result<u64> {
    let body = http()?
        .post(format!("{}/completion", server.url))
        .bearer_auth(&server.key)
        .timeout(Duration::from_secs(15))
        .json(&json!({"prompt":vec![42;80],"n_predict":1,"cache_prompt":true,"temperature":0}))
        .send()
        .await?
        .error_for_status()?
        .json::<serde_json::Value>()
        .await?;
    body["timings"]["cache_n"]
        .as_u64()
        .context("missing cache count")
}

#[tokio::test]
async fn bundled_engine_resets_slot_without_reloading() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let model = dir.path().join("fixture.gguf");
    fixture(&model)?;
    let path = std::env::current_exe()?
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    let base = if path.join("llama/llama-server.exe").is_file() {
        path
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets")
    };
    for (window, q8) in [
        (Window::K64, false),
        (Window::K128, true),
        (Window::K256, false),
    ] {
        let options = Options {
            window,
            q8,
            ..Options::default()
        };
        let mut server = tokio::time::timeout(
            Duration::from_secs(25),
            Server::launch(
                &base,
                &model,
                &crate::tuning::Profile::default(),
                "A".into(),
                false,
                options,
                None,
            ),
        )
        .await??;
        let pid = server.child.id();
        let props = http()?
            .get(format!("{}/props", server.url))
            .bearer_auth(&server.key)
            .send()
            .await?
            .json::<serde_json::Value>()
            .await?;
        assert_eq!(props["default_generation_settings"]["n_ctx"], window.size());
        assert_eq!(request(&server).await?, 0);
        server.counts.insert("A".into(), 80);
        server.bind_scope("A").await?;
        let reused = request(&server).await?;
        ensure!(reused > 0, "未命中相同前缀");
        server.bind_scope("B").await?;
        assert!(server.counts.is_empty());
        assert_eq!(request(&server).await?, 0);
        assert_eq!(pid, server.child.id());
        assert!(server.reusable(options));
        println!("{window:?} q8={q8}: prefix reused {reused}, after scope reset 0, same process");
    }
    Ok(())
}
