//! Lightweight native Win32 floating HUD pill (`geoduo hud`).
//!
//! Styled in the GeoDUO/Geodemia palette: deep navy (`#142B54`) with sage green
//! (`#7AA761`) accent border and crisp white status text. Always on top, no
//! taskbar button, press Escape or click to dismiss.

use anyhow::Result;

#[cfg(windows)]
pub fn show(hotkey: &str, provider: &str, seconds: u64) -> Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
        FillRect, FrameRect, GetStockObject, InvalidateRect, NULL_BRUSH, PAINTSTRUCT, PS_SOLID,
        SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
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

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    const TIMER_CLOSE_ID: usize = 1;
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

                // Sage green #7AA761 accent border
                let border_brush = unsafe { CreateSolidBrush(COLORREF(0x0061A77A)) };
                unsafe { FrameRect(hdc, &rect, border_brush) };
                let _ = unsafe { DeleteObject(border_brush) };

                // Inner thin accent bar on the left
                let bar = RECT {
                    left: 1,
                    top: 1,
                    right: 6,
                    bottom: rect.bottom - 1,
                };
                let bar_brush = unsafe { CreateSolidBrush(COLORREF(0x0061A77A)) };
                unsafe { FillRect(hdc, &bar, bar_brush) };
                let _ = unsafe { DeleteObject(bar_brush) };

                let pen = unsafe { CreatePen(PS_SOLID, 1, COLORREF(0x0061A77A)) };
                let old_pen = unsafe { SelectObject(hdc, pen) };
                let old_brush = unsafe { SelectObject(hdc, GetStockObject(NULL_BRUSH)) };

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
                    left: 18,
                    top: 0,
                    right: rect.right - 12,
                    bottom: rect.bottom,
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
                unsafe { SelectObject(hdc, old_brush) };
                unsafe { SelectObject(hdc, old_pen) };
                let _ = unsafe { DeleteObject(pen) };
                let _ = unsafe { EndPaint(hwnd, &ps) };
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            WM_KEYDOWN if wparam.0 == VK_ESCAPE => {
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_CLOSE_ID => {
                let _ = unsafe { KillTimer(hwnd, TIMER_CLOSE_ID) };
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    let class_name = to_wide("GeoDUOHudClass");
    let title = to_wide("GeoDUO HUD");
    let hinstance = unsafe { GetModuleHandleW(None)? };

    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let width = 460;
    let height = 44;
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
    let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 238, LWA_ALPHA) };
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    let _ = unsafe { InvalidateRect(hwnd, None, true) };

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
