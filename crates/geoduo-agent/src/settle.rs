//! Adaptive change-driven post-action settle detector.
//!
//! Replaces static post-action sleeps by polling the active window and UIA tree
//! until a meaningful change occurs (ignoring ticking clocks and timestamps),
//! bounded by a short maximum timeout.

use geoduo_os::{OsBackend, UiNode, UiTree};
use std::time::{Duration, Instant};

/// True when `s` is purely a clock or media timestamp (e.g. `12:34`, `1:05 PM`, `04:19 / 12:00`).
pub fn is_clock_like(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() || t.len() > 24 {
        return false;
    }
    let cleaned = t
        .to_ascii_lowercase()
        .replace("am", "")
        .replace("pm", "")
        .replace(['/', '-'], " ");
    let parts: Vec<&str> = cleaned.split_whitespace().collect();
    if parts.is_empty() {
        return false;
    }
    let mut saw_colon = false;
    for part in parts {
        if !part.contains(':') {
            return false;
        }
        saw_colon = true;
        let segs: Vec<&str> = part.split(':').collect();
        if !(2..=3).contains(&segs.len()) {
            return false;
        }
        if segs
            .iter()
            .any(|seg| seg.is_empty() || seg.len() > 2 || !seg.chars().all(|c| c.is_ascii_digit()))
        {
            return false;
        }
    }
    saw_colon
}

fn tree_fingerprint(tree: &UiTree) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    tree.app.hash(&mut hasher);
    fn walk(nodes: &[UiNode], hasher: &mut std::collections::hash_map::DefaultHasher) {
        for n in nodes {
            if !is_clock_like(&n.name) {
                n.role.hash(hasher);
                n.name.hash(hasher);
                n.invoke.hash(hasher);
            }
            walk(&n.children, hasher);
        }
    }
    walk(&tree.nodes, &mut hasher);
    hasher.finish()
}

/// Snapshot current meaningful UI fingerprint (window title + non-clock UIA nodes).
pub fn snapshot_fingerprint(os: &OsBackend) -> Option<u64> {
    os.accessibility()
        .dump_active()
        .ok()
        .map(|t| tree_fingerprint(&t))
}

/// Wait adaptively until the UI meaningfully changes from `before`, or `max_wait` elapses.
/// Returns the elapsed duration in milliseconds.
pub fn wait_for_settle(os: &OsBackend, before: Option<u64>, max_wait: Duration) -> u128 {
    let start = Instant::now();
    let poll = Duration::from_millis(50);
    let min_wait = Duration::from_millis(80);
    while start.elapsed() < max_wait {
        std::thread::sleep(poll);
        if start.elapsed() < min_wait {
            continue;
        }
        if let (Some(prev), Some(curr)) = (before, snapshot_fingerprint(os))
            && curr != prev
        {
            // Give animations a brief moment to finish after the first change.
            std::thread::sleep(Duration::from_millis(60));
            break;
        }
    }
    start.elapsed().as_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_clocks_and_timestamps() {
        assert!(is_clock_like("12:34"));
        assert!(is_clock_like("1:05 PM"));
        assert!(is_clock_like("04:19 / 12:00"));
        assert!(!is_clock_like("Save document"));
        assert!(!is_clock_like("Calculator"));
    }
}
