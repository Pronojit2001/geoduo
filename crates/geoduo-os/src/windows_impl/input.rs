use crate::InputDriver;
use anyhow::{Result, bail};
use geoduo_core::MouseButton;
use std::time::Duration;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN,
    VK_END, VK_ESCAPE, VK_F1, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN,
    VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

const MOUSEEVENTF_HWHEEL: MOUSE_EVENT_FLAGS = MOUSE_EVENT_FLAGS(0x1000);

pub struct WinInput;

impl InputDriver for WinInput {
    fn cursor_pos(&self) -> Result<(i32, i32)> {
        let mut pt = POINT::default();
        unsafe { GetCursorPos(&mut pt)? };
        Ok((pt.x, pt.y))
    }

    fn move_cursor(&self, x: i32, y: i32) -> Result<()> {
        unsafe { SetCursorPos(x, y)? };
        Ok(())
    }

    fn click(&self, x: i32, y: i32, button: MouseButton, count: u8) -> Result<()> {
        anyhow::ensure!((1..=3).contains(&count), "invalid click count {count}");
        if x != i32::MIN && y != i32::MIN {
            self.move_cursor(x, y)?;
        }
        for _ in 0..count {
            let (down, up) = match button {
                MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
                MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            };
            mouse_event_flags(down, 0)?;
            std::thread::sleep(Duration::from_millis(30));
            mouse_event_flags(up, 0)?;
            std::thread::sleep(Duration::from_millis(45));
        }
        Ok(())
    }

    fn drag(&self, x1: i32, y1: i32, x2: i32, y2: i32) -> Result<()> {
        self.move_cursor(x1, y1)?;
        mouse_event_flags(MOUSEEVENTF_LEFTDOWN, 0)?;
        for step in 1..=12 {
            let t = step as f32 / 12.0;
            let x = x1 + ((x2 - x1) as f32 * t) as i32;
            let y = y1 + ((y2 - y1) as f32 * t) as i32;
            self.move_cursor(x, y)?;
            std::thread::sleep(Duration::from_millis(8));
        }
        mouse_event_flags(MOUSEEVENTF_LEFTUP, 0)?;
        Ok(())
    }

    fn scroll(&self, dx: i32, dy: i32) -> Result<()> {
        let steps = dy.abs().max(dx.abs()).clamp(1, 20);
        let sy = (dy / steps).clamp(-120, 120);
        let sx = (dx / steps).clamp(-120, 120);
        for _ in 0..steps {
            if sy != 0 {
                mouse_event_flags(MOUSEEVENTF_WHEEL, sy)?;
            }
            if sx != 0 {
                mouse_event_flags(MOUSEEVENTF_HWHEEL, sx)?;
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        Ok(())
    }

    fn type_text(&self, text: &str) -> Result<()> {
        for ch in text.chars() {
            if ch == '\n' {
                key_event(VK_RETURN, 0, KEYBD_EVENT_FLAGS(0), false)?;
                key_event(VK_RETURN, 0, KEYBD_EVENT_FLAGS(0), true)?;
                continue;
            }
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                key_event(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE, false)?;
                key_event(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE, true)?;
            }
        }
        Ok(())
    }

    fn press_combo(&self, combo: &str) -> Result<()> {
        let keys = parse_combo(combo)?;
        for vk in &keys {
            key_event(*vk, 0, KEYBD_EVENT_FLAGS(0), false)?;
        }
        for vk in keys.iter().rev() {
            key_event(*vk, 0, KEYBD_EVENT_FLAGS(0), true)?;
        }
        Ok(())
    }

    fn hold_combo(&self, combo: &str) -> Result<()> {
        for vk in parse_combo(combo)? {
            key_event(vk, 0, KEYBD_EVENT_FLAGS(0), false)?;
        }
        Ok(())
    }

    fn release_combo(&self, combo: &str) -> Result<()> {
        for vk in parse_combo(combo)?.into_iter().rev() {
            key_event(vk, 0, KEYBD_EVENT_FLAGS(0), true)?;
        }
        Ok(())
    }

    fn set_volume(&self, percent: u8) -> Result<()> {
        // Windows volume steps are ~2%; pull to 0 then raise to the requested level.
        let percent = percent.min(100);
        for _ in 0..50 {
            key_event(VK_VOLUME_DOWN, 0, KEYBD_EVENT_FLAGS(0), false)?;
            key_event(VK_VOLUME_DOWN, 0, KEYBD_EVENT_FLAGS(0), true)?;
        }
        if percent == 0 {
            key_event(VK_VOLUME_MUTE, 0, KEYBD_EVENT_FLAGS(0), false)?;
            key_event(VK_VOLUME_MUTE, 0, KEYBD_EVENT_FLAGS(0), true)?;
        } else {
            for _ in 0..(percent as usize).div_ceil(2) {
                key_event(VK_VOLUME_UP, 0, KEYBD_EVENT_FLAGS(0), false)?;
                key_event(VK_VOLUME_UP, 0, KEYBD_EVENT_FLAGS(0), true)?;
            }
        }
        Ok(())
    }

    fn release_all_keys(&self) -> Result<()> {
        for vk in [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN] {
            key_event(vk, 0, KEYBD_EVENT_FLAGS(0), true)?;
        }
        mouse_event_flags(
            MOUSE_EVENT_FLAGS(
                MOUSEEVENTF_LEFTUP.0 | MOUSEEVENTF_RIGHTUP.0 | MOUSEEVENTF_MIDDLEUP.0,
            ),
            0,
        )?;
        Ok(())
    }
}

fn mouse_event_flags(flags: MOUSE_EVENT_FLAGS, data: i32) -> Result<()> {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send(&[input])
}

fn key_event(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS, up: bool) -> Result<()> {
    let flags = KEYBD_EVENT_FLAGS(flags.0 | if up { KEYEVENTF_KEYUP.0 } else { 0 });
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send(&[input])
}

fn send(inputs: &[INPUT]) -> Result<()> {
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        bail!("SendInput dispatched {sent} of {} events", inputs.len());
    }
    Ok(())
}

fn parse_combo(combo: &str) -> Result<Vec<VIRTUAL_KEY>> {
    let mut result = Vec::new();
    for part in combo.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        result.push(key_to_vk(part)?);
    }
    if result.is_empty() {
        bail!("empty key combination");
    }
    Ok(result)
}

fn key_to_vk(key: &str) -> Result<VIRTUAL_KEY> {
    let k = key.to_ascii_lowercase();
    Ok(match k.as_str() {
        "ctrl" | "control" => VK_CONTROL,
        "alt" => VK_MENU,
        "shift" => VK_SHIFT,
        "win" | "super" | "meta" => VK_LWIN,
        "enter" | "return" => VK_RETURN,
        "tab" => VK_TAB,
        "esc" | "escape" => VK_ESCAPE,
        "space" => VK_SPACE,
        "backspace" => VK_BACK,
        "delete" | "del" => VK_DELETE,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" | "pgup" => VK_PRIOR,
        "pagedown" | "pgdn" => VK_NEXT,
        "volumeup" => VK_VOLUME_UP,
        "volumedown" => VK_VOLUME_DOWN,
        "volumemute" => VK_VOLUME_MUTE,
        _ if k.len() == 1 => {
            let c = k.chars().next().unwrap();
            if c.is_ascii_alphanumeric() {
                VIRTUAL_KEY(c.to_ascii_uppercase() as u16)
            } else {
                match c {
                    '-' => VIRTUAL_KEY(0xBD),
                    '=' => VIRTUAL_KEY(0xBB),
                    '[' => VIRTUAL_KEY(0xDB),
                    ']' => VIRTUAL_KEY(0xDD),
                    ';' => VIRTUAL_KEY(0xBA),
                    '\'' => VIRTUAL_KEY(0xDE),
                    ',' => VIRTUAL_KEY(0xBC),
                    '.' => VIRTUAL_KEY(0xBE),
                    '/' => VIRTUAL_KEY(0xBF),
                    '\\' => VIRTUAL_KEY(0xDC),
                    '`' => VIRTUAL_KEY(0xC0),
                    _ => bail!("unsupported key: {key}"),
                }
            }
        }
        _ if k.starts_with('f') => {
            let n: u16 = k[1..].parse()?;
            if (1..=24).contains(&n) {
                VIRTUAL_KEY(VK_F1.0 + n - 1)
            } else {
                bail!("unsupported function key: {key}")
            }
        }
        _ => bail!("unsupported key: {key}"),
    })
}
