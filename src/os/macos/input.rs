//! Keys, the mouse, and starting things.
use super::cf::{CGPoint, Cf, Ref};
use super::{home, may_act, on_main, ui, Point};
use crate::act::pause;
use crate::state;
use objc2::rc::autoreleasepool;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventCreateKeyboardEvent(source: Ref, code: u16, down: bool) -> Ref;
    fn CGEventKeyboardSetUnicodeString(e: Ref, n: usize, s: *const u16);
    fn CGEventCreateMouseEvent(source: Ref, kind: u32, at: CGPoint, button: u32) -> Ref;
    fn CGEventCreateScrollWheelEvent2(source: Ref, unit: u32, wheels: u32, one: i32, two: i32, three: i32) -> Ref;
    fn CGEventSetFlags(e: Ref, f: u64);
    fn CGEventSetIntegerValueField(e: Ref, field: u32, v: i64);
    fn CGEventPost(tap: u32, e: Ref);
}
#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn TISCopyCurrentKeyboardLayoutInputSource() -> Ref;
    fn TISGetInputSourceProperty(s: Ref, key: Ref) -> Ref;
    fn CFDataGetBytePtr(d: Ref) -> *const u8;
    fn LMGetKbdType() -> u8;
    #[allow(clippy::too_many_arguments)]
    fn UCKeyTranslate(layout: *const u8, code: u16, action: u16, mods: u32, keyboard: u32, options: u32, dead: *mut u32, max: usize, n: *mut usize, to: *mut u16) -> i32;
    static kTISPropertyUnicodeKeyLayoutData: Ref;
}

/// Marks what Meow presses itself, so that it is not taken for the user's.
pub const OURS: i64 = 0x6d65_6f77;
pub const MARK: u32 = 42;

const SHIFT: u64 = 0x2_0000;
const CTRL: u64 = 0x4_0000;
const OPTION: u64 = 0x8_0000;
const CMD: u64 = 0x10_0000;
/// Set on every key that is not a letter or a number: arrows, F1 and so on.
const FN: u64 = 0x80_0000;
const PAD: u64 = 0x20_0000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    /// Shift, Ctrl, Option or Cmd: its flag and its key.
    Mod(u64, u16),
    Code(u16, u64),
    /// A key that is found by what it writes on the user's keyboard.
    Sign(char),
    /// Sound and music.
    Media(isize),
}

/// "cmd+shift+s" as keys, modifiers first.
pub fn parse_keys(s: &str) -> Result<Vec<Key>, String> {
    let s = s.trim().to_lowercase();
    let parts: Vec<&str> = if s == "+" { vec!["+"] } else { s.split('+').map(str::trim).collect() };
    parts.into_iter().map(|p| {
        Ok(match p {
            "cmd" | "command" | "meta" | "win" | "windows" | "super" => Key::Mod(CMD, 55),
            "ctrl" | "control" => Key::Mod(CTRL, 59),
            "alt" | "option" | "opt" => Key::Mod(OPTION, 58),
            "shift" => Key::Mod(SHIFT, 56),
            "fn" => Key::Mod(FN, 63),
            "enter" | "return" => Key::Code(36, 0),
            "esc" | "escape" => Key::Code(53, 0),
            "tab" => Key::Code(48, 0),
            "space" => Key::Code(49, 0),
            // The key that a Mac calls delete.
            "backspace" | "delete" => Key::Code(51, 0),
            "del" | "forwarddelete" => Key::Code(117, FN),
            "insert" => Key::Code(114, FN),
            "home" => Key::Code(115, FN),
            "end" => Key::Code(119, FN),
            "pageup" => Key::Code(116, FN),
            "pagedown" => Key::Code(121, FN),
            "up" => Key::Code(126, FN | PAD),
            "down" => Key::Code(125, FN | PAD),
            "left" => Key::Code(123, FN | PAD),
            "right" => Key::Code(124, FN | PAD),
            "plus" => Key::Sign('+'),
            "minus" => Key::Sign('-'),
            "volumeup" => Key::Media(0),
            "volumedown" => Key::Media(1),
            "mute" => Key::Media(7),
            "playpause" => Key::Media(16),
            "nexttrack" => Key::Media(17),
            "previoustrack" => Key::Media(18),
            _ => {
                const F: [u16; 12] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];
                if let Some(c) = p.strip_prefix('f').and_then(|n| n.parse::<usize>().ok()).and_then(|n| F.get(n.wrapping_sub(1))) {
                    return Ok(Key::Code(*c, FN));
                }
                let mut c = p.chars();
                let (Some(ch), None) = (c.next(), c.next()) else { return Err(format!("unknown key \"{p}\"")) };
                Key::Sign(ch)
            }
        })
    }).collect()
}

/// The keys as they are on a US keyboard, for when the user's can't be asked about.
fn usual(c: char) -> Option<(u16, bool)> {
    const PLAIN: &str = "asdfhgzxcv\u{0}bqweryt123465=97-80]ou[ip\u{0}lj'k;\\,/nm.";
    PLAIN.chars().position(|k| k == c && k != '\0').map(|i| (i as u16, false)).or((c == '+').then_some((24, true)))
}

/// The key that writes this on the user's keyboard, and whether Shift goes with it.
fn key_for(c: char) -> Option<(u16, bool)> {
    // Asking for the keyboard is only allowed on the main thread.
    let asked = on_main(|| unsafe {
        let source = Cf::own(TISCopyCurrentKeyboardLayoutInputSource())?;
        let data = TISGetInputSourceProperty(source.raw(), kTISPropertyUnicodeKeyLayoutData);
        if data.is_null() {
            return None;
        }
        let writes = |code: u16, shift: bool| {
            let (mut dead, mut n, mut to) = (0u32, 0usize, [0u16; 4]);
            UCKeyTranslate(CFDataGetBytePtr(data), code, 3, if shift { 2 } else { 0 }, LMGetKbdType() as u32, 1, &mut dead, 4, &mut n, to.as_mut_ptr());
            String::from_utf16_lossy(&to[..n.min(4)]) == c.to_string()
        };
        // The number pad has its own keys for the same signs, further on.
        [false, true].into_iter().find_map(|shift| (0..51).find(|k| writes(*k, shift)).map(|k| (k, shift)))
    });
    asked.flatten().or_else(|| usual(c))
}

fn send(e: Option<Cf>) -> Result<(), String> {
    let e = e.ok_or("the key can't be pressed")?;
    unsafe {
        CGEventSetIntegerValueField(e.raw(), MARK, OURS);
        CGEventPost(0, e.raw());
    }
    Ok(())
}

fn key(code: u16, down: bool, flags: u64) -> Result<(), String> {
    let e = Cf::own(unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), code, down) });
    if let Some(e) = &e {
        unsafe { CGEventSetFlags(e.raw(), flags) };
    }
    send(e)
}

fn media(k: isize) -> Result<(), String> {
    for state in [0xAisize, 0xB] {
        autoreleasepool(|_| unsafe {
            let none: *const AnyObject = std::ptr::null();
            let e: *mut AnyObject = msg_send![class!(NSEvent), otherEventWithType: 14usize, location: CGPoint::default(), modifierFlags: (state as usize) << 8,
                timestamp: 0f64, windowNumber: 0isize, context: none, subtype: 8i16, data1: k << 16 | state << 8, data2: -1isize];
            if e.is_null() {
                return Err("the key can't be pressed".to_string());
            }
            let raw: *mut c_void = msg_send![e, CGEvent];
            send(Cf::hold(raw as Ref))
        })?;
    }
    Ok(())
}

pub fn press(keys: &[Key]) -> Result<(), String> {
    may_act()?;
    let (mut mods, mut rest, mut flags) = (vec![], vec![], 0);
    for k in keys {
        match *k {
            Key::Mod(f, code) => {
                flags |= f;
                mods.push((f, code));
            }
            Key::Code(c, f) => rest.push((c, f)),
            Key::Media(m) => media(m)?,
            Key::Sign(c) => {
                let (code, shift) = key_for(c).ok_or(format!("the keyboard has no key for \"{c}\""))?;
                if shift && flags & SHIFT == 0 && !matches!(c, '+') {
                    flags |= SHIFT;
                    mods.push((SHIFT, 56));
                } else if shift {
                    flags |= SHIFT;
                }
                rest.push((code, 0));
            }
        }
    }
    let mut held = 0;
    for (f, code) in &mods {
        held |= f;
        key(*code, true, held)?;
    }
    for (code, f) in &rest {
        key(*code, true, flags | f)?;
        key(*code, false, flags | f)?;
    }
    for (f, code) in mods.iter().rev() {
        held &= !f;
        key(*code, false, held)?;
    }
    std::thread::sleep(Duration::from_millis(5));
    Ok(())
}

pub fn type_text(s: &str) -> Result<(), String> {
    may_act()?;
    for ch in s.replace("\r\n", "\n").chars() {
        if state::cancelled() {
            return Err("stopped".into());
        }
        match ch {
            // A plain Enter would send a half-written message in chat apps.
            '\n' => press(&[Key::Mod(SHIFT, 56), Key::Code(36, 0)])?,
            '\t' => press(&[Key::Code(48, 0)])?,
            _ => {
                let mut b = [0u16; 2];
                let units = ch.encode_utf16(&mut b);
                for down in [true, false] {
                    // The key itself counts for programs that look at it. What it writes is said along with it.
                    let code = usual(ch.to_ascii_lowercase()).map_or(0, |k| k.0);
                    let e = Cf::own(unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), if ch == ' ' { 49 } else { code }, down) });
                    if let Some(e) = &e {
                        unsafe {
                            CGEventSetFlags(e.raw(), 0);
                            CGEventKeyboardSetUnicodeString(e.raw(), units.len(), units.as_ptr());
                        }
                    }
                    send(e)?;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    Ok(())
}

/// Runs `f` with Meow's own bar letting everything through, if it covers that point.
pub fn without_bar(p: Point, f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let covers = super::bar_shows() && state::lock(&ui::BODY).has(p);
    if covers {
        ui::LETS_THROUGH.store(true, SeqCst);
        on_main(ui::see_mouse);
        pause(60);
    }
    let out = f();
    if covers {
        pause(60);
        ui::LETS_THROUGH.store(false, SeqCst);
    }
    out
}

fn mouse(kind: u32, p: Point, button: u32, count: i64) -> Result<(), String> {
    let e = Cf::own(unsafe { CGEventCreateMouseEvent(std::ptr::null(), kind, p.into(), button) });
    if let Some(e) = &e {
        unsafe {
            CGEventSetFlags(e.raw(), 0);
            CGEventSetIntegerValueField(e.raw(), 1, count); // One click or two.
        }
    }
    send(e)
}

pub fn click(p: Point, button: &str, times: u64) -> Result<(), String> {
    may_act()?;
    let (down, up, b) = if button == "right" { (3, 4, 1) } else { (1, 2, 0) };
    without_bar(p, || {
        mouse(5, p, 0, 0)?;
        pause(30);
        for n in 1..=times as i64 {
            mouse(down, p, b, n)?;
            std::thread::sleep(Duration::from_millis(15));
            mouse(up, p, b, n)?;
            std::thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    })
}

/// Turns the wheel at this point, up if `n` is above zero.
pub fn scroll(p: Point, n: i32) -> Result<(), String> {
    may_act()?;
    mouse(5, p, 0, 0)?;
    std::thread::sleep(Duration::from_millis(15));
    for _ in 0..n.abs() {
        // About as far as a notch of the wheel takes one elsewhere.
        send(Cf::own(unsafe { CGEventCreateScrollWheelEvent2(std::ptr::null(), 0, 1, 100 * n.signum(), 0, 0) }))?;
        std::thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}

/// Name and place of every app.
pub fn apps() -> Result<Vec<(String, String)>, String> {
    fn read(dir: &Path, deep: u8, out: &mut Vec<(String, String)>) {
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()) {
            let name = f.file_stem().unwrap_or_default().to_string_lossy().to_string();
            if f.extension().is_some_and(|e| e == "app") {
                if !name.starts_with('.') && !out.iter().any(|o| o.0 == name) {
                    out.push((name, f.to_string_lossy().to_string()));
                }
            } else if deep > 0 && f.is_dir() {
                read(&f, deep - 1, out);
            }
        }
    }
    let mut out = vec![("Finder".to_string(), "/System/Library/CoreServices/Finder.app".to_string())];
    for d in ["/Applications".into(), home().join("Applications"), "/System/Applications".into()] {
        read(&d, 2, &mut out);
    }
    // Safari lies in a place of its own, and is only shown among the others.
    let safari = "/System/Cryptexes/App/System/Applications/Safari.app";
    if !out.iter().any(|o| o.0 == "Safari") && Path::new(safari).exists() {
        out.push(("Safari".into(), safari.into()));
    }
    Ok(out)
}

/// The system's own way to open things: it goes on without Meow.
fn open(args: &[&std::ffi::OsStr]) -> Result<(), String> {
    let out = Command::new("/usr/bin/open").args(args).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(crate::screen::clip(&String::from_utf8_lossy(&out.stderr), 200)) }
}

/// The id is a path from Meow's own list, never from Claude.
pub fn start_app(id: &str) -> Result<(), String> {
    open(&["-a".as_ref(), id.as_ref()])
}

pub fn open_url(url: &str) {
    let _ = open(&[url.as_ref()]);
}

/// Opens a file in the user's own viewer.
pub fn open_file(file: &Path) -> bool {
    open(&[file.as_ref()]).is_ok()
}

/// Shows a file in its folder, marked.
pub fn show_in_folder(file: &Path) -> Result<(), String> {
    open(&["-R".as_ref(), file.as_ref()])
}

/// What the user's viewer for such files is called, in lower case.
pub fn viewer(ending: &str) -> String {
    let kind = match ending { "mp4" => "public.mpeg-4", "log" | "txt" => "public.plain-text", _ => "public.png" };
    autoreleasepool(|_| unsafe {
        let t: *mut AnyObject = msg_send![class!(UTType), typeWithIdentifier: Cf::string(kind).raw() as *const AnyObject];
        let all: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        if t.is_null() {
            return String::new();
        }
        let url: *mut AnyObject = msg_send![all, URLForApplicationToOpenContentType: t];
        if url.is_null() {
            return String::new();
        }
        let path: *const AnyObject = msg_send![url, path];
        let path = Cf::hold(path as Ref).and_then(|p| p.text()).unwrap_or_default();
        PathBuf::from(path).file_stem().unwrap_or_default().to_string_lossy().to_lowercase()
    })
}

#[link(name = "UniformTypeIdentifiers", kind = "framework")]
extern "C" {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(parse_keys("cmd+s").unwrap(), [Key::Mod(CMD, 55), Key::Sign('s')]);
        assert_eq!(parse_keys("Ctrl + Shift + Tab").unwrap(), [Key::Mod(CTRL, 59), Key::Mod(SHIFT, 56), Key::Code(48, 0)]);
        assert_eq!(parse_keys("f5").unwrap(), [Key::Code(96, FN)]);
        assert_eq!(parse_keys("f").unwrap(), [Key::Sign('f')]);
        assert!(parse_keys("banana").is_err() && parse_keys("").is_err() && parse_keys("f13").is_err());
    }

    #[test]
    fn finds_the_usual_keys() {
        for (c, code) in [('a', 0), ('s', 1), ('v', 9), ('b', 11), ('q', 12), ('t', 17), ('1', 18), ('=', 24), ('-', 27), ('0', 29), ('p', 35), ('l', 37), (',', 43), ('.', 47), ('[', 33), (']', 30), ('/', 44)] {
            assert_eq!(usual(c), Some((code, false)), "{c}");
        }
        assert_eq!(usual('+'), Some((24, true)));
        assert_eq!(usual('é'), None);
    }

    #[test]
    fn finds_apps() {
        let l = apps().unwrap();
        for n in ["Finder", "Calculator", "TextEdit", "Terminal"] {
            assert!(l.iter().any(|a| a.0 == n && Path::new(&a.1).exists()), "{n}");
        }
        assert!(!viewer("png").is_empty());
    }
}
