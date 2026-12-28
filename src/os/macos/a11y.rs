//! The controls in a window, through Accessibility, which screen readers use as well.
use super::cf::{CGPoint, CGRect, CGSize, Cf, Ref};
use super::{front, monitor_at, pid_of, place, program, Point, Rect, Win};
use crate::screen::{clip, Control, Found, MAX_CONTROLS, MAX_TEXTS};
use crate::state::lock;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementCopyAttributeValue(e: Ref, what: Ref, to: *mut Ref) -> i32;
    fn AXUIElementCopyMultipleAttributeValues(e: Ref, what: Ref, options: u32, to: *mut Ref) -> i32;
    fn AXUIElementSetAttributeValue(e: Ref, what: Ref, v: Ref) -> i32;
    fn AXUIElementPerformAction(e: Ref, what: Ref) -> i32;
    fn AXUIElementCopyElementAtPosition(app: Ref, x: f32, y: f32, to: *mut Ref) -> i32;
    fn AXUIElementSetMessagingTimeout(e: Ref, seconds: f32) -> i32;
    fn AXValueGetValue(v: Ref, kind: u32, to: *mut c_void) -> u8;
    fn AXValueGetTypeID() -> usize;
    /// The number of a window. Not documented, but window managers have relied on it for many years.
    fn _AXUIElementGetWindow(e: Ref, to: *mut u32) -> i32;
}

/// As many as are looked at in one window, and for how long.
const MAX_NODES: usize = 2500;
const MAX_TIME: Duration = Duration::from_millis(1500);

const NOT_ALLOWED: &str = "I am not allowed to click and type. Open System Settings, Privacy & Security, Accessibility, and turn on Meow";

/// Whether the user lets Meow operate the computer.
pub fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

pub fn may_act() -> Result<(), String> {
    if trusted() { Ok(()) } else { Err(NOT_ALLOWED.into()) }
}

/// There is nothing to keep: every program is asked by itself.
#[derive(Clone)]
pub struct Ui;

pub fn automation() -> Result<Ui, String> {
    super::warm_up();
    Ok(Ui)
}

fn get(e: &Cf, what: &str) -> Option<Cf> {
    let mut v: Ref = std::ptr::null();
    let r = unsafe { AXUIElementCopyAttributeValue(e.raw(), Cf::string(what).raw(), &mut v) };
    Cf::own(v).filter(|_| r == 0)
}

fn app(pid: i32) -> Option<Cf> {
    let a = Cf::own(unsafe { AXUIElementCreateApplication(pid) })?;
    // A program that hangs must not take Meow along.
    unsafe { AXUIElementSetMessagingTimeout(a.raw(), 0.6) };
    Some(a)
}

fn number_of(w: &Cf) -> Option<u32> {
    let mut n = 0;
    (unsafe { _AXUIElementGetWindow(w.raw(), &mut n) } == 0 && n != 0).then_some(n)
}

fn window_of(app: &Cf, id: u32) -> Option<Cf> {
    get(app, "AXFocusedWindow").filter(|w| number_of(w) == Some(id)).or_else(|| get(app, "AXWindows")?.items().into_iter().find(|w| number_of(w) == Some(id)))
}

/// The window of a program that has the keyboard.
pub fn focused_window(pid: i32) -> Option<u32> {
    if !trusted() {
        return None;
    }
    number_of(&get(&app(pid)?, "AXFocusedWindow")?)
}

pub fn window_title(pid: i32, id: u32) -> Option<String> {
    if !trusted() {
        return None;
    }
    get(&window_of(&app(pid)?, id)?, "AXTitle")?.text()
}

/// Brings a program to the front, with this window on top.
pub fn raise(pid: i32, h: Win) {
    let Some(a) = app(pid).filter(|_| trusted()) else { return };
    unsafe {
        if let Some(w) = (h.0 > 0).then(|| window_of(&a, h.0 as u32)).flatten() {
            AXUIElementSetAttributeValue(w.raw(), Cf::string("AXMain").raw(), Cf::yes().raw());
            AXUIElementPerformAction(w.raw(), Cf::string("AXRaise").raw());
        }
        AXUIElementSetAttributeValue(a.raw(), Cf::string("AXFrontmost").raw(), Cf::yes().raw());
    }
}

/// Browsers, and apps made like them, only tell what is on a page once someone asks for it.
fn tell_all(a: &Cf, pid: i32, program: &str) {
    static ASKED: Mutex<Vec<i32>> = Mutex::new(vec![]);
    let mut asked = lock(&ASKED);
    if asked.contains(&pid) {
        return;
    }
    asked.push(pid);
    drop(asked);
    let chrome = ["chrome", "msedge", "brave", "vivaldi", "opera", "arc"].contains(&program);
    let what = if chrome { "AXEnhancedUserInterface" } else { "AXManualAccessibility" };
    let new = unsafe { AXUIElementSetAttributeValue(a.raw(), Cf::string(what).raw(), Cf::yes().raw()) } == 0;
    if new {
        std::thread::sleep(Duration::from_millis(if chrome { 350 } else { 200 })); // It puts it together now.
    }
}

struct Node {
    role: String,
    sub: String,
    name: String,
    value: String,
    /// What it says about itself when it has no name.
    hint: String,
    /// What it lies in, by its place in the list.
    parent: usize,
    place: Rect,
}

const ASKED: [&str; 11] = ["AXRole", "AXSubrole", "AXTitle", "AXDescription", "AXValue", "AXPosition", "AXSize", "AXHelp", "AXPlaceholderValue", "AXSelected", "AXChildren"];

fn asked() -> &'static Cf {
    static NAMES: std::sync::OnceLock<Cf> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| Cf::array(&ASKED.map(Cf::string)))
}

/// All about one part, asked in one go. Also whether it is chosen, and what lies in it.
fn read(e: &Cf, parent: usize) -> Option<(Node, bool, Vec<Cf>)> {
    let mut all: Ref = std::ptr::null();
    if unsafe { AXUIElementCopyMultipleAttributeValues(e.raw(), asked().raw(), 0, &mut all) } != 0 {
        return None;
    }
    let v = Cf::own(all)?.items();
    if v.len() < ASKED.len() {
        return None;
    }
    let text = |i: usize| v[i].text().unwrap_or_default();
    let mut r = CGRect::default();
    unsafe {
        // What is missing comes as an error in the same wrapping, which these don't take.
        if v[5].is_type(AXValueGetTypeID()) {
            AXValueGetValue(v[5].raw(), 1, &mut r.at as *mut CGPoint as *mut c_void);
        }
        if v[6].is_type(AXValueGetTypeID()) {
            AXValueGetValue(v[6].raw(), 2, &mut r.size as *mut CGSize as *mut c_void);
        }
    }
    let (title, about) = (text(2), text(3));
    let role = text(0);
    let value = if matches!(role.as_str(), "AXCheckBox" | "AXRadioButton") {
        v[4].number().map_or(String::new(), |n| if n > 0.0 { "on" } else { "off" }.into())
    } else {
        v[4].text().unwrap_or_default()
    };
    let hint = [text(7), text(8)].into_iter().find(|t| !t.trim().is_empty()).unwrap_or_default();
    let name = if title.trim().is_empty() { about } else { title };
    let place = if r.at.x.is_finite() && r.at.y.is_finite() { r.rect() } else { Rect::default() };
    Some((Node { sub: text(1), role, name, value, hint, parent, place }, v[9].number() == Some(1.0), v[10].items()))
}

fn kind_of(n: &Node) -> Option<&'static str> {
    Some(match (n.role.as_str(), n.sub.as_str()) {
        ("AXRadioButton", "AXTabButton") | ("AXButton", "AXTabButton") => "tab",
        ("AXButton" | "AXMenuButton" | "AXDisclosureTriangle" | "AXDockItem", _) => "button",
        ("AXCheckBox", _) => "checkbox",
        ("AXPopUpButton", _) => "dropdown",
        ("AXTextField" | "AXTextArea" | "AXComboBox" | "AXSearchField", _) => "field",
        ("AXWebArea", _) => "document",
        ("AXLink", _) => "link",
        ("AXRow", "AXOutlineRow") => "tree item",
        ("AXRow" | "AXCell", _) => "item",
        ("AXMenuItem" | "AXMenuBarItem", _) => "menu item",
        ("AXRadioButton", _) => "option",
        ("AXSlider", _) => "slider",
        ("AXStaticText" | "AXHeading", _) => "text",
        _ => return None,
    })
}

fn is_password(n: &Node) -> bool {
    n.sub == "AXSecureTextField"
}

fn is_dialog(n: &Node) -> bool {
    n.role == "AXSheet" || matches!(n.sub.as_str(), "AXDialog" | "AXSystemDialog" | "AXApplicationDialog" | "AXApplicationAlertDialog")
}

/// Everything that shows in a window, from the outside in, and after it the menus of its program.
fn nodes(h: Win) -> Vec<Node> {
    let mut out: Vec<Node> = vec![];
    let Some((pid, a)) = pid_of(h).filter(|_| trusted()).and_then(|p| Some((p, app(p)?))) else { return out };
    tell_all(&a, pid, &program(h));
    let end = Instant::now() + MAX_TIME;
    let window = (h.0 > 0).then(|| window_of(&a, h.0 as u32)).flatten();
    let screen = super::area_of(h).unwrap_or_default();
    let area = place(h).unwrap_or(screen);

    // What lies outside the window can't be seen: long lists have most of their rows there.
    let gone = |r: &Rect, area: &Rect| r.right > r.left && r.bottom > r.top && (r.right <= area.left || r.left >= area.right || r.bottom <= area.top || r.top >= area.bottom);
    let mut walk = |from: Vec<Cf>, area: Rect, closed: bool| {
        let mut wait: VecDeque<(Cf, usize)> = from.into_iter().map(|e| (e, usize::MAX)).collect();
        while let Some((e, parent)) = wait.pop_front() {
            if out.len() >= MAX_NODES || Instant::now() > end {
                return;
            }
            let Some((n, chosen, kids)) = read(&e, parent) else { continue };
            if gone(&n.place, &area) {
                continue;
            }
            // A menu tells of all that is in it, even when it is closed.
            let shut = closed && n.role == "AXMenuBarItem" && !chosen || !closed && n.role == "AXMenu" && n.place.right - n.place.left < 3 || n.role == "AXMenuItem" && !chosen;
            let i = out.len();
            if !shut {
                wait.extend(kids.into_iter().map(|k| (k, i)));
            }
            out.push(n);
        }
    };
    // A menu that is open lies over everything.
    let open: Vec<Cf> = get(&a, "AXChildren").map(|c| c.items()).unwrap_or_default().into_iter().filter(|c| get(c, "AXRole").and_then(|r| r.text()).as_deref() == Some("AXMenu")).collect();
    walk(open, screen, false);
    walk(window.into_iter().collect(), area, false);
    walk(get(&a, "AXMenuBar").into_iter().collect(), screen, true);
    out
}

/// One after the other as one reads them: what lies in something comes right after it.
fn in_order(all: &[Node]) -> Vec<usize> {
    let mut kids: Vec<Vec<usize>> = vec![vec![]; all.len()];
    let mut tops = vec![];
    for (i, n) in all.iter().enumerate() {
        if n.parent < all.len() { kids[n.parent].push(i) } else { tops.push(i) }
    }
    let (mut out, mut stack) = (vec![], tops.into_iter().rev().collect::<Vec<_>>());
    while let Some(i) = stack.pop() {
        out.push(i);
        stack.extend(kids[i].iter().rev());
    }
    out
}

/// What something is called: by itself, or by the first words in it.
fn name_of(all: &[Node], i: usize) -> String {
    let n = &all[i];
    let own = |n: &Node| if kind_of(n) == Some("text") && n.name.trim().is_empty() { n.value.clone() } else { n.name.clone() };
    let name = own(n);
    if !name.trim().is_empty() {
        return name;
    }
    if matches!(kind_of(n), Some("field" | "document")) {
        return n.hint.clone();
    }
    // Rows and links have their words in a part of a part. A part always comes after what it lies in.
    let inside = |mut k: usize| (0..4).any(|_| { k = all[k].parent; k == i || k >= all.len() }) && k == i;
    let words: Vec<String> = (i + 1..all.len()).filter(|k| matches!(kind_of(&all[*k]), Some("text" | "field")) || all[*k].role == "AXImage").filter(|k| inside(*k)).map(|k| own(&all[k])).filter(|w| !w.trim().is_empty()).take(3).collect();
    if words.is_empty() { n.hint.clone() } else { words.join(" ") }
}

pub fn controls(_: &Ui, front: Win, area: Rect) -> Found {
    let mut f = Found::default();
    let all = nodes(front);
    for i in in_order(&all) {
        let (n, Some(kind)) = (&all[i], kind_of(&all[i])) else { continue };
        let r = n.place;
        let at = Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        if r.right - r.left < 3 || r.bottom - r.top < 3 || !area.has(at) {
            continue;
        }
        let name = clip(&name_of(&all, i), 90);
        // The label of a button, or a cell in a row, says the same as what it lies in.
        let (mut around, mut twice) = (n.parent, false);
        for _ in 0..4 {
            let Some(p) = all.get(around) else { break };
            twice |= matches!(kind_of(p), Some("button" | "checkbox" | "tab" | "link" | "menu item" | "option" | "dropdown" | "item" | "tree item")) && matches!(kind, "text" | "item") && clip(&name_of(&all, around), 90).contains(&name);
            around = p.parent;
        }
        if twice {
            continue;
        }
        if is_password(n) {
            f.passwords.push(r);
        }
        if kind == "text" {
            if !name.is_empty() && f.texts.len() < MAX_TEXTS && f.texts.last() != Some(&name) {
                f.texts.push(name);
            }
            continue;
        }
        if f.controls.len() < MAX_CONTROLS && (!name.is_empty() || matches!(kind, "field" | "document")) {
            f.controls.push(Control { kind, name, at });
            f.values.push(if !is_password(n) && matches!(kind, "field" | "checkbox" | "option" | "dropdown") { clip(&n.value.replace('\u{fffc}', " "), 200) } else { String::new() });
        }
    }
    f
}

/// The name of what is at this point.
pub fn name_at(_: &Ui, p: Point) -> Option<String> {
    let a = app(pid_of(front())?).filter(|_| trusted())?;
    let mut e: Ref = std::ptr::null();
    let r = unsafe { AXUIElementCopyElementAtPosition(a.raw(), p.x as f32, p.y as f32, &mut e) };
    let mut e = Cf::own(e).filter(|_| r == 0)?;
    // It may be the label or the picture in a button.
    let mut said = None;
    for _ in 0..4 {
        let (n, _, _) = read(&e, usize::MAX)?;
        let name = Some(if n.name.trim().is_empty() && kind_of(&n) == Some("text") { n.value.clone() } else { n.name.clone() }).filter(|t| !t.trim().is_empty());
        said = said.or(name.clone());
        if kind_of(&n).is_some_and(|k| k != "text") {
            return name.or(said);
        }
        e = get(&e, "AXParent")?;
    }
    said
}

/// The pictures of the window in front that can be seen whole, as one reads them: name and place.
/// An error if a popup lies over the page.
pub fn pictures(_: &Ui) -> Result<Vec<(String, Rect)>, String> {
    super::may_act()?;
    let h = front();
    let r = place(h).unwrap_or_default();
    let Some(area) = monitor_at(Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 }) else { return Ok(vec![]) };
    let all = nodes(h);
    // The page itself, without the bars of the browser around it.
    let page = all.iter().find(|n| n.role == "AXWebArea").map_or(r, |n| n.place);
    let view = Rect { left: page.left.max(area.left).max(r.left), top: page.top.max(area.top).max(r.top), right: page.right.min(area.right).min(r.right), bottom: page.bottom.min(area.bottom).min(r.bottom) };
    let middle = Point { x: (view.left + view.right) / 2, y: (view.top + view.bottom) / 2 };
    // The window itself may be a dialog.
    if all.iter().any(|n| n.parent != usize::MAX && is_dialog(n) && n.place.has(middle)) {
        return Err("a popup lies over the page. Close it first, then save the images".into());
    }
    let mut out: Vec<(String, Rect)> = vec![];
    // Safari leaves out a picture without a description. What is left of it is the link around it: no name, and nothing in it.
    let bare = |i: usize, n: &Node| n.role == "AXLink" && n.name.trim().is_empty() && n.value.trim().is_empty() && !all.iter().any(|k| k.parent == i);
    for (_, n) in all.iter().enumerate().filter(|(i, n)| n.role == "AXImage" || bare(*i, n)) {
        let r = n.place;
        let whole = r.left >= view.left - 2 && r.right <= view.right + 2 && r.top >= view.top - 2 && r.bottom <= view.bottom + 2;
        if r.right - r.left >= 110 && r.bottom - r.top >= 80 && whole && !out.iter().any(|o| o.1 == r) {
            out.push((n.name.clone(), r));
        }
    }
    out.sort_by_key(|o| ((o.1.top - view.top) / 120, o.1.left));
    Ok(out)
}
