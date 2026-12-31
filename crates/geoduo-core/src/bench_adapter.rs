//! Benchmark adapter types compatible with OSWorld / Realtime-Bench style task lists.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalTask {
    pub id: String,
    pub suite: String,
    pub prompt: String,
    /// Substrings that must appear in the emitted action captions (empty = any valid run).
    #[serde(default)]
    pub expected_actions: Vec<String>,
    /// Optional latency budget in milliseconds.
    #[serde(default)]
    pub max_latency_ms: Option<u128>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalResult {
    pub task_id: String,
    pub suite: String,
    pub prompt: String,
    pub source: String,
    pub passed: bool,
    pub latency_ms: u128,
    pub actions: Vec<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalReport {
    pub total: usize,
    pub passed: usize,
    pub local_hits: usize,
    pub p50_ms: u128,
    pub p95_ms: u128,
    pub results: Vec<EvalResult>,
}

impl EvalReport {
    pub fn from_results(results: Vec<EvalResult>) -> Self {
        let total = results.len();
        let passed = results.iter().filter(|r| r.passed).count();
        let local_hits = results
            .iter()
            .filter(|r| r.source == "tier0" || r.source == "reflex")
            .count();
        let mut latencies: Vec<u128> = results.iter().map(|r| r.latency_ms).collect();
        latencies.sort_unstable();
        let pct = |p: usize| -> u128 {
            if latencies.is_empty() {
                return 0;
            }
            let idx = ((latencies.len() - 1) * p / 100).min(latencies.len() - 1);
            latencies[idx]
        };
        Self {
            total,
            passed,
            local_hits,
            p50_ms: pct(50),
            p95_ms: pct(95),
            results,
        }
    }

    pub fn to_markdown(&self) -> String {
        let rate = if self.total == 0 {
            0.0
        } else {
            self.passed as f64 * 100.0 / self.total as f64
        };
        let local_rate = if self.total == 0 {
            0.0
        } else {
            self.local_hits as f64 * 100.0 / self.total as f64
        };
        let mut md = format!(
            "# GeoDUO Evaluation Report\n\n\
             - Passed: {}/{} ({:.1}%)\n\
             - Local fast-path hits (tier0/reflex): {}/{} ({:.1}%)\n\
             - Latency p50 / p95: {} ms / {} ms\n\n\
             | Task | Suite | Source | Pass | ms | Note |\n\
             |---|---|---|---:|---:|---|\n",
            self.passed,
            self.total,
            rate,
            self.local_hits,
            self.total,
            local_rate,
            self.p50_ms,
            self.p95_ms
        );
        for r in &self.results {
            md.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} |\n",
                r.task_id,
                r.suite,
                r.source,
                if r.passed { "yes" } else { "no" },
                r.latency_ms,
                r.note.as_deref().unwrap_or("")
            ));
        }
        md
    }
}

/// Built-in smoke suite mirroring Realtime-Bench instant desktop control tasks.
pub fn builtin_suite() -> Vec<EvalTask> {
    vec![
        EvalTask {
            id: "rt-01".into(),
            suite: "realtime-smoke".into(),
            prompt: "scroll down".into(),
            expected_actions: vec!["scroll".into()],
            max_latency_ms: Some(50),
        },
        EvalTask {
            id: "rt-02".into(),
            suite: "realtime-smoke".into(),
            prompt: "next tab".into(),
            expected_actions: vec!["next tab".into()],
            max_latency_ms: Some(50),
        },
        EvalTask {
            id: "rt-03".into(),
            suite: "realtime-smoke".into(),
            prompt: "open calculator and scroll down".into(),
            expected_actions: vec!["open".into(), "scroll".into()],
            max_latency_ms: Some(50),
        },
        EvalTask {
            id: "rt-04".into(),
            suite: "realtime-smoke".into(),
            prompt: "volume 50".into(),
            expected_actions: vec!["volume 50%".into()],
            max_latency_ms: Some(50),
        },
        EvalTask {
            id: "rt-05".into(),
            suite: "realtime-smoke".into(),
            prompt: "stop listening".into(),
            expected_actions: vec![],
            max_latency_ms: Some(50),
        },
        EvalTask {
            id: "osw-01".into(),
            suite: "osworld-smoke".into(),
            prompt: "find the blue button".into(),
            expected_actions: vec!["done".into()],
            max_latency_ms: None,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_report_metrics() {
        let report = EvalReport::from_results(vec![
            EvalResult {
                task_id: "t1".into(),
                suite: "s".into(),
                prompt: "scroll down".into(),
                source: "tier0".into(),
                passed: true,
                latency_ms: 1,
                actions: vec!["scroll (0,-400)".into()],
                note: None,
            },
            EvalResult {
                task_id: "t2".into(),
                suite: "s".into(),
                prompt: "other".into(),
                source: "demo".into(),
                passed: false,
                latency_ms: 20,
                actions: vec![],
                note: Some("miss".into()),
            },
        ]);
        assert_eq!(report.passed, 1);
        assert_eq!(report.local_hits, 1);
        assert!(report.to_markdown().contains("50.0%"));
    }
}
