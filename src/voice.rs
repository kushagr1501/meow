//! Meow's side of the listening process.
use crate::os;
use crate::state::{self, lock, News, View, LEVEL, VIEW};
use crate::log;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub static HEARD: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// What the user added while Meow was already working. It belongs to the same task.
pub static MORE: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
/// The words so far of a sentence that is not over yet.
static PARTIAL: Mutex<String> = Mutex::new(String::new());
/// When the last of them were heard.
static TALKING: Mutex<Option<Instant>> = Mutex::new(None);

/// The last resort: words that nobody has finished within some seconds are taken as they are,
/// and the listening process starts again. Called now and then.
pub fn unstick() {
    let stuck = chatting() && lock(&TALKING).is_some_and(|t| t.elapsed() > Duration::from_secs(6));
    if !stuck {
        return;
    }
    *lock(&TALKING) = None;
    log::line("voice: it hung, so the words are taken as they are");
    let words = std::mem::take(&mut *lock(&PARTIAL));
    lock(&HEARD).push_back(words);
    os::tell_bar(News::Heard);
    std::thread::spawn(|| *lock(&EAR) = None); // It is started again when its output ends.
}

/// Waits until the user has finished a sentence that is under way, and gives what was added.
/// Not for long, as it may be a video that talks.
pub fn go_on() -> Option<String> {
    let began = Instant::now();
    while chatting() && !state::cancelled() && began.elapsed() < Duration::from_secs(5) {
        let talking = lock(&TALKING).is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        // Words in HEARD are still to be looked at by the window: they may be a "stop".
        if !talking && lock(&HEARD).is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if state::cancelled() { None } else { more() }
}

/// What was added so far, without waiting.
pub fn more() -> Option<String> {
    let all: Vec<String> = lock(&MORE).drain(..).collect();
    (!all.is_empty()).then(|| all.join(" "))
}

struct Ear {
    child: Child,
    stdin: ChildStdin,
}

impl Drop for Ear {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

static EAR: Mutex<Option<Ear>> = Mutex::new(None);
/// Voice mode: the microphone stays open until the user turns it off.
static CHAT: AtomicBool = AtomicBool::new(false);
static RESTARTS: AtomicU32 = AtomicU32::new(0);
/// Counts the times Meow listened. What still comes from an earlier time is ignored.
static ROUND: AtomicU32 = AtomicU32::new(0);

fn start() -> Option<Ear> {
    let mut c = Command::new(std::env::current_exe().ok()?);
    os::no_window(&mut c);
    let mut child = c.arg("--ear")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().ok()?;
    os::tie_to_us(&child);
    let (stdin, stdout) = (child.stdin.take()?, child.stdout.take()?);
    std::thread::spawn(move || {
        let mut round = 0;
        for l in BufReader::new(stdout).lines().map_while(Result::ok) {
            let mut p = l.splitn(3, ' ');
            let (what, n, text) = (p.next().unwrap_or(""), p.next().unwrap_or(""), p.next().unwrap_or("").trim());
            if what == "L" {
                LEVEL.store(n.parse::<f32>().unwrap_or(0.0).to_bits(), SeqCst);
                continue;
            }
            if n != ROUND.load(SeqCst).to_string() || !(chatting() || matches!(*lock(&VIEW), View::Listening(_))) {
                continue;
            }
            round = ROUND.load(SeqCst);
            match what {
                "P" => {
                    *lock(&TALKING) = (!text.is_empty()).then(Instant::now);
                    *lock(&PARTIAL) = text.into();
                    let mut v = lock(&VIEW);
                    if matches!(*v, View::Listening(_)) {
                        *v = View::Listening(text.into()); // The next frame shows it.
                        os::tell_bar(News::Talking);
                    }
                }
                "D" => log::line(&format!("voice: {text}")),
                "N" => {
                    if !text.is_empty() {
                        log::line(&format!("voice: {text}"));
                    }
                    *lock(&state::ANSWERED_TEXT) = text.into();
                    state::refresh();
                }
                "F" => {
                    lock(&HEARD).push_back(text.into());
                    *lock(&TALKING) = None;
                    RESTARTS.store(0, SeqCst);
                    os::tell_bar(News::Heard);
                }
                "E" => {
                    CHAT.store(false, SeqCst);
                    log::line(&format!("voice: {text}"));
                    state::show(View::Reply(text.into()));
                }
                _ => {}
            }
        }
        // It should not end during a conversation. If it did, the microphone opens again.
        std::thread::sleep(Duration::from_millis(400));
        if chatting() && ROUND.load(SeqCst) == round && RESTARTS.fetch_add(1, SeqCst) < 5 {
            log::line("voice: started again");
            tell(&format!("chat {round}"), true);
        }
    });
    Some(Ear { child, stdin })
}

fn tell(order: &str, wake: bool) -> bool {
    let mut e = lock(&EAR);
    for _ in 0..2 {
        if e.is_none() && wake {
            *e = start();
        }
        let Some(ear) = e.as_mut() else { return false };
        if writeln!(ear.stdin, "{}", order.replace(['\r', '\n'], " ")).and_then(|_| ear.stdin.flush()).is_ok() {
            return true;
        }
        *e = None; // It ends by itself when it has nothing to do.
    }
    false
}

pub fn chatting() -> bool {
    CHAT.load(SeqCst)
}

/// Loads the speech model ahead, so that the first words are understood at once.
pub fn warm() {
    std::thread::spawn(|| tell("warm", true));
}

/// The voice files are there now. The listening process looks for them only once.
#[cfg(target_os = "macos")]
pub fn renew() {
    if !chatting() {
        *lock(&EAR) = None;
    }
}

/// `hold`: one sentence, until `finish`. Otherwise voice mode, until `cancel`.
pub fn listen(hold: bool) {
    tell("cancel", false);
    lock(&HEARD).clear();
    lock(&MORE).clear();
    *lock(&TALKING) = None;
    CHAT.store(!hold, SeqCst);
    RESTARTS.store(0, SeqCst);
    let n = ROUND.fetch_add(1, SeqCst) + 1;
    LEVEL.store(0, SeqCst);
    state::show(View::Listening(String::new()));
    if !tell(&format!("{} {n}", if hold { "hold" } else { "chat" }), true) {
        CHAT.store(false, SeqCst);
        state::show(View::Reply("Voice did not start.".into()));
    }
}

pub fn finish() {
    tell("finish", false);
}

pub fn cancel() {
    CHAT.store(false, SeqCst);
    ROUND.fetch_add(1, SeqCst);
    lock(&HEARD).clear();
    lock(&MORE).clear();
    *lock(&TALKING) = None;
    tell("cancel", false);
}
