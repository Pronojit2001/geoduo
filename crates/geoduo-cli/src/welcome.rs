//! First-time setup / onboarding wizard (`welcome::maybe_show()` / `geoduo welcome`).
//!
//! Shown once on first launch (tracked by `%APPDATA%/GeoDUO/welcome-v1`) so
//! anyone can pick Gemini, Ollama, or Instant Mode in one click before entering
//! the main GeoDUO desktop app.

use anyhow::Result;
use geoduo_core::Config;
use std::path::PathBuf;

pub fn marker_path() -> Result<PathBuf> {
    Ok(Config::dir()?.join("welcome-v1"))
}

pub fn memory_dir() -> Result<PathBuf> {
    Ok(Config::dir()?.join("memory"))
}

/// Ensure `%APPDATA%/GeoDUO/memory/{memory.md,scratchpad.md,session-log.md}` exist.
pub fn ensure_memory_files() -> Result<()> {
    let dir = memory_dir()?;
    std::fs::create_dir_all(&dir)?;
    let mem = dir.join("memory.md");
    if !mem.exists() {
        std::fs::write(&mem, "# GeoDUO Memory\n\nPreferences and durable facts.\n")?;
    }
    let pad = dir.join("scratchpad.md");
    if !pad.exists() {
        std::fs::write(&pad, "# Scratchpad\n\nNotes for the active task.\n")?;
    }
    let log = dir.join("session-log.md");
    if !log.exists() {
        std::fs::write(&log, "# Session Log\n")?;
    }
    Ok(())
}

pub fn has_completed() -> bool {
    marker_path().is_ok_and(|p| p.exists())
}

pub fn mark_completed() -> Result<()> {
    let p = marker_path()?;
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(p, "1")?;
    Ok(())
}

/// Show the wizard only if this is the user's first run.
pub fn maybe_show() -> Result<()> {
    let _ = ensure_memory_files();
    if !has_completed() {
        show()?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn show() -> Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::{Mutex, OnceLock};
    use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        Arc, BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW,
        EndPaint, FillRect, GetStockObject, HBRUSH, InvalidateRect, NULL_BRUSH, PAINTSTRUCT,
        PS_SOLID, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW,
        DispatchMessageW, ES_AUTOHSCROLL, ES_PASSWORD, GetClientRect, GetDlgItem, GetMessageW,
        GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, HMENU, KillTimer, LoadIconW, MSG,
        PostQuitMessage, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SendMessageW, SetTimer,
        SetWindowTextW, ShowWindow, TranslateMessage, WINDOW_STYLE, WM_COMMAND, WM_CREATE,
        WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY, WM_PAINT, WM_SETFONT, WM_TIMER, WNDCLASSW,
        WS_BORDER, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP,
        WS_VISIBLE,
    };
    use windows::core::PCWSTR;

    const ID_PICK_GEMINI: usize = 4001;
    const ID_PICK_OLLAMA: usize = 4002;
    const ID_PICK_INSTANT: usize = 4003;
    const ID_API_KEY: usize = 4004;
    const ID_CONFIRM: usize = 4005;
    const ID_FAST: usize = 4006;
    const ID_START: usize = 4007;
    const ID_STATUS: usize = 4008;
    const TIMER_ANIM_ID: usize = 1;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Choice {
        Gemini,
        Ollama,
        Instant,
    }

    struct State {
        hinstance: isize,
        bg_brush: isize,
        edit_brush: isize,
        frame: u32,
        choice: Choice,
    }
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn set_text(hwnd: HWND, id: usize, text: &str) {
        if let Ok(ctrl) = unsafe { GetDlgItem(hwnd, id as i32) } {
            let w = to_wide(text);
            let _ = unsafe { SetWindowTextW(ctrl, PCWSTR(w.as_ptr())) };
        }
    }

    fn get_text(hwnd: HWND, id: usize) -> String {
        let Ok(ctrl) = (unsafe { GetDlgItem(hwnd, id as i32) }) else {
            return String::new();
        };
        let len = unsafe { GetWindowTextLengthW(ctrl) } as usize;
        if len == 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len + 1];
        let copied = unsafe { GetWindowTextW(ctrl, &mut buf) } as usize;
        String::from_utf16_lossy(&buf[..copied]).trim().to_string()
    }

    fn is_checked(hwnd: HWND, id: usize) -> bool {
        let Ok(ctrl) = (unsafe { GetDlgItem(hwnd, id as i32) }) else {
            return false;
        };
        unsafe { SendMessageW(ctrl, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1 }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_label(
        hwnd: HWND,
        hinst: HINSTANCE,
        font: isize,
        id: Option<usize>,
        text: &str,
        x: i32,
        y: i32,
        w: i32,
    ) {
        if let Ok(lbl) = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(to_wide("STATIC").as_ptr()),
                PCWSTR(to_wide(text).as_ptr()),
                WS_CHILD | WS_VISIBLE,
                x,
                y,
                w,
                22,
                hwnd,
                id.map(|i| HMENU(i as *mut _)).unwrap_or_default(),
                hinst,
                None,
            )
        } {
            unsafe {
                let _ = SendMessageW(lbl, WM_SETFONT, WPARAM(font as usize), LPARAM(1));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_btn(
        hwnd: HWND,
        hinst: HINSTANCE,
        font: isize,
        id: usize,
        text: &str,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) {
        if let Ok(btn) = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(to_wide("BUTTON").as_ptr()),
                PCWSTR(to_wide(text).as_ptr()),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                x,
                y,
                w,
                h,
                hwnd,
                HMENU(id as *mut _),
                hinst,
                None,
            )
        } {
            unsafe {
                let _ = SendMessageW(btn, WM_SETFONT, WPARAM(font as usize), LPARAM(1));
            }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CREATE => {
                let hinst = STATE
                    .get()
                    .and_then(|m| m.lock().ok())
                    .map(|s| HINSTANCE(s.hinstance as *mut _))
                    .unwrap_or_default();
                let font = unsafe {
                    CreateFontW(
                        16,
                        0,
                        0,
                        0,
                        500,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        5,
                        0,
                        PCWSTR(to_wide("Segoe UI").as_ptr()),
                    )
                };
                let f = font.0 as isize;

                make_label(
                    hwnd,
                    hinst,
                    f,
                    None,
                    "1. Choose your AI brain (you can change this anytime in Settings):",
                    28,
                    118,
                    484,
                );
                make_btn(
                    hwnd,
                    hinst,
                    f,
                    ID_PICK_GEMINI,
                    "Gemini (Recommended)",
                    28,
                    148,
                    162,
                    38,
                );
                make_btn(
                    hwnd,
                    hinst,
                    f,
                    ID_PICK_OLLAMA,
                    "Ollama (Free Local)",
                    198,
                    148,
                    158,
                    38,
                );
                make_btn(
                    hwnd,
                    hinst,
                    f,
                    ID_PICK_INSTANT,
                    "Instant Mode Only",
                    364,
                    148,
                    148,
                    38,
                );

                make_label(
                    hwnd,
                    hinst,
                    f,
                    Some(ID_STATUS),
                    "Selected: Gemini (gemini-3.5-flash-lite) — paste your API key below.",
                    28,
                    196,
                    484,
                );

                make_label(
                    hwnd,
                    hinst,
                    f,
                    None,
                    "2. Gemini API Key (skip if using Ollama or Instant Mode):",
                    28,
                    228,
                    484,
                );
                if let Ok(edit) = unsafe {
                    CreateWindowExW(
                        Default::default(),
                        PCWSTR(to_wide("EDIT").as_ptr()),
                        PCWSTR(to_wide("").as_ptr()),
                        WS_CHILD
                            | WS_VISIBLE
                            | WS_BORDER
                            | WS_TABSTOP
                            | WINDOW_STYLE((ES_AUTOHSCROLL | ES_PASSWORD) as u32),
                        28,
                        254,
                        484,
                        30,
                        hwnd,
                        HMENU(ID_API_KEY as *mut _),
                        hinst,
                        None,
                    )
                } {
                    unsafe {
                        let _ = SendMessageW(edit, WM_SETFONT, WPARAM(f as usize), LPARAM(1));
                    }
                    if let Ok(cfg) = Config::load()
                        && let Some(k) = cfg.provider_api_key
                    {
                        set_text(hwnd, ID_API_KEY, &k);
                    }
                }

                make_label(hwnd, hinst, f, None, "3. Safety & Speed:", 28, 298, 260);
                for (id, text, y) in [
                    (ID_CONFIRM, "Ask me before risky actions (Recommended)", 324),
                    (ID_FAST, "Fast mode (skip slow thinking delay)", 352),
                ] {
                    if let Ok(chk) = unsafe {
                        CreateWindowExW(
                            Default::default(),
                            PCWSTR(to_wide("BUTTON").as_ptr()),
                            PCWSTR(to_wide(text).as_ptr()),
                            WS_CHILD
                                | WS_VISIBLE
                                | WS_TABSTOP
                                | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
                            28,
                            y,
                            460,
                            24,
                            hwnd,
                            HMENU(id as *mut _),
                            hinst,
                            None,
                        )
                    } {
                        unsafe {
                            let _ = SendMessageW(chk, BM_SETCHECK, WPARAM(1), LPARAM(0));
                            let _ = SendMessageW(chk, WM_SETFONT, WPARAM(f as usize), LPARAM(1));
                        }
                    }
                }

                make_btn(
                    hwnd,
                    hinst,
                    f,
                    ID_START,
                    "Get Started  ->",
                    332,
                    394,
                    180,
                    38,
                );
                let _ = unsafe { SetTimer(hwnd, TIMER_ANIM_ID, 40, None) };
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };

                // Main dark navy canvas
                let bg = unsafe { CreateSolidBrush(COLORREF(0x00341A0C)) };
                unsafe { FillRect(hdc, &rect, bg) };
                let _ = unsafe { DeleteObject(bg) };

                // Elevated header #142B54
                let hdr = RECT {
                    left: 0,
                    top: 0,
                    right: rect.right,
                    bottom: 98,
                };
                let hb = unsafe { CreateSolidBrush(COLORREF(0x00542B14)) };
                unsafe { FillRect(hdc, &hdr, hb) };
                let _ = unsafe { DeleteObject(hb) };

                // Sage accent stripe
                let stripe = RECT {
                    left: 0,
                    top: 96,
                    right: rect.right,
                    bottom: 99,
                };
                let sb = unsafe { CreateSolidBrush(COLORREF(0x0061A77A)) };
                unsafe { FillRect(hdc, &stripe, sb) };
                let _ = unsafe { DeleteObject(sb) };

                // Animated Skydive-style moving dual-wing GeoDUO emblem
                let f = STATE
                    .get()
                    .and_then(|m| m.lock().ok())
                    .map(|s| s.frame)
                    .unwrap_or(0) as f32;
                let phase = f * 0.12;
                let cx = 56 + (phase.sin() * 5.0) as i32;
                let cy = 48 + (phase.cos() * 3.0) as i32;
                let r = 24;
                let a1 = phase * 1.4;
                let a2 = a1 + std::f32::consts::PI;

                let sage_pen = unsafe { CreatePen(PS_SOLID, 5, COLORREF(0x0061A77A)) };
                let white_pen = unsafe { CreatePen(PS_SOLID, 5, COLORREF(0x00FFFFFF)) };
                let old_brush = unsafe { SelectObject(hdc, GetStockObject(NULL_BRUSH)) };
                let old_pen = unsafe { SelectObject(hdc, sage_pen) };
                let _ = unsafe {
                    Arc(
                        hdc,
                        cx - r,
                        cy - r,
                        cx + r,
                        cy + r,
                        cx + (a1.cos() * r as f32) as i32,
                        cy + (a1.sin() * r as f32) as i32,
                        cx + ((a1 + 2.0).cos() * r as f32) as i32,
                        cy + ((a1 + 2.0).sin() * r as f32) as i32,
                    )
                };
                let _ = unsafe { SelectObject(hdc, white_pen) };
                let _ = unsafe {
                    Arc(
                        hdc,
                        cx - r,
                        cy - r,
                        cx + r,
                        cy + r,
                        cx + (a2.cos() * r as f32) as i32,
                        cy + (a2.sin() * r as f32) as i32,
                        cx + ((a2 + 2.0).cos() * r as f32) as i32,
                        cy + ((a2 + 2.0).sin() * r as f32) as i32,
                    )
                };
                unsafe { SelectObject(hdc, old_pen) };
                unsafe { SelectObject(hdc, old_brush) };
                let _ = unsafe { DeleteObject(sage_pen) };
                let _ = unsafe { DeleteObject(white_pen) };

                // Welcome title + subtitle
                let title_font = unsafe {
                    CreateFontW(
                        28,
                        0,
                        0,
                        0,
                        700,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        5,
                        0,
                        PCWSTR(to_wide("Segoe UI").as_ptr()),
                    )
                };
                let old_f = unsafe { SelectObject(hdc, title_font) };
                unsafe { SetBkMode(hdc, TRANSPARENT) };
                unsafe { SetTextColor(hdc, COLORREF(0x00FFFFFF)) };
                let mut rt = RECT {
                    left: 102,
                    top: 18,
                    right: 520,
                    bottom: 52,
                };
                let mut wt: Vec<u16> = OsStr::new("Welcome to GeoDUO").encode_wide().collect();
                unsafe {
                    DrawTextW(
                        hdc,
                        &mut wt,
                        &mut rt,
                        windows::Win32::Graphics::Gdi::DT_LEFT
                            | windows::Win32::Graphics::Gdi::DT_SINGLELINE,
                    )
                };
                unsafe { SelectObject(hdc, old_f) };
                let _ = unsafe { DeleteObject(title_font) };

                let sub_font = unsafe {
                    CreateFontW(
                        15,
                        0,
                        0,
                        0,
                        400,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        5,
                        0,
                        PCWSTR(to_wide("Segoe UI").as_ptr()),
                    )
                };
                let old_sf = unsafe { SelectObject(hdc, sub_font) };
                unsafe { SetTextColor(hdc, COLORREF(0x00D2B4A0)) };
                let mut rs = RECT {
                    left: 102,
                    top: 56,
                    right: 520,
                    bottom: 82,
                };
                let mut ws: Vec<u16> =
                    OsStr::new("Made by Geodemia  •  Quick 30-second first-time setup")
                        .encode_wide()
                        .collect();
                unsafe {
                    DrawTextW(
                        hdc,
                        &mut ws,
                        &mut rs,
                        windows::Win32::Graphics::Gdi::DT_LEFT
                            | windows::Win32::Graphics::Gdi::DT_SINGLELINE,
                    )
                };
                unsafe { SelectObject(hdc, old_sf) };
                let _ = unsafe { DeleteObject(sub_font) };

                let _ = unsafe { EndPaint(hwnd, &ps) };
                LRESULT(0)
            }
            WM_CTLCOLORSTATIC => {
                let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
                unsafe {
                    SetTextColor(hdc, COLORREF(0x00FFFFFF));
                    SetBkColor(hdc, COLORREF(0x00341A0C));
                }
                LRESULT(
                    STATE
                        .get()
                        .and_then(|m| m.lock().ok())
                        .map(|s| s.bg_brush)
                        .unwrap_or(0),
                )
            }
            WM_CTLCOLOREDIT => {
                let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
                unsafe {
                    SetTextColor(hdc, COLORREF(0x00FFFFFF));
                    SetBkColor(hdc, COLORREF(0x0024120A));
                }
                LRESULT(
                    STATE
                        .get()
                        .and_then(|m| m.lock().ok())
                        .map(|s| s.edit_brush)
                        .unwrap_or(0),
                )
            }
            WM_TIMER if wparam.0 == TIMER_ANIM_ID => {
                if let Some(lock) = STATE.get()
                    && let Ok(mut st) = lock.lock()
                {
                    st.frame = st.frame.wrapping_add(1);
                }
                let area = RECT {
                    left: 0,
                    top: 0,
                    right: 100,
                    bottom: 95,
                };
                let _ = unsafe { InvalidateRect(hwnd, Some(&area), false) };
                LRESULT(0)
            }
            WM_COMMAND => {
                match wparam.0 & 0xFFFF {
                    ID_PICK_GEMINI => {
                        if let Some(lock) = STATE.get()
                            && let Ok(mut st) = lock.lock()
                        {
                            st.choice = Choice::Gemini;
                        }
                        set_text(
                            hwnd,
                            ID_STATUS,
                            "Selected: Gemini (gemini-3.5-flash-lite) — paste your API key below.",
                        );
                    }
                    ID_PICK_OLLAMA => {
                        if let Some(lock) = STATE.get()
                            && let Ok(mut st) = lock.lock()
                        {
                            st.choice = Choice::Ollama;
                        }
                        set_text(
                            hwnd,
                            ID_STATUS,
                            "Selected: Ollama (100% local & free, qwen2.5:7b) — no API key needed.",
                        );
                    }
                    ID_PICK_INSTANT => {
                        if let Some(lock) = STATE.get()
                            && let Ok(mut st) = lock.lock()
                        {
                            st.choice = Choice::Instant;
                        }
                        set_text(
                            hwnd,
                            ID_STATUS,
                            "Selected: Instant Mode — zero-latency local commands only.",
                        );
                    }
                    ID_START => {
                        let choice = STATE
                            .get()
                            .and_then(|m| m.lock().ok())
                            .map(|s| s.choice)
                            .unwrap_or(Choice::Gemini);
                        let mut cfg = Config::load().unwrap_or_default();
                        match choice {
                            Choice::Gemini => {
                                cfg.provider_endpoint = Some(
                                    "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
                                        .into(),
                                );
                                cfg.provider_model = Some("gemini-3.5-flash-lite".into());
                                let key = get_text(hwnd, ID_API_KEY);
                                if !key.is_empty() {
                                    cfg.provider_api_key = Some(key);
                                }
                            }
                            Choice::Ollama => {
                                cfg.provider_endpoint =
                                    Some("http://127.0.0.1:11434/v1/chat/completions".into());
                                cfg.provider_model = Some("qwen2.5:7b".into());
                                cfg.provider_api_key = None;
                            }
                            Choice::Instant => {
                                cfg.provider_endpoint = None;
                                cfg.provider_model = None;
                                cfg.provider_api_key = None;
                            }
                        }
                        cfg.confirm_irreversible = is_checked(hwnd, ID_CONFIRM);
                        cfg.no_think = is_checked(hwnd, ID_FAST);
                        let _ = cfg.save();
                        let _ = mark_completed();
                        let _ = ensure_memory_files();
                        let _ = unsafe { KillTimer(hwnd, TIMER_ANIM_ID) };
                        unsafe { PostQuitMessage(0) };
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = unsafe { KillTimer(hwnd, TIMER_ANIM_ID) };
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    let hinstance = unsafe { GetModuleHandleW(None)? };
    let _ = STATE.get_or_init(|| {
        let bg_brush: HBRUSH = unsafe { CreateSolidBrush(COLORREF(0x00341A0C)) };
        let edit_brush: HBRUSH = unsafe { CreateSolidBrush(COLORREF(0x0024120A)) };
        Mutex::new(State {
            hinstance: hinstance.0 as isize,
            bg_brush: bg_brush.0 as isize,
            edit_brush: edit_brush.0 as isize,
            frame: 0,
            choice: Choice::Gemini,
        })
    });

    let cls = to_wide("GeoDUOWelcomeClass");
    let title = to_wide("Welcome to GeoDUO — First-Time Setup");
    let icon = unsafe { LoadIconW(hinstance, PCWSTR(std::ptr::without_provenance::<u16>(1))) }.ok();
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        hIcon: icon.unwrap_or_default(),
        lpszClassName: PCWSTR(cls.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let w = 556;
    let h = 492;
    let sx = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let sy = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            ((sx - w) / 2).max(0),
            ((sy - h) / 2).max(0),
            w,
            h,
            None,
            None,
            hinstance,
            None,
        )?
    };
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        let _ = unsafe { TranslateMessage(&msg) };
        unsafe { DispatchMessageW(&msg) };
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn show() -> Result<()> {
    anyhow::bail!("native Welcome wizard is implemented for Windows only")
}
