//! Native Win32 floating HUD pill (`geoduo hud`) with Skydive-inspired moving icon.
//!
//! Styled in the GeoDUO/Geodemia palette: deep navy (`#142B54`) with sage green
//! (`#7AA761`) accent border and an animated dual-wing circle gliding gently
//! while active. Always on top, no taskbar button; click or press Esc to close.

use anyhow::Result;

#[cfg(windows)]
pub fn show(hotkey: &str, provider: &str, seconds: u64) -> Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        Arc, BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW,
        EndPaint, FillRect, FrameRect, GetStockObject, InvalidateRect, NULL_BRUSH, PAINTSTRUCT,
        PS_SOLID, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
        GetSystemMetrics, KillTimer, LWA_ALPHA, MSG, PostQuitMessage, RegisterClassW, SM_CXSCREEN,
        SW_SHOW, SetLayeredWindowAttributes, SetTimer, ShowWindow, TranslateMessage, WM_DESTROY,
        WM_KEYDOWN, WM_LBUTTONDOWN, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };
    use windows::core::PCWSTR;

    static HUD_TEXT: OnceLock<String> = OnceLock::new();
    let _ = HUD_TEXT.set(format!("GeoDUO  •  {provider}  •  {hotkey}  •  Esc×2 stop"));
    static FRAME: AtomicU32 = AtomicU32::new(0);
    FRAME.store(0, Ordering::Release);

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    const TIMER_ANIM_ID: usize = 1;
    const TIMER_CLOSE_ID: usize = 2;
    const VK_ESCAPE: usize = 0x1B;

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

                // Deep navy #142B54 (COLORREF is 0x00BBGGRR)
                let bg = unsafe { CreateSolidBrush(COLORREF(0x00542B14)) };
                unsafe { FillRect(hdc, &rect, bg) };
                let _ = unsafe { DeleteObject(bg) };

                // Sage green #7AA761 border
                let border_brush = unsafe { CreateSolidBrush(COLORREF(0x0061A77A)) };
                unsafe { FrameRect(hdc, &rect, border_brush) };
                let _ = unsafe { DeleteObject(border_brush) };

                // Smooth Skydive-style gliding accent trail along the bottom edge
                let f = FRAME.load(Ordering::Acquire) as f32;
                let phase = f * 0.14;
                let track_w = (rect.right - 2).max(1) as f32;
                let glider_x = ((phase.sin() * 0.5 + 0.5) * (track_w - 64.0)) as i32 + 1;
                let trail = RECT {
                    left: glider_x,
                    top: rect.bottom - 4,
                    right: (glider_x + 64).min(rect.right - 1),
                    bottom: rect.bottom - 1,
                };
                let trail_brush = unsafe { CreateSolidBrush(COLORREF(0x0061A77A)) };
                unsafe { FillRect(hdc, &trail, trail_brush) };
                let _ = unsafe { DeleteObject(trail_brush) };

                // Animated dual-wing spinning GeoDUO emblem on the left
                let cx = 28;
                let cy = rect.bottom / 2;
                let bob_y = (phase.cos() * 2.5) as i32;
                let r = 11;
                let angle1 = phase * 1.4;
                let angle2 = angle1 + std::f32::consts::PI;

                let sage_pen = unsafe { CreatePen(PS_SOLID, 3, COLORREF(0x0061A77A)) };
                let white_pen = unsafe { CreatePen(PS_SOLID, 3, COLORREF(0x00FFFFFF)) };
                let old_brush = unsafe { SelectObject(hdc, GetStockObject(NULL_BRUSH)) };

                let old_pen = unsafe { SelectObject(hdc, sage_pen) };
                let (x1, y1) = (
                    cx + (angle1.cos() * r as f32) as i32,
                    cy + bob_y + (angle1.sin() * r as f32) as i32,
                );
                let (x2, y2) = (
                    cx + ((angle1 + 1.9).cos() * r as f32) as i32,
                    cy + bob_y + ((angle1 + 1.9).sin() * r as f32) as i32,
                );
                let _ = unsafe {
                    Arc(
                        hdc,
                        cx - r,
                        cy + bob_y - r,
                        cx + r,
                        cy + bob_y + r,
                        x1,
                        y1,
                        x2,
                        y2,
                    )
                };

                let _ = unsafe { SelectObject(hdc, white_pen) };
                let (x3, y3) = (
                    cx + (angle2.cos() * r as f32) as i32,
                    cy + bob_y + (angle2.sin() * r as f32) as i32,
                );
                let (x4, y4) = (
                    cx + ((angle2 + 1.9).cos() * r as f32) as i32,
                    cy + bob_y + ((angle2 + 1.9).sin() * r as f32) as i32,
                );
                let _ = unsafe {
                    Arc(
                        hdc,
                        cx - r,
                        cy + bob_y - r,
                        cx + r,
                        cy + bob_y + r,
                        x3,
                        y3,
                        x4,
                        y4,
                    )
                };

                unsafe { SelectObject(hdc, old_pen) };
                unsafe { SelectObject(hdc, old_brush) };
                let _ = unsafe { DeleteObject(sage_pen) };
                let _ = unsafe { DeleteObject(white_pen) };

                // Status text
                let font_name = to_wide("Segoe UI");
                let font = unsafe {
                    CreateFontW(
                        17,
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
                        PCWSTR(font_name.as_ptr()),
                    )
                };
                let old_font = unsafe { SelectObject(hdc, font) };
                unsafe { SetBkMode(hdc, TRANSPARENT) };
                unsafe { SetTextColor(hdc, COLORREF(0x00FFFFFF)) };

                let text = HUD_TEXT.get().map(String::as_str).unwrap_or("GeoDUO");
                let mut wide: Vec<u16> = OsStr::new(text).encode_wide().collect();
                let mut text_rect = RECT {
                    left: 52,
                    top: 0,
                    right: rect.right - 14,
                    bottom: rect.bottom - 3,
                };
                unsafe {
                    DrawTextW(
                        hdc,
                        &mut wide,
                        &mut text_rect,
                        windows::Win32::Graphics::Gdi::DT_LEFT
                            | windows::Win32::Graphics::Gdi::DT_VCENTER
                            | windows::Win32::Graphics::Gdi::DT_SINGLELINE,
                    )
                };

                unsafe { SelectObject(hdc, old_font) };
                let _ = unsafe { DeleteObject(font) };
                let _ = unsafe { EndPaint(hwnd, &ps) };
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_ANIM_ID => {
                FRAME.fetch_add(1, Ordering::Release);
                let _ = unsafe { InvalidateRect(hwnd, None, false) };
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_CLOSE_ID => {
                let _ = unsafe { KillTimer(hwnd, TIMER_ANIM_ID) };
                let _ = unsafe { KillTimer(hwnd, TIMER_CLOSE_ID) };
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let _ = unsafe { KillTimer(hwnd, TIMER_ANIM_ID) };
                unsafe { PostQuitMessage(0) };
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

    let class_name = to_wide("GeoDUOHudAnimClass");
    let title = to_wide("GeoDUO HUD");
    let hinstance = unsafe { GetModuleHandleW(None)? };

    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let width = 490;
    let height = 48;
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let x = ((screen_w - width) / 2).max(0);
    let y = 18;

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            hinstance,
            None,
        )?
    };
    let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 242, LWA_ALPHA) };
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    let _ = unsafe { SetTimer(hwnd, TIMER_ANIM_ID, 33, None) };

    if seconds > 0 {
        let _ = unsafe { SetTimer(hwnd, TIMER_CLOSE_ID, (seconds * 1000) as u32, None) };
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        let _ = unsafe { TranslateMessage(&msg) };
        unsafe { DispatchMessageW(&msg) };
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn show(_hotkey: &str, _provider: &str, _seconds: u64) -> Result<()> {
    anyhow::bail!("native floating HUD is implemented for Windows only")
}
