//! Keys, the mouse, and starting things.
use super::{bar_shows, home, on_wayland, show_bar, wayland, x, Point, X};
use crate::act::pause;
use crate::state::{self, lock};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::ConnectionExt as _;

const SHIFT: u32 = 0xffe1;
const RETURN: u32 = 0xff0d;
const TAB: u32 = 0xff09;

/// When Meow last pressed Esc itself, so that it is not taken for the user's.
pub static OWN_ESC: Mutex<Option<Instant>> = Mutex::new(None);

/// Which key gives which sign, on the user's keyboard.
pub struct Keys {
    first: u8,
    each: usize,
    pub signs: Vec<u32>,
}

impl Keys {
    pub fn read(x: &X) -> Option<Keys> {
        let s = x.c.setup();
        let r = x.c.get_keyboard_mapping(s.min_keycode, s.max_keycode - s.min_keycode + 1).ok()?.reply().ok()?;
        Some(Keys { first: s.min_keycode, each: r.keysyms_per_keycode as usize, signs: r.keysyms })
    }

    pub fn at(&self, code: u8, level: usize) -> u32 {
        let i = (code as usize).wrapping_sub(self.first as usize).wrapping_mul(self.each).wrapping_add(level);
        if level < self.each { self.signs.get(i).copied().unwrap_or(0) } else { 0 }
    }

    /// The key for a sign, and whether Shift goes with it.
    pub fn find(&self, sign: u32) -> Option<(u8, bool)> {
        (0..2.min(self.each)).find_map(|level| {
            let i = self.signs.chunks(self.each).position(|k| k.get(level) == Some(&sign))?;
            Some((self.first + i as u8, level == 1))
        })
    }

    /// A key that gives nothing.
    fn free(&self) -> Option<u8> {
        self.signs.chunks(self.each).rposition(|k| k.iter().all(|s| *s == 0)).map(|i| self.first + i as u8)
    }
}

/// The number X11 has for a character.
pub fn sign_of(c: char) -> u32 {
    let n = c as u32;
    if (0x20..0x7f).contains(&n) || (0xa0..0x100).contains(&n) { n } else { 0x0100_0000 | n }
}

/// "ctrl+shift+s" as signs, modifiers first.
pub fn parse_keys(s: &str) -> Result<Vec<u32>, String> {
    let s = s.trim().to_lowercase();
    let parts: Vec<&str> = if s == "+" { vec!["+"] } else { s.split('+').map(str::trim).collect() };
    parts.into_iter().map(|p| {
        Ok(match p {
            "ctrl" | "control" => 0xffe3,
            "alt" => 0xffe9,
            "shift" => SHIFT,
            "win" | "windows" | "super" => 0xffeb,
            "enter" | "return" => RETURN,
            "esc" | "escape" => 0xff1b,
            "tab" => TAB,
            "space" => 0x20,
            "backspace" => 0xff08,
            "delete" | "del" => 0xffff,
            "insert" => 0xff63,
            "home" => 0xff50,
            "end" => 0xff57,
            "pageup" => 0xff55,
            "pagedown" => 0xff56,
            "up" => 0xff52,
            "down" => 0xff54,
            "left" => 0xff51,
            "right" => 0xff53,
            "plus" => '+' as u32,
            "minus" => '-' as u32,
            "playpause" => 0x1008_ff14,
            "nexttrack" => 0x1008_ff17,
            "previoustrack" => 0x1008_ff16,
            "volumeup" => 0x1008_ff13,
            "volumedown" => 0x1008_ff11,
            "mute" => 0x1008_ff12,
            _ => {
                if let Some(n) = p.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=12).contains(n)) {
                    return Ok(0xffbe + n - 1);
                }
                let mut c = p.chars();
                let (Some(ch), None) = (c.next(), c.next()) else { return Err(format!("unknown key \"{p}\"")) };
                sign_of(ch)
            }
        })
    }).collect()
}

fn fake(x: &X, kind: u8, code: u8) -> Result<(), String> {
    x.c.xtest_fake_input(kind, code, 0, x11rb::NONE, 0, 0, 0).map(drop).map_err(|e| e.to_string())
}

/// Presses keys together. A sign the keyboard does not have is put on a free key first.
fn strike(x: &X, keys: &Keys, lent: &mut Option<(u8, u32)>, signs: &[u32]) -> Result<(), String> {
    let mut codes = vec![];
    for s in signs {
        let (code, shifted) = match (keys.find(*s), *lent) {
            (Some(k), _) => k,
            (None, Some((code, now))) if now == *s => (code, false),
            _ => {
                let code = lent.map(|l| l.0).or_else(|| keys.free()).ok_or("the keyboard has no key for that")?;
                std::thread::sleep(Duration::from_millis(30)); // The last sign has to be read before the key changes.
                x.c.change_keyboard_mapping(1, code, keys.each as u8, &vec![*s; keys.each]).map_err(|e| e.to_string())?;
                x.settle();
                std::thread::sleep(Duration::from_millis(40));
                *lent = Some((code, *s));
                (code, false)
            }
        };
        if shifted && !signs.contains(&SHIFT) {
            if let Some((c, _)) = keys.find(SHIFT) {
                codes.insert(0, c);
            }
        }
        codes.push(code);
    }
    if signs.contains(&0xff1b) {
        *lock(&OWN_ESC) = Some(Instant::now());
    }
    for c in &codes {
        fake(x, KEY_PRESS_EVENT, *c)?;
    }
    for c in codes.iter().rev() {
        fake(x, KEY_RELEASE_EVENT, *c)?;
    }
    x.settle();
    Ok(())
}

fn give_back(x: &X, keys: &Keys, lent: Option<(u8, u32)>) {
    if let Some((code, _)) = lent {
        std::thread::sleep(Duration::from_millis(120));
        let _ = x.c.change_keyboard_mapping(1, code, keys.each as u8, &vec![0; keys.each]);
        x.settle();
    }
}

pub fn press(signs: &[u32]) -> Result<(), String> {
    if on_wayland() {
        return wayland::strike(signs);
    }
    let x = x()?;
    let keys = Keys::read(x).ok_or("the keyboard can't be read")?;
    let mut lent = None;
    let r = strike(x, &keys, &mut lent, signs);
    give_back(x, &keys, lent);
    r
}

pub fn type_text(s: &str) -> Result<(), String> {
    if on_wayland() {
        return wayland::type_text(s);
    }
    let x = x()?;
    let keys = Keys::read(x).ok_or("the keyboard can't be read")?;
    let mut lent = None;
    let mut out = Ok(());
    for ch in s.replace("\r\n", "\n").chars() {
        if state::cancelled() {
            out = Err("stopped".into());
            break;
        }
        // A plain Enter would send a half-written message in chat apps.
        out = match ch {
            '\n' => strike(x, &keys, &mut lent, &[SHIFT, RETURN]),
            '\t' => strike(x, &keys, &mut lent, &[TAB]),
            _ => strike(x, &keys, &mut lent, &[sign_of(ch)]),
        };
        if out.is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    give_back(x, &keys, lent);
    out
}

/// Runs `f` with Meow's own bar out of the way if it covers that point.
pub fn without_bar(p: Point, f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let at = if on_wayland() { x().map_or(p, |x| wayland::for_x11(x, p)) } else { p };
    let covers = bar_shows() && lock(&super::ui::BODY).has(at);
    if covers {
        show_bar(false);
        pause(60);
    }
    let out = f();
    if covers {
        pause(60);
        show_bar(true);
    }
    out
}

fn move_to(x: &X, p: Point) -> Result<(), String> {
    x.c.warp_pointer(x11rb::NONE, x.root, 0, 0, 0, 0, p.x as i16, p.y as i16).map_err(|e| e.to_string())?;
    x.settle();
    Ok(())
}

pub fn click(p: Point, button: &str, times: u64) -> Result<(), String> {
    let b = if button == "right" { 3 } else { 1 };
    without_bar(p, || {
        if on_wayland() {
            wayland::move_to(p)?;
            pause(20);
            for _ in 0..times {
                wayland::button(button == "right")?;
                std::thread::sleep(Duration::from_millis(30));
            }
            return Ok(());
        }
        let x = x()?;
        move_to(x, p)?;
        pause(20);
        for _ in 0..times {
            fake(x, BUTTON_PRESS_EVENT, b)?;
            fake(x, BUTTON_RELEASE_EVENT, b)?;
            x.settle();
            std::thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    })
}

/// Turns the wheel at this point, up if `n` is above zero.
pub fn scroll(p: Point, n: i32) -> Result<(), String> {
    if on_wayland() {
        wayland::move_to(p)?;
        for _ in 0..n.abs() {
            wayland::wheel(n > 0)?;
            std::thread::sleep(Duration::from_millis(8));
        }
        return Ok(());
    }
    let x = x()?;
    move_to(x, p)?;
    for _ in 0..n.abs() {
        let b = if n > 0 { 4 } else { 5 };
        fake(x, BUTTON_PRESS_EVENT, b)?;
        fake(x, BUTTON_RELEASE_EVENT, b)?;
        x.settle();
        std::thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}

fn app_folders() -> Vec<PathBuf> {
    let own = std::env::var_os("XDG_DATA_HOME").map_or_else(|| home().join(".local/share"), PathBuf::from);
    let all = std::env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or("/usr/local/share:/usr/share".into());
    let more = [home().join(".local/share/flatpak/exports/share"), "/var/lib/flatpak/exports/share".into(), "/var/lib/snapd/desktop".into()];
    let mut out: Vec<PathBuf> = vec![];
    for d in std::iter::once(own).chain(all.split(':').map(PathBuf::from)).chain(more) {
        let d = d.join("applications");
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// The lines of the main part of an app's entry.
fn entry(text: &str) -> impl Fn(&str) -> Option<String> + '_ {
    move |key| {
        text.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('['))
            .find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_string()))
    }
}

/// Name and file of every app that a menu would show.
pub fn apps() -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = vec![];
    for f in app_folders().iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten().map(|f| f.path()) {
        let Some(text) = f.extension().filter(|e| *e == "desktop").and_then(|_| std::fs::read_to_string(&f).ok()) else { continue };
        let get = entry(&text);
        let on = |k: &str| get(k).as_deref() == Some("true");
        if let (Some(name), Some(_), false) = (get("Name"), get("Exec"), on("NoDisplay") || on("Hidden") || on("Terminal")) {
            if !out.iter().any(|o| o.0 == name) {
                out.push((name, f.to_string_lossy().to_string()));
            }
        }
    }
    Ok(out)
}

/// An Exec line in its words, without the places for files.
fn words(exec: &str) -> Vec<String> {
    let (mut out, mut now, mut quoted, mut any) = (vec![], String::new(), false, false);
    let mut c = exec.chars().peekable();
    while let Some(ch) = c.next() {
        match ch {
            '"' => (quoted, any) = (!quoted, true),
            '\\' if quoted => now.extend(c.next()),
            '%' => {
                if c.next() == Some('%') {
                    now.push('%');
                }
            }
            ' ' if !quoted => {
                if any || !now.is_empty() {
                    out.push(std::mem::take(&mut now));
                }
                any = false;
            }
            _ => now.push(ch),
        }
    }
    if any || !now.is_empty() {
        out.push(now);
    }
    out
}

/// Starts something that goes on without Meow.
fn launch(program: &str, args: &[String]) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(program);
    c.args(args).process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).current_dir(home());
    let mut child = c.spawn().map_err(|e| format!("{program} did not start: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub fn find_program(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).map(|d| d.join(name)).find(|p| p.is_file())
}

/// Browsers like Chrome only tell what is on a page when they are asked to at the start.
const TELL_ALL: &str = "--force-renderer-accessibility";
const CHROMES: [&str; 6] = ["google-chrome-stable", "google-chrome", "chromium", "chromium-browser", "microsoft-edge", "brave-browser"];

/// The id is a file from the system's own list, never from Claude.
pub fn start_app(id: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(id).map_err(|e| e.to_string())?;
    let mut w = words(&entry(&text)("Exec").ok_or("that app can't be started")?);
    if w.is_empty() {
        return Err("that app can't be started".into());
    }
    let program = w.remove(0);
    if CHROMES.iter().any(|c| Path::new(&program).file_name().is_some_and(|n| n == *c)) {
        w.push(TELL_ALL.into());
    }
    launch(&program, &w)
}

/// Chrome or one of its kind. Without it, whatever browser the desktop prefers.
pub fn open_url(url: &str) {
    if let Some(b) = CHROMES.iter().find_map(|c| find_program(c)) {
        if launch(&b.to_string_lossy(), &[TELL_ALL.into(), url.into()]).is_ok() {
            return;
        }
    }
    let _ = launch("xdg-open", &[url.into()]);
}

/// Opens a file in the user's own viewer.
pub fn open_file(file: &Path) -> bool {
    launch("xdg-open", &[file.to_string_lossy().to_string()]).is_ok()
}

/// Shows a file in its folder, marked if the file manager can do that.
pub fn show_in_folder(file: &Path) -> Result<(), String> {
    let shown = zbus::blocking::Connection::session().and_then(|c| {
        c.call_method(Some("org.freedesktop.FileManager1"), "/org/freedesktop/FileManager1", Some("org.freedesktop.FileManager1"), "ShowItems", &(vec![format!("file://{}", file.display())], ""))
    });
    if shown.is_ok() {
        return Ok(());
    }
    launch("xdg-open", &[file.parent().unwrap_or(file).to_string_lossy().to_string()])
}

/// What the user's viewer for such files is called, in lower case.
pub fn viewer(ending: &str) -> String {
    let kind = match ending { "mp4" => "video/mp4", "log" | "txt" => "text/plain", _ => "image/png" };
    let out = Command::new("xdg-mime").args(["query", "default", kind]).stdin(Stdio::null()).output();
    let name = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_end_matches(".desktop").to_lowercase()).unwrap_or_default();
    name.rsplit('.').next().unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(parse_keys("ctrl+s").unwrap(), [0xffe3, 's' as u32]);
        assert_eq!(parse_keys("Ctrl + Shift + Tab").unwrap(), [0xffe3, SHIFT, TAB]);
        assert_eq!(parse_keys("f5").unwrap(), [0xffc2]);
        assert_eq!(parse_keys("f").unwrap(), ['f' as u32]);
        assert!(parse_keys("banana").is_err() && parse_keys("").is_err());
        assert_eq!((sign_of('a'), sign_of('é'), sign_of('₹')), (0x61, 0xe9, 0x0100_20b9));
    }

    #[test]
    fn reads_app_entries() {
        let t = "[Desktop Entry]\nName=Text Editor\nName[de]=Editor\nExec=\"/opt/my editor/run\" --new %U\n[Desktop Action x]\nName=Other\n";
        assert_eq!(entry(t)("Name").unwrap(), "Text Editor");
        assert_eq!(words(&entry(t)("Exec").unwrap()), ["/opt/my editor/run", "--new"]);
        assert!(entry(t)("Terminal").is_none());
    }
}
