use crate::{RedactionMask, TileMask, compute_dirty, is_excluded};
use anyhow::Result;
use chrono::{DateTime, Utc};
use geoduo_core::Config;
use geoduo_os::{OsBackend, UiTree};
use image::RgbaImage;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct Observation {
    pub frame: RgbaImage,
    pub dirty: TileMask,
    pub uia_changed: bool,
    pub uia_tokens: usize,
    pub uia_prompt: String,
    pub dt_ms: u128,
    pub captured_at: DateTime<Utc>,
}

impl Observation {
    /// Compact, privacy-aware desktop context for a model request.
    /// Only changed-screen geometry and the native accessibility tree are included;
    /// raw pixels stay local.
    pub fn context(&self) -> String {
        let bounds = self
            .dirty
            .changed_bounds_pct()
            .map(|(x1, y1, x2, y2)| format!("changed region {x1}%..{x2}% x {y1}%..{y2}%"))
            .unwrap_or_else(|| "no visual change".into());
        format!(
            "Observation: {} ({} of {} tiles dirty), accessibility {}\n{}",
            bounds,
            self.dirty.changed_count(),
            self.dirty.tiles.len(),
            if self.uia_changed {
                "changed"
            } else {
                "unchanged"
            },
            self.uia_prompt
        )
    }
}

/// Bounded ring of recent observations, with the latest frame retained for diffing.
pub struct ObservationRing {
    capacity: usize,
    observations: VecDeque<Observation>,
    last_frame: Option<RgbaImage>,
}

impl ObservationRing {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.clamp(1, 16),
            observations: VecDeque::new(),
            last_frame: None,
        }
    }

    pub fn last_frame(&self) -> Option<&RgbaImage> {
        self.last_frame.as_ref()
    }
    pub fn len(&self) -> usize {
        self.observations.len()
    }
    pub fn is_empty(&self) -> bool {
        self.observations.is_empty()
    }
    pub fn latest(&self) -> Option<&Observation> {
        self.observations.back()
    }

    pub fn push(&mut self, obs: Observation) {
        self.last_frame = Some(obs.frame.clone());
        if self.observations.len() >= self.capacity {
            self.observations.pop_front();
        }
        self.observations.push_back(obs);
    }

    pub fn changed_ticks(&self) -> usize {
        self.observations
            .iter()
            .filter(|o| o.dirty.changed() || o.uia_changed)
            .count()
    }
}

/// Change-gated observer combining screen deltas, UIA deltas, and local redaction.
pub struct Observer {
    os: Arc<OsBackend>,
    cfg: Config,
    ring: ObservationRing,
    threshold: u8,
    sample_step: u32,
    min_changed_per_tile: usize,
    redact: bool,
    max_uia_tokens: usize,
    last_uia: Option<String>,
    last_tick: Option<Instant>,
}

impl Observer {
    pub fn new(os: Arc<OsBackend>, cfg: Config) -> Self {
        Self {
            os,
            cfg,
            ring: ObservationRing::new(2),
            threshold: 12,
            sample_step: 3,
            min_changed_per_tile: 4,
            redact: true,
            max_uia_tokens: 900,
            last_uia: None,
            last_tick: None,
        }
    }

    pub fn with_redaction(mut self, redact: bool) -> Self {
        self.redact = redact;
        self
    }
    pub fn with_thresholds(mut self, threshold: u8, sample_step: u32, min_changed: usize) -> Self {
        self.threshold = threshold;
        self.sample_step = sample_step;
        self.min_changed_per_tile = min_changed;
        self
    }
    pub fn ring(&self) -> &ObservationRing {
        &self.ring
    }

    pub fn tick(&mut self) -> Result<Observation> {
        let mut frame = self.os.capture().capture_screen()?;
        if self.redact {
            let windows = self.os.windows().list_windows().unwrap_or_default();
            let mask = RedactionMask::from_windows(&windows, &self.cfg.excluded_apps);
            if !mask.is_empty() {
                mask.apply(&mut frame);
            }
        }
        let dirty = match self.ring.last_frame() {
            Some(prev) => compute_dirty(
                prev,
                &frame,
                self.threshold,
                self.sample_step,
                self.min_changed_per_tile,
            )?,
            None => TileMask::all_dirty(crate::GRID_COLS, crate::GRID_ROWS),
        };
        let active_excluded = self
            .os
            .windows()
            .active_window()
            .map(|w| is_excluded(&w.title, &self.cfg.excluded_apps))
            .unwrap_or(false);
        let uia_prompt = if active_excluded {
            // Never read accessibility trees of excluded windows.
            "[excluded window — accessibility suppressed]".into()
        } else {
            match self.os.accessibility().dump_active() {
                Ok(tree) => compact_tree(&tree, self.max_uia_tokens),
                Err(_) => String::new(),
            }
        };
        let uia_changed = self.last_uia.as_deref() != Some(uia_prompt.as_str());
        self.last_uia = Some(uia_prompt.clone());
        let uia_tokens = uia_prompt.len() / 4;
        let dt_ms = self.last_tick.map(|t| t.elapsed().as_millis()).unwrap_or(0);
        self.last_tick = Some(Instant::now());

        let obs = Observation {
            frame,
            dirty,
            uia_changed,
            uia_tokens,
            uia_prompt,
            dt_ms,
            captured_at: Utc::now(),
        };
        self.ring.push(obs.clone());
        Ok(obs)
    }
}

fn compact_tree(tree: &UiTree, max_tokens: usize) -> String {
    tree.to_compact_prompt(max_tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_bounds_and_change_count() {
        let mut ring = ObservationRing::new(2);
        let obs = Observation {
            frame: RgbaImage::from_pixel(8, 6, image::Rgba([0, 0, 0, 255])),
            dirty: TileMask::all_dirty(crate::GRID_COLS, crate::GRID_ROWS),
            uia_changed: true,
            uia_tokens: 10,
            uia_prompt: "app: test\n".into(),
            dt_ms: 0,
            captured_at: Utc::now(),
        };
        ring.push(obs.clone());
        ring.push(obs.clone());
        ring.push(obs);
        assert_eq!(ring.len(), 2);
        assert_eq!(ring.changed_ticks(), 2);
        assert!(
            ring.latest()
                .unwrap()
                .context()
                .contains("accessibility changed")
        );
    }
}
