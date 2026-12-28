//! The bar at the top of the screen, the tray icon and the shortcuts.
use crate::bar::{self, *};
use crate::state::{self, lock, View, VIEW};
use crate::{act, agent, capture, log, store, voice};
use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering::SeqCst;
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A test build does not get in the way of the Meow in use.
pub const CLASS: PCWSTR = if cfg!(debug_assertions) { w!("MeowBarTest") } else { w!("MeowBar") };
/// Tells one build of Meow from another, as a mark on its window.
pub const BUILD_MARK: PCWSTR = w!("MeowBuild");

pub fn build() -> isize {
    let made = std::env::current_exe().and_then(std::fs::metadata).and_then(|m| m.modified()).ok();
    made.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(1, |d| d.as_secs() as isize)
}

pub const WM_REFRESH: u32 = WM_APP + 1;
pub const WM_HEARD: u32 = WM_APP + 4;
pub const WM_TALKING: u32 = WM_APP + 7;
pub const WM_SHOW_BAR: u32 = WM_APP + 2;
const WM_TRAY: u32 = WM_APP + 3;
const WM_STOP: u32 = WM_APP + 6;
const HOTKEY: i32 = 1;

const ID_ASK: usize = 1;
const ID_PASTE: usize = 90;
const ID_NO_CODE: usize = 91;
const ID_STOP: usize = 2;
const ID_EXIT: usize = 3;
const ID_AUTOSTART: usize = 4;
const ID_LOG: usize = 5;
const ID_MODEL: usize = 10;

const ID_RECORD: usize = 7;
const ID_SHOT: usize = 8;
const ID_HOME: usize = 9;
/// One frame of the bar's animation.
const TIMER_FRAME: usize = 2;
/// Looks whether the shortcut is still held down.
const TIMER_HOLD: usize = 3;
const TIMER_UPDATE: usize = 4;

/// The scale of the bar, as dots per inch: a little smaller than Windows draws its own things.
unsafe fn scale() -> i32 {
    GetDpiForSystem() as i32 * 4 / 5
}

struct Ui {
    edit: HWND,
    edit_proc: WNDPROC,
    font: HFONT,
    small: HFONT,
    tiny: HFONT,
    icon: HICON,
    /// The window that shows everything. The bar itself, nearly invisible on top, takes the clicks and the typing.
    glass: HWND,
    key: VIRTUAL_KEY,
    dpi: i32,
    shortcut: &'static str,
    /// The window the user was in before the bar opened.
    before: HWND,
    hook: Option<HHOOK>,
    last: String,
    close: RECT,
    /// Talk, send or stop, depending on what goes on.
    action: RECT,
    yes: RECT,
    no: RECT,
    taskbar_created: u32,
    /// Where the user put the bar. Without it, it is at the top in the middle.
    place: Option<(i32, i32)>,
    /// The mouse button is down on the bar: where, from the bar's corner, and whether the bar has moved since.
    drag: Option<(POINT, bool)>,
    /// How many lines of the text field show.
    lines: i32,
    /// Catches the mouse on the part of the cat that looks out over the bar.
    grip: HWND,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    static STAGE: RefCell<Stage> = RefCell::new(Stage::default());
    static PRESSED: Cell<Option<Instant>> = const { Cell::new(None) };
    static LAST_ESC: RefCell<Option<Instant>> = const { RefCell::new(None) };
}

/// Never hold this over a call that can send a message back to the window.
fn with<T>(f: impl FnOnce(&mut Ui) -> T) -> Option<T> {
    UI.with(|u| u.try_borrow_mut().ok().and_then(|mut u| u.as_mut().map(f)))
}

fn px(n: i32) -> i32 {
    n * with(|u| u.dpi).unwrap_or(96) / 96
}

/// Esc twice stops, whatever window has the keyboard. Only installed while a task or a conversation runs. Meow's own keys don't count.
unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 && w.0 as u32 == WM_KEYDOWN {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        if cfg!(debug_assertions) || !k.flags.contains(LLKHF_INJECTED) {
            // A question is answered from the keyboard: Enter is yes, Esc is no. The key goes no further.
            let asked = matches!(VIEW.try_lock().as_deref(), Ok(View::Confirm(_)));
            if asked && (k.vkCode == VK_RETURN.0 as u32 || k.vkCode == VK_ESCAPE.0 as u32) {
                state::answer(k.vkCode == VK_RETURN.0 as u32);
                return LRESULT(1);
            }
            LAST_ESC.with(|t| {
                let mut t = t.borrow_mut();
                if k.vkCode == VK_ESCAPE.0 as u32 {
                    if t.is_some_and(|x| x.elapsed().as_millis() < 700) {
                        let _ = PostMessageW(state::bar(), WM_STOP, WPARAM(0), LPARAM(0));
                    }
                    *t = Some(Instant::now());
                } else {
                    *t = None;
                }
            });
        }
    }
    CallNextHookEx(None, code, w, l)
}

/// The left top corner for a bar of this size, on the screen the user put it.
unsafe fn corner(wide: i32, tall: i32) -> (i32, i32) {
    let Some((Some(at), dpi)) = with(|u| (u.place, u.dpi)) else { return ((GetSystemMetrics(SM_CXSCREEN) - wide) / 2, px(TOP)) };
    let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromPoint(POINT { x: at.0 + wide / 2, y: at.1 }, MONITOR_DEFAULTTONEAREST), &mut m);
    within(m.rcWork, at, wide, tall, above(dpi))
}

/// The mouse button went down on the bar or the cat.
unsafe fn grab(h: HWND) {
    let (mut p, mut r) = (POINT::default(), RECT::default());
    if GetCursorPos(&mut p).is_ok() && GetWindowRect(h, &mut r).is_ok() {
        with(|u| u.drag = Some((POINT { x: p.x - r.left, y: p.y - r.top }, false)));
        SetCapture(h);
    }
}

/// The mouse moved with the button down.
unsafe fn drag(h: HWND) {
    let Some(Some((at, moved))) = with(|u| u.drag) else { return };
    let (mut p, mut r) = (POINT::default(), RECT::default());
    if GetCursorPos(&mut p).is_err() || GetWindowRect(h, &mut r).is_err() {
        return;
    }
    let to = (p.x - at.x, p.y - at.y);
    if !moved && (to.0 - r.left).abs().max((to.1 - r.top).abs()) < px(6) {
        return; // A click with an unsteady hand.
    }
    with(|u| (u.drag, u.place) = (Some((at, true)), Some(to)));
    let (x, y) = corner(r.right - r.left, r.bottom - r.top);
    let _ = SetWindowPos(h, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    frame(h);
}

/// Ends a drag. True if the bar was moved, so that it was no click.
unsafe fn drop_bar(h: HWND) -> bool {
    let Some(Some((_, moved))) = with(|u| u.drag.take()) else { return false };
    if moved {
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_ok() {
            with(|u| u.place = Some((r.left, r.top)));
            store::set_place(Some((r.left, r.top)));
        }
    }
    moved
}

unsafe extern "system" fn grip_proc(g: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_LBUTTONDOWN {
        grab(state::bar());
        return LRESULT(0);
    }
    if m == WM_RBUTTONUP {
        menu(state::bar());
        return LRESULT(0);
    }
    DefWindowProcW(g, m, w, l)
}

/// How many lines what was typed takes, as far as they show.
unsafe fn lines(edit: HWND) -> i32 {
    (SendMessageW(edit, 0x00BA, WPARAM(0), LPARAM(0)).0 as i32).clamp(1, LINES) // EM_GETLINECOUNT
}

/// Sizes and shows the bar for what it says now.
unsafe fn refresh(h: HWND) {
    let v = view();
    let running = matches!(v, View::Busy(_) | View::Confirm(_));
    let Some((edit, font, small, tiny, dpi)) = with(|u| (u.edit, u.font, u.small, u.tiny, u.dpi)) else { return };

    let (wide, row, pad) = (px(WIDE), px(ROW), px(LEFT));
    // While it works the field is away, and with it its lines.
    let shown = if running { 1 } else { lines(edit) };
    let one = line_tall(font);
    if with(|u| std::mem::replace(&mut u.lines, shown)) != Some(shown) {
        let _ = SetWindowPos(edit, None, 0, 0, px(WIDE - 85) - text_left(dpi), one * shown + 1, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        // It had scrolled to make room that is there now.
        SendMessageW(edit, 0x00B6, WPARAM(0), LPARAM(-9999)); // EM_LINESCROLL
        SendMessageW(edit, 0x00B7, WPARAM(0), LPARAM(0)); // EM_SCROLLCARET
    }
    let mut tall = row + one * (shown - 1);
    if let Some(text) = body(&v) {
        let (heard, answer) = parts(&text);
        tall += heard_tall(heard, tiny, wide - 2 * pad, dpi) + super::measure(answer, small, Some(wide - 2 * pad)).1.min(px(420)) + px(30);
        if matches!(v, View::Confirm(_)) {
            tall += px(50);
        }
    }
    let (x, y) = corner(wide, tall);
    let button = |right: i32| RECT { left: right - px(116), top: tall - px(54), right, bottom: tall - px(18) };
    let (yes, no) = if matches!(v, View::Confirm(_)) { (button(wide - px(20)), button(wide - px(20) - px(126))) } else { Default::default() };
    let side = |right: i32, size: i32| RECT { left: right - px(size), top: (row - px(38)) / 2, right, bottom: (row + px(38)) / 2 };
    let (close, action) = (side(wide - px(12), 30), side(wide - px(44), 38));
    with(|u| (u.close, u.action, u.yes, u.no) = (close, action, yes, no));

    // While it works, a click on the bar must not take the keyboard from the window Meow works in.
    let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
    let quiet = WS_EX_NOACTIVATE.0 as isize;
    SetWindowLongPtrW(h, GWL_EXSTYLE, if running { style | quiet } else { style & !quiet });
    let _ = ShowWindow(edit, if running { SW_HIDE } else { SW_SHOWNA });
    let _ = SetWindowPos(h, HWND_TOPMOST, x, y, wide, tall, SWP_NOACTIVATE | if running || matches!(v, View::Reply(_)) { SWP_SHOWWINDOW } else { SET_WINDOW_POS_FLAGS(0) });
    if IsWindowVisible(h).as_bool() {
        appear(h);
    }

    watch(running || voice::chatting());
}

/// Whether Esc is noticed while another window has the keyboard.
unsafe fn watch(on: bool) {
    let hooked = with(|u| u.hook.is_some()).unwrap_or(false);
    if on && !hooked {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), GetModuleHandleW(None).unwrap_or_default(), 0).ok();
        with(|u| u.hook = hook);
    } else if !on && hooked {
        if let Some(Some(k)) = with(|u| u.hook.take()) {
            let _ = UnhookWindowsHookEx(k);
        }
    }
}

/// Starts the animation, from the beginning if the bar was away.
unsafe fn appear(h: HWND) {
    STAGE.with(|s| {
        let s = &mut *s.borrow_mut();
        if s.open < 0.02 {
            *s = Stage { tall: px(ROW) as f32, ..Default::default() };
        }
        s.closing = false;
        s.fast = true;
    });
    SetTimer(h, TIMER_FRAME, 10, None);
    frame(h);
}

unsafe fn open_bar(h: HWND) {
    if matches!(view(), View::Busy(_) | View::Confirm(_)) {
        return;
    }
    let front = GetForegroundWindow();
    if front != h {
        with(|u| u.before = front);
    }
    agent::get_ready();
    if store::talks() && !voice::chatting() {
        voice::warm();
    }
    refresh(h);
    let _ = ShowWindow(h, SW_SHOW);
    appear(h);
    let _ = SetForegroundWindow(h);
    if let Some(edit) = with(|u| u.edit) {
        let _ = SetFocus(edit);
    }
}

unsafe fn hide_bar(h: HWND) {
    voice::cancel();
    watch(false);
    lock(&state::ANSWERED_TEXT).clear();
    STAGE.with(|s| (s.borrow_mut().closing, s.borrow_mut().fast) = (true, true));
    SetTimer(h, TIMER_FRAME, 10, None);
    let _ = ShowWindow(h, SW_HIDE);
    *lock(&VIEW) = View::Input;
    if let Some(edit) = with(|u| u.edit) {
        let _ = SetWindowTextW(edit, w!(""));
    }
    if let Some(b) = with(|u| u.before).filter(|b| !b.is_invalid()) {
        let _ = SetForegroundWindow(b);
    }
}

unsafe fn typed(edit: HWND) -> String {
    let mut b = vec![0u16; 4000];
    let n = GetWindowTextW(edit, &mut b);
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

unsafe fn listen(h: HWND, hold: bool) {
    if let Some(edit) = with(|u| u.edit) {
        let _ = SetWindowTextW(edit, w!(""));
    }
    lock(&state::ANSWERED_TEXT).clear();
    agent::get_ready();
    voice::listen(hold);
    refresh(h);
}

/// Back to typing.
unsafe fn stop_listening(h: HWND) {
    voice::cancel();
    let last = std::mem::take(&mut *lock(&state::ANSWERED_TEXT));
    *lock(&VIEW) = if last.is_empty() { View::Input } else { View::Reply(last) };
    refresh(h);
}

unsafe fn heard(h: HWND) {
    match bar::heard() {
        Next::Nothing => {}
        Next::Refresh => refresh(h),
        Next::StopListening => stop_listening(h),
        Next::Submit(words) => submit(h, words, true),
    }
}

unsafe fn submit(h: HWND, task: String, spoken: bool) {
    let Some(edit) = with(|u| u.edit) else { return };
    let task = task.trim().to_string();
    if task.is_empty() || matches!(view(), View::Busy(_) | View::Confirm(_)) {
        return;
    }
    // In voice mode the microphone stays open.
    let chat = voice::chatting();
    if !chat && !spoken {
        voice::cancel();
    }
    let _ = SetWindowTextW(edit, w!(""));
    with(|u| u.last = task.clone());
    state::CANCEL.store(false, SeqCst);
    *lock(&VIEW) = View::Busy("Looking".into());
    refresh(h);
    if let Some(b) = with(|u| u.before).filter(|b| IsWindow(*b).as_bool()) {
        act::bring_forward(b);
    }
    bar::work_on(task, spoken, chat);
}

unsafe extern "system" fn edit_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let bar = GetParent(h).unwrap_or_default();
    match m {
        WM_KEYDOWN => match VIRTUAL_KEY(w.0 as u16) {
            VK_RETURN => {
                let t = typed(h);
                if matches!(view(), View::Listening(_)) && t.trim().is_empty() { voice::finish() } else { submit(bar, t, false) }
                return LRESULT(0);
            }
            VK_ESCAPE => {
                if matches!(view(), View::Listening(_)) { stop_listening(bar) } else { hide_bar(bar) }
                return LRESULT(0);
            }
            VK_UP if lines(h) == 1 => {
                let last = with(|u| u.last.clone()).unwrap_or_default();
                let _ = SetWindowTextW(h, &HSTRING::from(last));
                SendMessageW(h, 0x00B1, WPARAM(usize::MAX >> 1), LPARAM(-1)); // EM_SETSEL: to the end
                return LRESULT(0);
            }
            _ => {}
        },
        // With nothing typed there is nothing to select: the bar can be taken here too.
        WM_LBUTTONDOWN if GetWindowTextLengthW(h) == 0 => {
            let _ = SetForegroundWindow(bar);
            let _ = SetFocus(h);
            grab(bar);
            return LRESULT(0);
        }
        // Typed text has cut, copy and paste there. With none, Meow's own menu is of more use.
        WM_RBUTTONUP if GetWindowTextLengthW(h) == 0 => {
            menu(bar);
            return LRESULT(0);
        }
        WM_CHAR if w.0 == 13 || w.0 == 27 => return LRESULT(0),
        WM_CHAR if matches!(view(), View::Listening(_)) && !voice::chatting() => stop_listening(bar), // Typing instead.
        WM_SYSCHAR => return LRESULT(0),
        _ => {}
    }
    let old = with(|u| u.edit_proc).flatten();
    let out = CallWindowProcW(old, h, m, w, l);
    // Only what can change the text: asking for the lines comes through here as well.
    let edits = matches!(m, WM_CHAR | WM_KEYDOWN | WM_SETTEXT | WM_PASTE | WM_CUT | WM_CLEAR | WM_UNDO | 0x00C2 | 0x00C7); // EM_REPLACESEL, EM_UNDO
    if edits && with(|u| u.lines).is_some_and(|n| n != lines(h)) && !matches!(view(), View::Busy(_) | View::Confirm(_)) {
        refresh(bar);
    }
    if matches!(m, WM_CHAR | WM_KEYDOWN | WM_LBUTTONDOWN | WM_SETTEXT | WM_PASTE | WM_MOUSEWHEEL) || (m == WM_MOUSEMOVE && w.0 & 1 != 0) {
        STAGE.with(|s| {
            if let Ok(mut s) = s.try_borrow_mut() {
                s.fast = true;
            }
        });
        SetTimer(bar, TIMER_FRAME, 10, None);
    }
    out
}

unsafe fn field(edit: HWND, font: HFONT) -> Field {
    let ask = |m: u32, w: usize| SendMessageW(edit, m, WPARAM(w), LPARAM(0)).0;
    let sel = ask(0x00B0, 0) as u32; // EM_GETSEL
    let count = ask(0x00BA, 0).max(1) as usize; // EM_GETLINECOUNT
    Field {
        text: typed(edit),
        starts: (0..count).map(|i| ask(0x00BB, i).max(0) as usize).collect(), // EM_LINEINDEX
        first: ask(0x00CE, 0).max(0) as usize, // EM_GETFIRSTVISIBLELINE
        shown: with(|u| u.lines).unwrap_or(1) as usize,
        from: (sel & 0xffff) as usize,
        to: (sel >> 16) as usize,
        line_tall: line_tall(font),
    }
}

/// Moves everything on by the time that passed, and paints it.
unsafe fn frame(h: HWND) {
    let Some((edit, font, small, tiny, dpi, glass, shortcut)) = with(|u| (u.edit, u.font, u.small, u.tiny, u.dpi, u.glass, u.shortcut)) else { return };
    // Where the user is now is where the next task begins.
    let front = GetForegroundWindow();
    if !front.is_invalid() && front != h && front != glass && IsWindowVisible(h).as_bool() {
        with(|u| u.before = front);
    }
    let f = field(edit, font);
    let mut v = view();
    let text = body(&v).unwrap_or_default();
    if matches!(v, View::Listening(_)) && !f.text.is_empty() {
        v = View::Input; // Typing in voice mode.
    }
    let mut target = RECT::default();
    let _ = GetWindowRect(h, &mut target);
    let mut mouse = POINT::default();
    let _ = GetCursorPos(&mut mouse);
    let dragged = with(|u| u.drag.is_some_and(|d| d.1)).unwrap_or(false);
    let gone = STAGE.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return false };
        let Some(wait) = step(&mut s, &v, text, &f, &Scene { fonts: [font, small, tiny], dpi, target, mouse, dragged, shortcut }) else { return true };
        put(&s, h, glass, target, dpi as f32 / 96.0);
        SetTimer(h, TIMER_FRAME, wait, None);
        false
    });
    if gone {
        let _ = KillTimer(h, TIMER_FRAME);
        let _ = ShowWindow(glass, SW_HIDE);
    }
}

/// Shows the painted bar. It drops in from above as it fades in.
unsafe fn put(s: &Stage, h: HWND, glass: HWND, target: RECT, k: f32) {
    let Some(c) = s.canvas.as_ref() else { return };
    let m = (M as f32 * k) as i32;
    let e = 1.0 - (1.0 - s.open).powi(2);
    let at = POINT { x: target.left - m, y: target.top + s.lag.round() as i32 - m - ((1.0 - e) * 16.0 * k) as i32 };
    let how = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: (e * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
    let _ = GdiFlush();
    let _ = UpdateLayeredWindow(glass, None, Some(&at), Some(&SIZE { cx: c.w, cy: c.h }), c.surface.dc, Some(&POINT::default()), COLORREF(0), Some(&how), ULW_ALPHA);
    if !IsWindowVisible(glass).as_bool() && IsWindowVisible(h).as_bool() {
        let _ = ShowWindow(glass, SW_SHOWNOACTIVATE);
    }
}

unsafe fn tray(h: HWND, what: NOTIFY_ICON_MESSAGE) {
    let mut d = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, ..Default::default() };
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    let shortcut = with(|u| {
        d.hIcon = u.icon;
        u.shortcut
    }).unwrap_or("");
    for (to, c) in d.szTip.iter_mut().zip(format!("Meow ({shortcut})\0").encode_utf16()) {
        *to = c;
    }
    let _ = Shell_NotifyIconW(what, &d);
}

unsafe fn menu(h: HWND) {
    let (Ok(m), Ok(models)) = (CreatePopupMenu(), CreatePopupMenu()) else { return };
    let add = |to: HMENU, flags: MENU_ITEM_FLAGS, id: usize, t: &str| {
        let _ = AppendMenuW(to, flags, id, &HSTRING::from(t));
    };
    let shortcut = with(|u| u.shortcut).unwrap_or("");
    let running = matches!(view(), View::Busy(_) | View::Confirm(_));
    if running {
        add(m, MF_STRING, ID_STOP, "Stop (Esc twice)");
    } else {
        if IsWindowVisible(h).as_bool() {
            add(m, MF_STRING, ID_PASTE, "Paste\tCtrl+V");
        } else {
            add(m, MF_STRING, ID_ASK, &format!("Ask Meow\t{shortcut}"));
        }
    }
    if let Some(l) = crate::code::line() {
        add(m, MF_STRING | MF_DISABLED, 0, &l);
        add(m, MF_STRING, ID_NO_CODE, "Stop coding");
    }
    add(m, MF_STRING, ID_SHOT, "Take a screenshot");
    add(m, MF_STRING, ID_RECORD, if capture::recording().is_some() { "Stop recording" } else { "Record the screen" });
    let now = store::model();
    for (i, (id, name)) in store::MODELS.iter().enumerate() {
        add(models, MF_STRING | if *id == now { MF_CHECKED } else { MF_UNCHECKED }, ID_MODEL + i, name);
    }
    add(m, MF_POPUP, models.0 as usize, &format!("Model: {}", if now == "deepseek" { "DeepSeek".into() } else { now[..1].to_uppercase() + &now[1..] }));
    add(m, MF_SEPARATOR, 0, "");
    add(m, MF_STRING | MF_DISABLED, 0, "USED BY MEOW ONLY");
    for l in store::own_usage() {
        add(m, MF_STRING | MF_DISABLED, 0, &l);
    }
    add(m, MF_SEPARATOR, 0, "");
    add(m, MF_STRING | MF_DISABLED, 0, store::plan_title());
    for l in store::plan_limits() {
        add(m, MF_STRING | MF_DISABLED, 0, &l);
    }
    add(m, MF_SEPARATOR, 0, "");
    let auto = super::starts_by_itself();
    if with(|u| u.place.is_some()) == Some(true) {
        add(m, MF_STRING, ID_HOME, "Put the bar back at the top");
    }
    add(m, MF_STRING | if auto { MF_CHECKED } else { MF_UNCHECKED }, ID_AUTOSTART, "Start with Windows");
    add(m, MF_STRING, ID_LOG, "Open log");
    add(m, MF_STRING, ID_EXIT, "Exit Meow");
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    let front = GetForegroundWindow();
    let _ = SetForegroundWindow(h); // Otherwise the menu would stay open after a click elsewhere.
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, h, None).0 as usize;
    let _ = DestroyMenu(m);
    if running && front != h {
        let _ = SetForegroundWindow(front); // Meow is working in that window.
    }
    match id {
        ID_ASK => open_bar(h),
        ID_NO_CODE => drop(crate::code::stop()),
        ID_PASTE => {
            if let Some(edit) = with(|u| u.edit) {
                let _ = SetFocus(edit);
                SendMessageW(edit, WM_PASTE, WPARAM(0), LPARAM(0));
            }
        }
        ID_STOP => state::cancel(),
        ID_HOME => {
            with(|u| u.place = None);
            store::set_place(None);
            refresh(h);
        }
        ID_SHOT | ID_RECORD if !running => {
            let o = if id == ID_SHOT { capture::Order::Shot } else if capture::recording().is_some() { capture::Order::Stop } else { capture::Order::Record };
            std::thread::spawn(move || {
                act::pause(400); // The menu fades away first.
                state::show(View::Reply(capture::carry_out(o).unwrap_or_else(|e| e)));
            });
        }
        ID_AUTOSTART => super::start_by_itself(!auto),
        ID_LOG => {
            let log = HSTRING::from(store::dir().join("meow.log").as_os_str());
            ShellExecuteW(None, w!("open"), &log, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
        ID_EXIT => {
            let _ = DestroyWindow(h);
        }
        _ if id >= ID_MODEL && id < ID_MODEL + store::MODELS.len() => {
            store::set_model(store::MODELS[id - ID_MODEL].0);
            agent::get_ready(); // With the new model.
        }
        _ => {}
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_HOTKEY => {
            let front = IsWindowVisible(h).as_bool() && IsChild(h, GetFocus()).as_bool();
            match view() {
                View::Busy(_) | View::Confirm(_) => {}
                // The shortcut never closes the microphone of voice mode.
                View::Listening(_) => {
                    if !front && voice::chatting() { open_bar(h) } else { voice::finish() }
                }
                // Once for typing, held down or again for talking.
                _ => {
                    if front { listen(h, false) } else { open_bar(h) }
                    PRESSED.with(|p| p.set(Some(Instant::now())));
                    SetTimer(h, TIMER_HOLD, 25, None);
                }
            }
        }
        WM_TIMER if w.0 == TIMER_FRAME => frame(h),
        WM_TIMER if w.0 == TIMER_UPDATE => {
            voice::unstick();
            // A newer Meow was installed: it takes over, but never while this one is in use.
            thread_local!(static SEEN: std::cell::Cell<isize> = const { std::cell::Cell::new(0) });
            let now = build();
            let is_new = now > 1 && now != GetPropW(h, BUILD_MARK).0 as isize;
            let whole = SEEN.with(|s| s.replace(now)) == now; // Not in the middle of being copied.
            let used = IsWindowVisible(h).as_bool() || voice::chatting() || matches!(view(), View::Busy(_) | View::Confirm(_)) || capture::recording().is_some() || crate::code::running();
            if is_new && whole && !used {
                log::line("a newer Meow takes over");
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--quiet").spawn();
                }
            }
        }
        WM_TIMER if w.0 == TIMER_HOLD => {
            let since = PRESSED.with(|p| p.get()).map_or(0, |t| t.elapsed().as_millis());
            let down = with(|u| u.key).is_some_and(|k| GetAsyncKeyState(k.0 as i32) < 0);
            let listening = matches!(view(), View::Listening(_));
            if !down {
                let _ = KillTimer(h, TIMER_HOLD);
                if listening && since > 450 && !voice::chatting() {
                    voice::finish(); // Let go: that was all.
                }
            } else if since > 260 && !listening && matches!(view(), View::Input | View::Reply(_)) {
                listen(h, true);
            }
        }
        WM_SYSCOMMAND if w.0 & 0xfff0 == SC_KEYMENU as usize => {} // Letting go of Alt opens no menu.
        WM_TALKING => {
            let front = GetForegroundWindow();
            let w = if front == h { with(|u| u.before) } else { Some(front) };
            if let Some(w) = w.filter(|w| voice::chatting() && IsWindow(*w).as_bool()) {
                agent::look_ahead(w.0 as isize);
            }
        }
        WM_HEARD => heard(h),
        WM_STOP => match view() {
            View::Busy(_) | View::Confirm(_) => state::cancel(),
            _ if voice::chatting() => stop_listening(h),
            _ => {}
        },
        WM_SHOW_BAR => open_bar(h),
        WM_REFRESH => refresh(h),
        WM_ACTIVATE if w.0 & 0xffff != 0 && !matches!(view(), View::Busy(_) | View::Confirm(_)) => {
            if let Some(edit) = with(|u| u.edit) {
                let _ = SetFocus(edit);
            }
        }
        WM_LBUTTONDOWN => grab(h),
        WM_RBUTTONUP => menu(h),
        WM_MOUSEMOVE => drag(h),
        WM_CAPTURECHANGED => {
            drop_bar(h); // Something else took the mouse.
        }
        WM_WINDOWPOSCHANGED => {
            if let Some((grip, dpi)) = with(|u| (u.grip, u.dpi)) {
                let mut r = RECT::default();
                let _ = GetWindowRect(h, &mut r);
                let show = if IsWindowVisible(h).as_bool() { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
                let _ = SetWindowPos(grip, HWND_TOPMOST, r.left + cat_left(dpi) + 5 * cell(dpi), r.top - above(dpi), 47 * cell(dpi), above(dpi), SWP_NOACTIVATE | show);
            }
        }
        WM_DISPLAYCHANGE if IsWindowVisible(h).as_bool() => refresh(h),
        WM_LBUTTONUP => {
            let moved = drop_bar(h);
            let _ = ReleaseCapture();
            if moved {
                return LRESULT(0);
            }
            let p = POINT { x: (l.0 & 0xffff) as i16 as i32, y: (l.0 >> 16 & 0xffff) as i16 as i32 };
            let Some((close, action, yes, no, edit)) = with(|u| (u.close, u.action, u.yes, u.no, u.edit)) else { return LRESULT(0) };
            let running = matches!(view(), View::Busy(_) | View::Confirm(_));
            if PtInRect(&yes, p).as_bool() {
                state::answer(true);
            } else if PtInRect(&no, p).as_bool() {
                state::answer(false);
            } else if PtInRect(&close, p).as_bool() {
                if running { state::cancel() } else { hide_bar(h) }
            } else if PtInRect(&action, p).as_bool() {
                match view() {
                    View::Busy(_) => state::cancel(),
                    View::Confirm(_) => {}
                    View::Listening(_) if !typed(edit).trim().is_empty() => submit(h, typed(edit), false),
                    View::Listening(_) => stop_listening(h),
                    _ => {
                        let t = typed(edit);
                        if t.trim().is_empty() { listen(h, false) } else { submit(h, t, false) }
                    }
                }
            }
        }
        WM_TRAY => match l.0 as u32 {
            WM_LBUTTONUP => open_bar(h),
            WM_RBUTTONUP => menu(h),
            _ => {}
        },
        WM_CLOSE => {
            let _ = DestroyWindow(h);
        }
        WM_DESTROY => {
            tray(h, NIM_DELETE);
            if capture::recording().is_some() {
                let _ = capture::stop(); // So the video is not lost.
            }
            PostQuitMessage(0);
        }
        _ => {
            if with(|u| u.taskbar_created) == Some(m) {
                tray(h, NIM_ADD); // Explorer restarted.
            }
            return DefWindowProcW(h, m, w, l);
        }
    }
    LRESULT(0)
}

pub fn fonts(dpi: i32) -> [HFONT; 3] {
    let make = |size: i32, face: PCWSTR| unsafe { CreateFontW(-(size * dpi / 96), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 4, 0, face) };
    [make(20, w!("Segoe UI Variable Display")), make(17, w!("Segoe UI Variable Text")), make(15, w!("Segoe UI Variable Small"))]
}

pub fn prepare() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn running() -> Option<HWND> {
    unsafe { FindWindowW(CLASS, PCWSTR::null()) }.ok()
}

/// Closes the Meow that runs.
pub fn exit_running() {
    if let Some(h) = running() {
        unsafe {
            let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Shows the bar of the Meow that runs, or becomes it.
pub fn start() -> Result<(), String> {
    prepare();
    let mut other = running();
    // An older Meow makes room for this one.
    if let Some(h) = other.filter(|&h| unsafe { GetPropW(h, BUILD_MARK) }.0 as isize != build()) {
        exit_running();
        for _ in 0..100 {
            if !unsafe { IsWindow(h) }.as_bool() {
                other = None;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    let Some(h) = other else { return run().map_err(|e| e.to_string()) };
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let _ = PostMessageW(h, WM_SHOW_BAR, WPARAM(0), LPARAM(0));
    }
    Ok(())
}

fn run() -> windows::core::Result<()> {
    unsafe {
        let me: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: me, lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() });
        let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED, CLASS, w!("Meow"), WS_POPUP | WS_CLIPCHILDREN, 0, 0, 10, 10, None, None, me, None)?;
        SetLayeredWindowAttributes(h, COLORREF(0), 1, LWA_ALPHA)?;
        let glass = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 10, 10, h, None, me, None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(grip_proc), hInstance: me, lpszClassName: w!("MeowGrip"), hCursor: LoadCursorW(None, IDC_SIZEALL)?, ..Default::default() });
        let grip = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE, w!("MeowGrip"), w!(""), WS_POPUP, 0, 0, 10, 10, h, None, me, None)?;
        SetLayeredWindowAttributes(grip, COLORREF(0), 1, LWA_ALPHA)?;
        state::set_bar(h);
        let _ = SetPropW(h, BUILD_MARK, HANDLE(build() as *mut _));
        // Meow's own bar stays out of the pictures Claude gets.
        if !cfg!(debug_assertions) {
            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
            let _ = SetWindowDisplayAffinity(glass, WDA_EXCLUDEFROMCAPTURE);
            let _ = SetWindowDisplayAffinity(grip, WDA_EXCLUDEFROMCAPTURE);
        }

        let dpi = scale();
        let s = |n: i32| n * dpi / 96;
        let [font, small, tiny] = fonts(dpi);
        let edit = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), w!(""), WS_CHILD | WS_VISIBLE | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL) as u32), text_left(dpi), s(16), s(WIDE - 85) - text_left(dpi), line_tall(font) + 1, h, None, me, None)?;
        SendMessageW(edit, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        SendMessageW(edit, 0x00D3, WPARAM(3), LPARAM(0)); // EM_SETMARGINS: none
        SendMessageW(edit, 0x00C5, WPARAM(3000), LPARAM(0)); // EM_SETLIMITTEXT
        let icon = CreateIconFromResourceEx(include_bytes!("../../icon.png"), true, 0x0003_0000, 64, 64, LR_DEFAULTCOLOR)?;

        // The first shortcut that no other app has taken.
        let shortcut = [("Alt+Space", MOD_ALT), ("Ctrl+Shift+Space", MOD_CONTROL | MOD_SHIFT), ("Ctrl+Alt+M", MOD_CONTROL | MOD_ALT)]
            .into_iter()
            .find(|(name, mods)| RegisterHotKey(h, HOTKEY, *mods | MOD_NOREPEAT, if name.ends_with('M') { 'M' as u32 } else { VK_SPACE.0 as u32 }).is_ok())
            .map_or("the mic button", |(name, _)| name);
        let key = if shortcut.ends_with('M') { VIRTUAL_KEY('M' as u16) } else { VK_SPACE };

        let old = GetWindowLongPtrW(edit, GWLP_WNDPROC);
        UI.with(|u| {
            *u.borrow_mut() = Some(Ui {
                edit,
                edit_proc: std::mem::transmute::<isize, WNDPROC>(old),
                font, small, tiny, icon, glass, key, dpi, shortcut,
                before: GetForegroundWindow(),
                hook: None,
                last: String::new(),
                close: RECT::default(),
                action: RECT::default(),
                yes: RECT::default(),
                no: RECT::default(),
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
                place: store::place(),
                drag: None,
                lines: 1,
                grip,
            })
        });
        SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as *const () as isize);
        tray(h, NIM_ADD);
        SetTimer(h, TIMER_UPDATE, 3000, None);
        // Ready before the first question: Claude, and the ears.
        agent::get_ready();
        if store::talks() {
            voice::warm();
        }
        if !std::env::args().any(|a| a == "--quiet") {
            open_bar(h);
        }

        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    Ok(())
}

/// Whether Windows is set to show animations.
pub fn moves() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| unsafe {
        let mut on = BOOL(1);
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        on.as_bool()
    })
}
