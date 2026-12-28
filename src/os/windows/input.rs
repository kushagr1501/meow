//! Keys, the mouse, and starting things.
use crate::act::pause;
use crate::state;
use std::time::Duration;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn send(inputs: &[INPUT]) -> Result<(), String> {
    let n = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if n as usize == inputs.len() { Ok(()) } else { Err("Windows blocked the input. The window may run as administrator.".into()) }
}

fn key_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

fn mouse_input(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

/// "ctrl+shift+s" as key codes, modifiers first.
pub fn parse_keys(s: &str) -> Result<Vec<u16>, String> {
    let s = s.trim().to_lowercase();
    let parts: Vec<&str> = if s == "+" { vec!["+"] } else { s.split('+').map(str::trim).collect() };
    let mut out = vec![];
    for p in parts {
        let vk = match p {
            "ctrl" | "control" => VK_CONTROL,
            "alt" => VK_MENU,
            "shift" => VK_SHIFT,
            "win" | "windows" | "super" => VK_LWIN,
            "enter" | "return" => VK_RETURN,
            "esc" | "escape" => VK_ESCAPE,
            "tab" => VK_TAB,
            "space" => VK_SPACE,
            "backspace" => VK_BACK,
            "delete" | "del" => VK_DELETE,
            "insert" => VK_INSERT,
            "home" => VK_HOME,
            "end" => VK_END,
            "pageup" => VK_PRIOR,
            "pagedown" => VK_NEXT,
            "up" => VK_UP,
            "down" => VK_DOWN,
            "left" => VK_LEFT,
            "right" => VK_RIGHT,
            "plus" => VK_OEM_PLUS,
            "minus" => VK_OEM_MINUS,
            "playpause" => VK_MEDIA_PLAY_PAUSE,
            "nexttrack" => VK_MEDIA_NEXT_TRACK,
            "previoustrack" => VK_MEDIA_PREV_TRACK,
            "volumeup" => VK_VOLUME_UP,
            "volumedown" => VK_VOLUME_DOWN,
            "mute" => VK_VOLUME_MUTE,
            _ => {
                if let Some(n) = p.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=12).contains(n)) {
                    out.push(VK_F1.0 + n - 1);
                    continue;
                }
                let mut c = p.encode_utf16();
                let (Some(ch), None) = (c.next(), c.next()) else { return Err(format!("unknown key \"{p}\"")) };
                let k = unsafe { VkKeyScanW(ch) };
                if k == -1 {
                    return Err(format!("unknown key \"{p}\""));
                }
                if k & 0x100 != 0 && !out.contains(&VK_SHIFT.0) {
                    out.push(VK_SHIFT.0);
                }
                out.push(k as u16 & 0xff);
                continue;
            }
        };
        out.push(vk.0);
    }
    Ok(out)
}

pub fn press(keys: &[u16]) -> Result<(), String> {
    let flags = |k: u16| {
        let v = VIRTUAL_KEY(k);
        if [VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_INSERT, VK_DELETE, VK_LWIN].contains(&v) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) }
    };
    let mut i: Vec<INPUT> = keys.iter().map(|&k| key_input(k, 0, flags(k))).collect();
    i.extend(keys.iter().rev().map(|&k| key_input(k, 0, flags(k) | KEYEVENTF_KEYUP)));
    send(&i)
}

pub fn type_text(s: &str) -> Result<(), String> {
    for ch in s.replace("\r\n", "\n").chars() {
        if state::cancelled() {
            return Err("stopped".into());
        }
        match ch {
            // A plain Enter would send a half-written message in chat apps.
            '\n' => press(&[VK_SHIFT.0, VK_RETURN.0])?,
            '\t' => press(&[VK_TAB.0])?,
            _ => {
                let mut b = [0u16; 2];
                for &u in ch.encode_utf16(&mut b).iter() {
                    send(&[key_input(0, u, KEYEVENTF_UNICODE), key_input(0, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)])?;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

/// Runs `f` with Meow's own bar out of the way if it covers that point.
pub fn without_bar(p: POINT, f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    unsafe {
        let bar = state::bar();
        let mut r = RECT::default();
        let covers = !bar.is_invalid() && IsWindowVisible(bar).as_bool() && GetWindowRect(bar, &mut r).is_ok()
            && p.x >= r.left && p.x < r.right && p.y >= r.top - 120 && p.y < r.bottom; // The cat looks out over the top.
        if covers {
            let _ = ShowWindow(bar, SW_HIDE);
            pause(60);
        }
        let out = f();
        if covers {
            pause(60);
            let _ = ShowWindow(bar, SW_SHOWNOACTIVATE);
        }
        out
    }
}

pub fn click(p: POINT, button: &str, times: u64) -> Result<(), String> {
    let (down, up) = if button == "right" { (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP) } else { (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP) };
    without_bar(p, || {
        unsafe { SetCursorPos(p.x, p.y) }.map_err(|e| e.to_string())?;
        pause(20);
        for _ in 0..times {
            send(&[mouse_input(down, 0), mouse_input(up, 0)])?;
            std::thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    })
}

/// Name and launch id of everything in the Start menu.
pub fn apps() -> Result<Vec<(String, String)>, String> {
    let read = || -> windows::core::Result<Vec<(String, String)>> {
        let mut out = vec![];
        unsafe {
            let folder: IShellItem = SHCreateItemFromParsingName(&HSTRING::from("shell:AppsFolder"), None::<&IBindCtx>)?;
            let list: IEnumShellItems = folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?;
            loop {
                let mut one = [None];
                let mut n = 0;
                if list.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                let Some(item) = one[0].take() else { break };
                let text = |k| -> windows::core::Result<String> {
                    let p = item.GetDisplayName(k)?;
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                    Ok(s)
                };
                if let (Ok(name), Ok(id)) = (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING)) {
                    out.push((name, id));
                }
            }
        }
        Ok(out)
    };
    read().map_err(|e| format!("could not list the apps: {e}"))
}

pub fn bring_forward(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        if !SetForegroundWindow(h).as_bool() {
            // Windows lets a program switch windows while Alt is down. The unassigned key in between keeps the
            // Alt from opening a menu, which would swallow what is typed next.
            let _ = send(&[key_input(VK_MENU.0, 0, KEYBD_EVENT_FLAGS(0)), key_input(0xE8, 0, KEYBD_EVENT_FLAGS(0)), key_input(0xE8, 0, KEYEVENTF_KEYUP)]);
            let _ = SetForegroundWindow(h);
            let _ = send(&[key_input(VK_MENU.0, 0, KEYEVENTF_KEYUP)]);
        }
    }
}

/// Turns the wheel at this point, up if `n` is above zero.
pub fn scroll(p: POINT, n: i32) -> Result<(), String> {
    unsafe { SetCursorPos(p.x, p.y) }.map_err(|e| e.to_string())?;
    send(&[mouse_input(MOUSEEVENTF_WHEEL, n * WHEEL_DELTA as i32)])
}

/// The id comes from Windows' own list, never from Claude.
pub fn start_app(id: &str) -> Result<(), String> {
    std::process::Command::new("explorer.exe").arg(format!("shell:AppsFolder\\{id}")).spawn().map(drop).map_err(|e| e.to_string())
}

/// Chrome, as the user wants. Without it, whatever browser Windows prefers.
pub fn open_url(url: &str) {
    let url = HSTRING::from(url);
    unsafe {
        if ShellExecuteW(None, w!("open"), w!("chrome.exe"), &url, PCWSTR::null(), SW_SHOWNORMAL).0 as isize <= 32 {
            ShellExecuteW(None, w!("open"), &url, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
}

/// Opens a file in the user's own viewer.
pub fn open_file(file: &std::path::Path) -> bool {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(file.as_os_str()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) }.0 as isize > 32
}

/// Shows a file in its folder, marked.
pub fn show_in_folder(file: &std::path::Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", file.display())).spawn().map(drop).map_err(|e| e.to_string())
}

/// What the user's viewer for such files is called, in lower case.
pub fn viewer(ending: &str) -> String {
    let (mut b, mut n) = ([0u16; 200], 200);
    let found = unsafe { AssocQueryStringW(ASSOCF(0), ASSOCSTR_FRIENDLYAPPNAME, &HSTRING::from(format!(".{ending}")), PCWSTR::null(), windows::core::PWSTR(b.as_mut_ptr()), &mut n) }.is_ok();
    if found { String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1)]).to_lowercase() } else { String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(parse_keys("ctrl+s").unwrap(), [VK_CONTROL.0, b'S' as u16]);
        assert_eq!(parse_keys("Ctrl + Shift + Tab").unwrap(), [VK_CONTROL.0, VK_SHIFT.0, VK_TAB.0]);
        assert_eq!(parse_keys("f5").unwrap(), [VK_F5.0]);
        assert_eq!(parse_keys("f").unwrap(), [b'F' as u16]);
        assert!(parse_keys("banana").is_err());
        assert!(parse_keys("").is_err());
    }
}
