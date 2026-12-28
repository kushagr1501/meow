//! data/meow.log: what was done and how long it took. Never what was typed or said.
use crate::{os, state, store};
use std::io::Write;
use std::sync::{atomic::Ordering::SeqCst, Mutex};

static FILE: Mutex<()> = Mutex::new(());

pub fn line(s: &str) {
    if state::HEADLESS.load(SeqCst) {
        println!("[meow] {s}");
    }
    let _guard = state::lock(&FILE);
    let path = store::dir().join("meow.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 500_000) {
        let _ = std::fs::rename(&path, store::dir().join("meow.old.log"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let [y, m, d, h, min, sec] = os::now();
        let _ = writeln!(f, "{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{sec:02} {}", s.replace('\n', " "));
    }
}
