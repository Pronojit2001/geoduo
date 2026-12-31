mod capture;
mod hotkey;
mod input;
mod uia;
mod window_discovery;

pub use capture::WinCapture;
pub use hotkey::WinHotkey;
pub use input::WinInput;
pub use uia::WinAccessibility;
pub use window_discovery::WinWindows;
