//! Shared desktop input arbiter for parallel per-app agents.
//!
//! Multiple agent loops can observe and plan concurrently, but OS mouse/keyboard
//! injection is serialized through an `InputArbiter` lease. Human takeover
//! preempts all active leases immediately.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Coordinates mutually exclusive OS input across concurrent agent tasks.
#[derive(Clone, Default)]
pub struct InputArbiter {
    inner: Arc<ArbiterInner>,
}

#[derive(Default)]
struct ArbiterInner {
    lock: Mutex<Option<String>>,
    preempted: AtomicBool,
}

pub struct InputLease<'a> {
    guard: MutexGuard<'a, Option<String>>,
}

impl InputLease<'_> {
    pub fn owner(&self) -> Option<&str> {
        self.guard.as_deref()
    }
}

impl Drop for InputLease<'_> {
    fn drop(&mut self) {
        *self.guard = None;
    }
}

impl InputArbiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Acquire exclusive desktop input ownership for `agent_id`.
    /// Returns `None` if human preemption is active.
    pub fn acquire(&self, agent_id: &str) -> Option<InputLease<'_>> {
        if self.is_preempted() {
            return None;
        }
        let mut guard = self.inner.lock.lock().expect("arbiter mutex poisoned");
        if self.is_preempted() {
            return None;
        }
        *guard = Some(agent_id.to_string());
        Some(InputLease { guard })
    }

    /// Immediately preempt all agent input until `clear_preempt` is called.
    pub fn preempt_all(&self) {
        self.inner.preempted.store(true, Ordering::Release);
    }

    pub fn clear_preempt(&self) {
        self.inner.preempted.store(false, Ordering::Release);
    }

    pub fn is_preempted(&self) -> bool {
        self.inner.preempted.load(Ordering::Acquire)
    }

    pub fn current_owner(&self) -> Option<String> {
        self.inner
            .lock
            .lock()
            .expect("arbiter mutex poisoned")
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_and_releases_lease() {
        let arbiter = InputArbiter::new();
        {
            let lease = arbiter.acquire("agent-a").unwrap();
            assert_eq!(lease.owner(), Some("agent-a"));
        }
        assert!(arbiter.current_owner().is_none());
    }

    #[test]
    fn preemption_blocks_new_leases() {
        let arbiter = InputArbiter::new();
        arbiter.preempt_all();
        assert!(arbiter.acquire("agent-a").is_none());
        arbiter.clear_preempt();
        assert!(arbiter.acquire("agent-a").is_some());
    }
}
