//! Assistive-pointer-aware human takeover detection.
//!
//! Ignores small jitter/tremor movements (e.g. eye-gaze, head-pointer, or
//! tremor-assisted mice) inside `radius_px`, and immediately signals human
//! takeover on deliberate movement outside that radius.

/// Pure geometric detector comparing the agent's last placed cursor position
/// against the live physical cursor position.
#[derive(Debug, Clone, Copy)]
pub struct TakeoverDetector {
    radius_sq: i64,
    expected: Option<(i32, i32)>,
}

impl TakeoverDetector {
    pub fn new(radius_px: i32) -> Self {
        let r = i64::from(radius_px.max(0));
        Self {
            radius_sq: r * r,
            expected: None,
        }
    }

    /// Record where the agent deliberately placed the cursor.
    pub fn set_expected(&mut self, x: i32, y: i32) {
        self.expected = Some((x, y));
    }

    /// Clear expectation (e.g. when idle).
    pub fn clear(&mut self) {
        self.expected = None;
    }

    /// Returns `true` when the live cursor moved farther than `radius_px` from
    /// the last agent-placed position.
    pub fn moved_by_human(&self, actual_x: i32, actual_y: i32) -> bool {
        let Some((ex, ey)) = self.expected else {
            return false;
        };
        let dx = i64::from(actual_x) - i64::from(ex);
        let dy = i64::from(actual_y) - i64::from(ey);
        dx * dx + dy * dy > self.radius_sq
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_tremor_within_radius_and_triggers_outside() {
        let mut d = TakeoverDetector::new(12);
        d.set_expected(500, 300);
        assert!(!d.moved_by_human(508, 306)); // dist 10 <= 12
        assert!(d.moved_by_human(520, 300)); // dist 20 > 12
    }

    #[test]
    fn no_expected_position_never_triggers() {
        let d = TakeoverDetector::new(12);
        assert!(!d.moved_by_human(1000, 1000));
    }
}
