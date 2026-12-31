//! Tier 0.5 deterministic UIA reflex router.
//!
//! Resolves direct control-invocation requests (e.g. "click the save button",
//! "press ok", "invoke settings") against the active accessibility tree without
//! any network or LLM round-trip. Falls back cleanly on ambiguity.

use geoduo_core::Action;
use geoduo_os::{UiNode, UiTree};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflexMatch {
    pub id: u32,
    pub name: String,
    pub score: usize,
    pub action: Action,
}

const VERB_PREFIXES: &[&str] = &[
    "click the ",
    "click on the ",
    "click on ",
    "click ",
    "press the ",
    "press ",
    "tap the ",
    "tap ",
    "hit the ",
    "hit ",
    "invoke the ",
    "invoke ",
];

const STOP_WORDS: &[&str] = &["button", "link", "tab", "menu", "item", "control", "icon"];

/// Attempt to resolve a short direct UI command against `tree`.
/// Returns `None` when the request isn't a direct control invocation,
/// or when no unique high-confidence match exists.
pub fn match_reflex(request: &str, tree: &UiTree) -> Option<ReflexMatch> {
    let lower = request.trim().to_ascii_lowercase();
    let target = VERB_PREFIXES
        .iter()
        .find_map(|prefix| lower.strip_prefix(prefix))?
        .trim();
    let target_tokens: Vec<&str> = target
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty() && !STOP_WORDS.contains(w))
        .collect();
    if target_tokens.is_empty() {
        return None;
    }

    let mut candidates = Vec::new();
    collect_invocable(&tree.nodes, &target_tokens, &mut candidates);
    candidates.sort_by_key(|a| std::cmp::Reverse(a.score));

    let best = candidates.first()?;
    if best.score < 2 {
        return None;
    }
    // Reject ambiguous ties so we never click the wrong control.
    if let Some(second) = candidates.get(1)
        && second.score == best.score
    {
        return None;
    }
    Some(best.clone())
}

fn collect_invocable(nodes: &[UiNode], target_tokens: &[&str], out: &mut Vec<ReflexMatch>) {
    for node in nodes {
        if node.invoke && !node.name.trim().is_empty() {
            let norm_name = node.name.trim().to_ascii_lowercase();
            let target_joined = target_tokens.join(" ");
            let score = if norm_name == target_joined {
                100
            } else {
                let name_tokens: Vec<&str> = norm_name
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .filter(|w| !w.is_empty())
                    .collect();
                let hits = target_tokens
                    .iter()
                    .filter(|t| name_tokens.contains(*t))
                    .count();
                if hits == target_tokens.len() {
                    10 + hits
                } else if hits > 0 {
                    hits * 2
                } else {
                    0
                }
            };
            if score > 0 {
                out.push(ReflexMatch {
                    id: node.id,
                    name: node.name.clone(),
                    score,
                    action: Action::Invoke { id: node.id },
                });
            }
        }
        collect_invocable(&node.children, target_tokens, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tree() -> UiTree {
        UiTree {
            app: "Demo".into(),
            estimated_tokens: 40,
            nodes: vec![
                UiNode {
                    id: 1,
                    name: "Save".into(),
                    role: "Button".into(),
                    rect: None,
                    invoke: true,
                    children: vec![],
                },
                UiNode {
                    id: 2,
                    name: "Cancel".into(),
                    role: "Button".into(),
                    rect: None,
                    invoke: true,
                    children: vec![],
                },
                UiNode {
                    id: 3,
                    name: "Open Settings".into(),
                    role: "Button".into(),
                    rect: None,
                    invoke: true,
                    children: vec![],
                },
            ],
        }
    }

    #[test]
    fn matches_unique_invocable_control() {
        let m = match_reflex("click the save button", &sample_tree()).unwrap();
        assert_eq!(m.id, 1);
        assert_eq!(m.action, Action::Invoke { id: 1 });
    }

    #[test]
    fn ignores_non_control_requests() {
        assert!(match_reflex("find the blue button", &sample_tree()).is_none());
    }
}
