use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Global microphone/talk shortcut, e.g. "alt+shift+space".
    pub hotkey: String,
    /// Double-Esc within this window stops the active run.
    pub double_esc_ms: u64,
    /// Applications never captured or controlled (case-insensitive substrings).
    pub excluded_apps: Vec<String>,
    /// When true, Confirm is required for irreversible actions.
    pub confirm_irreversible: bool,
    /// Ask before every click/keystroke (strict mode).
    pub confirm_every_action: bool,
    /// Enable the visual HUD overlay.
    pub show_hud: bool,
    /// Save JSONL traces for `geoduo replay`.
    pub record_traces: bool,
    /// Optional OpenAI-compatible endpoint for model turns.
    pub provider_endpoint: Option<String>,
    pub provider_model: Option<String>,
    /// Optional API key stored locally (used if GEODUO_API_KEY / OPENAI_API_KEY env vars are unset).
    #[serde(default)]
    pub provider_api_key: Option<String>,
    /// Optional OpenAI-compatible `/audio/transcriptions` endpoint for voice input.
    #[serde(default)]
    pub stt_endpoint: Option<String>,
    /// Transcription model name (defaults to `whisper-1` when unset).
    #[serde(default)]
    pub stt_model: Option<String>,
    /// Optional fallback OpenAI-compatible endpoint used automatically if the primary fails.
    #[serde(default)]
    pub fallback_endpoint: Option<String>,
    #[serde(default)]
    pub fallback_model: Option<String>,
    /// Speak `say` replies aloud using offline Windows SAPI TTS (full-duplex voice out).
    #[serde(default = "default_true")]
    pub speak_replies: bool,
    /// Disable reasoning/thinking tokens where the provider supports it (fast preset).
    #[serde(default = "default_true")]
    pub no_think: bool,
    /// Maximum observe → act → settle steps per multi-step task.
    #[serde(default = "default_max_steps")]
    pub max_steps: usize,
    /// Per-session cap on remote provider calls (None = unlimited).
    #[serde(default)]
    pub max_provider_calls: Option<usize>,
    /// Assistive-pointer tremor tolerance radius (pixels) before cursor motion counts as takeover.
    #[serde(default = "default_assistive_radius")]
    pub assistive_pointer_radius_px: i32,
}

fn default_true() -> bool {
    true
}

fn default_assistive_radius() -> i32 {
    12
}

fn default_max_steps() -> usize {
    8
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: "alt+shift+space".into(),
            double_esc_ms: 900,
            excluded_apps: vec![
                "1password".into(),
                "bitwarden".into(),
                "keepass".into(),
                "dashlane".into(),
                "lastpass".into(),
                "keychain access".into(),
            ],
            confirm_irreversible: true,
            confirm_every_action: false,
            show_hud: true,
            record_traces: true,
            provider_endpoint: None,
            provider_model: None,
            provider_api_key: None,
            stt_endpoint: None,
            stt_model: None,
            fallback_endpoint: None,
            fallback_model: None,
            speak_replies: true,
            no_think: true,
            max_steps: 8,
            max_provider_calls: None,
            assistive_pointer_radius_px: 12,
        }
    }
}

impl Config {
    pub fn dir() -> Result<PathBuf> {
        let base = dirs::config_dir().context("cannot locate user config directory")?;
        Ok(base.join("GeoDUO"))
    }

    pub fn path() -> Result<PathBuf> {
        Ok(Self::dir()?.join("config.json"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if !path.exists() {
            return Ok(Self::default());
        }
        let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        let text = std::str::from_utf8(&bytes)
            .with_context(|| format!("invalid UTF-8 in {}", path.display()))?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        serde_json::from_str(text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(&path, json).with_context(|| format!("writing {}", path.display()))
    }

    pub fn is_excluded(&self, window_title: &str) -> bool {
        let lower = window_title.to_ascii_lowercase();
        self.excluded_apps
            .iter()
            .any(|app| lower.contains(&app.to_ascii_lowercase()))
    }

    pub fn traces_dir() -> Result<PathBuf> {
        Ok(Self::dir()?.join("traces"))
    }

    pub fn macros_dir() -> Result<PathBuf> {
        Ok(Self::dir()?.join("macros"))
    }

    pub fn undo_path() -> Result<PathBuf> {
        Ok(Self::dir()?.join("undo.jsonl"))
    }

    pub fn config_for_display(&self) -> String {
        format!(
            "hotkey={} confirm_irreversible={} confirm_every_action={} excluded_apps={}",
            self.hotkey,
            self.confirm_irreversible,
            self.confirm_every_action,
            self.excluded_apps.len()
        )
    }

    pub fn load_or_create<P: AsRef<Path>>(path: P) -> Result<Self> {
        let path = path.as_ref();
        if path.exists() {
            Ok(serde_json::from_slice(&std::fs::read(path)?)?)
        } else {
            let cfg = Self::default();
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, serde_json::to_string_pretty(&cfg)?)?;
            Ok(cfg)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusion_is_case_insensitive() {
        let cfg = Config::default();
        assert!(cfg.is_excluded("1Password - Vault"));
        assert!(!cfg.is_excluded("Notepad"));
    }

    #[test]
    fn round_trip_config() {
        let cfg = Config {
            hotkey: "ctrl+shift+k".into(),
            ..Config::default()
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.hotkey, "ctrl+shift+k");
    }
}
