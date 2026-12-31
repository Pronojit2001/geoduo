use crate::Action;
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Span {
    pub name: String,
    pub start_ms: u128,
    pub duration_ms: u128,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecord {
    pub run_id: String,
    pub started_at: DateTime<Utc>,
    pub request: String,
    pub source: String,
    pub actions: Vec<String>,
    #[serde(default)]
    pub raw_actions: Vec<Action>,
    pub spans: Vec<Span>,
    pub outcome: String,
}

impl RunRecord {
    pub fn new(request: impl Into<String>, source: impl Into<String>) -> Self {
        Self {
            run_id: Uuid::new_v4().to_string(),
            started_at: Utc::now(),
            request: request.into(),
            source: source.into(),
            actions: Vec::new(),
            raw_actions: Vec::new(),
            spans: Vec::new(),
            outcome: "running".into(),
        }
    }

    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# GeoDUO run {}\n\n- Started: {}\n- Request: `{}`\n- Source: {}\n- Outcome: {}\n\n## Actions\n\n",
            self.run_id,
            self.started_at.to_rfc3339(),
            self.request,
            self.source,
            self.outcome
        );
        if self.actions.is_empty() {
            out.push_str("_none_\n");
        } else {
            for (i, a) in self.actions.iter().enumerate() {
                out.push_str(&format!("{}. `{a}`\n", i + 1));
            }
        }
        out.push_str("\n## Timings\n\n| Span | ms | Detail |\n|---|---:|---|\n");
        for s in &self.spans {
            out.push_str(&format!(
                "| {} | {} | {} |\n",
                s.name,
                s.duration_ms,
                s.detail.as_deref().unwrap_or("")
            ));
        }
        out
    }
}

pub struct TraceStore {
    dir: PathBuf,
}

impl TraceStore {
    pub fn new(dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    pub fn append(&self, record: &RunRecord) -> Result<PathBuf> {
        let path = self.dir.join(format!("{}.jsonl", record.run_id));
        let line = serde_json::to_string(record)?;
        std::fs::write(&path, format!("{line}\n"))?;
        Ok(path)
    }

    pub fn read_all(dir: &Path) -> Result<Vec<RunRecord>> {
        let mut records = Vec::new();
        if !dir.exists() {
            return Ok(records);
        }
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                continue;
            }
            for line in std::fs::read_to_string(&path)?.lines() {
                if !line.trim().is_empty() {
                    records.push(serde_json::from_str(line)?);
                }
            }
        }
        records.sort_by_key(|r| r.started_at);
        Ok(records)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_export_contains_request() {
        let mut run = RunRecord::new("scroll down", "grammar");
        run.actions.push("scroll (0,-400)".into());
        run.outcome = "ok".into();
        let md = run.to_markdown();
        assert!(md.contains("scroll down"));
        assert!(md.contains("scroll (0,-400)"));
    }
}
