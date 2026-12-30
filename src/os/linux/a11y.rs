//! The controls in a window, through AT-SPI, which screen readers use as well.
use super::{front, monitor_at, on_wayland, pid_of, place, title, wayland, x, Point, Rect, Win};
use crate::log;
use crate::screen::{clip, Control, Found, MAX_CONTROLS, MAX_TEXTS};
use crate::state::lock;
use futures_util::future::join_all;
use std::cell::RefCell;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::Connection;

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const COMPONENT: &str = "org.a11y.atspi.Component";
/// As many as are looked at in one window, and for how long.
const MAX_NODES: usize = 2500;
const MAX_TIME: Duration = Duration::from_millis(1500);
/// How many are asked about at once.
const AT_ONCE: usize = 150;

const SHOWING: u64 = 1 << 25;
const ACTIVE: u64 = 1 << 1;

/// Without AT-SPI there are only pictures to go by.
#[derive(Clone)]
pub struct Ui(Option<Connection>);

type Id = (String, OwnedObjectPath);

struct Node {
    id: Id,
    role: u32,
    /// What it lies in, by its place in the list.
    parent: usize,
    states: u64,
    name: String,
    place: Rect,
}

async fn call<B, T>(c: &Connection, id: &Id, iface: &str, what: &str, body: &B) -> Option<T>
where
    B: serde::ser::Serialize + zbus::zvariant::DynamicType,
    T: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    let m = c.call_method(Some(id.0.as_str()), &id.1, Some(iface), what, body).await.ok()?;
    m.body().deserialize::<T>().ok()
}

async fn text_property(c: &Connection, id: &Id, what: &str) -> String {
    let v: Option<OwnedValue> = call(c, id, "org.freedesktop.DBus.Properties", "Get", &(ACCESSIBLE, what)).await;
    v.and_then(|v| String::try_from(v).ok()).unwrap_or_default()
}

/// Gives up on something that takes too long.
async fn within<T>(d: Duration, f: impl std::future::Future<Output = T>) -> Option<T> {
    let f = std::pin::pin!(f);
    match futures_util::future::select(f, async_io::Timer::after(d)).await {
        futures_util::future::Either::Left((v, _)) => Some(v),
        _ => None,
    }
}

async fn connect() -> zbus::Result<Connection> {
    let session = Connection::session().await?;
    // Some programs only tell about themselves while someone wants to know.
    let on = zbus::zvariant::Value::from(true);
    let _ = session.call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.freedesktop.DBus.Properties"), "Set", &("org.a11y.Status", "IsEnabled", &on)).await;
    let m = session.call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &()).await?;
    let address: String = m.body().deserialize()?;
    zbus::connection::Builder::address(address.as_str())?.build().await
}

pub fn automation() -> Result<Ui, String> {
    static BUS: Mutex<Option<Connection>> = Mutex::new(None);
    static FAILED: Mutex<Option<Instant>> = Mutex::new(None);
    let mut bus = lock(&BUS);
    // After a failure it is tried again, but not each time.
    if bus.is_none() && lock(&FAILED).is_none_or(|t| t.elapsed().as_secs() > 60) {
        match async_io::block_on(within(Duration::from_secs(3), connect())) {
            Some(Ok(c)) => *bus = Some(c),
            e => {
                *lock(&FAILED) = Some(Instant::now());
                let why = e.and_then(Result::err).map_or("no answer".into(), |e| e.to_string());
                log::line(&format!("the names of controls are not available, only pictures: {why}"));
            }
        }
    }
    Ok(Ui(bus.clone()))
}

fn root() -> Id {
    ("org.a11y.atspi.Registry".into(), OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root").expect("a fixed path"))
}

async fn children(c: &Connection, id: &Id) -> Vec<Id> {
    call(c, id, ACCESSIBLE, "GetChildren", &()).await.unwrap_or_default()
}

async fn states(c: &Connection, id: &Id) -> u64 {
    let s: Vec<u32> = call(c, id, ACCESSIBLE, "GetState", &()).await.unwrap_or_default();
    s.first().copied().unwrap_or(0) as u64 | (s.get(1).copied().unwrap_or(0) as u64) << 32
}

/// Where something is: on the screen, or in its window.
async fn extents(c: &Connection, id: &Id, in_window: bool) -> Option<Rect> {
    let (x, y, w, h): (i32, i32, i32, i32) = call::<_, ((i32, i32, i32, i32),)>(c, id, COMPONENT, "GetExtents", &(in_window as u32,)).await?.0;
    Some(Rect { left: x, top: y, right: x + w, bottom: y + h })
}

/// Whether a program only knows places in its own window, as all with GTK 4 do.
async fn is_lost(c: &Connection, window: &Id) -> bool {
    let app: Id = (window.0.clone(), root().1);
    let get = |what: &'static str| {
        let app = &app;
        async move { call::<_, OwnedValue>(c, app, "org.freedesktop.DBus.Properties", "Get", &("org.a11y.atspi.Application", what)).await.and_then(|v| String::try_from(v).ok()).unwrap_or_default() }
    };
    let (kit, version) = futures_util::future::join(get("ToolkitName"), get("Version")).await;
    kit.eq_ignore_ascii_case("gtk") && version.split('.').next().and_then(|v| v.parse::<u32>().ok()).is_some_and(|v| v >= 4)
}

/// What AT-SPI knows of a window.
async fn window_of(c: &Connection, h: Win, name: &str) -> Option<Id> {
    let pid = pid_of(h);
    let apps = children(c, &root()).await;
    let bus: Id = ("org.freedesktop.DBus".into(), OwnedObjectPath::try_from("/org/freedesktop/DBus").ok()?);
    let of = join_all(apps.iter().map(|a| {
        let bus = &bus;
        async move { call::<_, u32>(c, bus, "org.freedesktop.DBus", "GetConnectionUnixProcessID", &(a.0.as_str(),)).await }
    })).await;
    let mut mine: Vec<Id> = apps.iter().zip(&of).filter(|(_, p)| pid.is_some() && **p == pid).map(|(a, _)| a.clone()).collect();
    let sure = !mine.is_empty();
    if !sure {
        mine = apps; // Programs in a box of their own have other numbers inside.
    }
    let wins: Vec<Id> = join_all(mine.iter().map(|a| children(c, a))).await.into_iter().flatten().collect();
    let about = join_all(wins.iter().map(|w| async move { (text_property(c, w, "Name").await, states(c, w).await) })).await;
    let find = |f: &dyn Fn(&(String, u64)) -> bool| about.iter().position(f);
    let i = find(&|a| a.0 == name && a.1 & ACTIVE != 0).or_else(|| find(&|a| a.0 == name))
        .or_else(|| if sure { find(&|a| a.1 & ACTIVE != 0).or_else(|| find(&|a| a.1 & SHOWING != 0)) } else { None })?;
    wins.into_iter().nth(i)
}

fn kind_of(role: u32) -> Option<&'static str> {
    Some(match role {
        43 | 62 | 129 => "button",
        7 | 130 => "checkbox",
        11 => "dropdown",
        40 | 52 | 60 | 61 | 76 | 77 | 79 => "field",
        82 | 92..=96 => "document",
        88 => "link",
        26 | 32 | 56 | 13 => "item",
        8 | 33 | 35 | 45 => "menu item",
        44 => "option",
        51 => "slider",
        37 => "tab",
        91 => "tree item",
        29 | 73 | 83 | 81 | 116 => "text",
        _ => return None,
    })
}

const IMAGE: u32 = 27;
const PASSWORD: u32 = 40;
const DIALOGS: [u32; 2] = [2, 16];

/// Everything that shows in a window, from the outside in.
async fn walk(c: &Connection, h: Win, out: &RefCell<Vec<Node>>) -> Option<()> {
    let outside = place(h)?;
    let top = window_of(c, h, &title(h)).await?;
    // Some toolkits do not know where on the screen they are. Then the place in the window has to do.
    let (seen, inside) = (extents(c, &top, false).await, extents(c, &top, true).await);
    let near = |r: &Rect| (r.left - outside.left).abs() < 60 && (r.top - outside.top).abs() < 60;
    // On Wayland no window knows, except those that use X11.
    let begins = if on_wayland() { wayland::inside(h, inside.map_or(0, |i| i.right - i.left)) } else { None };
    let in_window = begins.is_some() || !seen.is_some_and(|r| near(&r)) || is_lost(c, &top).await;
    // A shadow that the window draws itself counts to the window, but not to what is in it.
    let gap = x().ok().filter(|_| !on_wayland()).map(|x| x.numbers(h.0, x.atoms._GTK_FRAME_EXTENTS)).filter(|g| g.len() == 4 && inside.is_some_and(|i| i.right - i.left < outside.right - outside.left));
    let k = begins.map_or(1.0, |b| b.1);
    let (dx, dy) = if let Some((b, _)) = begins { (b.x, b.y) } else if !in_window { (0, 0) } else { (outside.left + gap.as_ref().map_or(0, |g| g[0] as i32), outside.top + gap.as_ref().map_or(0, |g| g[2] as i32)) };

    let mut level: Vec<(Id, usize)> = vec![(top, usize::MAX)];
    let mut first = true;
    while !level.is_empty() && out.borrow().len() < MAX_NODES {
        let mut next = vec![];
        for part in level.chunks(AT_ONCE) {
            let got = join_all(part.iter().map(|(id, parent)| async move {
                let what = async {
                    let role = call::<_, u32>(c, id, ACCESSIBLE, "GetRole", &()).await.unwrap_or(0);
                    let wanted = kind_of(role).is_some() || role == IMAGE || DIALOGS.contains(&role);
                    let (name, at) = if wanted { futures_util::future::join(text_property(c, id, "Name"), extents(c, id, in_window)).await } else { (String::new(), None) };
                    (role, name, at)
                };
                let ((role, name, at), states, kids) = futures_util::future::join3(what, states(c, id), children(c, id)).await;
                let place = at.map_or(Rect::default(), |r| {
                    let to = |v: i32, d: i32| (v as f32 * k).round() as i32 + d;
                    Rect { left: to(r.left, dx), top: to(r.top, dy), right: to(r.right, dx), bottom: to(r.bottom, dy) }
                });
                (Node { id: id.clone(), role, parent: *parent, states, name, place }, kids)
            })).await;
            for (n, kids) in got {
                if first || n.states & SHOWING != 0 {
                    let i = out.borrow().len();
                    next.extend(kids.into_iter().map(|k| (k, i)));
                    out.borrow_mut().push(n);
                }
            }
        }
        first = false;
        level = next;
    }
    Some(())
}

/// What is in a window, as far as it can be told in time.
fn nodes(ui: &Ui, h: Win) -> Vec<Node> {
    let out = RefCell::new(vec![]);
    if let (Some(c), false) = (&ui.0, h.is_invalid()) {
        async_io::block_on(within(MAX_TIME, walk(c, h, &out)));
    }
    out.into_inner()
}

/// One after the other as one reads them: what lies in something comes right after it.
fn in_order(all: &[Node]) -> Vec<usize> {
    let mut kids: Vec<Vec<usize>> = vec![vec![]; all.len()];
    for (i, n) in all.iter().enumerate().filter(|(_, n)| n.parent < all.len()) {
        kids[n.parent].push(i);
    }
    let (mut out, mut stack) = (vec![], if all.is_empty() { vec![] } else { vec![0] });
    while let Some(i) = stack.pop() {
        out.push(i);
        stack.extend(kids[i].iter().rev());
    }
    out
}

pub fn controls(ui: &Ui, front: Win, area: Rect) -> Found {
    let mut f = Found::default();
    let Some(c) = &ui.0 else { return f };
    let all = nodes(ui, front);
    let mut picked: Vec<usize> = vec![];
    for i in in_order(&all) {
        let (n, Some(kind)) = (&all[i], kind_of(all[i].role)) else { continue };
        let r = n.place;
        let at = Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        if r.right - r.left < 3 || r.bottom - r.top < 3 || !area.has(at) {
            continue;
        }
        // Some buttons are made of a button in a button, or have their label as a part of its own.
        let mut around = n.parent;
        let mut twice = false;
        for _ in 0..3 {
            let Some(p) = all.get(around) else { break };
            twice |= matches!(kind_of(p.role), Some("button" | "checkbox" | "tab" | "link" | "menu item" | "option" | "dropdown")) && (kind == "text" || p.place == r) && (n.name.is_empty() || n.name == p.name);
            around = p.parent;
        }
        if twice {
            continue;
        }
        if n.role == PASSWORD {
            f.passwords.push(r);
        }
        let mut name = clip(&n.name, 90);
        if kind == "text" {
            if !name.is_empty() && f.texts.len() < MAX_TEXTS && f.texts.last() != Some(&name) {
                f.texts.push(name);
            }
            continue;
        }
        if name.is_empty() {
            // The label may be a part of its own.
            name = all.iter().find(|k| k.parent == i && !k.name.is_empty()).map(|k| clip(&k.name, 90)).unwrap_or_default();
        }
        if f.controls.len() < MAX_CONTROLS {
            f.controls.push(Control { kind, name, at });
            picked.push(i);
        }
    }
    // What fields say, and what buttons with only a picture are for.
    let more = join_all(picked.iter().zip(&f.controls).map(|(i, k)| {
        let n = &all[*i];
        async move {
            let value = if n.role != PASSWORD && matches!(k.kind, "field" | "document") {
                call::<_, String>(c, &n.id, "org.a11y.atspi.Text", "GetText", &(0i32, 400i32)).await.unwrap_or_default()
            } else {
                String::new()
            };
            let name = if k.name.is_empty() { text_property(c, &n.id, "Description").await } else { String::new() };
            // A sign that stands for something in the text says nothing.
            (clip(&value.replace('\u{fffc}', " "), 200), clip(&name, 90))
        }
    }));
    let more = async_io::block_on(within(Duration::from_millis(600), more)).unwrap_or_else(|| vec![Default::default(); picked.len()]);
    for (k, (value, name)) in f.controls.iter_mut().zip(more) {
        if k.name.is_empty() {
            k.name = name;
        }
        f.values.push(value);
    }
    let keep: Vec<bool> = f.controls.iter().map(|k| !k.name.is_empty() || matches!(k.kind, "field" | "document")).collect();
    let (mut a, mut b) = (keep.iter(), keep.iter());
    f.controls.retain(|_| *a.next().unwrap_or(&true));
    f.values.retain(|_| *b.next().unwrap_or(&true));
    f
}

/// The name of what is at this point.
pub fn name_at(ui: &Ui, p: Point) -> Option<String> {
    let all = nodes(ui, front());
    let big = |n: &Node| (n.place.right - n.place.left) as i64 * (n.place.bottom - n.place.top) as i64;
    let i = (0..all.len()).filter(|i| all[*i].place.has(p) && kind_of(all[*i].role).is_some()).min_by_key(|i| big(&all[*i]))?;
    Some(all[i].name.clone()).filter(|n| !n.is_empty()).or_else(|| all.iter().find(|k| k.parent == i && !k.name.is_empty()).map(|k| k.name.clone()))
}

/// The pictures of the window in front that can be seen whole, as one reads them: name and place.
/// An error if a popup lies over the page.
pub fn pictures(ui: &Ui) -> Result<Vec<(String, Rect)>, String> {
    let h = front();
    let r = place(h).unwrap_or_default();
    let Some(area) = monitor_at(Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 }) else { return Ok(vec![]) };
    let all = nodes(ui, h);
    // The page itself, without the bars of the browser around it.
    let page = all.iter().find(|n| kind_of(n.role) == Some("document")).map_or(r, |n| n.place);
    let view = Rect { left: page.left.max(area.left), top: page.top.max(area.top), right: page.right.min(area.right), bottom: page.bottom.min(area.bottom) };
    let middle = Point { x: (view.left + view.right) / 2, y: (view.top + view.bottom) / 2 };
    // The window itself may be a dialog.
    if all.iter().skip(1).any(|n| DIALOGS.contains(&n.role) && n.place.has(middle)) {
        return Err("a popup lies over the page. Close it first, then save the images".into());
    }
    let mut out: Vec<(String, Rect)> = vec![];
    for n in all.iter().filter(|n| n.role == IMAGE) {
        let r = n.place;
        let whole = r.left >= view.left - 2 && r.right <= view.right + 2 && r.top >= view.top - 2 && r.bottom <= view.bottom + 2;
        if r.right - r.left >= 110 && r.bottom - r.top >= 80 && whole && !out.iter().any(|o| o.1 == r) {
            out.push((n.name.clone(), r));
        }
    }
    out.sort_by_key(|o| ((o.1.top - view.top) / 120, o.1.left));
    Ok(out)
}
