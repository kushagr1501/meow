//! Windows, their controls and the pixels on the screen, as Windows knows them.
use crate::screen::{clip, Control, Found, MAX_CONTROLS, MAX_TEXTS};
use crate::state;
use std::ffi::c_void;
use windows::core::{BSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn front() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// Where a window is, unless it is minimized.
pub fn place(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { !IsIconic(h).as_bool() && GetWindowRect(h, &mut r).is_ok() }.then_some(r)
}

/// The window that a small one, such as a bubble, belongs to.
pub fn owner(h: HWND) -> HWND {
    unsafe { GetAncestor(h, GA_ROOTOWNER) }
}

/// The name of what is at this point.
pub fn name_at(ui: &IUIAutomation, p: POINT) -> Option<String> {
    unsafe { ui.ElementFromPoint(p).and_then(|e| e.CurrentName()) }.ok().map(|n| n.to_string())
}

pub fn title(h: HWND) -> String {
    let mut b = [0u16; 300];
    let n = unsafe { GetWindowTextW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// File name of the program a window belongs to, in lower case and without ".exe".
pub fn program(h: HWND) -> String {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut b = [0u16; 600];
        let mut n = b.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        if !ok {
            return String::new();
        }
        let path = String::from_utf16_lossy(&b[..n as usize]).to_lowercase();
        path.rsplit('\\').next().unwrap_or("").trim_end_matches(".exe").to_string()
    }
}

pub fn windows() -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        (*(l.0 as *mut Vec<HWND>)).push(h);
        TRUE
    }
    let mut all: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize));
        all.retain(|&h| {
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut c_void, 4);
            IsWindowVisible(h).as_bool() && cloaked == 0 && h != state::bar() && GetWindowTextLengthW(h) > 0
        });
    }
    all
}

pub fn automation() -> Result<IUIAutomation, String> {
    unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.map_err(|e| format!("UI Automation is not available: {e}"))
}

fn kind_of(t: UIA_CONTROLTYPE_ID) -> Option<&'static str> {
    #[allow(non_upper_case_globals)]
    Some(match t {
        UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => "button",
        UIA_CheckBoxControlTypeId => "checkbox",
        UIA_ComboBoxControlTypeId => "dropdown",
        UIA_EditControlTypeId => "field",
        UIA_DocumentControlTypeId => "document",
        UIA_HyperlinkControlTypeId => "link",
        UIA_ListItemControlTypeId | UIA_DataItemControlTypeId => "item",
        UIA_MenuItemControlTypeId => "menu item",
        UIA_RadioButtonControlTypeId => "option",
        UIA_SliderControlTypeId => "slider",
        UIA_TabItemControlTypeId => "tab",
        UIA_TreeItemControlTypeId => "tree item",
        UIA_TextControlTypeId => "text",
        _ => return None,
    })
}

pub fn controls(ui: &IUIAutomation, front: HWND, area: RECT) -> Found {
    let mut f = Found { controls: vec![], texts: vec![], passwords: vec![], values: vec![] };
    let _ = (|| -> windows::core::Result<()> {
        unsafe {
            let cache = ui.CreateCacheRequest()?;
            for p in [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsPasswordPropertyId, UIA_ValueValuePropertyId] {
                cache.AddProperty(p)?;
            }
            let on_screen = ui.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &false.into())?;
            let cond = ui.CreateAndCondition(&ui.ControlViewCondition()?, &on_screen)?;
            let all = ui.ElementFromHandle(front)?.FindAllBuildCache(TreeScope_Descendants, &cond, &cache)?;
            for i in 0..all.Length()?.min(2500) {
                let Ok(e) = all.GetElement(i) else { continue };
                let (Ok(r), Ok(t)) = (e.CachedBoundingRectangle(), e.CachedControlType()) else { continue };
                let Some(kind) = kind_of(t) else { continue };
                let at = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
                if r.right - r.left < 3 || r.bottom - r.top < 3 || !PtInRect(&area, at).as_bool() {
                    continue;
                }
                let secret = e.CachedIsPassword().is_ok_and(|b| b.as_bool());
                if secret {
                    f.passwords.push(r);
                }
                let name = clip(&e.CachedName().unwrap_or_default().to_string(), 90);
                if kind == "text" {
                    if !name.is_empty() && f.texts.len() < MAX_TEXTS && f.texts.last() != Some(&name) {
                        f.texts.push(name);
                    }
                    continue;
                }
                let value = if secret || !matches!(kind, "field" | "dropdown" | "document") {
                    String::new()
                } else {
                    e.GetCachedPropertyValue(UIA_ValueValuePropertyId).ok().and_then(|v| BSTR::try_from(&v).ok()).map(|s| clip(&s.to_string(), 200)).unwrap_or_default()
                };
                if f.controls.len() < MAX_CONTROLS && !(name.is_empty() && !matches!(kind, "field" | "document")) {
                    f.controls.push(Control { kind, name, at });
                    f.values.push(value);
                }
            }
        }
        Ok(())
    })();
    f
}

pub fn area_of(front: HWND) -> Option<RECT> {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY), &mut mi) }.as_bool().then_some(mi.rcMonitor)
}

/// The pictures of the window in front that can be seen whole, as one reads them: name and place.
/// An error if a popup lies over the page.
pub fn pictures(ui: &IUIAutomation) -> Result<Vec<(String, RECT)>, String> {
    let front = unsafe { GetForegroundWindow() };
    let Some(area) = area_of(front) else { return Ok(vec![]) };
    let read = || -> windows::core::Result<Option<Vec<(String, RECT)>>> {
        unsafe {
            let cache = ui.CreateCacheRequest()?;
            cache.AddProperty(UIA_NamePropertyId)?;
            cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
            let of_kind = |t: UIA_CONTROLTYPE_ID| ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &t.0.into());
            let root = ui.ElementFromHandle(front)?;
            // The page itself, without the bars of the browser around it.
            let mut view = area;
            if let Ok(d) = root.FindFirst(TreeScope_Descendants, &of_kind(UIA_DocumentControlTypeId)?) {
                let r = d.CurrentBoundingRectangle()?;
                let mut both = RECT::default();
                if IntersectRect(&mut both, &r, &area).as_bool() {
                    view = both;
                }
            }
            let on_screen = ui.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &false.into())?;
            let all = root.FindAllBuildCache(TreeScope_Descendants, &ui.CreateAndCondition(&of_kind(UIA_ImageControlTypeId)?, &on_screen)?, &cache)?;
            // A popup would be in the pictures, and most of them darken the page as well.
            let mut dialogs = vec![];
            if let Ok(found) = ui.CreatePropertyCondition(UIA_IsDialogPropertyId, &true.into()).and_then(|c| ui.CreateAndCondition(&c, &on_screen)).and_then(|c| root.FindAll(TreeScope_Descendants, &c)) {
                for i in 0..found.Length()?.min(20) {
                    dialogs.push(found.GetElement(i)?.CurrentBoundingRectangle()?);
                }
            }
            dialogs.retain(|d| d.right - d.left > 60 && d.bottom - d.top > 40);
            let middle = POINT { x: (view.left + view.right) / 2, y: (view.top + view.bottom) / 2 };
            if dialogs.iter().any(|d| PtInRect(d, middle).as_bool()) {
                return Ok(None);
            }
            let mut out: Vec<(String, RECT)> = vec![];
            for i in 0..all.Length()?.min(400) {
                let e = all.GetElement(i)?;
                let r = e.CachedBoundingRectangle()?;
                let whole = r.left >= view.left - 2 && r.right <= view.right + 2 && r.top >= view.top - 2 && r.bottom <= view.bottom + 2;
                if r.right - r.left < 110 || r.bottom - r.top < 80 || !whole || out.iter().any(|o| o.1 == r) {
                    continue;
                }
                // Something that stays in place, such as a search bar, may lie on it.
                let (w, x) = (r.right - r.left, (r.left + r.right) / 2);
                let wide = |y: i32| ui.ElementFromPoint(POINT { x, y }).and_then(|t| t.CurrentBoundingRectangle()).is_ok_and(|t| t.right - t.left > w + w / 2);
                let covered = !wide((r.top + r.bottom) / 2) && (wide(r.top + 6) || wide(r.bottom - 6));
                let under = dialogs.iter().any(|d| IntersectRect(&mut RECT::default(), d, &r).as_bool());
                if !covered && !under {
                    out.push((e.CachedName().unwrap_or_default().to_string(), r));
                }
            }
            out.sort_by_key(|o| ((o.1.top - view.top) / 120, o.1.left));
            Ok(Some(out))
        }
    };
    read().unwrap_or(Some(vec![])).ok_or("a popup lies over the page. Close it first, then save the images".into())
}

pub fn grab(area: RECT, sw: i32, sh: i32) -> Result<Vec<u8>, String> {
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, sw, sh);
        let old = SelectObject(dc, bmp);
        SetStretchBltMode(dc, HALFTONE);
        let ok = StretchBlt(dc, 0, 0, sw, sh, screen, area.left, area.top, area.right - area.left, area.bottom - area.top, SRCCOPY).as_bool();
        SelectObject(dc, old);
        let mut px = vec![0u8; (sw * sh * 4) as usize];
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: sw,
            biHeight: -sh,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let lines = GetDIBits(dc, bmp, 0, sh as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        if ok && lines == sh { Ok(px) } else { Err("I can't take a screenshot right now. Is the screen locked?".into()) }
    }
}
