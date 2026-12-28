//! The first minutes with Meow on a Mac: one step after the other, each ticked off as soon as it is done.
//! What is done is read from the system every time, so it goes on where it was after a restart, and comes back
//! when macOS has taken a permission away.
use super::cf::Cf;
use super::{bundle, end_tree, later, screen, ui, Rect};
use crate::state::{lock, Card, News, Row, View, VIEW};
use crate::{agent, claude, dsh, ear, log, store, voice};
use block2::RcBlock;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::Duration;

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {}

/// Everything that scripts/get-voice.sh fetches, in bytes.
const VOICE_SIZE: u64 = 730_000_000;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Login {
    #[default]
    Unknown,
    NoClaude,
    SignedOut,
    Ready,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mic {
    #[default]
    NotAsked,
    Refused,
    Allowed,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Claude,
    Click,
    See,
    Talk,
    Keys,
}

const STEPS: [(Step, &str); 5] = [
    (Step::Claude, "Sign in to Claude"),
    (Step::Click, "Let Meow click and type"),
    (Step::See, "Let Meow see the screen"),
    (Step::Talk, "Talk to Meow"),
    (Step::Keys, "Try the shortcut"),
];

/// What a button does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    SignIn,
    AskClick,
    AskSee,
    ShowQuestion,
    Restart,
    Fetch,
    AskMic,
    MicSettings,
    SkipTalk,
    OtherKeys,
    SkipKeys,
    Try,
    Done,
}

#[derive(Clone, PartialEq, Default)]
pub struct Facts {
    login: Login,
    click: bool,
    see: bool,
    /// It is allowed, but macOS tells only a program that starts after that.
    sees_next: bool,
    /// Restarting has not helped, so it is not done by itself again.
    again: bool,
    voice: bool,
    mic: Mic,
    /// How much of the voice has been fetched, in percent.
    fetching: Option<u8>,
    failed: bool,
    talk_passed: bool,
    keys_passed: bool,
    /// The user was sent to macOS for these.
    asked_login: bool,
    asked_click: bool,
    asked_see: bool,
    asked_mic: bool,
    /// macOS shows a message that waits for an answer.
    question: bool,
    /// Where System Settings and the messages of macOS are, to stay beside them.
    settings: Option<Rect>,
}

static FACTS: Mutex<Option<Facts>> = Mutex::new(None);
static WATCHING: AtomicBool = AtomicBool::new(false);
static FETCH: Mutex<Option<Child>> = Mutex::new(None);

fn facts() -> Facts {
    lock(&FACTS).clone().unwrap_or_default()
}

fn change(f: impl FnOnce(&mut Facts)) {
    f(lock(&FACTS).get_or_insert_with(Facts::default));
}

impl Facts {
    fn done(&self, s: Step) -> bool {
        match s {
            Step::Claude => self.login == Login::Ready,
            Step::Click => self.click,
            Step::See => self.see,
            Step::Talk => self.talk_passed || self.voice && self.mic == Mic::Allowed,
            Step::Keys => self.keys_passed,
        }
    }

    fn now(&self) -> Option<Step> {
        STEPS.iter().map(|s| s.0).find(|s| !self.done(*s))
    }

    /// What to say about the step, and the buttons, the main one first.
    fn say(&self, keys: &str) -> (String, Vec<(&'static str, Act)>) {
        let (text, buttons): (String, Vec<_>) = match self.now() {
            Some(Step::Claude) => match self.login {
                Login::Unknown => ("Looking for Claude on this Mac…".into(), vec![]),
                _ if self.asked_login => ("Follow the steps in Terminal and in your browser. Meow goes on by itself once you are signed in.".into(), vec![("Open again", Act::SignIn)]),
                Login::NoClaude => ("Meow thinks with Claude Code, which is not on this Mac yet. A Terminal window will install it from claude.ai and sign you in.".into(), vec![("Install and sign in", Act::SignIn)]),
                _ => ("Meow uses your own Claude plan. A Terminal window will open and take you to your browser to sign in.".into(), vec![("Sign in", Act::SignIn)]),
            },
            Some(Step::Click) if self.asked_click => ("In System Settings, turn on the switch next to Meow. This gets ticked off by itself. If Meow is not in the list, press + and choose it.".into(), vec![("Open Settings", Act::AskClick)]),
            Some(Step::Click) => ("Meow clicks and types for you, and macOS wants your yes for that. Open the settings and turn on the switch next to Meow.".into(), vec![("Open Settings", Act::AskClick)]),
            Some(Step::See) if self.sees_next && self.again => ("It is switched on, but macOS does not let Meow see yet. Restart Meow once more. If that doesn't help, turn the switch off and on again.".into(), vec![("Restart Meow", Act::Restart)]),
            Some(Step::See) if self.sees_next => ("Got it. Meow restarts for a moment, as macOS wants it, and goes on from here.".into(), vec![]),
            Some(Step::See) if self.asked_see && self.question => ("macOS has a message for you: choose Open System Settings in it. Then turn on the switch next to Meow.".into(), vec![("Show the message", Act::ShowQuestion)]),
            Some(Step::See) if self.asked_see => (format!("macOS does not list Meow here by itself, so add it: press the small + right below the upper list, not the lower one. Choose Meow in {}, and press Open. If Meow is in the list already, just turn on its switch.", folder()), vec![("Open Settings", Act::AskSee)]),
            Some(Step::See) => ("When you give Meow a task, it takes a picture of the screen to find its way. It does not watch you in between.".into(), vec![("Allow", Act::AskSee)]),
            Some(Step::Talk) => match (self.fetching, self.voice, self.mic) {
                (Some(p), ..) => (format!("Fetching the voice, {p}% so far. You can go on, it finishes by itself."), vec![("Go on", Act::SkipTalk)]),
                (None, false, _) if self.failed => ("The voice did not arrive. Check your internet connection, and that 1.5 GB of the disk are free.".into(), vec![("Try again", Act::Fetch), ("Skip", Act::SkipTalk)]),
                (None, false, _) => ("Optional: speak instead of typing. It needs a download of about 690 MB, once. The sound of your voice never leaves this Mac.".into(), vec![("Download", Act::Fetch), ("Skip", Act::SkipTalk)]),
                (None, true, Mic::Refused) => ("The microphone is turned off for Meow. You can turn it on in System Settings, under Microphone.".into(), vec![("Open Settings", Act::MicSettings), ("Skip", Act::SkipTalk)]),
                (None, true, _) => ("Optional: speak instead of typing. The sound of your voice never leaves this Mac.".into(), vec![("Allow microphone", Act::AskMic), ("Skip", Act::SkipTalk)]),
            },
            Some(Step::Keys) => (format!("Press {} now. That opens Meow from anywhere. If another app answers instead, choose other keys.", keys.replace('+', " + ")), vec![("Other keys", Act::OtherKeys), ("Skip", Act::SkipKeys)]),
            None => {
                let talk = if self.voice || self.fetching.is_some() { ", or hold it and talk" } else { "" };
                let open = if keys.contains('+') { format!("Press {}", keys.replace('+', " + ")) } else { "Click the cat in the menu bar".into() };
                (format!("{open} and type what you want{talk}. Press Esc twice to stop Meow at any time. Everything else is in the menu of the cat at the top of the screen."), vec![("Try it: open Calculator", Act::Try), ("Done", Act::Done)])
            }
        };
        (text, buttons)
    }

    fn card(&self, keys: &str) -> Card {
        let now = self.now();
        let at = STEPS.iter().position(|s| Some(s.0) == now);
        let (text, buttons) = self.say(keys);
        let rows = STEPS.iter().map(|(s, name)| {
            let note = match (s, self.fetching) {
                (Step::Talk, Some(p)) => format!("{p}%"),
                (Step::Talk, None) if !self.done(*s) => "optional".into(),
                (Step::Talk, None) if !self.voice || self.mic != Mic::Allowed => "later".into(),
                _ => String::new(),
            };
            Row { name, note, done: self.done(*s), now: Some(*s) == now }
        }).collect();
        Card {
            title: if at.is_some() { "Let's get Meow ready" } else { "Meow is ready" }.into(),
            count: at.map_or(String::new(), |i| format!("Step {} of {}", i + 1, STEPS.len())),
            rows,
            text,
            progress: self.fetching.filter(|_| now == Some(Step::Talk)).map(|p| p as f32 / 100.0),
            buttons: buttons.iter().map(|b| b.0.to_string()).collect(),
            // Without a main one: Enter must not do what nobody asked for.
            main: now != Some(Step::Keys),
        }
    }
}

/// Whether there is something that Meow can't do without, or this Mac has not seen the steps yet.
pub fn needed() -> bool {
    !store::set_up() || !super::trusted() || !super::may_see()
}

/// Whether all is there that a task needs.
pub fn usable() -> bool {
    super::trusted() && super::may_see()
}

pub fn showing() -> bool {
    matches!(*lock(&VIEW), View::Setup(_))
}

/// Shows the steps in place of whatever there is.
pub fn begin(keys: &str) {
    let known = store::set_up();
    let mut f = lock(&FACTS).take().unwrap_or_default();
    (f.talk_passed, f.keys_passed) = (f.talk_passed || known, f.keys_passed || known || !keys.contains('+'));
    f.again |= std::env::args().any(|a| a == "--again");
    look(&mut f);
    *lock(&FACTS) = Some(f);
    *lock(&VIEW) = View::Setup(card(keys));
    watch();
}

/// All steps from the start, for someone who asks for them.
pub fn begin_anew(keys: &str) {
    store::set_set_up(false);
    *lock(&FACTS) = None;
    begin(keys);
}

pub fn card(keys: &str) -> Card {
    let f = facts();
    if f.now().is_none() {
        store::set_set_up(true);
    }
    f.card(keys)
}

/// The bar goes to the side while the user is busy with macOS. Gives what it has to leave free, if there is something.
pub fn aside() -> Option<Option<Rect>> {
    let f = facts();
    let sent = match f.now()? {
        Step::Claude => f.asked_login,
        Step::Click => f.asked_click,
        Step::See => f.asked_see,
        Step::Talk => f.mic == Mic::Refused || f.asked_mic && f.mic == Mic::NotAsked,
        Step::Keys => false,
    };
    sent.then_some(f.settings)
}

pub fn button(i: usize, keys: &str) -> Option<Act> {
    facts().say(keys).1.get(i).map(|b| b.1)
}

/// The shortcut was pressed. True if that was what the step waited for.
pub fn pressed() -> bool {
    let waits = facts().now() == Some(Step::Keys);
    if waits {
        change(|f| f.keys_passed = true);
    }
    waits
}

/// What can be asked at once, without waiting for anything.
fn look(f: &mut Facts) {
    (f.click, f.see) = (super::trusted(), super::may_see());
    f.voice = has_voice();
    f.mic = mic();
    f.settings = screen::system_place();
    f.question = screen::system_asks();
}

/// Keeps looking for what has changed, as long as the steps are in view.
fn watch() {
    if WATCHING.swap(true, SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        while showing() {
            let before = facts();
            let login = if before.login == Login::Ready { Login::Ready } else { login() };
            // Asked by another process of this app, as macOS tells this one only what was so when it started.
            let sees_next = before.sees_next || before.now() == Some(Step::See) && another_sees();
            let (fetching, failed) = fetched(before.failed);
            change(|f| {
                look(f);
                (f.login, f.sees_next, f.fetching, f.failed) = (login, sees_next && !f.see, fetching, failed);
            });
            let now = facts();
            if now.now() != before.now() || now.login != before.login {
                log::line(&format!("setup: next is {:?}, Claude {:?}, microphone {:?}", now.now(), now.login, now.mic));
            }
            if now != before {
                super::tell_bar(News::Refresh);
            }
            if now.login == Login::Ready && before.login != Login::Ready {
                agent::get_ready();
            }
            if now.voice && !before.voice {
                voice_is_there();
            }
            if now.sees_next && !now.again && now.now() == Some(Step::See) {
                std::thread::sleep(Duration::from_millis(1600)); // Time to read why.
                log::line("setup: the screen may be seen, so Meow starts again");
                return later(restart);
            }
            std::thread::sleep(Duration::from_millis(700));
        }
        WATCHING.store(false, SeqCst);
        // It may have been opened again at this very moment.
        if showing() {
            watch();
        }
    });
}

fn login() -> Login {
    if store::model() == dsh::MODEL || claude::check_login().is_ok() {
        Login::Ready
    } else if super::own_claude().exists() {
        Login::SignedOut
    } else {
        Login::NoClaude
    }
}

fn another_sees() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    Command::new(exe).arg("--may-see").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

fn mic() -> Mic {
    let sound = Cf::string("soun");
    let n: isize = unsafe { msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: sound.raw() as *const AnyObject] };
    match n {
        0 => Mic::NotAsked,
        3 => Mic::Allowed,
        _ => Mic::Refused,
    }
}

fn has_voice() -> bool {
    let d = ear::folder();
    ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt", super::VOICE_LIBRARY, "libonnxruntime.1.17.1.dylib"].iter().all(|f| d.join(f).exists())
}

/// How far the voice is, and whether it failed.
fn fetched(failed: bool) -> (Option<u8>, bool) {
    let mut c = lock(&FETCH);
    let Some(child) = c.as_mut() else { return (None, failed) };
    match child.try_wait() {
        Ok(None) => {
            let size: u64 = std::fs::read_dir(ear::folder()).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
            (Some((size * 100 / VOICE_SIZE).min(99) as u8), false)
        }
        end => {
            *c = None;
            let ok = end.is_ok_and(|s| s.is_some_and(|s| s.success())) && has_voice();
            log::line(if ok { "setup: the voice is there" } else { "setup: the voice did not arrive" });
            if ok {
                voice_is_there();
            }
            (None, !ok)
        }
    }
}

/// The listening process has seen that there was none, so it starts anew.
fn voice_is_there() {
    voice::renew();
    if store::talks() {
        voice::warm();
    }
}

fn fetch() {
    // In the app, or in the project while it is being worked on.
    let script = bundle().map_or(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/get-voice.sh")), |b| b.join("Contents/Resources/get-voice.sh"));
    let mut c = lock(&FETCH);
    if c.is_none() {
        *c = Command::new("/bin/sh").arg(script).arg(ear::folder()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
        let started = c.is_some();
        drop(c);
        change(|f| (f.fetching, f.failed) = (started.then_some(0), !started));
        // It goes on when the steps are closed, and somebody has to notice the end.
        std::thread::spawn(|| while lock(&FETCH).is_some() {
            std::thread::sleep(Duration::from_secs(1));
            if !showing() {
                let (p, bad) = fetched(false);
                change(|f| (f.fetching, f.failed) = (p, bad));
            }
        });
    }
}

/// A download that is under way ends with Meow.
pub fn stop_fetching() {
    if let Some(mut c) = lock(&FETCH).take() {
        end_tree(&c);
        let _ = c.wait();
    }
}

/// Where the user finds Meow in the window that opens with the +.
fn folder() -> &'static str {
    if bundle().is_some_and(|b| b.starts_with(super::home())) { "the Applications folder of your home" } else { "Applications" }
}

fn settings(page: &str) {
    super::open_url(&format!("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_{page}"));
}

/// Claude Code asks and answers in a terminal, so it gets one.
fn sign_in() {
    let file = store::dir().join("sign-in.command");
    let text = "#!/bin/sh\n# Made by Meow: installs Claude Code if it is missing, and signs in with your Claude plan.\nclear\nexport PATH=\"$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH\"\ncommand -v claude >/dev/null || curl -fsSL https://claude.ai/install.sh | bash\nclaude auth login && printf '\\nDone. You can close this window and go back to Meow.\\n'\n";
    let made = std::fs::write(&file, text).and_then(|_| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)));
    if made.is_ok() {
        super::open_file(&file);
    }
}

/// Does what a button says. The rest is up to the bar.
pub fn act(a: Act) {
    log::line(&format!("setup: {a:?}"));
    match a {
        Act::SignIn => {
            change(|f| f.asked_login = true);
            sign_in();
        }
        // No message of macOS is needed: Meow is on that list since it first looked whether it is allowed.
        Act::AskClick => {
            change(|f| f.asked_click = true);
            settings("Accessibility");
        }
        // Older versions of macOS answer this with a message that leads to the settings. Newer ones do nothing at all,
        // and don't even put Meow on the list: the user has to add it there.
        Act::AskSee => {
            let before = std::mem::replace(&mut lock(&FACTS).get_or_insert_with(Facts::default).asked_see, true);
            ui::ask_to_see();
            if before {
                return settings("ScreenCapture"); // Whoever asks again wants to get there.
            }
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(1200));
                if !screen::system_asks() {
                    settings("ScreenCapture");
                }
            });
        }
        Act::ShowQuestion => drop(std::thread::spawn(screen::show_question)),
        Act::Restart => later(restart),
        Act::Fetch => fetch(),
        Act::AskMic => {
            change(|f| f.asked_mic = true);
            let sound = Cf::string("soun");
            let done = RcBlock::new(|_: Bool| super::tell_bar(News::Refresh));
            unsafe {
                let _: () = msg_send![class!(AVCaptureDevice), requestAccessForMediaType: sound.raw() as *const AnyObject, completionHandler: &*done];
            }
        }
        Act::MicSettings => settings("Microphone"),
        Act::SkipTalk => change(|f| f.talk_passed = true),
        Act::SkipKeys => change(|f| f.keys_passed = true),
        Act::OtherKeys | Act::Try | Act::Done => {}
    }
}

/// Ends Meow and starts it again. The new one waits for the end of this one, or it would only show it.
fn restart() {
    let me = std::process::id().to_string();
    let wait = "while kill -0 \"$1\" 2>/dev/null; do sleep 0.1; done; shift; exec \"$@\"";
    let mut c = Command::new("/bin/sh");
    c.args(["-c", wait, "meow", &me]);
    match (bundle(), std::env::current_exe()) {
        (Some(app), _) => c.args(["/usr/bin/open", "-n"]).arg(app).args(["--args", "--again"]),
        (None, Ok(exe)) => c.arg(exe).arg("--again"),
        _ => return,
    };
    if c.stdin(Stdio::null()).spawn().is_ok() {
        ui::end();
    }
}

/// Every step as it looks, for `bar::looks`. The pictures in macos/INSTALL.md are made of these.
#[cfg(debug_assertions)]
pub fn samples() -> Vec<Card> {
    let a = Facts { login: Login::SignedOut, ..Default::default() };
    let b = Facts { login: Login::Ready, ..a.clone() };
    let c = Facts { asked_click: true, ..b.clone() };
    let d = Facts { click: true, ..c.clone() };
    let e = Facts { sees_next: true, ..d.clone() };
    let f = Facts { see: true, sees_next: false, ..e.clone() };
    let g = Facts { fetching: Some(43), ..f.clone() };
    let h = Facts { talk_passed: true, ..g.clone() };
    let i = Facts { fetching: None, voice: true, mic: Mic::Allowed, keys_passed: true, ..h.clone() };
    let j = Facts { asked_see: true, ..d.clone() };
    let k = Facts { voice: true, ..f.clone() };
    [a, b, c, d, e, f, g, h, i, j, k].iter().map(|f| f.card("Option+Space")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_step_after_the_other() {
        let mut f = Facts::default();
        let buttons = |f: &Facts| f.say("Option+Space").1.into_iter().map(|b| b.1).collect::<Vec<_>>();
        assert!(f.now() == Some(Step::Claude) && buttons(&f).is_empty());
        f.login = Login::NoClaude;
        assert_eq!(buttons(&f), [Act::SignIn]);
        f.login = Login::Ready;
        assert_eq!(buttons(&f), [Act::AskClick]);
        f.click = true;
        assert_eq!(buttons(&f), [Act::AskSee]);
        // The message of macOS comes first, then its settings. The way there is always open.
        (f.asked_see, f.question) = (true, true);
        assert!(f.say("").0.contains("message") && buttons(&f) == [Act::ShowQuestion]);
        f.question = false;
        assert!(f.say("").0.contains("press the small +") && buttons(&f) == [Act::AskSee]);
        // Allowed, but only for the next start. If that didn't help, the user decides.
        f.sees_next = true;
        assert!(buttons(&f).is_empty());
        f.again = true;
        assert_eq!(buttons(&f), [Act::Restart]);
        (f.see, f.sees_next) = (true, false);
        assert_eq!(buttons(&f), [Act::Fetch, Act::SkipTalk]);
        f.voice = true;
        assert_eq!(buttons(&f), [Act::AskMic, Act::SkipTalk]);
        f.mic = Mic::Refused;
        assert_eq!(buttons(&f), [Act::MicSettings, Act::SkipTalk]);
        f.mic = Mic::Allowed;
        assert_eq!(f.now(), Some(Step::Keys));
        assert!(!f.card("Option+Space").main);
        f.keys_passed = true;
        assert_eq!(buttons(&f), [Act::Try, Act::Done]);
        // macOS took a permission away: only that step comes back.
        f.see = false;
        assert_eq!(f.now(), Some(Step::See));
        assert_eq!(f.card("Option+Space").rows.iter().filter(|r| !r.done).count(), 1);
    }
}
