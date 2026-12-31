//! Change-gated perception: 48-tile dirty regions, visual redaction of excluded
//! windows, and a bounded observation ring combining screen deltas with UIA deltas.

pub mod redact;
pub mod ring;
pub mod tiles;

pub use redact::{RedactionMask, is_excluded};
pub use ring::{Observation, ObservationRing, Observer};
pub use tiles::{GRID_COLS, GRID_ROWS, TILE_COUNT, TileMask, compute_dirty};
