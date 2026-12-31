//! Trace-to-macro compiler and persistent macro store.
//!
//! Compiles recorded `RunRecord` traces into reusable, named `MacroDef` files
//! under `%APPDATA%/GeoDUO/macros/`. Every step still passes through
//! `geoduo_safety::SafetyGate` when executed.

use crate::{Action, trace::RunRecord};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacroDef {
    pub name: String,
    pub description: String,
    pub source_run_id: String,
    pub created_at: DateTime<Utc>,
    pub steps: Vec<Action>,
}

impl MacroDef {
    /// Sanitize a macro name into a safe file stem.
    pub fn sanitize_name(name: &str) -> Result<String> {
        let cleaned: String = name
            .trim()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c.to_ascii_lowercase()
                } else if c.is_whitespace() {
                    '-'
                } else {
                    '_'
                }
            })
            .collect();
        let cleaned = cleaned.trim_matches(|c| c == '-' || c == '_').to_string();
        if cleaned.is_empty() {
            bail!("macro name cannot be empty");
        }
        Ok(cleaned)
    }
}

/// Compile a recorded run into a reusable macro.
///
/// Prefers `record.raw_actions` for lossless fidelity; falls back to parsing
/// `record.actions` streaming lines/captions for legacy traces.
pub fn compile_trace(name: &str, record: &RunRecord) -> Result<MacroDef> {
    let safe_name = MacroDef::sanitize_name(name)?;
    let steps: Vec<Action> = if !record.raw_actions.is_empty() {
        record
            .raw_actions
            .iter()
            .filter(|a| !matches!(a, Action::Done { .. } | Action::Label { .. } | Action::Stop))
            .cloned()
            .collect()
    } else {
        record
            .actions
            .iter()
            .filter_map(|s| parse_caption_or_line(s))
            .filter(|a| !matches!(a, Action::Done { .. } | Action::Label { .. } | Action::Stop))
            .collect()
    };
    if steps.is_empty() {
        bail!("trace '{}' has no compilable actions", record.run_id);
    }
    Ok(MacroDef {
        name: safe_name,
        description: record.request.clone(),
        source_run_id: record.run_id.clone(),
        created_at: Utc::now(),
        steps,
    })
}

fn parse_caption_or_line(s: &str) -> Option<Action> {
    let s = s.trim();
    if let Ok(a) = s.parse::<Action>() {
        return Some(a);
    }
    if s.eq_ignore_ascii_case("next tab") {
        return Some(Action::NextTab);
    }
    if s.eq_ignore_ascii_case("previous tab") || s.eq_ignore_ascii_case("prev tab") {
        return Some(Action::PrevTab);
    }
    if s.eq_ignore_ascii_case("close tab") {
        return Some(Action::CloseTab);
    }
    if s.eq_ignore_ascii_case("hide hud") {
        return Some(Action::HideHud);
    }
    if s.eq_ignore_ascii_case("show hud") {
        return Some(Action::ShowHud);
    }
    if let Some(rest) = s.strip_prefix("scroll (").and_then(|r| r.strip_suffix(')')) {
        let (dx, dy) = rest.split_once(',')?;
        return Some(Action::Scroll {
            dx: dx.trim().parse().ok()?,
            dy: dy.trim().parse().ok()?,
        });
    }
    if let Some(rest) = s.strip_prefix("volume ").and_then(|r| r.strip_suffix('%')) {
        return Some(Action::Volume {
            percent: rest.trim().parse().ok()?,
        });
    }
    None
}

pub struct MacroStore {
    dir: PathBuf,
}

impl MacroStore {
    pub fn new(dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn save(&self, macro_def: &MacroDef) -> Result<PathBuf> {
        let name = MacroDef::sanitize_name(&macro_def.name)?;
        let path = self.dir.join(format!("{name}.json"));
        let json = serde_json::to_string_pretty(macro_def)?;
        std::fs::write(&path, json).with_context(|| format!("writing {}", path.display()))?;
        Ok(path)
    }

    pub fn load(&self, name: &str) -> Result<MacroDef> {
        let safe = MacroDef::sanitize_name(name)?;
        let path = self.dir.join(format!("{safe}.json"));
        let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn list(&self) -> Result<Vec<MacroDef>> {
        let mut out = Vec::new();
        if !self.dir.exists() {
            return Ok(out);
        }
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&path)
                && let Ok(def) = serde_json::from_slice::<MacroDef>(&bytes)
            {
                out.push(def);
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_lossless_raw_actions_and_filters_meta() {
        let mut run = RunRecord::new("scroll and switch", "tier0");
        run.raw_actions = vec![
            Action::Label {
                text: "working".into(),
            },
            Action::Scroll { dx: 0, dy: -400 },
            Action::NextTab,
            Action::Done {
                summary: "ok".into(),
            },
        ];
        let m = compile_trace("My Scroll Macro!", &run).unwrap();
        assert_eq!(m.name, "my-scroll-macro");
        assert_eq!(
            m.steps,
            vec![Action::Scroll { dx: 0, dy: -400 }, Action::NextTab]
        );
    }

    #[test]
    fn compiles_legacy_captions() {
        let mut run = RunRecord::new("legacy", "tier0");
        run.actions = vec![
            "scroll (0,-300)".into(),
            "next tab".into(),
            "volume 50%".into(),
        ];
        let m = compile_trace("legacy_demo", &run).unwrap();
        assert_eq!(m.steps.len(), 3);
        assert_eq!(m.steps[2], Action::Volume { percent: 50 });
    }
}
