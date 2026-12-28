//! What the window thread and the working thread share.
use crate::os;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// What other threads tell the bar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum News {
    /// There is something else to show.
    Refresh,
    /// What was said is complete, in `voice::HEARD`.
    Heard,
    /// The user is talking.
    Talking,
}

/// The first steps with Meow, as a list.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, PartialEq)]
pub struct Card {
    pub title: String,
    pub count: String,
    pub rows: Vec<Row>,
    /// About the step that is next, or at the end if there is none.
    pub text: String,
    pub progress: Option<f32>,
    pub buttons: Vec<String>,
    /// Whether the first button is what one would do next.
    pub main: bool,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, PartialEq)]
pub struct Row {
    pub name: &'static str,
    pub note: String,
    pub done: bool,
    pub now: bool,
}

#[derive(Clone, PartialEq)]
pub enum View {
    Input,
    /// The words heard so far.
    Listening(String),
    Busy(String),
    Confirm(String),
    Reply(String),
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Setup(Card),
}

pub static VIEW: Mutex<View> = Mutex::new(View::Input);
pub static CANCEL: AtomicBool = AtomicBool::new(false);
pub static HEADLESS: AtomicBool = AtomicBool::new(false);
/// The last answer. It stays in view while Meow listens for what comes next.
pub static ANSWERED_TEXT: Mutex<String> = Mutex::new(String::new());
/// How loud the microphone is now, 0 to 1, as f32 bits.
pub static LEVEL: AtomicU32 = AtomicU32::new(0);
static BAR: AtomicIsize = AtomicIsize::new(0);
static ANSWER: Mutex<Option<bool>> = Mutex::new(None);
static ANSWERED: Condvar = Condvar::new();

/// A thread that panicked must not take the others down with it.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn set_bar(h: os::Win) {
    BAR.store(os::to_number(h), SeqCst);
}

pub fn bar() -> os::Win {
    os::from_number(BAR.load(SeqCst))
}

pub fn cancelled() -> bool {
    CANCEL.load(SeqCst)
}

pub fn cancel() {
    CANCEL.store(true, SeqCst);
    ANSWERED.notify_all();
}

pub fn show(v: View) {
    if HEADLESS.load(SeqCst) {
        if let View::Busy(s) = &v {
            println!("[meow] {s}");
        }
        return;
    }
    *lock(&VIEW) = v;
    refresh();
}

pub fn refresh() {
    os::tell_bar(News::Refresh);
}

pub fn answer(yes: bool) {
    *lock(&ANSWER) = Some(yes);
    ANSWERED.notify_all();
}

/// Asks the user, and waits. Nobody is there to ask in a --run, so the answer is no.
pub fn confirm(question: &str) -> bool {
    if HEADLESS.load(SeqCst) {
        println!("[meow] needs a yes, declined: {question}");
        return false;
    }
    *lock(&ANSWER) = None;
    show(View::Confirm(question.to_string()));
    let mut a = lock(&ANSWER);
    loop {
        if cancelled() {
            return false;
        }
        if let Some(yes) = a.take() {
            return yes;
        }
        a = ANSWERED.wait_timeout(a, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
    }
}
