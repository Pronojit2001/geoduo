use crate::{WindowDiscovery, WindowSummary};
use anyhow::{Result, bail};
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, SW_RESTORE, SetForegroundWindow,
    ShowWindow,
};

pub struct WinWindows;

impl WindowDiscovery for WinWindows {
    fn active_window(&self) -> Result<WindowSummary> {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            bail!("no foreground window");
        }
        Ok(describe(hwnd))
    }

    fn list_windows(&self) -> Result<Vec<WindowSummary>> {
        let mut out = Vec::new();
        unsafe {
            EnumWindows(
                Some(enum_proc),
                LPARAM(&mut out as *mut Vec<WindowSummary> as isize),
            )?;
        }
        Ok(out)
    }

    fn focus_window(&self, title_substring: &str) -> Result<String> {
        focus_by_title(&title_substring.to_ascii_lowercase())
    }

    fn open_target(&self, target: &str) -> Result<()> {
        let target = resolve_windows_target(target.trim());
        if target.is_empty() {
            bail!("empty target");
        }
        // ShellExecuteW handles URLs, URI schemes, folders, and .exe app names.
        let wide: Vec<u16> = OsString::from(&target)
            .encode_wide()
            .chain(Some(0))
            .collect();
        let verb: Vec<u16> = OsString::from("open")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let res = unsafe {
            ShellExecuteW(
                None,
                windows::core::PCWSTR(verb.as_ptr()),
                windows::core::PCWSTR(wide.as_ptr()),
                None,
                None,
                SW_RESTORE,
            )
        };
        let code = res.0 as usize;
        if code <= 32 {
            bail!("ShellExecuteW failed for '{target}' with code {code}");
        }
        Ok(())
    }
}

fn resolve_windows_target(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "calculator" | "calc" => "calc.exe".into(),
        "notepad" | "notes" => "notepad.exe".into(),
        "paint" => "mspaint.exe".into(),
        "explorer" | "file explorer" | "files" => "explorer.exe".into(),
        "terminal" | "windows terminal" => "wt.exe".into(),
        "powershell" => "powershell.exe".into(),
        "cmd" | "command prompt" => "cmd.exe".into(),
        "settings" | "windows settings" => "ms-settings:".into(),
        "task manager" | "taskmgr" => "taskmgr.exe".into(),
        "chrome" | "google chrome" => "chrome.exe".into(),
        "edge" | "microsoft edge" => "msedge.exe".into(),
        "firefox" => "firefox.exe".into(),
        "vscode" | "vs code" | "code" => "code.cmd".into(),
        "snipping tool" => "snippingtool.exe".into(),
        "clock" => "ms-clock:".into(),
        "camera" => "microsoft.windows.camera:".into(),
        "store" | "microsoft store" => "ms-windows-store:".into(),
        "browser" | "google" => "https://www.google.com".into(),
        "youtube" => "https://www.youtube.com".into(),
        "gmail" => "https://mail.google.com".into(),
        "github" => "https://github.com".into(),
        _ => raw.to_string(),
    }
}

fn focus_by_title(needle: &str) -> Result<String> {
    struct State<'a> {
        needle: &'a str,
        found: Option<(HWND, String)>,
    }
    unsafe extern "system" fn proc(hwnd: HWND, lparam: LPARAM) -> windows::Win32::Foundation::BOOL {
        let state = unsafe { &mut *(lparam.0 as *mut State<'_>) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return true.into();
        }
        let title = window_text(hwnd);
        if title.to_ascii_lowercase().contains(state.needle) {
            state.found = Some((hwnd, title));
            return false.into();
        }
        true.into()
    }
    let mut state = State {
        needle,
        found: None,
    };
    unsafe {
        EnumWindows(Some(proc), LPARAM(&mut state as *mut State<'_> as isize))?;
    }
    let (hwnd, title) = state
        .found
        .ok_or_else(|| anyhow::anyhow!("no visible window matching '{needle}'"))?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(title)
}

unsafe extern "system" fn enum_proc(
    hwnd: HWND,
    lparam: LPARAM,
) -> windows::Win32::Foundation::BOOL {
    let out = unsafe { &mut *(lparam.0 as *mut Vec<WindowSummary>) };
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return true.into();
    }
    let title = window_text(hwnd);
    if title.is_empty() {
        return true.into();
    }
    out.push(describe(hwnd));
    true.into()
}

fn window_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd) as usize;
        if len == 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len + 1];
        let got = GetWindowTextW(hwnd, &mut buf);
        OsString::from_wide(&buf[..got as usize])
            .to_string_lossy()
            .into_owned()
    }
}

fn class_name(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 256];
        let got = GetClassNameW(hwnd, &mut buf);
        OsString::from_wide(&buf[..got as usize])
            .to_string_lossy()
            .into_owned()
    }
}

fn describe(hwnd: HWND) -> WindowSummary {
    unsafe {
        let mut rect = windows::Win32::Foundation::RECT::default();
        let _ = GetWindowRect(hwnd, &mut rect);
        let mut pid = 0u32;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        WindowSummary {
            title: window_text(hwnd),
            class: class_name(hwnd),
            pid,
            rect: (rect.left, rect.top, rect.right, rect.bottom),
        }
    }
}
