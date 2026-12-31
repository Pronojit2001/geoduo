use crate::Hotkey;
use anyhow::{Result, bail};
use std::sync::Mutex;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
    TranslateMessage, WM_HOTKEY,
};

const HOTKEY_ID: i32 = 1;

#[derive(Default)]
pub struct WinHotkey {
    registered: Mutex<Option<HOT_KEY_MODIFIERS>>,
    esc_state: Mutex<(bool, Option<Instant>)>,
}

impl WinHotkey {
    pub fn new() -> Self {
        Self::default()
    }
}

fn parse_combo(combo: &str) -> Result<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut key = None;
    for part in combo.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "alt" => mods |= MOD_ALT,
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            "win" | "super" | "meta" => mods |= MOD_WIN,
            _ => {
                let vk = key_vk(&lower)
                    .ok_or_else(|| anyhow::anyhow!("unsupported hotkey key '{part}'"))?;
                key = Some(vk);
            }
        }
    }
    let vk = key.ok_or_else(|| anyhow::anyhow!("hotkey '{combo}' has no main key"))?;
    Ok((mods, vk))
}

fn key_vk(key: &str) -> Option<u32> {
    match key {
        "space" => Some(0x20),
        "esc" | "escape" => Some(0x1B),
        "enter" | "return" => Some(0x0D),
        "tab" => Some(0x09),
        "backspace" => Some(0x08),
        "up" => Some(0x26),
        "down" => Some(0x28),
        "left" => Some(0x25),
        "right" => Some(0x27),
        _ if key.starts_with('f') && key.len() <= 3 => {
            let n: u32 = key[1..].parse().ok()?;
            (1..=12).contains(&n).then_some(0x70 + n - 1)
        }
        _ if key.len() == 1 => {
            let ch = key.chars().next()?;
            if ch.is_ascii_alphanumeric() {
                Some(ch.to_ascii_uppercase() as u32)
            } else {
                None
            }
        }
        _ => None,
    }
}

impl Hotkey for WinHotkey {
    fn register(&self, combo: &str) -> Result<()> {
        let (mods, vk) = parse_combo(combo)?;
        let mut registered = self.registered.lock().expect("hotkey mutex poisoned");
        if registered.is_some() {
            unsafe { UnregisterHotKey(HWND::default(), HOTKEY_ID) }.ok();
        }
        unsafe { RegisterHotKey(HWND::default(), HOTKEY_ID, mods, vk) }
            .map_err(|e| anyhow::anyhow!("RegisterHotKey('{combo}') failed: {e}"))?;
        *registered = Some(mods);
        Ok(())
    }

    fn unregister(&self) -> Result<()> {
        let mut registered = self.registered.lock().expect("hotkey mutex poisoned");
        if registered.take().is_some() {
            unsafe { UnregisterHotKey(HWND::default(), HOTKEY_ID) }
                .map_err(|e| anyhow::anyhow!("UnregisterHotKey failed: {e}"))?;
        }
        Ok(())
    }

    fn wait(&self, timeout_ms: u32) -> Result<bool> {
        if self
            .registered
            .lock()
            .expect("hotkey mutex poisoned")
            .is_none()
        {
            bail!("no hotkey registered");
        }
        let result = unsafe { MsgWaitForMultipleObjects(None, false, timeout_ms, QS_ALLINPUT) };
        if result == WAIT_TIMEOUT {
            return Ok(false);
        }
        if result != WAIT_OBJECT_0 {
            bail!("MsgWaitForMultipleObjects failed: {result:?}");
        }
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID {
                return Ok(true);
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        Ok(false)
    }

    fn double_esc(&self, window_ms: u64) -> bool {
        let down = (unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } as u16) & 0x8000 != 0;
        let mut state = self.esc_state.lock().expect("esc mutex poisoned");
        let now = Instant::now();
        let was_down = state.0;
        state.0 = down;
        if !down || was_down {
            return false;
        }
        let doubled = state
            .1
            .is_some_and(|prev| prev.elapsed().as_millis() <= window_ms as u128);
        state.1 = Some(now);
        doubled
    }
}

impl Drop for WinHotkey {
    fn drop(&mut self) {
        let _ = self.unregister();
    }
}
