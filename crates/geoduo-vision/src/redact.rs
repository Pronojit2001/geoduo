use geoduo_os::WindowSummary;
use image::{Rgba, RgbaImage};

/// Rectangles of excluded windows to black out before frames leave the machine.
#[derive(Debug, Clone, Default)]
pub struct RedactionMask {
    pub rects: Vec<(i32, i32, i32, i32)>,
}

/// Case-insensitive substring match against configured excluded app names.
pub fn is_excluded(title: &str, excluded_apps: &[String]) -> bool {
    let lower = title.to_ascii_lowercase();
    excluded_apps
        .iter()
        .any(|app| lower.contains(&app.to_ascii_lowercase()))
}

impl RedactionMask {
    pub fn from_windows(windows: &[WindowSummary], excluded_apps: &[String]) -> Self {
        let rects = windows
            .iter()
            .filter(|w| is_excluded(&w.title, excluded_apps))
            .map(|w| w.rect)
            .collect();
        Self { rects }
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    /// Paint masked rectangles opaque black in-place.
    pub fn apply(&self, image: &mut RgbaImage) {
        let (w, h) = image.dimensions();
        for (x1, y1, x2, y2) in &self.rects {
            let x1 = (*x1).max(0) as u32;
            let y1 = (*y1).max(0) as u32;
            let x2 = (*x2).max(0) as u32;
            let y2 = (*y2).max(0) as u32;
            if x1 >= x2 || y1 >= y2 {
                continue;
            }
            for y in y1..y2.min(h) {
                for x in x1..x2.min(w) {
                    image.put_pixel(x, y, Rgba([0, 0, 0, 255]));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_only_excluded_window() {
        let windows = vec![
            WindowSummary {
                title: "1Password - Vault".into(),
                class: "Chrome".into(),
                pid: 1,
                rect: (0, 0, 20, 20),
            },
            WindowSummary {
                title: "Notepad".into(),
                class: "Notepad".into(),
                pid: 2,
                rect: (20, 0, 40, 20),
            },
        ];
        let excluded = vec!["1password".to_string()];
        let mask = RedactionMask::from_windows(&windows, &excluded);
        assert_eq!(mask.rects.len(), 1);
        let mut img = RgbaImage::from_pixel(40, 20, Rgba([200, 200, 200, 255]));
        mask.apply(&mut img);
        assert_eq!(img.get_pixel(5, 5).0, [0, 0, 0, 255]);
        assert_eq!(img.get_pixel(25, 5).0, [200, 200, 200, 255]);
    }
}
