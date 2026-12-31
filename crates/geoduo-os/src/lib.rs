//! Native OS abstractions: screen capture, input dispatch, accessibility DOM, and window discovery.
//!
//! Non-Windows builds expose the same API with explicit unsupported errors until
//! their platform backends land in Phase 1.

use anyhow::Result;
use geoduo_core::MouseButton;
use image::RgbaImage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiNode {
    pub id: u32,
    pub name: String,
    pub role: String,
    pub rect: Option<(i32, i32, i32, i32)>,
    pub invoke: bool,
    pub children: Vec<UiNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiTree {
    pub app: String,
    pub nodes: Vec<UiNode>,
    /// Estimated token count of the compacted representation.
    pub estimated_tokens: usize,
}

impl UiTree {
    pub fn node_count(&self) -> usize {
        fn count(nodes: &[UiNode]) -> usize {
            nodes.iter().map(|n| 1 + count(&n.children)).sum()
        }
        count(&self.nodes)
    }

    /// Compact indented representation with `#id` handles for invocable controls,
    /// bounded by an approximate token budget for provider context.
    pub fn to_compact_prompt(&self, max_tokens: usize) -> String {
        let mut out = format!("app: {}\n", self.app);
        let budget_chars = max_tokens.saturating_mul(4).max(256);
        render_nodes(&self.nodes, 0, budget_chars, &mut out);
        out
    }
}

fn render_nodes(nodes: &[UiNode], depth: usize, budget_chars: usize, out: &mut String) {
    if out.len() >= budget_chars {
        return;
    }
    for node in nodes {
        let name = node.name.replace('\n', " ");
        let handle = if node.invoke {
            format!("#{} ", node.id)
        } else {
            String::new()
        };
        if !name.is_empty() || node.invoke {
            out.push_str(&"  ".repeat(depth.min(6)));
            out.push_str(&format!("[{} {handle}{name}]\n", node.role));
            if out.len() >= budget_chars {
                return;
            }
        }
        render_nodes(&node.children, depth + 1, budget_chars, out);
        if out.len() >= budget_chars {
            return;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowSummary {
    pub title: String,
    pub class: String,
    pub pid: u32,
    pub rect: (i32, i32, i32, i32),
}

pub trait ScreenCapture: Send + Sync {
    fn capture_screen(&self) -> Result<RgbaImage>;
}

pub trait InputDriver: Send + Sync {
    fn cursor_pos(&self) -> Result<(i32, i32)>;
    fn move_cursor(&self, x: i32, y: i32) -> Result<()>;
    fn click(&self, x: i32, y: i32, button: MouseButton, count: u8) -> Result<()>;
    fn drag(&self, x1: i32, y1: i32, x2: i32, y2: i32) -> Result<()>;
    fn scroll(&self, dx: i32, dy: i32) -> Result<()>;
    fn type_text(&self, text: &str) -> Result<()>;
    fn press_combo(&self, combo: &str) -> Result<()>;
    fn hold_combo(&self, combo: &str) -> Result<()>;
    fn release_combo(&self, combo: &str) -> Result<()>;
    fn set_volume(&self, percent: u8) -> Result<()>;
    fn release_all_keys(&self) -> Result<()>;
}

pub trait Accessibility: Send + Sync {
    fn dump_active(&self) -> Result<UiTree>;
    fn invoke(&self, id: u32) -> Result<String>;
}

pub trait WindowDiscovery: Send + Sync {
    fn active_window(&self) -> Result<WindowSummary>;
    fn list_windows(&self) -> Result<Vec<WindowSummary>>;
    fn focus_window(&self, title_substring: &str) -> Result<String>;
    fn open_target(&self, target: &str) -> Result<()>;
}

/// Global talk hotkey and Esc×2 human-takeover detection.
pub trait Hotkey: Send + Sync {
    fn register(&self, combo: &str) -> Result<()>;
    fn unregister(&self) -> Result<()>;
    /// Blocks up to `timeout_ms`; returns true if the registered hotkey fired.
    fn wait(&self, timeout_ms: u32) -> Result<bool>;
    /// True on the second Escape keypress within `window_ms`.
    fn double_esc(&self, window_ms: u64) -> bool;
}

pub struct OsBackend {
    capture: Box<dyn ScreenCapture>,
    input: Box<dyn InputDriver>,
    accessibility: Box<dyn Accessibility>,
    windows: Box<dyn WindowDiscovery>,
    hotkey: Box<dyn Hotkey>,
}

impl OsBackend {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            Self::windows_backend()
        }
        #[cfg(not(windows))]
        {
            Self::unsupported()
        }
    }

    #[cfg(windows)]
    fn windows_backend() -> Self {
        Self {
            capture: Box::new(windows_impl::WinCapture),
            input: Box::new(windows_impl::WinInput),
            accessibility: Box::new(windows_impl::WinAccessibility::new()),
            windows: Box::new(windows_impl::WinWindows),
            hotkey: Box::new(windows_impl::WinHotkey::new()),
        }
    }

    #[cfg(not(windows))]
    fn unsupported() -> Self {
        Self {
            capture: Box::new(Unsupported),
            input: Box::new(Unsupported),
            accessibility: Box::new(Unsupported),
            windows: Box::new(Unsupported),
            hotkey: Box::new(Unsupported),
        }
    }

    pub fn capture(&self) -> &dyn ScreenCapture {
        self.capture.as_ref()
    }
    pub fn input(&self) -> &dyn InputDriver {
        self.input.as_ref()
    }
    pub fn accessibility(&self) -> &dyn Accessibility {
        self.accessibility.as_ref()
    }
    pub fn windows(&self) -> &dyn WindowDiscovery {
        self.windows.as_ref()
    }
    pub fn hotkey(&self) -> &dyn Hotkey {
        self.hotkey.as_ref()
    }
}

impl Default for OsBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(windows))]
struct Unsupported;

#[cfg(not(windows))]
impl ScreenCapture for Unsupported {
    fn capture_screen(&self) -> Result<RgbaImage> {
        anyhow::bail!("screen capture backend is not yet implemented on this OS (Phase 1)")
    }
}

#[cfg(not(windows))]
impl InputDriver for Unsupported {
    fn cursor_pos(&self) -> Result<(i32, i32)> {
        anyhow::bail!("input backend not yet implemented on this OS (Phase 1)")
    }
    fn move_cursor(&self, _x: i32, _y: i32) -> Result<()> {
        anyhow::bail!("input backend not yet implemented on this OS (Phase 1)")
    }
    fn click(&self, _x: i32, _y: i32, _button: MouseButton, _count: u8) -> Result<()> {
        anyhow::bail!("input backend not yet implemented on this OS (Phase 1)")
    }
    fn drag(&self, _x1: i32, _y1: i32, _x2: i32, _y2: i32) -> Result<()> {
        anyhow::bail!("input backend not yet implemented on this OS (Phase 1)")
    }
    fn scroll(&self, _dx: i32, _dy: i32) -> Result<()> {
        anyhow::bail!("input backend not yet implemented on this OS (Phase 1)")
    }
    fn type_text(&self, _text: &str) -> Result<()> {
        anyhow::bail!("input backend not yet implemented on this OS (Phase 1)")
    }
    fn press_combo(&self, _combo: &str) -> Result<()> {
        anyhow::bail!("input backend not yet implemented on this OS (Phase 1)")
    }
    fn hold_combo(&self, _combo: &str) -> Result<()> {
        anyhow::bail!("input backend not yet implemented on this OS (Phase 1)")
    }
    fn release_combo(&self, _combo: &str) -> Result<()> {
        anyhow::bail!("input backend not yet implemented on this OS (Phase 1)")
    }
    fn set_volume(&self, _percent: u8) -> Result<()> {
        anyhow::bail!("input backend not yet implemented on this OS (Phase 1)")
    }
    fn release_all_keys(&self) -> Result<()> {
        anyhow::bail!("input backend not yet implemented on this OS (Phase 1)")
    }
}

#[cfg(not(windows))]
impl Accessibility for Unsupported {
    fn dump_active(&self) -> Result<UiTree> {
        anyhow::bail!("accessibility backend not yet implemented on this OS (Phase 1)")
    }
    fn invoke(&self, _id: u32) -> Result<String> {
        anyhow::bail!("accessibility backend not yet implemented on this OS (Phase 1)")
    }
}

#[cfg(not(windows))]
impl Hotkey for Unsupported {
    fn register(&self, _combo: &str) -> Result<()> {
        anyhow::bail!("hotkey backend not yet implemented on this OS (Phase 1)")
    }
    fn unregister(&self) -> Result<()> {
        Ok(())
    }
    fn wait(&self, _timeout_ms: u32) -> Result<bool> {
        anyhow::bail!("hotkey backend not yet implemented on this OS (Phase 1)")
    }
    fn double_esc(&self, _window_ms: u64) -> bool {
        false
    }
}

#[cfg(not(windows))]
impl WindowDiscovery for Unsupported {
    fn active_window(&self) -> Result<WindowSummary> {
        anyhow::bail!("window discovery not yet implemented on this OS (Phase 1)")
    }
    fn list_windows(&self) -> Result<Vec<WindowSummary>> {
        anyhow::bail!("window discovery not yet implemented on this OS (Phase 1)")
    }
    fn focus_window(&self, _title_substring: &str) -> Result<String> {
        anyhow::bail!("window discovery not yet implemented on this OS (Phase 1)")
    }
    fn open_target(&self, _target: &str) -> Result<()> {
        anyhow::bail!("window discovery not yet implemented on this OS (Phase 1)")
    }
}

#[cfg(windows)]
mod windows_impl;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_constructs() {
        let os = OsBackend::new();
        assert!(os.windows().list_windows().is_ok());
    }
}
