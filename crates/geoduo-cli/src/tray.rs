//! Native Windows system tray icon, settings launcher, and modal Confirm dialog.
//!
//! Uses the embedded `geoduo.ico` (resource ID 1 in `geoduo.rc`) directly in the
//! Windows notification area — zero Electron, zero WebView2.

use anyhow::Result;

/// Native always-on-top modal confirmation dialog for high-risk actions.
#[cfg(windows)]
pub fn confirm_dialog(title: &str, message: &str) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONWARNING, MB_TOPMOST, MB_YESNO, MessageBoxW,
    };
    use windows::core::PCWSTR;

    let t: Vec<u16> = OsStr::new(title).encode_wide().chain(Some(0)).collect();
    let m: Vec<u16> = OsStr::new(message).encode_wide().chain(Some(0)).collect();
    let resp = unsafe {
        MessageBoxW(
            None,
            PCWSTR(m.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_YESNO | MB_ICONWARNING | MB_TOPMOST,
        )
    };
    resp == IDYES
}

#[cfg(not(windows))]
pub fn confirm_dialog(_title: &str, _message: &str) -> bool {
    false
}

/// Start the GeoDUO system tray icon until the user clicks "Exit".
#[cfg(windows)]
pub fn run_tray(hotkey: &str, provider: &str) -> Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
        ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
        DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, MF_SEPARATOR, MF_STRING, MSG,
        PostQuitMessage, RegisterClassW, SW_SHOW, SetForegroundWindow, TPM_BOTTOMALIGN,
        TPM_LEFTALIGN, TrackPopupMenu, TranslateMessage, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK,
        WM_RBUTTONUP, WM_USER, WNDCLASSW,
    };
    use windows::core::PCWSTR;

    const WM_TRAY: u32 = WM_USER + 1;
    const ID_HUD: usize = 1001;
    const ID_SETTINGS: usize = 1002;
    const ID_CONFIRM_DEMO: usize = 1003;
    const ID_EXIT: usize = 1004;

    static TRAY_INFO: OnceLock<(String, String)> = OnceLock::new();
    let _ = TRAY_INFO.set((hotkey.to_string(), provider.to_string()));

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn open_config_file() {
        if let Ok(cfg_path) = geoduo_core::Config::path() {
            if !cfg_path.exists() {
                let _ = geoduo_core::Config::default().save();
            }
            let op = to_wide("open");
            let path = to_wide(&cfg_path.to_string_lossy());
            unsafe {
                let _ = ShellExecuteW(
                    None,
                    PCWSTR(op.as_ptr()),
                    PCWSTR(path.as_ptr()),
                    None,
                    None,
                    SW_SHOW,
                );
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
            WM_TRAY => {
                let event = (lparam.0 & 0xFFFF) as u32;
                if event == WM_LBUTTONDBLCLK {
                    if let Some((hk, prov)) = TRAY_INFO.get() {
                        let hk = hk.clone();
                        let prov = prov.clone();
                        std::thread::spawn(move || {
                            let _ = crate::hud::show(&hk, &prov, 4);
                        });
                    }
                } else if event == WM_RBUTTONUP {
                    let mut pt = POINT::default();
                    let _ = unsafe { GetCursorPos(&mut pt) };
                    if let Ok(menu) = unsafe { CreatePopupMenu() } {
                        let s_hud = to_wide("Show Moving HUD (4s)");
                        let s_cfg = to_wide("Open Settings (config.json)");
                        let s_cfm = to_wide("Test Confirm Gate Dialog");
                        let s_exit = to_wide("Exit GeoDUO");
                        let _ =
                            unsafe { AppendMenuW(menu, MF_STRING, ID_HUD, PCWSTR(s_hud.as_ptr())) };
                        let _ = unsafe {
                            AppendMenuW(menu, MF_STRING, ID_SETTINGS, PCWSTR(s_cfg.as_ptr()))
                        };
                        let _ = unsafe {
                            AppendMenuW(menu, MF_STRING, ID_CONFIRM_DEMO, PCWSTR(s_cfm.as_ptr()))
                        };
                        let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, None) };
                        let _ = unsafe {
                            AppendMenuW(menu, MF_STRING, ID_EXIT, PCWSTR(s_exit.as_ptr()))
                        };
                        let _ = unsafe { SetForegroundWindow(hwnd) };
                        let _ = unsafe {
                            TrackPopupMenu(
                                menu,
                                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                                pt.x,
                                pt.y,
                                0,
                                hwnd,
                                None,
                            )
                        };
                        let _ = unsafe { DestroyMenu(menu) };
                    }
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                match wparam.0 & 0xFFFF {
                    ID_HUD => {
                        if let Some((hk, prov)) = TRAY_INFO.get() {
                            let hk = hk.clone();
                            let prov = prov.clone();
                            std::thread::spawn(move || {
                                let _ = crate::hud::show(&hk, &prov, 4);
                            });
                        }
                    }
                    ID_SETTINGS => open_config_file(),
                    ID_CONFIRM_DEMO => {
                        let ok = confirm_dialog(
                            "GeoDUO Safety Gate",
                            "Example irreversible action:\n\nPress Enter in Notepad\n\nAllow this action?",
                        );
                        tracing::info!(allowed = ok, "confirm dialog test completed");
                    }
                    ID_EXIT => unsafe { PostQuitMessage(0) },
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

    let class_name = to_wide("GeoDUOTrayClass");
    let title = to_wide("GeoDUO Tray");
    let hinstance = unsafe { GetModuleHandleW(None)? };

    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        )?
    };

    // Load embedded geoduo.ico (resource ID 1 in geoduo.rc).
    let icon = unsafe { LoadIconW(hinstance, PCWSTR(std::ptr::without_provenance::<u16>(1))) }?;

    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    let tip = format!("GeoDUO by Geodemia ({provider}) - {hotkey}");
    for (i, ch) in tip.encode_utf16().take(nid.szTip.len() - 1).enumerate() {
        nid.szTip[i] = ch;
    }

    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }

    println!("GeoDUO system tray running (right-click tray icon for HUD/Settings/Exit)");
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        let _ = unsafe { TranslateMessage(&msg) };
        unsafe { DispatchMessageW(&msg) };
    }

    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn run_tray(_hotkey: &str, _provider: &str) -> Result<()> {
    anyhow::bail!("native system tray is implemented for Windows only")
}
