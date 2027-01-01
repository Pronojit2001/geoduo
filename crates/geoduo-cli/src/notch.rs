//! MacBook-Pro-style Dynamic Notch overlay docked flush at top-center (`geoduo notch`).
//!
//! Compact idle pill (156×30 px) with the animated Skydive-style dual-wing
//! GeoDUO emblem. Click to expand/collapse (420×66 px), right-click to open the
//! main GeoDUO app, or press Esc to close.

use anyhow::Result;

#[cfg(windows)]
pub fn show(hotkey: &str, provider: &str) -> Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        Arc, BeginPaint, CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush,
        DeleteObject, DrawTextW, EndPaint, FillRect, GetStockObject, InvalidateRect, NULL_BRUSH,
        PAINTSTRUCT, PS_SOLID, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
        GetSystemMetrics, HWND_TOPMOST, KillTimer, LWA_ALPHA, MSG, PostQuitMessage, RegisterClassW,
        SM_CXSCREEN, SW_SHOW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetTimer,
        SetWindowPos, ShowWindow, TranslateMessage, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN,
        WM_PAINT, WM_RBUTTONDOWN, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };
    use windows::core::PCWSTR;

    const IDLE_W: i32 = 156;
    const IDLE_H: i32 = 30;
    const EXP_W: i32 = 420;
    const EXP_H: i32 = 66;
    const TIMER_ANIM_ID: usize = 1;
    const VK_ESCAPE: usize = 0x1B;

    static EXPANDED: AtomicBool = AtomicBool::new(false);
    static FRAME: AtomicU32 = AtomicU32::new(0);
    static INFO: OnceLock<(String, String)> = OnceLock::new();
    let _ = INFO.set((hotkey.to_string(), provider.to_string()));
    EXPANDED.store(false, Ordering::Release);
    FRAME.store(0, Ordering::Release);

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn apply_shape(hwnd: HWND, w: i32, h: i32) {
        let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let x = ((screen_w - w) / 2).max(0);
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                0,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            // Extend top slightly above 0 so only bottom corners appear rounded (true notch shape).
            let rgn = CreateRoundRectRgn(0, -18, w + 1, h + 1, 22, 22);
            let _ = SetWindowRgn(hwnd, rgn, true);
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
                let mut rect = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                let exp = EXPANDED.load(Ordering::Acquire);

                // Deep sleek obsidian-navy notch background
                let bg = unsafe { CreateSolidBrush(COLORREF(0x0024120A)) };
                unsafe { FillRect(hdc, &rect, bg) };
                let _ = unsafe { DeleteObject(bg) };

                // Subtle sage bottom glow line when expanded
                if exp {
                    let bar = RECT {
                        left: 18,
                        top: rect.bottom - 3,
                        right: rect.right - 18,
                        bottom: rect.bottom,
                    };
                    let sb = unsafe { CreateSolidBrush(COLORREF(0x0061A77A)) };
                    unsafe { FillRect(hdc, &bar, sb) };
                    let _ = unsafe { DeleteObject(sb) };
                }

                // Animated Skydive-style dual-wing GeoDUO emblem
                let f = FRAME.load(Ordering::Acquire) as f32;
                let phase = f * 0.14;
                let (cx, cy, r) = if exp { (34, 32, 13) } else { (24, 15, 8) };
                let a1 = phase * 1.5;
                let a2 = a1 + std::f32::consts::PI;

                let sage_pen = unsafe { CreatePen(PS_SOLID, 2, COLORREF(0x0061A77A)) };
                let white_pen = unsafe { CreatePen(PS_SOLID, 2, COLORREF(0x00FFFFFF)) };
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

                let (hk, prov) = INFO
                    .get()
                    .map(|(a, b)| (a.as_str(), b.as_str()))
                    .unwrap_or(("alt+shift+space", "GeoDUO"));

                let font = unsafe {
                    CreateFontW(
                        if exp { 16 } else { 14 },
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
                let old_f = unsafe { SelectObject(hdc, font) };
                unsafe { SetBkMode(hdc, TRANSPARENT) };
                unsafe { SetTextColor(hdc, COLORREF(0x00FFFFFF)) };

                if exp {
                    let mut r1 = RECT {
                        left: 60,
                        top: 10,
                        right: rect.right - 14,
                        bottom: 34,
                    };
                    let mut t1: Vec<u16> = OsStr::new(&format!("GeoDUO  •  {prov}"))
                        .encode_wide()
                        .collect();
                    unsafe {
                        DrawTextW(
                            hdc,
                            &mut t1,
                            &mut r1,
                            windows::Win32::Graphics::Gdi::DT_LEFT
                                | windows::Win32::Graphics::Gdi::DT_SINGLELINE,
                        )
                    };
                    unsafe { SetTextColor(hdc, COLORREF(0x00D2B4A0)) };
                    let mut r2 = RECT {
                        left: 60,
                        top: 34,
                        right: rect.right - 14,
                        bottom: 56,
                    };
                    let mut t2: Vec<u16> =
                        OsStr::new(&format!("{hk}  •  Click to fold  •  Esc to close"))
                            .encode_wide()
                            .collect();
                    unsafe {
                        DrawTextW(
                            hdc,
                            &mut t2,
                            &mut r2,
                            windows::Win32::Graphics::Gdi::DT_LEFT
                                | windows::Win32::Graphics::Gdi::DT_SINGLELINE,
                        )
                    };
                } else {
                    let mut r = RECT {
                        left: 42,
                        top: 0,
                        right: rect.right - 10,
                        bottom: rect.bottom,
                    };
                    let mut t: Vec<u16> = OsStr::new("GeoDUO").encode_wide().collect();
                    unsafe {
                        DrawTextW(
                            hdc,
                            &mut t,
                            &mut r,
                            windows::Win32::Graphics::Gdi::DT_LEFT
                                | windows::Win32::Graphics::Gdi::DT_VCENTER
                                | windows::Win32::Graphics::Gdi::DT_SINGLELINE,
                        )
                    };
                }

                unsafe { SelectObject(hdc, old_f) };
                let _ = unsafe { DeleteObject(font) };
                let _ = unsafe { EndPaint(hwnd, &ps) };
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let next = !EXPANDED.load(Ordering::Acquire);
                EXPANDED.store(next, Ordering::Release);
                if next {
                    apply_shape(hwnd, EXP_W, EXP_H);
                } else {
                    apply_shape(hwnd, IDLE_W, IDLE_H);
                }
                let _ = unsafe { InvalidateRect(hwnd, None, true) };
                LRESULT(0)
            }
            WM_RBUTTONDOWN => {
                std::thread::spawn(|| {
                    let _ = crate::app::launch();
                });
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_ANIM_ID => {
                FRAME.fetch_add(1, Ordering::Release);
                let _ = unsafe { InvalidateRect(hwnd, None, false) };
                LRESULT(0)
            }
            WM_KEYDOWN if wparam.0 == VK_ESCAPE => {
                let _ = unsafe { KillTimer(hwnd, TIMER_ANIM_ID) };
                unsafe { PostQuitMessage(0) };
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

    let cls = to_wide("GeoDUONotchClass");
    let title = to_wide("GeoDUO Notch");
    let hinstance = unsafe { GetModuleHandleW(None)? };
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: PCWSTR(cls.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            PCWSTR(cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            ((screen_w - IDLE_W) / 2).max(0),
            0,
            IDLE_W,
            IDLE_H,
            None,
            None,
            hinstance,
            None,
        )?
    };
    apply_shape(hwnd, IDLE_W, IDLE_H);
    let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 245, LWA_ALPHA) };
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    let _ = unsafe { SetTimer(hwnd, TIMER_ANIM_ID, 33, None) };

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        let _ = unsafe { TranslateMessage(&msg) };
        unsafe { DispatchMessageW(&msg) };
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn show(_hotkey: &str, _provider: &str) -> Result<()> {
    anyhow::bail!("Dynamic Notch overlay is implemented for Windows only")
}
