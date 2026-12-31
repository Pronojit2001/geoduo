//! Local offline `whisper.cpp` voice bundle helper (`geoduo voice-setup`).
//!
//! Manages `%LOCALAPPDATA%/GeoDUO/whisper/`, prints or downloads the official
//! `ggml-org/whisper.cpp` Windows sidecar + model, and configures
//! `stt_endpoint` in `%APPDATA%/GeoDUO/config.json` for zero-cloud-API voice.

use anyhow::{Context, Result};
use geoduo_core::Config;
use std::path::PathBuf;
use std::process::Command;

const DEFAULT_MODEL: &str = "base.en";
const WHISPER_PORT: u16 = 8080;

pub fn whisper_dir() -> Result<PathBuf> {
    let base = dirs::data_local_dir().context("cannot locate local app data directory")?;
    Ok(base.join("GeoDUO").join("whisper"))
}

pub fn model_filename(model: &str) -> String {
    format!("ggml-{model}.bin")
}

pub fn model_url(model: &str) -> String {
    format!(
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{}",
        model_filename(model)
    )
}

pub fn run(model: Option<&str>, check_only: bool, download: bool) -> Result<()> {
    let model = model.unwrap_or(DEFAULT_MODEL);
    let dir = whisper_dir()?;
    let model_path = dir.join(model_filename(model));
    let server_path = dir.join("whisper-server.exe");
    let url = model_url(model);

    println!("GeoDUO offline voice bundle (whisper.cpp)");
    println!("  dir:    {}", dir.display());
    println!(
        "  server: {} ({})",
        server_path.display(),
        if server_path.exists() {
            "installed"
        } else {
            "missing"
        }
    );
    println!(
        "  model:  {} ({})",
        model_path.display(),
        if model_path.exists() {
            "installed"
        } else {
            "missing"
        }
    );

    if check_only {
        return Ok(());
    }

    if download {
        std::fs::create_dir_all(&dir)?;
        if !model_path.exists() {
            println!("Downloading {model} from {url}...");
            let status = Command::new("curl.exe")
                .args(["-L", "--fail", "-o"])
                .arg(&model_path)
                .arg(&url)
                .status()
                .context("failed to run curl.exe")?;
            anyhow::ensure!(status.success(), "download failed for {url}");
        }
        if !server_path.exists() {
            println!(
                "NOTE: Download whisper-server.exe from https://github.com/ggml-org/whisper.cpp/releases\n\
                 and place it in: {}",
                dir.display()
            );
        }
    }

    let mut cfg = Config::load()?;
    cfg.stt_endpoint = Some(format!(
        "http://127.0.0.1:{WHISPER_PORT}/v1/audio/transcriptions"
    ));
    cfg.stt_model = Some(model.to_string());
    cfg.save()?;

    println!(
        "Configured stt_endpoint=http://127.0.0.1:{WHISPER_PORT}/v1/audio/transcriptions (model={model})"
    );
    println!("Start sidecar:");
    println!(
        "  \"{}\" -m \"{}\" --port {WHISPER_PORT} --inference-path /v1/audio/transcriptions",
        server_path.display(),
        model_path.display()
    );
    println!("Then run: geoduo voice");
    Ok(())
}
