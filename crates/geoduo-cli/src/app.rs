//! Native Windows desktop app (`geoduo app`, or launching `geoduo.exe` with no args).
//!
//! Pure Win32 UI styled in GeoDUO/Geodemia navy (`#142B54`) + sage green (`#7AA761`)
//! with:
//! - Default **Drive** mode (real live desktop control, protected by `SafetyGate`)
//! - Non-blocking background execution (UI never freezes during Gemini/Ollama turns)
//! - **Enter** key submits commands immediately
//! - Built-in **Talk** button for live microphone voice control

use anyhow::Result;

#[cfg(windows)]
pub fn launch() -> Result<()> {
    let _ = crate::welcome::maybe_show();
    use geoduo_agent::{AgentLoop, ExecutionMode};
    use geoduo_core::Config;
    use geoduo_os::OsBackend;
    use geoduo_providers::active_provider;
    use geoduo_safety::{Confirmation, SafetyGate};
    use geoduo_voice::{AsrConfig, GeminiAsr, StreamingAsr, WhisperAsr, WinMic};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        Arc as GdiArc, BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject,
        DrawTextW, EndPaint, FillRect, GetStockObject, HBRUSH, InvalidateRect, NULL_BRUSH,
        PAINTSTRUCT, PS_SOLID, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DispatchMessageW, ES_AUTOHSCROLL,
        ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, GetClientRect, GetDlgItem, GetMessageW,
        GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, HMENU, KillTimer, LoadIconW, MSG,
        PostMessageW, PostQuitMessage, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW,
        SendMessageW, SetTimer, SetWindowTextW, ShowWindow, TranslateMessage, WINDOW_STYLE, WM_APP,
        WM_COMMAND, WM_CREATE, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY, WM_KEYDOWN,
        WM_PAINT, WM_TIMER, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX,
        WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
    };
    use windows::core::PCWSTR;

    const ID_INPUT: usize = 2001;
    const ID_RUN: usize = 2002;
    const ID_MODE_BTN: usize = 2003;
    const ID_OBSERVE: usize = 2004;
    const ID_UNDO: usize = 2005;
    const ID_DOCTOR: usize = 2006;
    const ID_NOTCH: usize = 2007;
    const ID_SETTINGS: usize = 2008;
    const ID_LOG: usize = 2009;
    const ID_QUICK_CALC: usize = 2010;
    const ID_QUICK_SCROLL: usize = 2011;
    const ID_QUICK_TAB: usize = 2012;
    const ID_VOICE: usize = 2013;
    const TIMER_ANIM_ID: usize = 1;
    const WM_LOG_UPDATE: u32 = WM_APP + 1;
    const WM_VOICE_DONE: u32 = WM_APP + 2;
    const VK_RETURN: usize = 0x0D;

    struct AppState {
        frame: u32,
        log: String,
        navy_brush: isize,
        dark_brush: isize,
        hinstance: isize,
        /// 0 = Preview (DryRun), 1 = Guide (Coach + Voice), 2 = Drive (Live, default!)
        mode_idx: u8,
        voice_active: AtomicBool,
        busy: AtomicBool,
    }

    static STATE: OnceLock<Mutex<AppState>> = OnceLock::new();
    static VOICE_STOP: AtomicBool = AtomicBool::new(false);

    struct GuiConfirm;
    impl Confirmation for GuiConfirm {
        fn confirm(&self, action: &geoduo_core::Action, risk: geoduo_safety::Risk) -> bool {
            crate::tray::confirm_dialog(
                "GeoDUO Safety Gate",
                &format!(
                    "Risk level: {risk:?}\nAction: {}\n\nAllow this action?",
                    action.caption()
                ),
            )
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn get_control_text(hwnd: HWND, id: usize) -> String {
        let Ok(ctrl) = (unsafe { GetDlgItem(hwnd, id as i32) }) else {
            return String::new();
        };
        let len = unsafe { GetWindowTextLengthW(ctrl) } as usize;
        if len == 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len + 1];
        let copied = unsafe { GetWindowTextW(ctrl, &mut buf) } as usize;
        String::from_utf16_lossy(&buf[..copied])
    }

    fn append_log(hwnd: HWND, line: &str) {
        if let Some(lock) = STATE.get()
            && let Ok(mut st) = lock.lock()
        {
            if !st.log.is_empty() {
                st.log.push_str("\r\n");
            }
            st.log.push_str(line);
            if st.log.len() > 16_000 {
                let cut = st.log.len() - 12_000;
                st.log = st.log.split_off(cut);
            }
            if let Ok(edit) = unsafe { GetDlgItem(hwnd, ID_LOG as i32) } {
                let wide = to_wide(&st.log);
                let _ = unsafe { SetWindowTextW(edit, PCWSTR(wide.as_ptr())) };
            }
        }
    }

    fn post_log(hwnd_raw: isize, line: impl Into<String>) {
        if let Some(lock) = STATE.get()
            && let Ok(mut st) = lock.lock()
        {
            let line = line.into();
            if !st.log.is_empty() {
                st.log.push_str("\r\n");
            }
            st.log.push_str(&line);
            if st.log.len() > 16_000 {
                let cut = st.log.len() - 12_000;
                st.log = st.log.split_off(cut);
            }
        }
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_raw as *mut _),
                WM_LOG_UPDATE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    fn current_mode() -> (ExecutionMode, &'static str) {
        let idx = STATE
            .get()
            .and_then(|m| m.lock().ok())
            .map(|s| s.mode_idx)
            .unwrap_or(2);
        match idx {
            0 => (ExecutionMode::DryRun, "preview"),
            1 => (ExecutionMode::Guide, "guide"),
            _ => (ExecutionMode::Live, "drive"),
        }
    }

    fn mode_button_label(idx: u8) -> &'static str {
        match idx {
            0 => "Mode: Preview (Safe)",
            1 => "Mode: Guide (Speaks)",
            _ => "Mode: Drive (Live)",
        }
    }

    fn run_command_async(hwnd: HWND, request: String) {
        let request = request.trim().to_string();
        if request.is_empty() {
            append_log(
                hwnd,
                "[!] Type a command first (e.g. 'open calculator' or 'scroll down').",
            );
            return;
        }
        if let Some(lock) = STATE.get()
            && let Ok(st) = lock.lock()
            && st.busy.swap(true, Ordering::AcqRel)
        {
            append_log(hwnd, "[!] Already running a command — please wait...");
            return;
        }
        let hwnd_raw = hwnd.0 as isize;
        let (mode, mode_label) = current_mode();
        append_log(hwnd, &format!("> [{mode_label}] {request}"));

        std::thread::spawn(move || {
            let cfg = match Config::load() {
                Ok(c) => c,
                Err(e) => {
                    post_log(hwnd_raw, format!("  [error] config: {e}"));
                    if let Some(lock) = STATE.get()
                        && let Ok(st) = lock.lock()
                    {
                        st.busy.store(false, Ordering::Release);
                    }
                    return;
                }
            };
            let speak = cfg.speak_replies;
            let gate = SafetyGate::new(cfg.clone(), Box::new(GuiConfirm));
            let mut agent = match AgentLoop::new(cfg, gate, mode) {
                Ok(a) => {
                    if speak {
                        a.with_tts(Arc::new(geoduo_voice::WinSapiTts::new()))
                    } else {
                        a
                    }
                }
                Err(e) => {
                    post_log(hwnd_raw, format!("  [error] agent: {e}"));
                    if let Some(lock) = STATE.get()
                        && let Ok(st) = lock.lock()
                    {
                        st.busy.store(false, Ordering::Release);
                    }
                    return;
                }
            };

            let mut step = 0usize;
            let mut first_caption: Option<String> = None;
            match agent.run_streaming(&request, mode, |a| {
                step += 1;
                if first_caption.is_none() {
                    first_caption = Some(a.to_string());
                }
                post_log(hwnd_raw, format!("  {step}. {a}"));
            }) {
                Ok(out) => {
                    if step == 0 {
                        post_log(hwnd_raw, format!("  (no actions) [{}]", out.source));
                    } else if mode == ExecutionMode::Guide
                        && speak
                        && let Some(first) = first_caption
                    {
                        let tts = geoduo_voice::WinSapiTts::new();
                        let _ = geoduo_voice::TextToSpeech::speak(
                            &tts,
                            &format!("Next step: {first}"),
                            true,
                        );
                    }
                    post_log(
                        hwnd_raw,
                        format!("  done ({}) via {}", out.record.outcome, out.source),
                    );
                }
                Err(e) => post_log(hwnd_raw, format!("  [error] {e}")),
            }

            if let Some(lock) = STATE.get()
                && let Ok(st) = lock.lock()
            {
                st.busy.store(false, Ordering::Release);
            }
        });
    }

    fn toggle_voice(hwnd: HWND) {
        let already = STATE
            .get()
            .and_then(|m| m.lock().ok())
            .is_some_and(|s| s.voice_active.load(Ordering::Acquire));
        if already {
            VOICE_STOP.store(true, Ordering::Release);
            append_log(hwnd, "[voice] stopping microphone...");
            return;
        }
        let cfg = Config::load().unwrap_or_default();
        let stt_endpoint = cfg.stt_endpoint.clone().filter(|s| !s.trim().is_empty());
        let api_key = std::env::var("GEODUO_STT_API_KEY")
            .ok()
            .or_else(|| std::env::var("GEODUO_API_KEY").ok())
            .or_else(|| std::env::var("OPENAI_API_KEY").ok())
            .or_else(|| {
                cfg.provider_api_key
                    .clone()
                    .filter(|s| !s.trim().is_empty())
            });
        let is_gemini = cfg
            .provider_endpoint
            .as_deref()
            .is_some_and(|e| e.contains("googleapis"));

        let mut asr: Box<dyn StreamingAsr> = if let Some(endpoint) = stt_endpoint {
            let model = cfg.stt_model.clone().unwrap_or_else(|| "whisper-1".into());
            let asr_cfg = AsrConfig::new(endpoint, model, api_key);
            Box::new(WhisperAsr::new(WinMic::new(), asr_cfg))
        } else if is_gemini && let Some(key) = api_key {
            let model = cfg
                .provider_model
                .clone()
                .unwrap_or_else(|| "gemini-3.5-flash-lite".into());
            Box::new(GeminiAsr::new(WinMic::new(), key, model))
        } else {
            append_log(
                hwnd,
                "[voice] Add a Gemini API key in Settings (or set a Whisper Voice Server) to enable live voice.",
            );
            return;
        };

        VOICE_STOP.store(false, Ordering::Release);
        if let Some(lock) = STATE.get()
            && let Ok(st) = lock.lock()
        {
            st.voice_active.store(true, Ordering::Release);
        }
        if let Ok(btn) = unsafe { GetDlgItem(hwnd, ID_VOICE as i32) } {
            let _ = unsafe { SetWindowTextW(btn, PCWSTR(to_wide("Stop Voice").as_ptr())) };
        }
        let hwnd_raw = hwnd.0 as isize;
        append_log(
            hwnd,
            if is_gemini && cfg.stt_endpoint.is_none() {
                "[voice] Listening via Gemini Voice... speak any command (click Stop Voice to stop)."
            } else {
                "[voice] Listening on microphone... speak any command (click Stop Voice to stop)."
            },
        );

        std::thread::spawn(move || {
            if let Err(e) = asr.start() {
                post_log(hwnd_raw, format!("[voice error] could not start mic: {e}"));
            } else {
                while !VOICE_STOP.load(Ordering::Acquire) {
                    match asr.poll_final() {
                        Ok(Some(transcript)) => {
                            let t = transcript.trim().to_string();
                            if !t.is_empty() {
                                post_log(hwnd_raw, format!("[heard] {t}"));
                                let (mode, _) = current_mode();
                                let speak = cfg.speak_replies;
                                let gate = SafetyGate::new(cfg.clone(), Box::new(GuiConfirm));
                                if let Ok(agent) = AgentLoop::new(cfg.clone(), gate, mode) {
                                    let mut agent = if speak {
                                        agent.with_tts(Arc::new(geoduo_voice::WinSapiTts::new()))
                                    } else {
                                        agent
                                    };
                                    match agent.run_streaming(&t, mode, |a| {
                                        post_log(hwnd_raw, format!("  -> {a}"));
                                    }) {
                                        Ok(out) => post_log(
                                            hwnd_raw,
                                            format!(
                                                "  done ({}) via {}",
                                                out.record.outcome, out.source
                                            ),
                                        ),
                                        Err(e) => post_log(hwnd_raw, format!("  [error] {e}")),
                                    }
                                }
                            }
                        }
                        Ok(None) => {}
                        Err(e) => post_log(hwnd_raw, format!("[voice error] {e}")),
                    }
                    std::thread::sleep(std::time::Duration::from_millis(60));
                }
                let _ = asr.stop();
            }
            if let Some(lock) = STATE.get()
                && let Ok(st) = lock.lock()
            {
                st.voice_active.store(false, Ordering::Release);
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut _),
                    WM_VOICE_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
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
                let f = font.0 as usize;

                let edit_cls = to_wide("EDIT");
                let btn_cls = to_wide("BUTTON");

                // Command input box
                if let Ok(input) = unsafe {
                    CreateWindowExW(
                        Default::default(),
                        PCWSTR(edit_cls.as_ptr()),
                        PCWSTR(to_wide("open calculator").as_ptr()),
                        WS_CHILD
                            | WS_VISIBLE
                            | WS_BORDER
                            | WS_TABSTOP
                            | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                        24,
                        92,
                        378,
                        32,
                        hwnd,
                        HMENU(ID_INPUT as *mut _),
                        hinst,
                        None,
                    )
                } {
                    unsafe {
                        let _ = SendMessageW(
                            input,
                            windows::Win32::UI::WindowsAndMessaging::WM_SETFONT,
                            WPARAM(f),
                            LPARAM(1),
                        );
                    }
                }

                // Run + Voice buttons
                for (id, label, x, w) in [(ID_RUN, "Run", 412, 86), (ID_VOICE, "Talk", 506, 90)] {
                    if let Ok(btn) = unsafe {
                        CreateWindowExW(
                            Default::default(),
                            PCWSTR(btn_cls.as_ptr()),
                            PCWSTR(to_wide(label).as_ptr()),
                            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                            x,
                            92,
                            w,
                            32,
                            hwnd,
                            HMENU(id as *mut _),
                            hinst,
                            None,
                        )
                    } {
                        unsafe {
                            let _ = SendMessageW(
                                btn,
                                windows::Win32::UI::WindowsAndMessaging::WM_SETFONT,
                                WPARAM(f),
                                LPARAM(1),
                            );
                        }
                    }
                }

                // Mode toggle (defaults to Drive/Live!) + quick-try chips
                if let Ok(mbtn) = unsafe {
                    CreateWindowExW(
                        Default::default(),
                        PCWSTR(btn_cls.as_ptr()),
                        PCWSTR(to_wide(mode_button_label(2)).as_ptr()),
                        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                        24,
                        132,
                        276,
                        26,
                        hwnd,
                        HMENU(ID_MODE_BTN as *mut _),
                        hinst,
                        None,
                    )
                } {
                    unsafe {
                        let _ = SendMessageW(
                            mbtn,
                            windows::Win32::UI::WindowsAndMessaging::WM_SETFONT,
                            WPARAM(f),
                            LPARAM(1),
                        );
                    }
                }
                for (id, label, x) in [
                    (ID_QUICK_CALC, "Try: Calc", 316),
                    (ID_QUICK_SCROLL, "Try: Scroll", 412),
                    (ID_QUICK_TAB, "Try: Tab", 508),
                ] {
                    if let Ok(btn) = unsafe {
                        CreateWindowExW(
                            Default::default(),
                            PCWSTR(btn_cls.as_ptr()),
                            PCWSTR(to_wide(label).as_ptr()),
                            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                            x,
                            132,
                            88,
                            26,
                            hwnd,
                            HMENU(id as *mut _),
                            hinst,
                            None,
                        )
                    } {
                        unsafe {
                            let _ = SendMessageW(
                                btn,
                                windows::Win32::UI::WindowsAndMessaging::WM_SETFONT,
                                WPARAM(f),
                                LPARAM(1),
                            );
                        }
                    }
                }

                // Quick action toolbar
                let buttons = [
                    (ID_OBSERVE, "Check Screen", 24),
                    (ID_UNDO, "Undo", 136),
                    (ID_DOCTOR, "Health Check", 248),
                    (ID_NOTCH, "Notch", 360),
                    (ID_SETTINGS, "Settings", 484),
                ];
                for (id, label, x) in buttons {
                    let w = if id == ID_NOTCH { 112 } else { 104 };
                    if let Ok(btn) = unsafe {
                        CreateWindowExW(
                            Default::default(),
                            PCWSTR(btn_cls.as_ptr()),
                            PCWSTR(to_wide(label).as_ptr()),
                            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
                            x,
                            168,
                            w,
                            30,
                            hwnd,
                            HMENU(id as *mut _),
                            hinst,
                            None,
                        )
                    } {
                        unsafe {
                            let _ = SendMessageW(
                                btn,
                                windows::Win32::UI::WindowsAndMessaging::WM_SETFONT,
                                WPARAM(f),
                                LPARAM(1),
                            );
                        }
                    }
                }

                // Scrollable live output log
                if let Ok(log) = unsafe {
                    CreateWindowExW(
                        Default::default(),
                        PCWSTR(edit_cls.as_ptr()),
                        PCWSTR(to_wide("").as_ptr()),
                        WS_CHILD
                            | WS_VISIBLE
                            | WS_BORDER
                            | WS_VSCROLL
                            | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32),
                        24,
                        210,
                        572,
                        214,
                        hwnd,
                        HMENU(ID_LOG as *mut _),
                        hinst,
                        None,
                    )
                } {
                    let mono = unsafe {
                        CreateFontW(
                            14,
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
                            PCWSTR(to_wide("Consolas").as_ptr()),
                        )
                    };
                    unsafe {
                        let _ = SendMessageW(
                            log,
                            windows::Win32::UI::WindowsAndMessaging::WM_SETFONT,
                            WPARAM(mono.0 as usize),
                            LPARAM(1),
                        );
                    }
                }

                let _ = unsafe { SetTimer(hwnd, TIMER_ANIM_ID, 40, None) };
                LRESULT(0)
            }
            WM_LOG_UPDATE => {
                if let Some(lock) = STATE.get()
                    && let Ok(st) = lock.lock()
                    && let Ok(edit) = unsafe { GetDlgItem(hwnd, ID_LOG as i32) }
                {
                    let wide = to_wide(&st.log);
                    let _ = unsafe { SetWindowTextW(edit, PCWSTR(wide.as_ptr())) };
                }
                LRESULT(0)
            }
            WM_VOICE_DONE => {
                if let Ok(btn) = unsafe { GetDlgItem(hwnd, ID_VOICE as i32) } {
                    let _ = unsafe { SetWindowTextW(btn, PCWSTR(to_wide("Talk").as_ptr())) };
                }
                append_log(hwnd, "[voice] stopped");
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };

                let bg = unsafe { CreateSolidBrush(COLORREF(0x00341A0C)) };
                unsafe { FillRect(hdc, &rect, bg) };
                let _ = unsafe { DeleteObject(bg) };

                let header = RECT {
                    left: 0,
                    top: 0,
                    right: rect.right,
                    bottom: 76,
                };
                let hbrush = unsafe { CreateSolidBrush(COLORREF(0x00542B14)) };
                unsafe { FillRect(hdc, &header, hbrush) };
                let _ = unsafe { DeleteObject(hbrush) };

                let stripe = RECT {
                    left: 0,
                    top: 74,
                    right: rect.right,
                    bottom: 77,
                };
                let sbrush = unsafe { CreateSolidBrush(COLORREF(0x0061A77A)) };
                unsafe { FillRect(hdc, &stripe, sbrush) };
                let _ = unsafe { DeleteObject(sbrush) };

                // Animated Skydive-style moving rotating dual-wing emblem
                let f = STATE
                    .get()
                    .and_then(|m| m.lock().ok())
                    .map(|s| s.frame)
                    .unwrap_or(0) as f32;
                let phase = f * 0.12;
                let cx = 42 + (phase.sin() * 5.0) as i32;
                let cy = 37 + (phase.cos() * 3.0) as i32;
                let r = 18;
                let a1 = phase * 1.4;
                let a2 = a1 + std::f32::consts::PI;

                let sage_pen = unsafe { CreatePen(PS_SOLID, 4, COLORREF(0x0061A77A)) };
                let white_pen = unsafe { CreatePen(PS_SOLID, 4, COLORREF(0x00FFFFFF)) };
                let old_brush = unsafe { SelectObject(hdc, GetStockObject(NULL_BRUSH)) };
                let old_pen = unsafe { SelectObject(hdc, sage_pen) };
                let _ = unsafe {
                    GdiArc(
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
                    GdiArc(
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

                // Active provider badge
                let cfg_now = Config::load().unwrap_or_default();
                let badge_text = match (&cfg_now.provider_model, &cfg_now.provider_endpoint) {
                    (Some(m), Some(ep)) if ep.contains("googleapis") => format!("Gemini  •  {m}"),
                    (Some(m), Some(ep)) if ep.contains("11434") => format!("Ollama  •  {m}"),
                    (Some(m), Some(ep)) if ep.contains("groq") => format!("Groq  •  {m}"),
                    (Some(m), Some(_)) => m.clone(),
                    _ => "Instant Mode".into(),
                };
                let pill_rect = RECT {
                    left: rect.right - 224,
                    top: 22,
                    right: rect.right - 20,
                    bottom: 52,
                };
                let pill_bg = unsafe { CreateSolidBrush(COLORREF(0x003D6E2E)) };
                unsafe { FillRect(hdc, &pill_rect, pill_bg) };
                let _ = unsafe { DeleteObject(pill_bg) };
                let pill_font = unsafe {
                    CreateFontW(
                        14,
                        0,
                        0,
                        0,
                        600,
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
                let old_pf = unsafe { SelectObject(hdc, pill_font) };
                unsafe { SetBkMode(hdc, TRANSPARENT) };
                unsafe { SetTextColor(hdc, COLORREF(0x00FFFFFF)) };
                let mut pr = pill_rect;
                let mut badge_w: Vec<u16> = OsStr::new(&badge_text).encode_wide().collect();
                unsafe {
                    DrawTextW(
                        hdc,
                        &mut badge_w,
                        &mut pr,
                        windows::Win32::Graphics::Gdi::DT_CENTER
                            | windows::Win32::Graphics::Gdi::DT_VCENTER
                            | windows::Win32::Graphics::Gdi::DT_SINGLELINE,
                    )
                };
                unsafe { SelectObject(hdc, old_pf) };
                let _ = unsafe { DeleteObject(pill_font) };

                // Header title
                let font_big = unsafe {
                    CreateFontW(
                        24,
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
                let old_font = unsafe { SelectObject(hdc, font_big) };
                unsafe { SetBkMode(hdc, TRANSPARENT) };
                unsafe { SetTextColor(hdc, COLORREF(0x00FFFFFF)) };
                let mut r_title = RECT {
                    left: 80,
                    top: 14,
                    right: 390,
                    bottom: 44,
                };
                let mut t_wide: Vec<u16> = OsStr::new("GeoDUO").encode_wide().collect();
                unsafe {
                    DrawTextW(
                        hdc,
                        &mut t_wide,
                        &mut r_title,
                        windows::Win32::Graphics::Gdi::DT_LEFT
                            | windows::Win32::Graphics::Gdi::DT_SINGLELINE
                            | windows::Win32::Graphics::Gdi::DT_NOPREFIX,
                    )
                };
                unsafe { SetTextColor(hdc, COLORREF(0x0061A77A)) };
                let mut r_brand = RECT {
                    left: 174,
                    top: 14,
                    right: 390,
                    bottom: 44,
                };
                let mut b_wide: Vec<u16> = OsStr::new("by Geodemia").encode_wide().collect();
                unsafe {
                    DrawTextW(
                        hdc,
                        &mut b_wide,
                        &mut r_brand,
                        windows::Win32::Graphics::Gdi::DT_LEFT
                            | windows::Win32::Graphics::Gdi::DT_SINGLELINE
                            | windows::Win32::Graphics::Gdi::DT_NOPREFIX,
                    )
                };
                unsafe { SelectObject(hdc, old_font) };
                let _ = unsafe { DeleteObject(font_big) };

                let font_sub = unsafe {
                    CreateFontW(
                        14,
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
                let old_sub = unsafe { SelectObject(hdc, font_sub) };
                unsafe { SetTextColor(hdc, COLORREF(0x00D2B4A0)) };
                let mut r_sub = RECT {
                    left: 80,
                    top: 46,
                    right: 390,
                    bottom: 68,
                };
                let mut s_wide: Vec<u16> =
                    OsStr::new("Voice & screen desktop agent  •  Esc×2 stops")
                        .encode_wide()
                        .collect();
                unsafe {
                    DrawTextW(
                        hdc,
                        &mut s_wide,
                        &mut r_sub,
                        windows::Win32::Graphics::Gdi::DT_LEFT
                            | windows::Win32::Graphics::Gdi::DT_SINGLELINE
                            | windows::Win32::Graphics::Gdi::DT_NOPREFIX,
                    )
                };
                unsafe { SelectObject(hdc, old_sub) };
                let _ = unsafe { DeleteObject(font_sub) };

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
                        .map(|s| s.navy_brush)
                        .unwrap_or(0),
                )
            }
            WM_CTLCOLOREDIT => {
                let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
                unsafe {
                    SetTextColor(hdc, COLORREF(0x00F8FAFC));
                    SetBkColor(hdc, COLORREF(0x0024120A));
                }
                LRESULT(
                    STATE
                        .get()
                        .and_then(|m| m.lock().ok())
                        .map(|s| s.dark_brush)
                        .unwrap_or(0),
                )
            }
            WM_TIMER if wparam.0 == TIMER_ANIM_ID => {
                if let Some(lock) = STATE.get()
                    && let Ok(mut st) = lock.lock()
                {
                    st.frame = st.frame.wrapping_add(1);
                }
                let header = RECT {
                    left: 0,
                    top: 0,
                    right: 78,
                    bottom: 74,
                };
                let _ = unsafe { InvalidateRect(hwnd, Some(&header), false) };
                LRESULT(0)
            }
            WM_COMMAND => {
                match wparam.0 & 0xFFFF {
                    ID_MODE_BTN => {
                        let next_idx = if let Some(lock) = STATE.get()
                            && let Ok(mut st) = lock.lock()
                        {
                            st.mode_idx = (st.mode_idx + 1) % 3;
                            st.mode_idx
                        } else {
                            2
                        };
                        if let Ok(btn) = unsafe { GetDlgItem(hwnd, ID_MODE_BTN as i32) } {
                            let label = to_wide(mode_button_label(next_idx));
                            let _ = unsafe { SetWindowTextW(btn, PCWSTR(label.as_ptr())) };
                        }
                        append_log(hwnd, &format!("[mode] {}", mode_button_label(next_idx)));
                    }
                    ID_RUN => {
                        let req = get_control_text(hwnd, ID_INPUT);
                        run_command_async(hwnd, req);
                    }
                    ID_VOICE => toggle_voice(hwnd),
                    ID_QUICK_CALC => run_command_async(hwnd, "open calculator".into()),
                    ID_QUICK_SCROLL => run_command_async(hwnd, "scroll down".into()),
                    ID_QUICK_TAB => run_command_async(hwnd, "next tab".into()),
                    ID_OBSERVE => {
                        let cfg = Config::load().unwrap_or_default();
                        let os = Arc::new(OsBackend::new());
                        match geoduo_agent::observe_once(&os, &cfg) {
                            Ok(obs) => append_log(hwnd, &format!("[observe]\r\n{obs}")),
                            Err(e) => append_log(hwnd, &format!("[observe error] {e}")),
                        }
                    }
                    ID_UNDO => {
                        let cfg = Config::load().unwrap_or_default();
                        let (mode, _) = current_mode();
                        let gate = SafetyGate::new(cfg.clone(), Box::new(GuiConfirm));
                        match AgentLoop::new(cfg, gate, mode).and_then(|mut a| a.undo_last(mode)) {
                            Ok(Some(cap)) => append_log(hwnd, &format!("[undo] {cap}")),
                            Ok(None) => append_log(hwnd, "[undo] nothing reversible to undo"),
                            Err(e) => append_log(hwnd, &format!("[undo error] {e}")),
                        }
                    }
                    ID_DOCTOR => {
                        let cfg = Config::load().unwrap_or_default();
                        let prov = active_provider(&cfg)
                            .map(|p| p.info().name)
                            .unwrap_or_else(|_| "demo".into());
                        let mut found = Vec::new();
                        for (name, port) in [
                            ("Ollama", 11434u16),
                            ("LM Studio", 1234u16),
                            ("Whisper", 8080u16),
                        ] {
                            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
                            if std::net::TcpStream::connect_timeout(
                                &addr,
                                std::time::Duration::from_millis(120),
                            )
                            .is_ok()
                            {
                                found.push(format!("{name}:{port}"));
                            }
                        }
                        append_log(
                            hwnd,
                            &format!(
                                "[health] provider={prov} hotkey={} local_servers={}",
                                cfg.hotkey,
                                if found.is_empty() {
                                    "none".into()
                                } else {
                                    found.join(",")
                                }
                            ),
                        );
                    }
                    ID_NOTCH => {
                        let cfg = Config::load().unwrap_or_default();
                        let prov = active_provider(&cfg)
                            .map(|p| p.info().name)
                            .unwrap_or_else(|_| "demo".into());
                        std::thread::spawn(move || {
                            let _ = crate::notch::show(&cfg.hotkey, &prov);
                        });
                        append_log(
                            hwnd,
                            "[notch] Dynamic Notch opened at top-center (click to expand, Esc to close)",
                        );
                    }
                    ID_SETTINGS => {
                        let hwnd_raw = hwnd.0 as isize;
                        std::thread::spawn(move || {
                            let _ = crate::settings::show();
                            let _ = unsafe { InvalidateRect(HWND(hwnd_raw as *mut _), None, true) };
                        });
                        append_log(hwnd, "[settings] opened Settings window");
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                VOICE_STOP.store(true, Ordering::Release);
                let _ = unsafe { KillTimer(hwnd, TIMER_ANIM_ID) };
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    let hinstance = unsafe { GetModuleHandleW(None)? };
    let _ = STATE.get_or_init(|| {
        let navy_brush: HBRUSH = unsafe { CreateSolidBrush(COLORREF(0x00341A0C)) };
        let dark_brush: HBRUSH = unsafe { CreateSolidBrush(COLORREF(0x0024120A)) };
        Mutex::new(AppState {
            frame: 0,
            log: String::new(),
            navy_brush: navy_brush.0 as isize,
            dark_brush: dark_brush.0 as isize,
            hinstance: hinstance.0 as isize,
            mode_idx: 2, // Drive (Live) by default!
            voice_active: AtomicBool::new(false),
            busy: AtomicBool::new(false),
        })
    });

    let class_name = to_wide("GeoDUODesktopAppClass");
    let title = to_wide("GeoDUO by Geodemia");
    let icon = unsafe { LoadIconW(hinstance, PCWSTR(std::ptr::without_provenance::<u16>(1))) }.ok();

    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        hIcon: icon.unwrap_or_default(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let win_w = 636;
    let win_h = 480;
    let sx = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let sy = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            ((sx - win_w) / 2).max(0),
            ((sy - win_h) / 2).max(0),
            win_w,
            win_h,
            None,
            None,
            hinstance,
            None,
        )?
    };
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    append_log(
        hwnd,
        "GeoDUO v0.7.0 ready in Drive (Live) mode!\r\nType a command and press Enter (or click Run), click Talk to speak, or try Calc / Scroll / Tab.\r\nRisky actions always ask before running. Press Esc×2 anytime to stop.",
    );

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        // Intercept Enter inside the command input box so users don't have to click Run.
        if msg.message == WM_KEYDOWN
            && msg.wParam.0 == VK_RETURN
            && let Ok(input) = unsafe { GetDlgItem(hwnd, ID_INPUT as i32) }
            && msg.hwnd == input
        {
            let req = get_control_text(hwnd, ID_INPUT);
            run_command_async(hwnd, req);
            continue;
        }
        let _ = unsafe { TranslateMessage(&msg) };
        unsafe { DispatchMessageW(&msg) };
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn launch() -> Result<()> {
    anyhow::bail!("native Windows desktop app is implemented for Windows only")
}
