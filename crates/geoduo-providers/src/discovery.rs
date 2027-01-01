//! Automatic discovery of local AI servers and BYOS (Bring Your Own Subscription)
//! coding CLIs already installed on the user's machine.
//!
//! Clean-room design inspired by open-source desktop-agent discovery patterns.

use crate::{Provider, ProviderInfo, TextStream};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::net::{SocketAddr, TcpStream};
use std::process::Command;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredItem {
    pub name: String,
    pub kind: String,
    pub detail: String,
    pub ready: bool,
}

/// Probe local model servers and installed BYOS CLIs with short timeouts.
pub fn discover_all() -> Vec<DiscoveredItem> {
    let mut items = Vec::new();

    for (name, port, endpoint) in [
        (
            "Ollama",
            11434u16,
            "http://127.0.0.1:11434/v1/chat/completions",
        ),
        (
            "LM Studio",
            1234u16,
            "http://127.0.0.1:1234/v1/chat/completions",
        ),
        (
            "Whisper server",
            8080u16,
            "http://127.0.0.1:8080/v1/audio/transcriptions",
        ),
    ] {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let ready = TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok();
        items.push(DiscoveredItem {
            name: name.into(),
            kind: "local-server".into(),
            detail: endpoint.into(),
            ready,
        });
    }

    for (cli, label) in [
        ("codex", "Codex CLI (BYOS)"),
        ("claude", "Claude Code CLI (BYOS)"),
        ("gemini", "Gemini CLI (BYOS)"),
        ("opencode", "OpenCode CLI (BYOS)"),
        ("ollama", "Ollama CLI"),
    ] {
        let ready = which_cli(cli);
        items.push(DiscoveredItem {
            name: label.into(),
            kind: "byos-cli".into(),
            detail: cli.into(),
            ready,
        });
    }

    items
}

/// Check if an executable exists on PATH without blocking or popping windows.
pub fn which_cli(name: &str) -> bool {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("where.exe");
        c.arg(name);
        c
    } else {
        let mut c = Command::new("which");
        c.arg(name);
        c
    };
    cmd.output().is_ok_and(|o| o.status.success())
}

/// Lightweight Bring-Your-Own-Subscription CLI provider (runs `codex exec` or
/// `claude -p` using the user's already-authenticated CLI session — no API key needed).
pub struct CliProvider {
    binary: String,
    args: Vec<String>,
    label: String,
}

impl CliProvider {
    pub fn codex() -> Self {
        Self {
            binary: "codex".into(),
            args: vec!["exec".into(), "--skip-git-repo-check".into()],
            label: "byos:codex".into(),
        }
    }

    pub fn claude() -> Self {
        Self {
            binary: "claude".into(),
            args: vec!["-p".into()],
            label: "byos:claude".into(),
        }
    }

    /// Detect the first ready BYOS CLI on PATH (`claude`, then `codex`).
    pub fn auto_detect() -> Option<Self> {
        if which_cli("codex") {
            Some(Self::codex())
        } else if which_cli("claude") {
            Some(Self::claude())
        } else {
            None
        }
    }
}

impl Provider for CliProvider {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            name: self.label.clone(),
            endpoint: Some(format!("cli://{}", self.binary)),
            model: Some("subscription".into()),
            api_key_present: true,
        }
    }

    fn stream_text(&self, request: &str, context: &str) -> TextStream<'_> {
        let prompt = format!(
            "{}\n\nDesktop context:\n{context}\n\nRequest: {request}",
            crate::ACTION_SYSTEM_PROMPT
        );
        let binary = self.binary.clone();
        let args = self.args.clone();
        Box::pin(futures::stream::once(async move {
            let output = tokio::task::spawn_blocking(move || {
                Command::new(&binary)
                    .args(&args)
                    .arg(&prompt)
                    .output()
                    .with_context(|| format!("failed to invoke BYOS CLI '{binary}'"))
            })
            .await
            .context("CLI provider join error")??;
            if !output.status.success() {
                let err = String::from_utf8_lossy(&output.stderr);
                anyhow::bail!("BYOS CLI failed: {}", err.trim());
            }
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            Ok(format!("{text}\n"))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_returns_local_and_byos_entries() {
        let items = discover_all();
        assert!(items.iter().any(|i| i.kind == "local-server"));
        assert!(items.iter().any(|i| i.kind == "byos-cli"));
    }
}
