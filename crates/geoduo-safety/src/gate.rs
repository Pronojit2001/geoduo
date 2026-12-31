use anyhow::Result;
use geoduo_core::{Action, Config};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Risk {
    None,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Decision {
    Allow,
    AllowAndRecord,
    Denied(String),
}

/// Local, deterministic risk classification. Runs in microseconds with no model call.
pub fn classify(action: &Action) -> Risk {
    match action {
        Action::Stop
        | Action::HideHud
        | Action::ShowHud
        | Action::Wait { .. }
        | Action::Label { .. }
        | Action::Say { .. }
        | Action::Done { .. } => Risk::None,
        Action::Scroll { .. }
        | Action::NextTab
        | Action::PrevTab
        | Action::FocusApp { .. }
        | Action::OpenApp { .. }
        | Action::OpenPath { .. }
        | Action::Volume { .. } => Risk::Low,
        Action::OpenUrl { .. }
        | Action::Click { .. }
        | Action::Drag { .. }
        | Action::Invoke { .. }
        | Action::Hold { .. }
        | Action::Release { .. } => Risk::Medium,
        Action::Type { text } => {
            let lower = text.to_ascii_lowercase();
            if ["password", "card", "cvv", "pin", "ssn", "otp", "passphrase"]
                .iter()
                .any(|k| lower.contains(k))
            {
                Risk::High
            } else {
                Risk::Medium
            }
        }
        Action::Press { combo } => {
            let lower = combo.to_ascii_lowercase();
            if matches_any_combo(
                &lower,
                &[
                    "delete",
                    "backspace",
                    "alt+f4",
                    "ctrl+w",
                    "cmd+q",
                    "ctrl+q",
                    "enter",
                ],
            ) {
                Risk::High
            } else {
                Risk::Medium
            }
        }
        Action::CloseTab => Risk::Medium,
    }
}

fn matches_any_combo(combo: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| combo.contains(n))
}

/// Callback used to show the local, un-bypassable Confirm prompt.
/// Returning `false` denies the action. Models and MCP clients cannot call it.
pub trait Confirmation: Send + Sync {
    fn confirm(&self, action: &Action, risk: Risk) -> bool;
}

pub struct AutoDeny;
impl Confirmation for AutoDeny {
    fn confirm(&self, _action: &Action, _risk: Risk) -> bool {
        false
    }
}

pub struct AutoAllow;
impl Confirmation for AutoAllow {
    fn confirm(&self, _action: &Action, _risk: Risk) -> bool {
        true
    }
}

pub struct SafetyGate {
    cfg: Config,
    confirm: Box<dyn Confirmation>,
}

impl SafetyGate {
    pub fn new(cfg: Config, confirm: Box<dyn Confirmation>) -> Self {
        Self { cfg, confirm }
    }

    pub fn with_config(cfg: Config) -> Self {
        Self::new(cfg, Box::new(AutoDeny))
    }

    pub fn risk(&self, action: &Action) -> Risk {
        classify(action)
    }

    pub fn authorize(&self, action: &Action, active_window: &str) -> Result<Decision> {
        if self.cfg.is_excluded(active_window) {
            return Ok(Decision::Denied(format!(
                "window excluded from control: {active_window}"
            )));
        }
        let risk = self.risk(action);
        let needs_confirm = (risk == Risk::High && self.cfg.confirm_irreversible)
            || (risk >= Risk::Medium && self.cfg.confirm_every_action);
        if needs_confirm && !self.confirm.confirm(action, risk) {
            return Ok(Decision::Denied(format!(
                "confirmation declined for {:?} action",
                risk
            )));
        }
        if action.is_reversible() {
            Ok(Decision::AllowAndRecord)
        } else {
            Ok(Decision::Allow)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn irreversible_requires_confirm() {
        let gate = SafetyGate::with_config(Config::default());
        let typing = Action::Type {
            text: "send money".into(),
        };
        assert_eq!(classify(&typing), Risk::Medium);
        let press = Action::Press {
            combo: "enter".into(),
        };
        assert!(matches!(
            gate.authorize(&press, "Notepad").unwrap(),
            Decision::Denied(_)
        ));
    }

    #[test]
    fn excluded_window_is_denied() {
        let gate = SafetyGate::new(Config::default(), Box::new(AutoAllow));
        assert!(matches!(
            gate.authorize(&Action::Scroll { dx: 0, dy: -100 }, "1Password")
                .unwrap(),
            Decision::Denied(_)
        ));
    }

    #[test]
    fn reversible_is_recorded() {
        let gate = SafetyGate::new(Config::default(), Box::new(AutoAllow));
        assert!(matches!(
            gate.authorize(&Action::Scroll { dx: 0, dy: -100 }, "Notepad")
                .unwrap(),
            Decision::AllowAndRecord
        ));
    }
}
