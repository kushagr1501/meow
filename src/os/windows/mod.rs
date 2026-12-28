//! Everything Meow needs from Windows.
mod capture;
mod input;
pub mod mic;
mod screen;
mod text;
pub mod ui;
pub use capture::*;
pub use input::*;
pub use screen::*;
pub use text::*;
#[cfg(debug_assertions)]
pub use ui::fonts;
pub use ui::moves;

use crate::state::{self, News};
use std::os::windows::{io::AsRawHandle, process::CommandExt};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::core::{HSTRING, PCSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;

pub use windows::Win32::Foundation::{HWND as Win, POINT as Point, RECT as Rect};
pub use windows::Win32::UI::Accessibility::IUIAutomation as Ui;

pub const NAME: &str = "Windows";

pub fn to_number(h: Win) -> isize {
    h.0 as isize
}

pub fn from_number(n: isize) -> Win {
    windows::Win32::Foundation::HWND(n as *mut _)
}

/// A thread needs one of these while it looks at windows.
pub struct Session(bool);

impl Session {
    pub fn new() -> Session {
        Session(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

pub fn tell_bar(n: News) {
    let m = match n {
        News::Refresh => ui::WM_REFRESH,
        News::Heard => ui::WM_HEARD,
        News::Talking => ui::WM_TALKING,
    };
    unsafe {
        let _ = PostMessageW(state::bar(), m, WPARAM(0), LPARAM(0));
    }
}

pub fn bar_shows() -> bool {
    let bar = state::bar();
    !bar.is_invalid() && unsafe { IsWindowVisible(bar) }.as_bool()
}

pub fn show_bar(yes: bool) {
    unsafe {
        let _ = ShowWindow(state::bar(), if yes { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}

/// Year, month, day, hour, minute and second, as the user's clock shows them.
pub fn now() -> [u32; 6] {
    let t = unsafe { GetLocalTime() };
    [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond].map(u32::from)
}

/// `data` next to the program.
pub fn data_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("data"))).unwrap_or_default()
}

/// `voice` next to the program.
pub fn voice_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("voice"))).unwrap_or_default()
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
}

/// The user's documents and desktop, wherever OneDrive has put them.
pub fn folders() -> (PathBuf, PathBuf) {
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let get = |id, name: &str| unsafe {
        SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok().and_then(|p| {
            let s = p.to_string().ok();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
            s
        }).map_or(home().join(name), PathBuf::from)
    };
    (get(&FOLDERID_Documents, "Documents"), get(&FOLDERID_Desktop, "Desktop"))
}

/// Ends a program that Meow started, and everything it started itself.
pub fn end_tree(child: &Child) {
    let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).creation_flags(0x0800_0000)
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
}

/// DeepSeek Harness without its window: its own starter does the same.
pub fn dsh() -> Option<Command> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Programs\DeepSeek Harness");
    let program = dir.join("DeepSeek Harness.exe");
    if !program.exists() {
        return None;
    }
    let mut c = Command::new(program);
    c.env("ELECTRON_RUN_AS_NODE", "1").arg("--expose-internals").arg(dir.join(r"resources\app.asar\dsh\node_modules\@deepseek-ai\dsh-desktop-host\lib\cli.js"));
    Some(c)
}

/// Where Claude Code puts itself.
pub fn own_claude() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(r".local\bin\claude.exe")
}

pub fn no_window(c: &mut Command) {
    c.creation_flags(0x0800_0000);
}

/// Ends every Claude process together with Meow, however Meow ends.
pub fn tie_to_us(child: &Child) {
    static JOB: OnceLock<isize> = OnceLock::new();
    unsafe {
        let job = *JOB.get_or_init(|| {
            let Ok(job) = CreateJobObjectW(None, PCWSTR::null()) else { return 0 };
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const _, std::mem::size_of_val(&info) as u32);
            job.0 as isize
        });
        if job != 0 {
            let _ = AssignProcessToJobObject(HANDLE(job as *mut _), HANDLE(child.as_raw_handle()));
        }
    }
}

fn run_key(args: &[&str]) -> bool {
    let mut c = std::process::Command::new("reg");
    c.args(&args[..1]).arg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run").args(["/v", "Meow"]).args(&args[1..]);
    c.creation_flags(0x0800_0000).stdin(std::process::Stdio::null()).output().is_ok_and(|o| o.status.success())
}

pub fn starts_by_itself() -> bool {
    run_key(&["query"])
}

pub fn start_by_itself(on: bool) {
    let exe = std::env::current_exe().map(|e| format!("\"{}\" --quiet", e.display())).unwrap_or_default();
    if on { run_key(&["add", "/t", "REG_SZ", "/f", "/d", &exe]) } else { run_key(&["delete", "/f"]) };
}

pub const VOICE_LIBRARY: &str = "sherpa-onnx-c-api.dll";

pub struct Library(HMODULE);

impl Library {
    pub fn open(file: &std::path::Path) -> Option<Library> {
        unsafe { LoadLibraryExW(&HSTRING::from(file.as_os_str()), HANDLE::default(), LOAD_WITH_ALTERED_SEARCH_PATH) }.ok().map(Library)
    }

    pub fn find(&self, name: &std::ffi::CStr) -> Option<unsafe extern "system" fn() -> isize> {
        unsafe { GetProcAddress(self.0, PCSTR(name.as_ptr() as *const u8)) }
    }
}

/// Windows may use this program's memory for others until it is needed again.
pub fn rest() {
    unsafe {
        let _ = EmptyWorkingSet(GetCurrentProcess());
    }
}
