//! Finds the Claude desktop app's working line with UI Automation. Reads class names and rectangles only;
//! never reads element names, conversation text or window titles.
use crate::geometry::Rect;
use windows::core::{Interface, Result, BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsIconic, IsWindowVisible};

fn rect(r: RECT) -> Rect { Rect { l: r.left as f64, t: r.top as f64, r: r.right as f64, b: r.bottom as f64 } }

fn is_claude_app(pid: u32) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        let path = String::from_utf16_lossy(&buf[..n as usize]).to_lowercase();
        ok && path.ends_with("\\claude.exe") && !path.contains("claude-code") // the command-line tool shares the name
    }
}

/// Visible, not minimised main windows of the Claude app, with their bounds.
pub fn claude_windows() -> Vec<(isize, Rect)> {
    unsafe extern "system" fn each(h: HWND, p: LPARAM) -> BOOL {
        let out = &mut *(p.0 as *mut Vec<(isize, Rect)>);
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() { return true.into() }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(h, &mut cls) as usize;
        if String::from_utf16_lossy(&cls[..n]) != "Chrome_WidgetWin_1" { return true.into() }
        let (mut cloaked, mut r, mut pid) = (0u32, RECT::default(), 0u32);
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        let _ = DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, 16);
        GetWindowThreadProcessId(h, Some(&mut pid));
        if cloaked == 0 && r.right - r.left > 300 && r.bottom - r.top > 200 && is_claude_app(pid) { out.push((h.0 as isize, rect(r))); }
        true.into()
    }
    let mut v = Vec::new();
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize)); }
    v
}

pub struct Finder { uia: IUIAutomation, groups: IUIAutomationCondition, texts: IUIAutomationCondition, cache: IUIAutomationCacheRequest }

impl Finder {
    /// COM must be initialised on this thread first.
    pub fn new() -> Result<Self> {
        unsafe {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(u2) = uia.cast::<IUIAutomation2>() { let _ = u2.SetConnectionTimeout(2000); let _ = u2.SetTransactionTimeout(3000); }
            let groups = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_GroupControlTypeId.0))?;
            let texts = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TextControlTypeId.0))?;
            let cache = uia.CreateCacheRequest()?;
            for p in [UIA_ClassNamePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId] { cache.AddProperty(p)?; }
            Ok(Self { uia, groups, texts, cache })
        }
    }
    /// Rectangles of the text inside every visible working line of one window.
    pub fn lines(&self, hwnd: isize) -> Result<Vec<Rect>> {
        let mut out = Vec::new();
        unsafe {
            let all = self.uia.ElementFromHandle(HWND(hwnd as _))?.FindAllBuildCache(TreeScope_Descendants, &self.groups, &self.cache)?;
            for i in 0..all.Length()? {
                let e = all.GetElement(i)?;
                let is_line = e.CachedClassName().map(|c| c.to_string().split_whitespace().any(|w| w == "group/status-line")).unwrap_or(false);
                if !is_line || e.CachedIsOffscreen().map(|b| b.as_bool()).unwrap_or(true) { continue }
                // The row can vanish between the two queries, so a failure here just means "not this one".
                if let Ok(t) = e.FindFirstBuildCache(TreeScope_Descendants, &self.texts, &self.cache) {
                    if let Ok(r) = t.CachedBoundingRectangle() { if r.right > r.left && r.bottom > r.top { out.push(rect(r)); } }
                }
            }
        }
        Ok(out)
    }
}