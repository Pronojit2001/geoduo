use anyhow::Result;
use chrono::{DateTime, Utc};
use geoduo_core::Action;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalEntry {
    pub at: DateTime<Utc>,
    pub action: Action,
    pub inverse: Option<Action>,
}

/// Bounded ledger of reversible actions so the user can roll back a run.
#[derive(Debug, Default)]
pub struct UndoJournal {
    entries: VecDeque<JournalEntry>,
    limit: usize,
}

impl UndoJournal {
    pub fn new(limit: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            limit,
        }
    }

    pub fn record(&mut self, action: Action) {
        let inverse = inverse_of(&action);
        if self.entries.len() >= self.limit {
            self.entries.pop_front();
        }
        self.entries.push_back(JournalEntry {
            at: Utc::now(),
            action,
            inverse,
        });
    }

    pub fn pop_undo(&mut self) -> Option<Action> {
        while let Some(entry) = self.entries.pop_back() {
            if let Some(inv) = entry.inverse {
                return Some(inv);
            }
        }
        None
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> impl Iterator<Item = &JournalEntry> {
        self.entries.iter()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Save the journal as JSONL so `geoduo undo` works across CLI invocations.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = String::new();
        for entry in &self.entries {
            out.push_str(&serde_json::to_string(entry)?);
            out.push('\n');
        }
        std::fs::write(path, out)?;
        Ok(())
    }

    /// Load a previously saved JSONL journal (returns empty journal if missing).
    pub fn load(path: &Path, limit: usize) -> Result<Self> {
        let mut journal = Self::new(limit);
        if !path.exists() {
            return Ok(journal);
        }
        for line in std::fs::read_to_string(path)?.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<JournalEntry>(trimmed) {
                if journal.entries.len() >= journal.limit {
                    journal.entries.pop_front();
                }
                journal.entries.push_back(entry);
            }
        }
        Ok(journal)
    }
}

fn inverse_of(action: &Action) -> Option<Action> {
    match action {
        Action::Scroll { dx, dy } => Some(Action::Scroll { dx: -dx, dy: -dy }),
        Action::NextTab => Some(Action::PrevTab),
        Action::PrevTab => Some(Action::NextTab),
        Action::HideHud => Some(Action::ShowHud),
        Action::ShowHud => Some(Action::HideHud),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_scroll_and_tabs() {
        let mut journal = UndoJournal::new(16);
        journal.record(Action::Scroll { dx: 0, dy: -400 });
        journal.record(Action::NextTab);
        assert_eq!(journal.pop_undo(), Some(Action::PrevTab));
        assert_eq!(journal.pop_undo(), Some(Action::Scroll { dx: 0, dy: 400 }));
        assert!(journal.is_empty());
    }
}
