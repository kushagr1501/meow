#![windows_subsystem = "windows"]
//! Meow: a small assistant that operates the computer through the Claude login of Claude Code.
//!   meow                    the bar and the tray icon
//!   meow --exit             closes a running Meow
//!   meow --run "<task>"     one task without the bar; steps that need a yes are declined

mod act;
mod agent;
mod bar;
mod capture;
mod cat;
mod claude;
mod code;
mod draw;
mod dsh;
mod ear;
#[cfg(not(windows))]
mod edit;
mod instant;
mod log;
mod os;
mod screen;
mod sound;
mod state;
mod store;
mod voice;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--ear") {
        return ear::run();
    }
    // Asked by the first steps: macOS tells a program only what was allowed when it started.
    #[cfg(target_os = "macos")]
    if std::env::args().nth(1).as_deref() == Some("--may-see") {
        std::process::exit(!os::may_see() as i32);
    }
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--bench") {
        return ear::bench(&std::env::args().skip(2).collect::<Vec<_>>());
    }
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--looks") {
        return bar::looks(&std::env::args().nth(2).unwrap_or_default());
    }
    // What Claude would get to see now, to check it by hand.
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--look") {
        os::ui::prepare();
        let _ready = os::Session::new();
        let began = std::time::Instant::now();
        match screen::automation().and_then(|ui| screen::look(&ui)) {
            Ok(l) => {
                println!("{} ms\n{}", began.elapsed().as_millis(), l.text);
                let _ = std::fs::write(std::env::args().nth(2).unwrap_or("look.jpg".into()), l.jpeg);
            }
            Err(e) => println!("FAILED: {e}"),
        }
        return;
    }
    // A coding job without the bar: --code <project> <new|old> <wish>
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--code") {
        let a: Vec<String> = std::env::args().skip(2).collect();
        state::HEADLESS.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(s) = std::env::var("MEOW_STOP_AFTER").ok().and_then(|s| s.parse().ok()) {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(s));
                println!("{}", code::stop());
            });
        }
        println!("{:?}", if a[1] == "undo" { code::undo() } else { code::start(&a[0], &a[2], a[1] == "new") });
        return code::wait();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--exit") => {
            os::ui::exit_running();
        }
        Some("--run") => {
            os::ui::prepare();
            state::HEADLESS.store(true, std::sync::atomic::Ordering::SeqCst);
            match agent::run(&args[1..].join(" "), cfg!(debug_assertions) && std::env::var_os("MEOW_SPOKEN").is_some(), cfg!(debug_assertions) && std::env::var_os("MEOW_OPEN").is_some()) {
                Ok(s) => {
                    println!("OK: {s}");
                    code::wait();
                }
                Err(e) => {
                    println!("FAILED: {e}");
                    std::process::exit(1);
                }
            }
        }
        _ => {
            if let Err(e) = os::ui::start() {
                eprintln!("Meow could not start: {e}");
                log::line(&format!("could not start: {e}"));
                std::process::exit(1);
            }
        }
    }
}
