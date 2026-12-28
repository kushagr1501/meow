//! The part that hears, in a process of its own (meow --ear): the speech model needs a lot of memory,
//! and all of it is free again as soon as this process ends. Everything stays on this computer: no sound is saved or sent.
//!
//! It is told, line by line:  warm | hold <n> | chat <n> | finish | cancel
//! It answers:                L <loudness> | P <n> <words so far> | F <n> <all words> | E <n> <problem> | N <n> <notice> | D <n> <figures for the log>
//! `hold` hears one sentence, until `finish`. `chat` keeps the microphone open, sentence after sentence, until `cancel`.
use std::ffi::{c_char, c_void, CStr, CString};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use crate::os::{self, mic::Real};

pub const RATE: usize = 16000;
/// After this long without work Windows may use the model's memory for others. Getting it back takes far less than loading.
const IDLE: Duration = Duration::from_secs(60);

static ENGINE: OnceLock<Result<Engine, String>> = OnceLock::new();

fn tell(s: &str) {
    let mut o = std::io::stdout().lock();
    if writeln!(o, "{}", s.replace(['\r', '\n'], " ")).and_then(|_| o.flush()).is_err() {
        std::process::exit(0); // Meow is gone.
    }
}

// ---- The speech model, through the C interface of sherpa-onnx 1.12.20

type P = *const c_void;

struct Engine {
    recognizer: P,
    create: unsafe extern "C" fn(P) -> P,
    accept: unsafe extern "C" fn(P, i32, *const f32, i32),
    decode: unsafe extern "C" fn(P, P),
    result: unsafe extern "C" fn(P) -> *const *const c_char,
    free_result: unsafe extern "C" fn(*const *const c_char),
    free: unsafe extern "C" fn(P),
}
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

pub fn folder() -> PathBuf {
    if let (true, Some(d)) = (cfg!(debug_assertions), std::env::var_os("MEOW_VOICE")) {
        return d.into();
    }
    os::voice_dir()
}

impl Engine {
    fn load() -> Result<Engine, String> {
        let dir = folder();
        let missing = || format!("The voice files are missing in {}", dir.display());
        let path = |n: &str| CString::new(dir.join(n).to_string_lossy().as_bytes()).unwrap_or_default();
        let (enc, dec, join, tokens) = (path("encoder.int8.onnx"), path("decoder.int8.onnx"), path("joiner.int8.onnx"), path("tokens.txt"));
        if !dir.join("encoder.int8.onnx").exists() || !dir.join("tokens.txt").exists() {
            return Err(missing());
        }
        unsafe {
            let lib = os::Library::open(&dir.join(os::VOICE_LIBRARY)).ok_or_else(missing)?;
            let f = |n: &CStr| lib.find(n).ok_or_else(|| "The voice engine is another version".to_string());
            // The whole configuration in 8-byte words. Zero means "the usual".
            let mut c = [0usize; 96];
            c[0] = RATE | 128 << 32; // sample rate, and how many sound bands this model wants
            c[1] = enc.as_ptr() as usize;
            c[2] = dec.as_ptr() as usize;
            c[3] = join.as_ptr() as usize;
            c[12] = tokens.as_ptr() as usize;
            c[13] = 4.min(std::thread::available_parallelism().map_or(2, |n| n.get())); // More than 4 made it slower.
            c[14] = c"cpu".as_ptr() as usize;
            c[15] = c"nemo_transducer".as_ptr() as usize;
            c[39] = c"greedy_search".as_ptr() as usize;
            let make: unsafe extern "C" fn(P) -> P = std::mem::transmute(f(c"SherpaOnnxCreateOfflineRecognizer")?);
            let recognizer = make(c.as_ptr() as P);
            if recognizer.is_null() {
                return Err("The voice model could not be loaded".into());
            }
            Ok(Engine {
                recognizer,
                create: std::mem::transmute(f(c"SherpaOnnxCreateOfflineStream")?),
                accept: std::mem::transmute(f(c"SherpaOnnxAcceptWaveformOffline")?),
                decode: std::mem::transmute(f(c"SherpaOnnxDecodeOfflineStream")?),
                result: std::mem::transmute(f(c"SherpaOnnxGetOfflineStreamResult")?),
                free_result: std::mem::transmute(f(c"SherpaOnnxDestroyOfflineRecognizerResult")?),
                free: std::mem::transmute(f(c"SherpaOnnxDestroyOfflineStream")?),
            })
        }
    }

    fn words(&self, sound: &[f32]) -> String {
        self.hear(sound).0
    }

    /// The words, and at which sample the last of them was said.
    fn hear(&self, sound: &[f32]) -> (String, usize) {
        let gain = gain_for(sound);
        let mut padded: Vec<f32> = sound.iter().map(|v| (v * gain).clamp(-1.0, 1.0)).collect();
        padded.resize(sound.len() + RATE * 3 / 10, 0.0); // A little silence, or the last word can go missing.
        unsafe {
            let st = (self.create)(self.recognizer);
            if st.is_null() {
                return (String::new(), 0);
            }
            (self.accept)(st, RATE as i32, padded.as_ptr(), padded.len() as i32);
            (self.decode)(self.recognizer, st);
            let r = (self.result)(st);
            let text = if r.is_null() || (*r).is_null() { String::new() } else { CStr::from_ptr(*r).to_string_lossy().trim().to_string() };
            let mut last = 0;
            if !r.is_null() {
                // After the text come: the times in seconds, how many, and (two further on) the pieces of words.
                let (times, count, pieces) = (*r.add(1) as *const f32, *(r.add(2) as *const i32), *r.add(4) as *const *const c_char);
                if !times.is_null() && !pieces.is_null() {
                    for i in 0..count.max(0) as usize {
                        // A full stop is often placed long after the last word.
                        if !(*pieces.add(i)).is_null() && CStr::from_ptr(*pieces.add(i)).to_string_lossy().chars().any(char::is_alphanumeric) {
                            last = (*times.add(i) * RATE as f32) as usize;
                        }
                    }
                }
                (self.free_result)(r);
            }
            (self.free)(st);
            (text, last.min(sound.len()))
        }
    }
}

/// How much louder the sound has to be. Of quiet speech the model understands little or nothing at all,
/// and many headsets are quiet. Not without limit, or the noise of an empty room would turn into words.
fn gain_for(sound: &[f32]) -> f32 {
    const TOP: usize = 160; // The loudest hundredth of a second, so that a single click does not count.
    if sound.len() <= TOP {
        return 1.0;
    }
    let mut v: Vec<f32> = sound.iter().map(|s| s.abs()).collect();
    let at = v.len() - TOP;
    let top = *v.select_nth_unstable_by(at, f32::total_cmp).1;
    (0.4 / top.max(1e-5)).clamp(1.0, 40.0)
}

// ---- The microphone

pub const PIECE: usize = RATE / 50; // 20 ms

enum Mic {
    Real(Real),
    /// For tests: a recording, at the speed of speech, and silence after it.
    File { sound: Vec<f32>, began: Instant, at: usize },
}

impl Mic {
    fn open() -> Result<Mic, String> {
        Mic::open_one(None)
    }

    /// `which`: its place in the list of `mics`, or none for the one that the user prefers.
    fn open_one(which: Option<usize>) -> Result<Mic, String> {
        if let (true, Some(f)) = (cfg!(debug_assertions), std::env::var_os("MEOW_MIC")) {
            let b = std::fs::read(f).map_err(|e| e.to_string())?;
            let from = b.windows(4).position(|w| w == b"data").map_or(0, |i| i + 8);
            let sound = b[from..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
            return Ok(Mic::File { sound, began: Instant::now(), at: 0 });
        }
        Real::open(which).map(Mic::Real)
    }

    /// The next 20 ms, once they are there.
    fn piece(&mut self) -> Option<Vec<f32>> {
        match self {
            Mic::Real(m) => m.piece(),
            Mic::File { sound, began, at } => {
                if (began.elapsed().as_millis() as usize) < *at / (RATE / 1000) {
                    return None;
                }
                let out = (*at..*at + PIECE).map(|i| sound.get(i).copied().unwrap_or(0.0)).collect();
                *at += PIECE;
                Some(out)
            }
        }
    }
}

fn loud(p: &[f32]) -> f32 {
    (p.iter().map(|v| v * v).sum::<f32>() / p.len().max(1) as f32).sqrt()
}

/// Less than this is not even a quiet room: the microphone is muted or not in use.
const DEAD: f32 = 0.0003;

/// Looks for a microphone that gives any sound, when the preferred one does not.
fn livelier(names: &[String]) -> Option<(Mic, String)> {
    (1..names.len()).find_map(|i| {
        let mut m = Mic::open_one(Some(i)).ok()?;
        let (t, mut peak) = (Instant::now(), 0f32);
        while t.elapsed() < Duration::from_millis(500) {
            match m.piece() {
                Some(p) => peak = peak.max(loud(&p)),
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        (peak > DEAD).then(|| (m, names[i].clone()))
    })
}

fn silent(name: &str) -> String {
    format!("No sound is coming from your microphone: {name}. Plug in your headset, or turn the microphone on: many laptops have a microphone key.{}", if cfg!(target_os = "macos") { " On a Mac, also check System Settings, Privacy & Security, Microphone." } else { "" })
}

/// Tells what may be speech from the noise of the room, by how loud it is. Only a hint: the model has the last word.
struct Gate {
    /// How loud the last seconds were. Complete silence, which some microphones put between words, says nothing.
    recent: std::collections::VecDeque<f32>,
    floor: f32,
}

impl Gate {
    fn new() -> Gate {
        Gate { recent: Default::default(), floor: 0.0008 }
    }

    fn is_speech(&mut self, rms: f32) -> bool {
        if rms > 0.0003 {
            self.recent.push_back(rms);
            if self.recent.len() > 250 {
                self.recent.pop_front();
            }
            if self.recent.len() >= 25 {
                let mut v: Vec<f32> = self.recent.iter().copied().collect();
                let at = v.len() * 15 / 100;
                self.floor = v.select_nth_unstable_by(at, f32::total_cmp).1.min(0.02);
            }
        }
        rms > (self.floor * 2.5).max(0.0012)
    }
}

struct Heard {
    sound: Vec<f32>,
    /// What the model made of the first `upto` samples.
    text: String,
    upto: usize,
    over: bool,
}

/// One sentence, for as long as the shortcut is held.
fn listen(n: &str, orders: &Receiver<String>) -> Result<(), String> {
    let mut mic = Mic::open()?;
    let heard = Mutex::new(Heard { sound: vec![], text: String::new(), upto: 0, over: false });
    let news = Condvar::new();
    let failed = AtomicBool::new(false);
    let out = std::thread::scope(|scope| {
        // The model works beside the recording, so no word is lost.
        scope.spawn(|| {
            let engine = match ENGINE.get_or_init(Engine::load) {
                Ok(e) => e,
                Err(e) => {
                    failed.store(true, SeqCst);
                    return tell(&format!("E {n} {e}"));
                }
            };
            loop {
                let mut h = heard.lock().unwrap();
                while !h.over && h.sound.len() < h.upto + RATE / 4 {
                    h = news.wait_timeout(h, Duration::from_millis(100)).unwrap().0;
                }
                if h.over {
                    return;
                }
                let sound = h.sound.clone();
                drop(h);
                let text = engine.words(&sound);
                let mut h = heard.lock().unwrap();
                h.upto = sound.len();
                if h.text != text && !h.over {
                    h.text = text;
                    tell(&format!("P {n} {}", h.text));
                }
                drop(h);
                news.notify_all();
            }
        });

        let mut gate = Gate::new();
        let (mut last_speech, mut peak, mut told) = (0, 0f32, Instant::now());
        let done = loop {
            if failed.load(SeqCst) {
                break false;
            }
            match orders.try_recv().as_deref() {
                Ok("finish") => break true,
                Ok("warm") => {}
                Ok(_) => break false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => std::process::exit(0),
                Err(_) => {}
            }
            let Some(p) = mic.piece() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            let rms = (p.iter().map(|v| v * v).sum::<f32>() / p.len().max(1) as f32).sqrt();
            peak = peak.max(rms);
            let mut h = heard.lock().unwrap();
            h.sound.extend(p);
            let len = h.sound.len();
            drop(h);
            news.notify_all();
            if gate.is_speech(rms) {
                last_speech = len;
            }
            if told.elapsed() > Duration::from_millis(30) {
                told = Instant::now();
                tell(&format!("L {:.3}", loudness(rms)));
            }
            if len > RATE * 4 && peak < 0.0002 {
                tell(&format!("E {n} {}", silent(&os::mic::names().first().cloned().unwrap_or_default())));
                break false;
            }
            if len > RATE * 60 {
                break true;
            }
        };
        drop(mic); // The microphone is off before anything else happens.

        let mut h = heard.lock().unwrap();
        // What came after the last speech adds nothing, so usually the words are there already.
        let need = if last_speech == 0 { h.sound.len() } else { (last_speech + RATE / 10).min(h.sound.len()) };
        while done && h.upto < need && !failed.load(SeqCst) {
            if h.sound.len() < h.upto + RATE / 4 {
                let more = h.upto + RATE / 4;
                h.sound.resize(more, 0.0);
                news.notify_all();
            }
            h = news.wait_timeout(h, Duration::from_millis(100)).unwrap().0;
        }
        h.over = true;
        news.notify_all();
        (done && !failed.load(SeqCst)).then(|| h.text.clone())
    });
    if let Some(text) = out {
        tell(&format!("F {n} {text}"));
    }
    Ok(())
}

fn words_of(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// How long a pause has to be for the sentence to be over. A finished sentence needs less than one left hanging.
fn pause_after(text: &str) -> usize {
    const OPEN: [&str; 27] = ["and", "then", "the", "a", "an", "to", "of", "for", "with", "in", "on", "at", "or", "but", "my", "is", "from", "that", "so", "um", "uh", "by", "about", "called", "also", "this", "next"];
    let last = words_of(text).pop().unwrap_or_default();
    let ms = if crate::instant::is_complete(text) { 450 } else if OPEN.contains(&last.as_str()) { 1500 } else if text.ends_with(['.', '?', '!']) { 700 } else { 900 };
    RATE * ms / 1000
}

/// What the recording and the understanding of a conversation share.
#[derive(Default)]
struct Room {
    sound: Vec<f32>,
    text: String,
    upto: usize,
    /// Where the last word was said.
    said: usize,
    /// Counts sentences and cuts, so that late work on an earlier one is dropped.
    part: u32,
    go: bool,
    over: bool,
}

impl Room {
    /// Forgets everything but the last `keep` samples.
    fn cut(&mut self, keep: usize) {
        let n = self.sound.len().saturating_sub(keep);
        self.sound.drain(..n);
        self.text.clear();
        (self.upto, self.said, self.go) = (0, 0, false);
        self.part += 1;
    }
}

/// The microphone stays open until `cancel`, whatever else goes on.
fn chat(n: &str, orders: &Receiver<String>) -> Result<(), String> {
    let mut mic = Some(Mic::open()?);
    let room = Mutex::new(Room::default());
    let news = Condvar::new();
    let failed = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let engine = match ENGINE.get_or_init(Engine::load) {
                Ok(e) => e,
                Err(e) => {
                    failed.store(true, SeqCst);
                    return tell(&format!("E {n} {e}"));
                }
            };
            loop {
                let mut r = room.lock().unwrap();
                while !r.over && (!r.go || r.sound.len() < r.upto + RATE / 4) {
                    r = news.wait_timeout(r, Duration::from_millis(100)).unwrap().0;
                }
                if r.over {
                    return;
                }
                let (sound, part) = (r.sound.clone(), r.part);
                drop(r);
                let (text, said) = engine.hear(&sound);
                let mut r = room.lock().unwrap();
                if r.part == part {
                    (r.upto, r.text, r.said) = (sound.len(), text, said);
                }
            }
        });

        let mut gate = Gate::new();
        let (mut speech, mut last_speech, mut same_since) = (0, 0, 0);
        let (mut shown, mut force) = (String::new(), None::<Instant>);
        let (mut told, mut heard_at) = (Instant::now(), Instant::now());
        let (mut began, mut sounded, mut noticed) = (Instant::now(), false, false);
        let real = matches!(mic, Some(Mic::Real { .. }));
        let (mut names, mut listed) = (if real { os::mic::names() } else { vec![] }, Instant::now());
        let mut name = names.first().cloned().unwrap_or_default();
        tell(&format!("D {n} listening to {name}"));
        loop {
            if failed.load(SeqCst) {
                break;
            }
            match orders.try_recv() {
                Ok(o) => match o.split_once(' ').unwrap_or((&o, "")) {
                    ("finish", _) => force = Some(Instant::now()),
                    ("warm", _) => {}
                    _ => break,
                },
                Err(std::sync::mpsc::TryRecvError::Disconnected) => std::process::exit(0),
                Err(_) => {}
            }
            let Some(p) = mic.as_mut().and_then(Mic::piece) else {
                std::thread::sleep(Duration::from_millis(5));
                // Unplugged, or the computer slept: open it again, for as long as it takes.
                if heard_at.elapsed() > Duration::from_secs(2) {
                    heard_at = Instant::now();
                    drop(mic.take());
                    mic = Mic::open().ok();
                    if mic.is_none() && !noticed {
                        noticed = true;
                        tell(&format!("N {n} The microphone went away. I go on as soon as it is back."));
                    }
                }
                continue;
            };
            heard_at = Instant::now();
            let rms = (p.iter().map(|v| v * v).sum::<f32>() / p.len().max(1) as f32).sqrt();
            if rms > DEAD && !sounded {
                sounded = true;
                if noticed {
                    noticed = false;
                    tell(&format!("N {n} ")); // It is fine now.
                }
            }
            if real && !sounded && !noticed && began.elapsed() > Duration::from_secs(4) {
                if let Some((m, other)) = livelier(&names) {
                    tell(&format!("D {n} no sound from {name}, so now listening to {other}"));
                    (mic, name, sounded) = (Some(m), other, true);
                    continue;
                }
                noticed = true;
                tell(&format!("N {n} {}", silent(&name)));
            }
            // A headset was plugged in or out: go on with the one that Windows prefers now.
            if real && listed.elapsed() > Duration::from_secs(1) {
                listed = Instant::now();
                let new = os::mic::names();
                if new != names && !new.is_empty() {
                    drop(mic.take());
                    mic = Mic::open().ok();
                    name = new[0].clone();
                    names = new;
                    gate = Gate::new();
                    tell(&format!("D {n} now listening to {name}"));
                    tell(&format!("N {n} Now listening to {name}."));
                    (began, sounded, noticed) = (Instant::now(), false, false);
                    continue;
                }
            }
            if told.elapsed() > Duration::from_millis(30) {
                told = Instant::now();
                tell(&format!("L {:.3}", loudness(rms)));
            }

            let mut r = room.lock().unwrap();
            r.sound.extend(p);
            let len = r.sound.len();
            if gate.is_speech(rms) {
                speech += 1;
                last_speech = len;
                r.go |= speech >= 3;
            }
            news.notify_all();
            if r.text != shown {
                shown = r.text.clone();
                same_since = len;
                // Also when the model takes its words back: otherwise Meow waits for the end of a sentence that is gone.
                tell(&format!("P {n} {shown}"));
            }
            let quiet = len - last_speech;
            let clear = r.upto >= last_speech;
            if shown.is_empty() {
                if speech == 0 {
                    force = None;
                }
                let calm = (clear || speech < 3) && quiet > RATE && len > RATE * 2;
                // Noise that goes on: the model has listened to it and there are no words.
                let noise = r.text.is_empty() && r.upto > RATE * 3;
                if calm || noise {
                    r.cut(if calm { RATE / 2 } else { RATE });
                    (speech, last_speech, same_since) = (0, 0, 0);
                }
                continue;
            }
            let pause = pause_after(&shown);
            // Two ways to know that a sentence is over: it is quiet, or it is not quiet but no more words come.
            let why = if force.is_some_and(|f| clear || f.elapsed() > Duration::from_millis(1500)) {
                "asked"
            } else if clear && quiet > pause && len - r.said.min(len) > pause * 2 / 3 {
                "quiet"
            } else if r.upto.saturating_sub(r.said) > pause + RATE * 3 / 10 {
                "no more words"
            } else if len - same_since > RATE * 5 / 2 {
                "same words"
            } else if len > RATE * 30 {
                "too long"
            } else {
                continue;
            };
            let s = |n: usize| n as f32 / RATE as f32;
            tell(&format!("D {n} {:.1} s of sound, taken {:.2} s after the last word ({why}), room noise {:.4}", s(len), s(len - r.said.min(len)), gate.floor));
            tell(&format!("F {n} {shown}"));
            r.cut(0);
            (speech, last_speech, same_since) = (0, 0, 0);
            force = None;
            shown.clear();
        }
        drop(mic);
        room.lock().unwrap().over = true;
        news.notify_all();
    });
    Ok(())
}

fn loudness(rms: f32) -> f32 {
    (rms.max(0.0005) / 0.0010).log10().clamp(0.0, 1.9) / 1.9
}

pub fn run() {
    let (tx, orders) = channel::<String>();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                return;
            }
        }
    });
    let mut rested = false;
    loop {
        let order = match orders.recv_timeout(IDLE) {
            Ok(o) => o,
            Err(RecvTimeoutError::Timeout) => {
                if !rested && ENGINE.get().is_some() {
                    rested = true;
                    os::rest();
                }
                continue;
            }
            Err(_) => return,
        };
        rested = false;
        let (what, rest) = order.split_once(' ').unwrap_or((&order, ""));
        match what {
            "warm" => {
                // One round over a second of nothing brings all of the model back into memory.
                std::thread::spawn(|| {
                    if let Ok(e) = ENGINE.get_or_init(Engine::load) {
                        e.words(&vec![0.0; RATE]);
                    }
                });
            }
            "hold" | "chat" => {
                let r = if what == "hold" { listen(rest, &orders) } else { chat(rest, &orders) };
                if let Err(e) = r {
                    tell(&format!("E {rest} {e}"));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_the_rest_of_a_sentence() {
        assert!(pause_after("Open Notepad.") < pause_after("Open Notepad") && pause_after("Open Notepad") < pause_after("Open Notepad and."));
    }


    #[test]
    fn quiet_speech_gets_louder_and_an_empty_room_does_not_shout() {
        let tone = |a: f32| (0..RATE).map(|i| a * (i as f32 * 0.1).sin()).collect::<Vec<_>>();
        assert!((gain_for(&tone(0.02)) * 0.02 - 0.4).abs() < 0.05);
        assert_eq!(gain_for(&tone(0.8)), 1.0);
        assert!(gain_for(&tone(0.001)) * 0.001 < 0.05);
    }

    #[test]
    fn speech_stands_out_from_noise() {
        for noise in [0.0008, 0.003, 0.01] {
            let mut g = Gate::new();
            for _ in 0..100 {
                g.is_speech(noise);
            }
            assert!(!g.is_speech(noise) && g.is_speech(noise * 5.0 + 0.01), "{noise}");
        }
    }
}

/// For measuring: how long loading and understanding take.
#[cfg(debug_assertions)]
pub fn bench(files: &[String]) {
    let t = Instant::now();
    let e = match Engine::load() {
        Ok(e) => e,
        Err(e) => return println!("{e}"),
    };
    println!("load {} ms", t.elapsed().as_millis());
    for f in files {
        let b = std::fs::read(f).unwrap_or_default();
        let from = b.windows(4).position(|w| w == b"data").map_or(0, |i| i + 8);
        let s: Vec<f32> = b[from..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
        for _ in 0..1 {
            let t = Instant::now();
            let (w, last) = e.hear(&s);
            if std::env::var_os("MEOW_REST").is_some() {
                os::rest();
                let kb = std::fs::read_to_string("/proc/self/statm").ok().and_then(|s| s.split(' ').nth(1)?.parse::<u64>().ok()).unwrap_or(0) * 4;
                println!("  at rest: {} MB", kb / 1024);
            }
            println!("  {:.1}s of speech: {} ms  last word at {:.2}  {w}", s.len() as f32 / RATE as f32, t.elapsed().as_millis(), last as f32 / RATE as f32);
        }
    }
}
