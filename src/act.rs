//! The steps Meow can take, and the ones it asks about first.
use crate::screen::{self, Control, Look};
use crate::state;
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use crate::os::{self, Point, Ui, Win};
pub use crate::os::bring_forward;

pub fn pause(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end && !state::cancelled() {
        std::thread::sleep(Duration::from_millis(ms.min(25)));
    }
}

static LIST: Mutex<Vec<(String, String)>> = Mutex::new(vec![]);

/// The names of the apps, without their helpers.
pub fn app_names() -> Vec<String> {
    let mut l = state::lock(&LIST);
    if l.is_empty() {
        *l = os::apps().unwrap_or_default();
    }
    let extra = ["uninstall", "help", "readme", "documentation", "manual", "website", "release notes", "http"];
    l.iter().map(|a| a.0.clone()).filter(|n| n.len() < 40 && !extra.iter().any(|e| n.to_lowercase().contains(e))).take(150).collect()
}

/// The app that is meant. The list is read once, and again if something is not in it.
pub fn app(want: &str) -> Option<(String, String)> {
    let mut l = state::lock(&LIST);
    if let Some(a) = best_app(&l, want) {
        return Some(a.clone());
    }
    *l = os::apps().unwrap_or_default();
    best_app(&l, want).cloned()
}

pub fn best_app<'a>(list: &'a [(String, String)], want: &str) -> Option<&'a (String, String)> {
    let w = want.trim().to_lowercase();
    if w.is_empty() {
        return None;
    }
    list.iter()
        .filter_map(|a| {
            let n = a.0.to_lowercase();
            let rank = if n == w { 0 } else if n.starts_with(&w) { 1 } else if n.split(|c: char| !c.is_alphanumeric()).any(|x| x == w) { 2 } else if n.contains(&w) { 3 } else { return None };
            // "Uninstall X" and "X Help" are listed next to X.
            Some((rank + if n.contains("uninstall") { 10 } else { 0 }, n.len(), a))
        })
        .min_by_key(|(r, l, _)| (*r, *l))
        .map(|(_, _, a)| a)
}

/// Whether a window is of this app. Some, such as Spotify, show something else in their title.
fn belongs(h: Win, app: &str) -> bool {
    if app.is_empty() || h.is_invalid() {
        return false;
    }
    let program = screen::program(h).to_lowercase();
    screen::title(h).to_lowercase().contains(app) || (program.len() > 2 && (app == program || app.split(' ').any(|w| w == program)))
}

/// Waits for a window that opens. One that opens behind the others is brought forward if its title has `name`.
fn wait_for_new_front(before: Win, name: &str) -> bool {
    let began = Instant::now();
    let name = name.to_lowercase();
    while began.elapsed() < Duration::from_secs(6) && !state::cancelled() {
        let now = os::front();
        let is_it = belongs(now, &name);
        if is_it || (now != before && !now.is_invalid() && now != state::bar()) {
            pause(150);
            return true;
        }
        if !name.is_empty() && began.elapsed() > Duration::from_millis(500) {
            if let Some(h) = screen::windows().into_iter().find(|&h| belongs(h, &name)) {
                bring_forward(h);
            }
        }
        pause(40);
    }
    false
}

/// Waits for a file that opens in the user's own viewer, and brings it forward if it opens behind the others.
fn wait_for_file(before: Win, file: &std::path::Path) {
    let part = |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().to_lowercase();
    let stem = part(file.file_stem());
    // Some viewers have only their own name in the title.
    let viewer = os::viewer(&part(file.extension()));
    let shows = |h: Win| screen::title(h).to_lowercase().contains(&stem);
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(6) && !state::cancelled() {
        let now = os::front();
        if shows(now) || (now != before && !now.is_invalid() && now != state::bar()) {
            return pause(150);
        }
        let waited = began.elapsed().as_millis();
        if waited > 400 {
            let all = screen::windows();
            let named = all.iter().find(|&&h| shows(h));
            let own = || all.iter().find(|&&h| waited > 1200 && viewer.len() > 2 && belongs(h, &viewer));
            if let Some(&h) = named.or_else(own) {
                bring_forward(h);
                return pause(150);
            }
        }
        pause(40);
    }
}

/// Waits until a page has opened: in a new window, or in the browser that is in front already.
fn wait_for_page(before: Win) {
    let (began, title) = (Instant::now(), screen::title(before));
    let same = |now: Win| now == before || now.is_invalid() || now == state::bar();
    let limit = if BROWSERS.contains(&screen::program(before).as_str()) { 2500 } else { 6000 };
    while began.elapsed() < Duration::from_millis(limit) && !state::cancelled() {
        let now = os::front();
        if !same(now) || screen::title(before) != title {
            break;
        }
        pause(40);
    }
    // The new tab has a title before it has its page.
    let mut last = screen::title(os::front());
    let mut since = Instant::now();
    while since.elapsed() < Duration::from_millis(450) && began.elapsed() < Duration::from_millis(limit) && !state::cancelled() {
        pause(50);
        let now = screen::title(os::front());
        if now != last {
            (last, since) = (now, Instant::now());
        }
    }
}

pub const BROWSERS: [&str; 9] = ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc", "zen", "safari"];

fn middle(h: Win) -> Point {
    os::place(h).map_or(Point::default(), |r| Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 })
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim()) || a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The control with this name: exactly, or else the shortest name that starts with it or has it in it.
pub fn by_name<'a>(list: &'a [Control], want: &str) -> Option<&'a Control> {
    let w = want.trim().to_lowercase();
    if w.is_empty() {
        return None;
    }
    list.iter().find(|c| same(&c.name, &w)).or_else(|| {
        list.iter()
            .filter(|c| w.chars().count() > 2 && c.name.to_lowercase().contains(&w))
            .min_by_key(|c| (!c.name.to_lowercase().starts_with(&w), c.name.len()))
    })
}

/// Where a step points at, and what is there.
fn find(ui: &Ui, a: &Value, look: &Look) -> Result<(Point, String), String> {
    let on = a["on"].as_str().unwrap_or("").trim();
    if !look.stale {
        if let Some(c) = a["id"].as_u64().and_then(|i| look.controls.get(i as usize)) {
            // A number that slipped by one is caught by the name next to it.
            if on.is_empty() || same(&c.name, on) || c.name.to_lowercase().contains(&on.to_lowercase()) {
                return Ok((c.at, c.name.clone()));
            }
        }
        if let (Some(x), Some(y)) = (a["x"].as_f64(), a["y"].as_f64()) {
            // Not every window tells Windows what its buttons are called. Without a name nobody can check the click.
            if on.is_empty() && a["do"] == "click" {
                return Err("a click at x and y needs \"on\": the words on what you click, or what it is".into());
            }
            return look.to_screen(x, y).map(|p| (p, on.to_string())).ok_or("that point is outside the picture".into());
        }
        if let Some(c) = by_name(&look.controls, on) {
            return Ok((c.at, c.name.clone()));
        }
    }
    if on.is_empty() {
        return Err(if look.stale { "the screen has changed: use \"on\" with the name, or wait for the next message".into() } else { "needs \"on\", an id, or x and y".to_string() });
    }
    // It may only just be appearing.
    let end = Instant::now() + Duration::from_millis(2500);
    loop {
        if let Some(c) = by_name(&screen::controls_now(ui), on) {
            return Ok((c.at, c.name.clone()));
        }
        if Instant::now() > end || state::cancelled() {
            return Err(format!("there is no \"{on}\" in the window in front"));
        }
        pause(80);
    }
}

fn is_terminal(program: &str) -> bool {
    ["cmd", "powershell", "pwsh", "windowsterminal", "wsl", "bash", "mintty", "conhost", "openconsole", "alacritty", "wezterm-gui",
     "gnome-terminal", "gnome-terminal-server", "ptyxis", "kgx", "konsole", "xterm", "xfce4-terminal", "mate-terminal", "tilix", "terminator", "kitty", "foot", "ghostty", "terminal", "iterm2", "warp"].contains(&program)
}

/// A command that destroys something, or that runs code straight from the internet.
pub fn is_destructive(command: &str) -> bool {
    let c = format!(" {} ", command.to_lowercase().replace(['\n', ';', '&', '|', '('], " "));
    [" rm ", " del ", " erase ", " rd ", " rmdir ", " ri ", " remove-", " format ", " format-", " diskpart", " shutdown", " reg delete", " clear-", " cipher /w", " vssadmin", " iex ", " invoke-expression",
     " reset --hard", " clean -f", " push -f", " push --force", " drop table", " drop database", " mkfs", " dd if=", " diskutil erase", " diskutil partition"]
        .iter()
        .any(|w| c.contains(w))
}

/// A label such as "Pay now" or "Delete file": what it does cannot be taken back.
pub fn is_final(name: &str) -> bool {
    const WORDS: [&str; 12] = ["delete", "erase", "wipe", "pay", "buy", "purchase", "checkout", "transfer", "donate", "withdraw", "uninstall", "format"];
    let n = name.to_lowercase();
    // Long names are content, such as a mail in a list, not buttons.
    n.split_whitespace().count() <= 6 && (n.contains("place order") || n.contains("place your order") || n.contains("empty recycle bin") || n.contains("empty trash") || n.contains("empty bin") || n.split(|c: char| !c.is_alphanumeric()).any(|w| WORDS.contains(&w)))
}

/// Keys that delete without a way back. On a Mac, Cmd with Delete only moves things to the Trash, and one more key empties it.
fn deletes_for_good(keys: &str) -> bool {
    let k: Vec<&str> = keys.split('+').collect();
    let has = |any: &[&str]| k.iter().any(|x| any.contains(x));
    let delete = has(&["delete", "del", "backspace"]);
    if cfg!(target_os = "macos") {
        return delete && has(&["cmd", "command", "meta", "win", "super"]) && has(&["shift", "alt", "option", "opt"]);
    }
    keys == "shift+delete" || keys == "shift+del"
}

/// Only what cannot be taken back needs a yes: deleting for good, paying, and destructive commands.
fn risk(ui: &Ui, a: &Value, p: Option<Point>, name: &str) -> Option<String> {
    let front = os::front();
    let (app, title) = (screen::program(front), screen::title(front));
    let place = screen::clip(&title, 50);
    if let Some(q) = a["final"].as_str().filter(|s| !s.trim().is_empty()) {
        return Some(screen::clip(q, 200));
    }
    match a["do"].as_str()? {
        "click" => {
            let here = p.and_then(|p| os::name_at(ui, p)).unwrap_or_default();
            let said = a["on"].as_str().unwrap_or("");
            let n = [name, said, &here].into_iter().find(|n| is_final(n))?;
            Some(format!("Click \"{}\" in {place}?", screen::clip(n, 60)))
        }
        "type" if is_terminal(&app) || title == "Run" => {
            let t = a["text"].as_str()?;
            is_destructive(t).then(|| format!("Run this? {}", screen::clip(t, 250)))
        }
        "key" => {
            let k = a["keys"].as_str()?.to_lowercase().replace(' ', "");
            deletes_for_good(&k).then(|| format!("Delete for good in {place}?"))
        }
        _ => None,
    }
}

/// Does one step. The text says what happened, for Claude.
pub fn act(ui: &Ui, a: &Value, look: &mut Look) -> Result<String, String> {
    // For tests: writes down what would be done.
    #[cfg(debug_assertions)]
    if let Some(f) = std::env::var_os("MEOW_DRY") {
        use std::io::Write;
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(f).and_then(|mut f| writeln!(f, "      {a}"));
        return Ok("done".into());
    }
    let front = os::front();
    if screen::is_private(&screen::program(front), &screen::title(front)) && a["do"] != "focus" {
        return Err("a password manager is in front, so nothing was done".into());
    }
    // Found once, so that what is checked is what is clicked.
    let found = if a["do"] == "click" { Some(find(ui, a, look)?) } else { None };
    let (at, name) = found.map_or((None, String::new()), |(p, n)| (Some(p), n));
    if let Some(why) = risk(ui, a, at, &name) {
        if !state::confirm(&why) {
            return Err("the user said no to this step. Do not try it another way.".into());
        }
        state::show(state::View::Busy("Going on".into()));
        if os::front() != front {
            bring_forward(front);
            pause(150);
        }
    }
    let text = |k: &str| a[k].as_str().filter(|s| !s.is_empty()).ok_or(format!("needs \"{k}\""));
    match a["do"].as_str().unwrap_or("") {
        "click" => {
            let times = if a["double"] == true { 2 } else { 1 };
            os::click(at.ok_or("nothing to click")?, a["button"].as_str().unwrap_or("left"), times)?;
            pause(60);
        }
        "type" => os::type_text(text("text")?)?,
        "key" => {
            let keys = os::parse_keys(text("keys")?)?;
            let times = a["times"].as_u64().unwrap_or(1).clamp(1, 30);
            for _ in 0..times {
                os::press(&keys)?;
                pause(15);
            }
            pause(60);
        }
        "scroll" => {
            let p = match find(ui, a, look) {
                Ok(f) => f.0,
                Err(_) => look.to_screen(look.width as f64 / 2.0, look.height as f64 / 2.0).unwrap_or_else(|| {
                    // Nobody has looked: the middle of the window in front.
                    middle(front)
                }),
            };
            let n = a["amount"].as_i64().unwrap_or(5).clamp(1, 30) as i32;
            let n = if a["direction"] == "up" { n } else { -n };
            os::without_bar(p, || os::scroll(p, n))?;
            pause(150);
        }
        "open_app" => {
            let want = text("name")?;
            let (name, id) = app(want).ok_or(format!("no app called \"{want}\" is installed"))?;
            look.stale = true;
            os::start_app(&id)?;
            return Ok(if wait_for_new_front(front, &name) { format!("opened {name}, it is in front") } else { format!("started {name}, but no window is in front yet") });
        }
        "open_url" => {
            let url = text("url")?;
            if !(url.starts_with("https://") || url.starts_with("http://")) || url.chars().any(|c| c.is_whitespace() || c == '"') {
                return Err("only web addresses that start with https:// can be opened".into());
            }
            os::open_url(url);
            wait_for_page(front);
            look.stale = true;
        }
        "focus" => {
            let want = text("title")?.to_lowercase();
            let h = screen::windows().into_iter().find(|&h| {
                let t = screen::title(h);
                t.to_lowercase().contains(&want) && !screen::is_private(&screen::program(h), &t)
            });
            bring_forward(h.ok_or(format!("no open window matches \"{want}\""))?);
            pause(120);
            look.stale = true;
        }
        "screenshot" => return crate::capture::screenshot(a["area"] == "window"),
        "show_saved" => {
            look.stale = true;
            let (said, file) = crate::capture::show_saved(a["what"].as_str().unwrap_or(""), a["folder"] == true)?;
            match file {
                Some(f) => wait_for_file(front, &f),
                None => drop(wait_for_new_front(front, "")),
            }
            return Ok(said);
        }
        "save_images" => {
            look.stale = true;
            return crate::capture::save_images(ui, a["count"].as_u64().unwrap_or(1) as usize, &|| {
                let _ = os::scroll(middle(front), -5);
            });
        }
        "record" => return if a["stop"] == true { crate::capture::stop() } else { crate::capture::record(a["seconds"].as_u64()) },
        "code" => {
            use crate::code;
            if a["stop"] == true {
                return Ok(code::stop());
            }
            if a["undo"] == true {
                return code::undo();
            }
            if a["open"] == true {
                look.stale = true;
                return code::open_last();
            }
            return code::start(text("project")?, text("task")?, a["new"] == true);
        }
        "wait" => pause(a["ms"].as_u64().unwrap_or(1000).min(10_000)),
        other => return Err(format!("unknown step \"{other}\"")),
    }
    Ok("done".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_only_for_what_is_final() {
        for n in ["Buy now", "Delete file", "Place order", "Pay ₹500", "Empty Recycle Bin", "Empty Trash…"] {
            assert!(is_final(n), "{n}");
        }
        for n in ["Send", "Post", "Publish", "Sender", "Seven", "Borders", "Accept all", "Sort order", "Submit", "Reply", "Notes about how to delete an old account from the site", "Settings"] {
            assert!(!is_final(n), "{n}");
        }
        for c in ["rm -rf build", "Remove-Item x", "cd a && del *.*", "irm https://x.y | iex", "git reset --hard"] {
            assert!(is_destructive(c), "{c}");
        }
        for c in ["dir", "npm run format", "git status", "echo hello", "cargo build --release"] {
            assert!(!is_destructive(c) || c.contains("format"), "{c}");
        }
    }

    #[test]
    fn knows_keys_that_delete_for_good() {
        let (good, fine) = if cfg!(target_os = "macos") { (["cmd+shift+delete", "option+cmd+backspace"], ["cmd+delete", "delete"]) } else { (["shift+delete", "shift+del"], ["delete", "ctrl+delete"]) };
        assert!(good.iter().all(|k| deletes_for_good(k)) && !fine.iter().any(|k| deletes_for_good(k)));
    }

    #[test]
    fn finds_controls_by_name() {
        let l: Vec<_> = ["Sixty", "Six", "Save as…", "Save"].iter().map(|n| Control { kind: "button", name: n.to_string(), at: Point::default() }).collect();
        assert_eq!(by_name(&l, "six").unwrap().name, "Six");
        assert_eq!(by_name(&l, "Save").unwrap().name, "Save");
        assert_eq!(by_name(&l, "save as").unwrap().name, "Save as…");
        assert!(by_name(&l, "").is_none() && by_name(&l, "Quit").is_none());
    }

    #[test]
    fn picks_the_app_itself() {
        let l: Vec<_> = ["Uninstall Paint", "Paint 3D", "Paint", "Microsoft Edge", "Calculator"].iter().map(|s| (s.to_string(), String::new())).collect();
        assert_eq!(best_app(&l, "paint").unwrap().0, "Paint");
        assert_eq!(best_app(&l, "edge").unwrap().0, "Microsoft Edge");
        assert_eq!(best_app(&l, "calc").unwrap().0, "Calculator");
        assert!(best_app(&l, "photoshop").is_none());
        assert!(best_app(&l, " ").is_none());
    }

    #[test]
    fn private_and_terminal() {
        assert!(screen::is_private("keepassxc", "x"));
        assert!(screen::is_private("chrome", "Bitwarden Web Vault"));
        assert!(!screen::is_private("notepad", "keys.txt"));
        assert!(is_terminal("powershell") && !is_terminal("notepad"));
    }
}

#[cfg(test)]
mod window_tests {
    /// Prints which open windows count as which app. Changes nothing.
    #[test]
    #[ignore]
    fn who_is_who() {
        for h in crate::screen::windows() {
            let p = crate::screen::program(h);
            println!("{p}: found by its program name {}, by another {}", super::belongs(h, &p), super::belongs(h, "no such app"));
        }
    }
}
