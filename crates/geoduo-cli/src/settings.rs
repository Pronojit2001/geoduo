//! Real native Windows GUI Settings window (`settings::show()`).
//!
//! Designed so anyone can configure GeoDUO in seconds without editing JSON:
//! one-click presets (Ollama, LM Studio, Gemini, Groq, OpenRouter, OpenAI),
//! optional masked API key field, plain-English labels, checkboxes for
//! safety/speed, and a Save button.

use anyhow::Result;

#[cfg(windows)]
pub fn show() -> Result<()> {
    use geoduo_core::Config;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::{Mutex, OnceLock};
    use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HBRUSH,
        PAINTSTRUCT, SetBkColor, SetTextColor,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW,
        DispatchMessageW, ES_AUTOHSCROLL, ES_PASSWORD, GetClientRect, GetDlgItem, GetMessageW,
        GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, HMENU, LoadIconW,
        MB_ICONINFORMATION, MB_OK, MB_TOPMOST, MSG, MessageBoxW, PostQuitMessage, RegisterClassW,
        SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SendMessageW, SetWindowTextW, ShowWindow,
        TranslateMessage, WINDOW_STYLE, WM_COMMAND, WM_CREATE, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC,
        WM_DESTROY, WM_PAINT, WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD,
        WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    };
    use windows::core::PCWSTR;

    const ID_PRESET_OLLAMA: usize = 3001;
    const ID_PRESET_LMSTUDIO: usize = 3002;
    const ID_PRESET_GEMINI: usize = 3003;
    const ID_PRESET_GROQ: usize = 3004;
    const ID_PRESET_OPENROUTER: usize = 3005;
    const ID_PRESET_OPENAI: usize = 3006;
    const ID_ENDPOINT: usize = 3010;
    const ID_MODEL: usize = 3011;
    const ID_API_KEY: usize = 3012;
    const ID_STT: usize = 3013;
    const ID_HOTKEY: usize = 3014;
    const ID_CONFIRM: usize = 3015;
    const ID_FAST: usize = 3016;
    const ID_SPEAK: usize = 3017;
    const ID_SAVE: usize = 3018;
    const ID_CANCEL: usize = 3019;

    struct State {
        hinstance: isize,
        bg_brush: isize,
        edit_brush: isize,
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

    fn set_checked(hwnd: HWND, id: usize, val: bool) {
        if let Ok(ctrl) = unsafe { GetDlgItem(hwnd, id as i32) } {
            unsafe {
                let _ = SendMessageW(ctrl, BM_SETCHECK, WPARAM(usize::from(val)), LPARAM(0));
            }
        }
    }

    fn make_label(hwnd: HWND, hinst: HINSTANCE, font: isize, text: &str, x: i32, y: i32, w: i32) {
        if let Ok(lbl) = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(to_wide("STATIC").as_ptr()),
                PCWSTR(to_wide(text).as_ptr()),
                WS_CHILD | WS_VISIBLE,
                x,
                y,
                w,
                20,
                hwnd,
                None,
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
    fn make_edit(
        hwnd: HWND,
        hinst: HINSTANCE,
        font: isize,
        id: usize,
        x: i32,
        y: i32,
        w: i32,
        password: bool,
    ) {
        let extra = if password {
            ES_AUTOHSCROLL | ES_PASSWORD
        } else {
            ES_AUTOHSCROLL
        };
        if let Ok(edit) = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(to_wide("EDIT").as_ptr()),
                PCWSTR(to_wide("").as_ptr()),
                WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | WINDOW_STYLE(extra as u32),
                x,
                y,
                w,
                28,
                hwnd,
                HMENU(id as *mut _),
                hinst,
                None,
            )
        } {
            unsafe {
                let _ = SendMessageW(edit, WM_SETFONT, WPARAM(font as usize), LPARAM(1));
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
                        15,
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
                    "1-Click AI & Voice Setup Presets:",
                    24,
                    16,
                    300,
                );
                make_btn(
                    hwnd,
                    hinst,
                    f,
                    ID_PRESET_GEMINI,
                    "Gemini (Default)",
                    24,
                    40,
                    136,
                    28,
                );
                make_btn(
                    hwnd,
                    hinst,
                    f,
                    ID_PRESET_OLLAMA,
                    "Ollama (Free)",
                    170,
                    40,
                    136,
                    28,
                );
                make_btn(
                    hwnd,
                    hinst,
                    f,
                    ID_PRESET_LMSTUDIO,
                    "LM Studio",
                    316,
                    40,
                    138,
                    28,
                );
                make_btn(
                    hwnd,
                    hinst,
                    f,
                    ID_PRESET_GROQ,
                    "Groq (Fast)",
                    24,
                    74,
                    136,
                    28,
                );
                make_btn(
                    hwnd,
                    hinst,
                    f,
                    ID_PRESET_OPENROUTER,
                    "OpenRouter",
                    170,
                    74,
                    136,
                    28,
                );
                make_btn(hwnd, hinst, f, ID_PRESET_OPENAI, "OpenAI", 316, 74, 138, 28);

                make_label(
                    hwnd,
                    hinst,
                    f,
                    "AI Model Address (leave blank for instant commands only):",
                    24,
                    116,
                    430,
                );
                make_edit(hwnd, hinst, f, ID_ENDPOINT, 24, 138, 430, false);

                make_label(hwnd, hinst, f, "AI Model Name:", 24, 174, 430);
                make_edit(hwnd, hinst, f, ID_MODEL, 24, 196, 430, false);

                make_label(
                    hwnd,
                    hinst,
                    f,
                    "API Key (optional for cloud; not needed for Ollama/LM Studio):",
                    24,
                    232,
                    430,
                );
                make_edit(hwnd, hinst, f, ID_API_KEY, 24, 254, 430, true);

                make_label(
                    hwnd,
                    hinst,
                    f,
                    "Voice Server Address (optional, e.g. local Whisper):",
                    24,
                    290,
                    430,
                );
                make_edit(hwnd, hinst, f, ID_STT, 24, 312, 430, false);

                make_label(hwnd, hinst, f, "Shortcut Key (Talk / Wake):", 24, 348, 260);
                make_edit(hwnd, hinst, f, ID_HOTKEY, 24, 370, 220, false);

                for (id, text, y) in [
                    (ID_CONFIRM, "Ask me before risky actions (Recommended)", 412),
                    (ID_FAST, "Fast mode (skip slow thinking delay)", 438),
                    (ID_SPEAK, "Speak replies aloud (offline Windows voice)", 464),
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
                            24,
                            y,
                            410,
                            24,
                            hwnd,
                            HMENU(id as *mut _),
                            hinst,
                            None,
                        )
                    } {
                        unsafe {
                            let _ = SendMessageW(chk, WM_SETFONT, WPARAM(f as usize), LPARAM(1));
                        }
                    }
                }

                make_btn(hwnd, hinst, f, ID_SAVE, "Save Settings", 224, 502, 120, 32);
                make_btn(hwnd, hinst, f, ID_CANCEL, "Cancel", 354, 502, 100, 32);

                let cfg = Config::load().unwrap_or_default();
                set_text(
                    hwnd,
                    ID_ENDPOINT,
                    cfg.provider_endpoint.as_deref().unwrap_or(""),
                );
                set_text(hwnd, ID_MODEL, cfg.provider_model.as_deref().unwrap_or(""));
                set_text(
                    hwnd,
                    ID_API_KEY,
                    cfg.provider_api_key.as_deref().unwrap_or(""),
                );
                set_text(hwnd, ID_STT, cfg.stt_endpoint.as_deref().unwrap_or(""));
                set_text(hwnd, ID_HOTKEY, &cfg.hotkey);
                set_checked(hwnd, ID_CONFIRM, cfg.confirm_irreversible);
                set_checked(hwnd, ID_FAST, cfg.no_think);
                set_checked(hwnd, ID_SPEAK, cfg.speak_replies);
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                let bg = unsafe { CreateSolidBrush(COLORREF(0x00542B14)) };
                unsafe { FillRect(hdc, &rect, bg) };
                let _ = unsafe { DeleteObject(bg) };
                let _ = unsafe { EndPaint(hwnd, &ps) };
                LRESULT(0)
            }
            WM_CTLCOLORSTATIC => {
                let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
                unsafe {
                    SetTextColor(hdc, COLORREF(0x00FFFFFF));
                    SetBkColor(hdc, COLORREF(0x00542B14));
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
            WM_COMMAND => {
                match wparam.0 & 0xFFFF {
                    ID_PRESET_OLLAMA => {
                        set_text(
                            hwnd,
                            ID_ENDPOINT,
                            "http://127.0.0.1:11434/v1/chat/completions",
                        );
                        set_text(hwnd, ID_MODEL, "qwen2.5:7b");
                        set_text(hwnd, ID_API_KEY, "");
                    }
                    ID_PRESET_LMSTUDIO => {
                        set_text(
                            hwnd,
                            ID_ENDPOINT,
                            "http://127.0.0.1:1234/v1/chat/completions",
                        );
                        set_text(hwnd, ID_MODEL, "local-model");
                        set_text(hwnd, ID_API_KEY, "");
                    }
                    ID_PRESET_GEMINI => {
                        set_text(
                            hwnd,
                            ID_ENDPOINT,
                            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
                        );
                        set_text(hwnd, ID_MODEL, "gemini-3.5-flash-lite");
                    }
                    ID_PRESET_GROQ => {
                        set_text(
                            hwnd,
                            ID_ENDPOINT,
                            "https://api.groq.com/openai/v1/chat/completions",
                        );
                        set_text(hwnd, ID_MODEL, "llama-3.3-70b-versatile");
                    }
                    ID_PRESET_OPENROUTER => {
                        set_text(
                            hwnd,
                            ID_ENDPOINT,
                            "https://openrouter.ai/api/v1/chat/completions",
                        );
                        set_text(hwnd, ID_MODEL, "openai/gpt-4o-mini");
                    }
                    ID_PRESET_OPENAI => {
                        set_text(
                            hwnd,
                            ID_ENDPOINT,
                            "https://api.openai.com/v1/chat/completions",
                        );
                        set_text(hwnd, ID_MODEL, "gpt-4o-mini");
                    }
                    ID_SAVE => {
                        let mut cfg = Config::load().unwrap_or_default();
                        let ep = get_text(hwnd, ID_ENDPOINT);
                        let mdl = get_text(hwnd, ID_MODEL);
                        let key = get_text(hwnd, ID_API_KEY);
                        let stt = get_text(hwnd, ID_STT);
                        let hk = get_text(hwnd, ID_HOTKEY);
                        cfg.provider_endpoint = (!ep.is_empty()).then_some(ep);
                        cfg.provider_model = (!mdl.is_empty()).then_some(mdl);
                        cfg.provider_api_key = (!key.is_empty()).then_some(key);
                        cfg.stt_endpoint = (!stt.is_empty()).then_some(stt);
                        if !hk.is_empty() {
                            cfg.hotkey = hk;
                        }
                        cfg.confirm_irreversible = is_checked(hwnd, ID_CONFIRM);
                        cfg.no_think = is_checked(hwnd, ID_FAST);
                        cfg.speak_replies = is_checked(hwnd, ID_SPEAK);
                        let msg = match cfg.save() {
                            Ok(()) => "Settings saved! Your changes are active right away.",
                            Err(e) => {
                                let err_msg = to_wide(&format!("Could not save settings: {e}"));
                                let title = to_wide("GeoDUO Settings");
                                unsafe {
                                    MessageBoxW(
                                        hwnd,
                                        PCWSTR(err_msg.as_ptr()),
                                        PCWSTR(title.as_ptr()),
                                        MB_OK | MB_ICONINFORMATION | MB_TOPMOST,
                                    );
                                }
                                return LRESULT(0);
                            }
                        };
                        let wmsg = to_wide(msg);
                        let title = to_wide("GeoDUO Settings");
                        unsafe {
                            MessageBoxW(
                                hwnd,
                                PCWSTR(wmsg.as_ptr()),
                                PCWSTR(title.as_ptr()),
                                MB_OK | MB_ICONINFORMATION | MB_TOPMOST,
                            );
                            PostQuitMessage(0);
                        }
                    }
                    ID_CANCEL => unsafe { PostQuitMessage(0) },
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    let hinstance = unsafe { GetModuleHandleW(None)? };
    let _ = STATE.get_or_init(|| {
        let bg_brush: HBRUSH = unsafe { CreateSolidBrush(COLORREF(0x00542B14)) };
        let edit_brush: HBRUSH = unsafe { CreateSolidBrush(COLORREF(0x0024120A)) };
        Mutex::new(State {
            hinstance: hinstance.0 as isize,
            bg_brush: bg_brush.0 as isize,
            edit_brush: edit_brush.0 as isize,
        })
    });

    let cls = to_wide("GeoDUOSettingsClass");
    let title = to_wide("GeoDUO Settings");
    let icon = unsafe { LoadIconW(hinstance, PCWSTR(std::ptr::without_provenance::<u16>(1))) }.ok();
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        hIcon: icon.unwrap_or_default(),
        lpszClassName: PCWSTR(cls.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let w = 492;
    let h = 588;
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
    anyhow::bail!("native Settings window is implemented for Windows only")
}
