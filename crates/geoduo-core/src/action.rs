use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// One atomic desktop action. Every action passes through `geoduo_safety::SafetyGate`
/// before reaching `geoduo_os`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Click {
        x: i32,
        y: i32,
        button: MouseButton,
        count: u8,
    },
    Drag {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
    },
    Scroll {
        dx: i32,
        dy: i32,
    },
    Type {
        text: String,
    },
    Press {
        combo: String,
    },
    Hold {
        combo: String,
    },
    Release {
        combo: String,
    },
    /// Invoke a native accessibility control by its short `#id`.
    Invoke {
        id: u32,
    },
    Wait {
        ms: u64,
    },
    OpenApp {
        name: String,
    },
    OpenUrl {
        url: String,
    },
    OpenPath {
        path: String,
    },
    FocusApp {
        name: String,
    },
    NextTab,
    PrevTab,
    CloseTab,
    Volume {
        percent: u8,
    },
    Label {
        text: String,
    },
    Say {
        text: String,
    },
    HideHud,
    ShowHud,
    Stop,
    Done {
        summary: String,
    },
}

impl Action {
    /// Short human-readable caption for the HUD and trace timeline.
    pub fn caption(&self) -> String {
        match self {
            Action::Click {
                x,
                y,
                button,
                count,
            } => {
                format!(
                    "{}{}click ({x},{y})",
                    count,
                    match button {
                        MouseButton::Left => "",
                        MouseButton::Right => "right ",
                        MouseButton::Middle => "middle ",
                    }
                )
            }
            Action::Drag { x1, y1, x2, y2 } => format!("drag ({x1},{y1}) → ({x2},{y2})"),
            Action::Scroll { dx, dy } => format!("scroll ({dx},{dy})"),
            Action::Type { text } => format!("type {} chars", text.chars().count()),
            Action::Press { combo } => format!("press {combo}"),
            Action::Hold { combo } => format!("hold {combo}"),
            Action::Release { combo } => format!("release {combo}"),
            Action::Invoke { id } => format!("invoke #{id}"),
            Action::Wait { ms } => format!("wait {ms} ms"),
            Action::OpenApp { name } => format!("open {name}"),
            Action::OpenUrl { url } => format!("open {url}"),
            Action::OpenPath { path } => format!("open {path}"),
            Action::FocusApp { name } => format!("focus {name}"),
            Action::NextTab => "next tab".into(),
            Action::PrevTab => "previous tab".into(),
            Action::CloseTab => "close tab".into(),
            Action::Volume { percent } => format!("volume {percent}%"),
            Action::Label { text } => format!("label {text}"),
            Action::Say { text } => format!("reply {text}"),
            Action::HideHud => "hide HUD".into(),
            Action::ShowHud => "show HUD".into(),
            Action::Stop => "stop".into(),
            Action::Done { summary } => format!("done: {summary}"),
        }
    }

    /// True when the action only affects local UI state and can be logged for rollback.
    pub fn is_reversible(&self) -> bool {
        matches!(
            self,
            Action::Scroll { .. }
                | Action::NextTab
                | Action::PrevTab
                | Action::FocusApp { .. }
                | Action::OpenApp { .. }
                | Action::OpenPath { .. }
                | Action::Volume { .. }
                | Action::HideHud
                | Action::ShowHud
        )
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.caption())
    }
}

impl FromStr for Action {
    type Err = anyhow::Error;

    /// Parses one streaming action line into an atomic `Action`.
    fn from_str(line: &str) -> Result<Self, Self::Err> {
        let line = line.trim().trim_end_matches(';').trim();
        if line.is_empty() || line.starts_with('#') {
            anyhow::bail!("empty or comment line");
        }
        let (verb, rest) = line
            .split_once(char::is_whitespace)
            .map(|(v, r)| (v.to_ascii_lowercase(), r.trim()))
            .unwrap_or_else(|| (line.to_ascii_lowercase(), ""));

        match verb.as_str() {
            "click" | "double" | "right" | "middle" => {
                let mut parts = rest.split_whitespace();
                let x: i32 = parts
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("missing x"))?
                    .parse()?;
                let y: i32 = parts
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("missing y"))?
                    .parse()?;
                let (button, count) = match verb.as_str() {
                    "double" => (MouseButton::Left, 2),
                    "right" => (MouseButton::Right, 1),
                    "middle" => (MouseButton::Middle, 1),
                    _ => (MouseButton::Left, 1),
                };
                Ok(Action::Click {
                    x,
                    y,
                    button,
                    count,
                })
            }
            "drag" => {
                let n: Vec<i32> = rest
                    .split_whitespace()
                    .map(|s| s.parse())
                    .collect::<Result<_, _>>()?;
                anyhow::ensure!(n.len() == 4, "drag needs x1 y1 x2 y2");
                Ok(Action::Drag {
                    x1: n[0],
                    y1: n[1],
                    x2: n[2],
                    y2: n[3],
                })
            }
            "scroll" => {
                let n: Vec<i32> = rest
                    .split_whitespace()
                    .map(|s| s.parse())
                    .collect::<Result<_, _>>()?;
                anyhow::ensure!(n.len() == 2, "scroll needs dx dy");
                Ok(Action::Scroll { dx: n[0], dy: n[1] })
            }
            "type" | "say" | "label" | "done" => {
                let text = unquote(rest);
                anyhow::ensure!(!text.is_empty(), "{verb} needs text");
                match verb.as_str() {
                    "type" => Ok(Action::Type { text }),
                    "say" => Ok(Action::Say { text }),
                    "label" => Ok(Action::Label { text }),
                    _ => Ok(Action::Done { summary: text }),
                }
            }
            "press" | "hold" | "release" => {
                let combo = rest.to_ascii_lowercase();
                anyhow::ensure!(!combo.is_empty(), "{verb} needs a key combination");
                match verb.as_str() {
                    "press" => Ok(Action::Press { combo }),
                    "hold" => Ok(Action::Hold { combo }),
                    _ => Ok(Action::Release { combo }),
                }
            }
            "invoke" | "focus" => {
                let raw = rest.trim_start_matches('#');
                let id: u32 = raw.parse()?;
                if verb == "invoke" {
                    Ok(Action::Invoke { id })
                } else {
                    Ok(Action::FocusApp {
                        name: format!("#{id}"),
                    })
                }
            }
            "wait" => Ok(Action::Wait { ms: rest.parse()? }),
            "open" => {
                let target = unquote(rest);
                anyhow::ensure!(!target.is_empty(), "open needs a target");
                if target.starts_with("http://")
                    || target.starts_with("https://")
                    || target.starts_with("mailto:")
                {
                    Ok(Action::OpenUrl { url: target })
                } else if target.contains('\\') || target.contains('/') || target.starts_with('~') {
                    Ok(Action::OpenPath { path: target })
                } else {
                    Ok(Action::OpenApp { name: target })
                }
            }
            "next_tab" => Ok(Action::NextTab),
            "prev_tab" | "previous_tab" => Ok(Action::PrevTab),
            "close_tab" => Ok(Action::CloseTab),
            "volume" => Ok(Action::Volume {
                percent: rest.parse()?,
            }),
            "hide_hud" => Ok(Action::HideHud),
            "show_hud" => Ok(Action::ShowHud),
            "stop" => Ok(Action::Stop),
            other => anyhow::bail!("unknown action verb: {other}"),
        }
    }
}

pub fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_streaming_lines() {
        assert_eq!(
            Action::from_str("click 12 34").unwrap(),
            Action::Click {
                x: 12,
                y: 34,
                button: MouseButton::Left,
                count: 1
            }
        );
        assert_eq!(
            Action::from_str("double 5 6").unwrap(),
            Action::Click {
                x: 5,
                y: 6,
                button: MouseButton::Left,
                count: 2
            }
        );
        assert_eq!(
            Action::from_str("invoke #42").unwrap(),
            Action::Invoke { id: 42 }
        );
        assert_eq!(
            Action::from_str("type \"hello world\"").unwrap(),
            Action::Type {
                text: "hello world".into()
            }
        );
        assert_eq!(
            Action::from_str("open https://example.com").unwrap(),
            Action::OpenUrl {
                url: "https://example.com".into()
            }
        );
        assert_eq!(
            Action::from_str("press ctrl+shift+tab").unwrap(),
            Action::Press {
                combo: "ctrl+shift+tab".into()
            }
        );
        assert!(Action::from_str("delete everything").is_err());
    }
}
