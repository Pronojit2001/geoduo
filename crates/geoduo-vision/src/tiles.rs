use anyhow::Result;
use image::RgbaImage;

pub const GRID_COLS: usize = 8;
pub const GRID_ROWS: usize = 6;
pub const TILE_COUNT: usize = GRID_COLS * GRID_ROWS;

/// 48-tile (8×6) dirty-region mask for change-gated screen streaming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileMask {
    pub cols: usize,
    pub rows: usize,
    pub tiles: Vec<bool>,
}

impl TileMask {
    pub fn all_dirty(cols: usize, rows: usize) -> Self {
        Self {
            cols,
            rows,
            tiles: vec![true; cols * rows],
        }
    }

    pub fn none(cols: usize, rows: usize) -> Self {
        Self {
            cols,
            rows,
            tiles: vec![false; cols * rows],
        }
    }

    pub fn changed_count(&self) -> usize {
        self.tiles.iter().filter(|&&b| b).count()
    }

    pub fn changed(&self) -> bool {
        self.tiles.iter().any(|&b| b)
    }

    pub fn dirty_indices(&self) -> Vec<usize> {
        self.tiles
            .iter()
            .enumerate()
            .filter_map(|(i, &b)| b.then_some(i))
            .collect()
    }

    /// Bounding box of dirty tiles in normalized 0..100 coordinates, for compact context.
    pub fn changed_bounds_pct(&self) -> Option<(u32, u32, u32, u32)> {
        let mut min_x = self.cols;
        let mut min_y = self.rows;
        let mut max_x = 0;
        let mut max_y = 0;
        for (i, &dirty) in self.tiles.iter().enumerate() {
            if !dirty {
                continue;
            }
            let (x, y) = (i % self.cols, i / self.cols);
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x + 1);
            max_y = max_y.max(y + 1);
        }
        if min_x >= max_x || min_y >= max_y {
            return None;
        }
        Some((
            (min_x * 100 / self.cols) as u32,
            (min_y * 100 / self.rows) as u32,
            (max_x * 100 / self.cols) as u32,
            (max_y * 100 / self.rows) as u32,
        ))
    }
}

/// Compare two frames with a sampled per-pixel channel threshold.
/// `sample_step` subsamples pixels (2 = every other pixel) for speed.
pub fn compute_dirty(
    prev: &RgbaImage,
    curr: &RgbaImage,
    threshold: u8,
    sample_step: u32,
    min_changed_per_tile: usize,
) -> Result<TileMask> {
    let step = sample_step.max(1);
    if prev.dimensions() != curr.dimensions() {
        return Ok(TileMask::all_dirty(GRID_COLS, GRID_ROWS));
    }
    let (w, h) = curr.dimensions();
    if w == 0 || h == 0 {
        return Ok(TileMask::none(GRID_COLS, GRID_ROWS));
    }
    let mut mask = TileMask::none(GRID_COLS, GRID_ROWS);
    let mut changed = vec![0usize; TILE_COUNT];

    for y in (0..h).step_by(step as usize) {
        let row = ((y as usize * GRID_ROWS) / h as usize).min(GRID_ROWS - 1);
        for x in (0..w).step_by(step as usize) {
            let col = ((x as usize * GRID_COLS) / w as usize).min(GRID_COLS - 1);
            let idx = row * GRID_COLS + col;
            let a = prev.get_pixel(x, y).0;
            let b = curr.get_pixel(x, y).0;
            let diff = a[0]
                .abs_diff(b[0])
                .max(a[1].abs_diff(b[1]))
                .max(a[2].abs_diff(b[2]));
            if diff > threshold {
                changed[idx] += 1;
            }
        }
    }
    for i in 0..TILE_COUNT {
        mask.tiles[i] = changed[i] >= min_changed_per_tile.max(1);
    }
    Ok(mask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn frame(w: u32, h: u32, color: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba(color))
    }

    #[test]
    fn identical_frames_have_no_dirty_tiles() {
        let a = frame(80, 60, [10, 20, 30, 255]);
        assert!(!compute_dirty(&a, &a, 12, 1, 1).unwrap().changed());
    }

    #[test]
    fn single_region_change_marks_only_its_tile() {
        let a = frame(80, 60, [10, 20, 30, 255]);
        let mut b = a.clone();
        // Tile (col 6, row 4) covers x=60..70, y=40..50.
        b.put_pixel(65, 45, Rgba([240, 240, 240, 255]));
        let mask = compute_dirty(&a, &b, 12, 1, 1).unwrap();
        assert_eq!(mask.changed_count(), 1);
        assert_eq!(mask.dirty_indices(), vec![4 * GRID_COLS + 6]);
        assert_eq!(mask.changed_bounds_pct(), Some((75, 66, 87, 83)));
    }

    #[test]
    fn size_change_marks_all_dirty() {
        let a = frame(80, 60, [0, 0, 0, 255]);
        let b = frame(100, 60, [0, 0, 0, 255]);
        assert_eq!(
            compute_dirty(&a, &b, 12, 1, 1).unwrap().changed_count(),
            TILE_COUNT
        );
    }
}
