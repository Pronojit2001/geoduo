use crate::{Accessibility, UiNode, UiTree};
use anyhow::{Result, bail};
use std::collections::HashMap;
use std::sync::Mutex;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern, IUIAutomationTreeWalker,
    UIA_InvokePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

const MAX_NODES: usize = 350;
const MAX_DEPTH: usize = 8;
const MAX_NAME_CHARS: usize = 96;

/// COM UI Automation objects initialized in the multi-threaded apartment.
/// All access is serialized through `WinAccessibility::inner`, so no
/// unsynchronized concurrent COM calls occur across threads.
struct AutomationState {
    automation: IUIAutomation,
    invokers: HashMap<u32, (IUIAutomationInvokePattern, String)>,
    next_id: u32,
}
unsafe impl Send for AutomationState {}

pub struct WinAccessibility {
    inner: Mutex<AutomationState>,
}

impl WinAccessibility {
    pub fn new() -> Self {
        // RPC_E_CHANGED_MODE means COM is already initialized on this thread; safe to ignore.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let automation: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
                .expect("creating UI Automation client");
        Self {
            inner: Mutex::new(AutomationState {
                automation,
                invokers: HashMap::new(),
                next_id: 1,
            }),
        }
    }
}

impl Accessibility for WinAccessibility {
    fn dump_active(&self) -> Result<UiTree> {
        let mut state = self.inner.lock().expect("UIA mutex poisoned");
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            bail!("no foreground window");
        }
        let root = unsafe { state.automation.ElementFromHandle(hwnd) }
            .or_else(|_| unsafe { state.automation.GetRootElement() })?;
        let walker = unsafe { state.automation.ControlViewWalker() }?;
        let app = unsafe { root.CurrentName() }
            .map(|s| s.to_string())
            .unwrap_or_default();

        state.invokers.clear();
        let mut ctx = DumpCtx {
            state: &mut state,
            walker: &walker,
            nodes: 0,
            tokens: 0,
        };

        let mut children = Vec::new();
        let mut child = unsafe { ctx.walker.GetFirstChildElement(&root) };
        while let Ok(el) = child {
            if ctx.nodes >= MAX_NODES {
                break;
            }
            if let Some(node) = ctx.walk(&el, 0) {
                children.push(node);
            }
            child = unsafe { ctx.walker.GetNextSiblingElement(&el) };
        }
        Ok(UiTree {
            app,
            nodes: children,
            estimated_tokens: ctx.tokens,
        })
    }

    fn invoke(&self, id: u32) -> Result<String> {
        let state = self.inner.lock().expect("UIA mutex poisoned");
        let (pattern, name) = state.invokers.get(&id).ok_or_else(|| {
            anyhow::anyhow!("unknown or expired accessibility control #{id}; re-run uia-dump")
        })?;
        unsafe { pattern.Invoke()? };
        Ok(name.clone())
    }
}

use windows::Win32::UI::Accessibility::CUIAutomation;

struct DumpCtx<'a> {
    state: &'a mut AutomationState,
    walker: &'a IUIAutomationTreeWalker,
    nodes: usize,
    tokens: usize,
}

impl DumpCtx<'_> {
    fn walk(&mut self, el: &IUIAutomationElement, depth: usize) -> Option<UiNode> {
        if self.nodes >= MAX_NODES || depth > MAX_DEPTH {
            return None;
        }
        let name = unsafe { el.CurrentName() }
            .map(|s| truncate(&s.to_string(), MAX_NAME_CHARS))
            .unwrap_or_default();
        let role_id = unsafe { el.CurrentControlType() }.map(|v| v.0).unwrap_or(0);
        let role = role_name(role_id).to_string();
        let rect = unsafe { el.CurrentBoundingRectangle() }
            .ok()
            .map(|r| (r.left, r.top, r.right, r.bottom));
        let invoke_pattern =
            unsafe { el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) }
                .ok();
        let invoke = invoke_pattern.is_some();
        let id = if let Some(pattern) = invoke_pattern {
            let id = self.state.next_id;
            self.state.next_id += 1;
            self.state.invokers.insert(id, (pattern, name.clone()));
            id
        } else {
            0
        };

        let mut children = Vec::new();
        if depth < MAX_DEPTH {
            let mut child = unsafe { self.walker.GetFirstChildElement(el) };
            while let Ok(c) = child {
                if self.nodes >= MAX_NODES {
                    break;
                }
                if let Some(node) = self.walk(&c, depth + 1) {
                    children.push(node);
                }
                child = unsafe { self.walker.GetNextSiblingElement(&c) };
            }
        }

        if name.is_empty() && !invoke && children.is_empty() {
            return None;
        }
        self.nodes += 1;
        self.tokens += (name.len() + role.len() + 20) / 4;
        Some(UiNode {
            id,
            name,
            role,
            rect,
            invoke,
            children,
        })
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars()
            .take(max - 1)
            .chain(std::iter::once('…'))
            .collect()
    }
}

fn role_name(id: i32) -> &'static str {
    match id {
        50000 => "Button",
        50002 => "CheckBox",
        50003 => "ComboBox",
        50004 => "Edit",
        50005 => "Hyperlink",
        50006 => "Image",
        50007 => "ListItem",
        50008 => "List",
        50009 => "Menu",
        50010 => "MenuBar",
        50011 => "MenuItem",
        50012 => "ProgressBar",
        50013 => "RadioButton",
        50014 => "ScrollBar",
        50015 => "Separator",
        50016 => "Slider",
        50017 => "Spinner",
        50018 => "StatusBar",
        50019 => "Tab",
        50020 => "TabItem",
        50021 => "Text",
        50022 => "ToolBar",
        50023 => "ToolTip",
        50024 => "Tree",
        50025 => "Custom",
        50026 => "Group",
        50027 => "Thumb",
        50028 => "DataGrid",
        50029 => "DataItem",
        50030 => "Document",
        50032 => "Pane",
        50033 => "Window",
        50034 => "Table",
        50035 => "TitleBar",
        50037 => "TreeItem",
        _ => "Control",
    }
}
