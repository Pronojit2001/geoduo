use std::sync::{Arc, Mutex};

/// Mid-flight steering: partial transcripts are merged into the active run
/// roughly every few words so the user can change direction while GeoDUO works.
#[derive(Debug, Default, Clone)]
pub struct SteeringHub {
    inner: Arc<Mutex<SteeringState>>,
}

#[derive(Debug, Default)]
struct SteeringState {
    partial: String,
    updates: Vec<String>,
    cancelled: bool,
    generation: u64,
}

impl SteeringHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_partial(&self, text: &str) {
        let mut state = self.inner.lock().expect("steering mutex poisoned");
        if !state.cancelled {
            state.partial = text.trim().to_string();
        }
    }

    pub fn commit_partial(&self) -> Option<String> {
        let mut state = self.inner.lock().expect("steering mutex poisoned");
        let text = std::mem::take(&mut state.partial);
        if text.is_empty() || state.cancelled {
            return None;
        }
        state.updates.push(text.clone());
        state.generation += 1;
        Some(text)
    }

    pub fn push_utterance(&self, text: &str) {
        let mut state = self.inner.lock().expect("steering mutex poisoned");
        if text.trim().is_empty() || state.cancelled {
            return;
        }
        state.partial.clear();
        state.updates.push(text.trim().to_string());
        state.generation += 1;
    }

    pub fn drain_updates(&self) -> Vec<String> {
        let mut state = self.inner.lock().expect("steering mutex poisoned");
        std::mem::take(&mut state.updates)
    }

    pub fn cancel(&self) {
        let mut state = self.inner.lock().expect("steering mutex poisoned");
        state.cancelled = true;
        state.partial.clear();
        state.updates.clear();
    }

    pub fn reset(&self) {
        let mut state = self.inner.lock().expect("steering mutex poisoned");
        *state = SteeringState::default();
    }

    pub fn generation(&self) -> u64 {
        self.inner
            .lock()
            .expect("steering mutex poisoned")
            .generation
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner
            .lock()
            .expect("steering mutex poisoned")
            .cancelled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_then_commit_and_cancel() {
        let hub = SteeringHub::new();
        hub.push_partial("open you");
        hub.push_partial("open youtube and");
        assert_eq!(hub.commit_partial().as_deref(), Some("open youtube and"));
        assert_eq!(hub.drain_updates(), vec!["open youtube and"]);
        hub.cancel();
        hub.push_utterance("ignore");
        assert!(hub.drain_updates().is_empty());
        assert!(hub.is_cancelled());
    }
}
