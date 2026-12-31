use crate::{Action, Config, MouseButton, action::unquote};

/// Zero-LLM deterministic command grammar. Returns `None` when a request needs
/// a model; `Some(vec![])` for recognized no-op control speech (e.g. "stop listening").
pub fn parse_instant(input: &str, _cfg: &Config) -> Option<Vec<Action>> {
    let raw = input.trim();
    if raw.is_empty() {
        return None;
    }
    let text = normalize(raw);

    // Never let the instant grammar perform irreversible/destructive work.
    if is_destructive(&text) {
        return None;
    }

    // Control phrases that run without a model and without changing the desktop.
    if matches_any(
        &text,
        &[
            "stop listening",
            "stop",
            "esc",
            "escape",
            "cancel",
            "berhenti",
            "остановись",
            "توقف",
            "arrête",
            "停止",
        ],
    ) {
        return Some(vec![Action::Stop]);
    }
    if text.contains("hide") && text.contains("hud") || text.contains("hide the notch") {
        return Some(vec![Action::HideHud]);
    }
    if text.contains("show") && text.contains("hud") || text.contains("show the notch") {
        return Some(vec![Action::ShowHud]);
    }

    let mut actions = Vec::new();
    // Split simple multi-step utterances: "open calculator and scroll down".
    for clause in split_clauses(&text) {
        let clause = clause.trim();
        if clause.is_empty() {
            continue;
        }
        // Any unrecognized clause means the whole utterance needs a model.
        let action = parse_clause(clause)?;
        actions.push(action);
    }
    if actions.is_empty() {
        None
    } else {
        Some(actions)
    }
}

fn normalize(s: &str) -> String {
    s.trim()
        .trim_end_matches(['.', '!', '?'])
        .to_ascii_lowercase()
}

fn matches_any(text: &str, phrases: &[&str]) -> bool {
    phrases
        .iter()
        .any(|p| text == *p || text.starts_with(&format!("{p} ")))
}

fn is_destructive(text: &str) -> bool {
    const DANGER: &[&str] = &[
        "delete",
        "remove",
        "erase",
        "wipe",
        "format",
        "send",
        "email",
        "pay",
        "purchase",
        "buy",
        "checkout",
        "transfer",
        "sign",
        "password",
        "credential",
        "install",
        "uninstall",
        "quit",
        "shutdown",
        "restart",
        "reboot",
        "удали",
        "отправ",
        "supprimer",
        "envoyer",
        "删除",
        "发送",
        "支付",
        "حذف",
        "إرسال",
    ];
    DANGER.iter().any(|word| text.contains(word))
}

fn split_clauses(text: &str) -> Vec<String> {
    // Only split when both sides look like simple instant commands.
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    for token in text.split_whitespace() {
        if token == "and" && !current.is_empty() || token == "then" && !current.is_empty() {
            parts.push(std::mem::take(&mut current));
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(token);
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

fn parse_clause(text: &str) -> Option<Action> {
    // Scroll
    if text.starts_with("scroll")
        || text.starts_with("desplázate")
        || text.starts_with("sogeza")
        || text.contains("往下滑")
    {
        let amount = first_number(text).unwrap_or(400) as i32;
        let down = text.contains("down")
            || text.contains("abajo")
            || text.contains("chini")
            || text.contains("下");
        let up = text.contains("up") || text.contains("arriba") || text.contains("上");
        let dy = if up { amount } else { -amount };
        let _ = down;
        return Some(Action::Scroll { dx: 0, dy });
    }

    // Tabs
    if text.contains("next tab") || text == "next" || text.contains("siguiente pestaña") {
        return Some(Action::NextTab);
    }
    if text.contains("previous tab")
        || text.contains("prev tab")
        || text.contains("anterior pestaña")
    {
        return Some(Action::PrevTab);
    }
    if text.contains("close tab") || text.contains("cerrar pestaña") {
        return Some(Action::CloseTab);
    }

    // Zoom
    if text.starts_with("zoom in") {
        return Some(Action::Press {
            combo: "ctrl+=".into(),
        });
    }
    if text.starts_with("zoom out") {
        return Some(Action::Press {
            combo: "ctrl+-".into(),
        });
    }

    // Volume
    if let Some(rest) = text.strip_prefix("volume ")
        && let Ok(percent) = rest.trim().parse::<u8>()
    {
        return Some(Action::Volume {
            percent: percent.min(100),
        });
    }
    if text.contains("mute") {
        return Some(Action::Volume { percent: 0 });
    }

    // Key combination
    if let Some(rest) = text.strip_prefix("press ") {
        return Some(Action::Press {
            combo: rest.trim().replace(' ', "+"),
        });
    }

    // Typing
    if let Some(rest) = text.strip_prefix("type ") {
        return Some(Action::Type {
            text: unquote(rest.trim()),
        });
    }

    // Click at pointer
    if text == "click" || text == "double click" || text == "right click" {
        let button = if text.contains("right") {
            MouseButton::Right
        } else {
            MouseButton::Left
        };
        let count = if text.contains("double") { 2 } else { 1 };
        return Some(Action::Click {
            x: i32::MIN,
            y: i32::MIN,
            button,
            count,
        });
    }

    // Open app, URL, or folder
    if let Some(rest) = text.strip_prefix("open ") {
        return parse_open_target(rest.trim());
    }
    if let Some(rest) = text.strip_prefix("focus ") {
        return Some(Action::FocusApp {
            name: unquote(rest.trim()),
        });
    }

    None
}

fn parse_open_target(target: &str) -> Option<Action> {
    let target = unquote(target);
    if target.is_empty() {
        return None;
    }
    if target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("mailto:")
    {
        return Some(Action::OpenUrl { url: target });
    }
    // Bare domain with a real TLD
    if !target.contains(char::is_whitespace)
        && target.contains('.')
        && !target.contains('\\')
        && !target.contains('/')
    {
        let tld = target.rsplit('.').next().unwrap_or("");
        if tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()) {
            return Some(Action::OpenUrl {
                url: format!("https://{target}"),
            });
        }
    }
    if target.contains('\\') || target.contains('/') || target.starts_with('~') {
        return Some(Action::OpenPath { path: target });
    }
    Some(Action::OpenApp { name: target })
}

fn first_number(s: &str) -> Option<u32> {
    s.split_whitespace().find_map(|tok| tok.parse::<u32>().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config::default()
    }

    #[test]
    fn instant_commands() {
        assert_eq!(
            parse_instant("scroll down", &cfg()),
            Some(vec![Action::Scroll { dx: 0, dy: -400 }])
        );
        assert_eq!(
            parse_instant("next tab", &cfg()),
            Some(vec![Action::NextTab])
        );
        assert_eq!(
            parse_instant("open calculator", &cfg()),
            Some(vec![Action::OpenApp {
                name: "calculator".into()
            }])
        );
        assert_eq!(
            parse_instant("open github.com", &cfg()),
            Some(vec![Action::OpenUrl {
                url: "https://github.com".into()
            }])
        );
        assert_eq!(
            parse_instant("stop listening", &cfg()),
            Some(vec![Action::Stop])
        );
        assert_eq!(
            parse_instant("open calculator and scroll down", &cfg()),
            Some(vec![
                Action::OpenApp {
                    name: "calculator".into()
                },
                Action::Scroll { dx: 0, dy: -400 }
            ])
        );
    }

    #[test]
    fn destructive_and_complex_go_to_model() {
        assert_eq!(parse_instant("delete the report", &cfg()), None);
        assert_eq!(parse_instant("send an email to Bob", &cfg()), None);
        assert_eq!(parse_instant("book a flight to Paris", &cfg()), None);
    }
}
