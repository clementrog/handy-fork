//! Local corpus replay, adapted from the asr_compare example on branch
//! worktree-agent-a002aa74b16d2a613. Never launches Handy or touches its settings.
//!
//! Build from src-tauri (macOS needs the clang runtime archive):
//! HANDY_FORCE_AI_STUB=1 CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo rustc \
//!   --release --example shared_vocab_compare -- -C link-arg="$(xcrun clang \
//!   -print-resource-dir)/lib/darwin/libclang_rt.osx.a"
//!
//! Run: --model MODEL --private-dir DIR --condition baseline|shared
//! Defaults to Metal (fails rather than silently using CPU). Override with
//! --backend auto|cpu for another host. Run conditions sequentially.
//! DIR holds manifest.json, manual.json, excluded.json and the exporter output.
//! All text is written to private files there. Stdout contains counts only.
//! This reuses the production reader, merge, packing and exact corrections.
//! It does not replay VAD, live drafts, language arbitration or Mode 1.

#[allow(dead_code)]
#[path = "../src/vocabulary/mod.rs"]
mod vocabulary;

use serde::Deserialize;
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use transcribe_cpp::{Backend, Model, ModelOptions, RunExtension, RunOptions, WhisperRunOptions};
use vocabulary::{VocabularyCache, VocabularySnapshot, WHISPER_PROMPT_TOKENS};

#[derive(Deserialize)]
struct Manifest {
    rows: Vec<Row>,
}
#[derive(Deserialize)]
struct Row {
    file: String,
    lang: String,
    split: String,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, &'static str> {
    let bytes = fs::read(path).map_err(|_| "read private input failed")?;
    serde_json::from_slice(&bytes).map_err(|_| "invalid private JSON")
}

fn read_wav(path: &str) -> Result<Vec<f32>, &'static str> {
    let mut reader = hound::WavReader::open(path).map_err(|_| "WAV open failed")?;
    let spec = reader.spec();
    if spec.sample_rate != 16_000 || spec.channels != 1 || spec.bits_per_sample != 16 {
        return Err("expected 16 kHz mono 16-bit WAV");
    }
    reader
        .samples::<i16>()
        .map(|s| {
            s.map(|v| v as f32 / 32768.0)
                .map_err(|_| "WAV sample failed")
        })
        .collect()
}

fn run() -> Result<(), &'static str> {
    let mut model_path = None;
    let mut private_dir = None;
    let mut condition = None;
    let mut backend = Backend::Metal;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--model" => model_path = args.next(),
            "--private-dir" => private_dir = args.next().map(PathBuf::from),
            "--condition" => condition = args.next(),
            "--backend" => {
                backend = match args.next().as_deref() {
                    Some("metal") => Backend::Metal,
                    Some("cpu") => Backend::Cpu,
                    Some("auto") => Backend::Auto,
                    _ => return Err("backend must be metal, cpu or auto"),
                }
            }
            _ => return Err("unknown argument"),
        }
    }
    let dir = private_dir.ok_or("--private-dir required")?;
    let condition = condition.ok_or("--condition required")?;
    if !matches!(condition.as_str(), "baseline" | "shared") {
        return Err("condition must be baseline or shared");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(&dir)
            .map_err(|_| "private directory missing")?
            .permissions()
            .mode()
            & 0o077
            != 0
        {
            return Err("private directory must have mode 0700");
        }
    }
    let manual: Vec<String> = read_json(&dir.join("manual.json"))?;
    let exclusions: Vec<String> = read_json(&dir.join("excluded.json"))?;
    let manifest: Manifest = read_json(&dir.join("manifest.json"))?;
    // The reader still uses its real platform-relative path, under a scratch
    // home prepared by the driver, never under the user's Library directory.
    let cache = VocabularyCache::new(Some(dir.join("home")));
    // Allow an entire polling interval before measurement. An empty merge is
    // valid when every exported name is already manual or was deleted, so it
    // cannot serve as a readiness signal. The driver validates the real export.
    std::thread::sleep(Duration::from_millis(2100));
    transcribe_cpp::disable_logging();
    let model = Model::load_with(
        model_path.ok_or("--model required")?,
        &ModelOptions {
            backend,
            device: None,
        },
    )
    .map_err(|_| "model load failed")?;
    if model.arch() != "whisper" {
        return Err("this comparison requires Whisper");
    }
    let mut session = model.session().map_err(|_| "session failed")?;
    let mut file = OpenOptions::new();
    file.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        file.mode(0o600);
    }
    let output = file
        .open(dir.join(format!("rows-{condition}.jsonl")))
        .map_err(|_| "private output already exists or cannot be created")?;
    let mut output = BufWriter::new(output);
    for (index, row) in manifest.rows.iter().enumerate() {
        // Snapshot creation is what begin_recording_vocabulary does. Token
        // packing happens at ASR time, so report it as a separate measurement.
        let start = Instant::now();
        let (snapshot, baseline_manual) = if condition == "shared" {
            (
                Some(VocabularySnapshot::capture(&cache, &manual, &exclusions)),
                None,
            )
        } else {
            (None, Some(manual.clone()))
        };
        let recording_start_us = start.elapsed().as_secs_f64() * 1e6;
        let start = Instant::now();
        let prompt = match &snapshot {
            Some(snapshot) => snapshot.whisper_prompt(&model),
            None => baseline_manual.map(|words| words.join(", ")),
        };
        let prompt_us = start.elapsed().as_secs_f64() * 1e6;
        let prompt_tokens = prompt
            .as_ref()
            .and_then(|p| model.tokenize(&format!(" {}", p.trim())).ok())
            .map(|t| t.len());
        let options = RunOptions {
            family: prompt.map(|prompt| {
                RunExtension::Whisper(WhisperRunOptions {
                    initial_prompt: Some(prompt),
                    max_prev_context_tokens: (condition == "shared")
                        .then_some(WHISPER_PROMPT_TOKENS as i32),
                    ..Default::default()
                })
            }),
            ..Default::default()
        };
        let pcm = read_wav(&row.file)?;
        let start = Instant::now();
        let transcript = session.run(&pcm, &options).map_err(|_| "ASR failed")?;
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let corrected = snapshot
            .as_ref()
            .map(|s| s.correct(&transcript.text, transcript.language.as_deref(), "whisper"));
        let segments: Vec<_> = transcript
            .segments
            .iter()
            .map(|s| {
                serde_json::json!({
                    "start_ms": s.t0_ms, "end_ms": s.t1_ms, "text": s.text,
                })
            })
            .collect();
        let record = serde_json::json!({
            "file":row.file, "lang":row.lang, "split":row.split,
            "audio_s":pcm.len() as f64 / 16000.0, "ms":ms,
            "recording_start_us":recording_start_us, "prompt_us":prompt_us,
            "prompt_tokens":prompt_tokens, "language":transcript.language,
            "backend":model.backend(),
            "text":transcript.text, "corrected":corrected, "segments":segments,
        });
        writeln!(output, "{record}").map_err(|_| "private output write failed")?;
        output.flush().map_err(|_| "private output flush failed")?;
        if (index + 1) % 25 == 0 || index + 1 == manifest.rows.len() {
            println!(
                "{{\"completed\":{},\"total\":{}}}",
                index + 1,
                manifest.rows.len()
            );
        }
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        // Never log errors from libraries/JSON: they can contain private text.
        eprintln!("{error}");
        std::process::exit(1);
    }
}
