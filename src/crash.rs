//! What happens when the app stops without being asked to.
//!
//! A window has no console, so every panic is written to a log beside the saved state. The open
//! conversations are noted in `state.live` while the app runs; the file goes away on a normal exit,
//! so finding one at startup means the last run was cut short and its panes should be reopened.
//! On Windows a second, windowless copy of the app waits for this one and starts it again if it
//! crashed. Closing it, or ending it from Task Manager, is not a crash.

use std::io::Write;
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 1024 * 1024;

/// `state.crash.log`, beside the saved state.
pub fn log_path(config: &Path) -> PathBuf {
    config.with_extension("crash.log")
}

/// Add an entry to the crash log. Never panics: this runs while something else already has.
pub fn note(log: &Path, what: &str) {
    if std::fs::metadata(log).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(log, log.with_extension("log.old"));
    }
    if let Some(dir) = log.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
        let _ = writeln!(file, "== unix time {at}, version {}, pid {}\n{what}\n", crate::update::VERSION, std::process::id());
    }
}

/// Record every panic, on any thread, with where it came from.
pub fn install(config: &Path) {
    let log = log_path(config);
    let ui = std::thread::current().id();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let trace = std::backtrace::Backtrace::force_capture();
        note(&log, &format!("thread '{}': {info}\n{trace}", thread.name().unwrap_or("unnamed")));
        before(info);
        // Nothing is left to draw the window: stop here rather than unwind through the window system.
        if !cfg!(test) && thread.id() == ui {
            die();
        }
    }));
}

/// The exit code of a Rust panic, and of `die`.
const CRASHED: u32 = 101;

/// The exit code after losing the graphics card, which no conversation is to blame for.
const LOST_GRAPHICS: u32 = 102;

/// End the process now, in a way the watcher takes for a crash.
fn die() -> ! {
    die_with(CRASHED)
}

fn die_with(code: u32) -> ! {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        let _ = TerminateProcess(GetCurrentProcess(), code);
    }
    #[cfg(not(windows))]
    let _ = code;
    std::process::abort()
}

/// The graphics library ends the app on any error unless told otherwise. Most cost one frame, so
/// write them down and carry on. A lost graphics card, or errors that keep coming, need a new start.
pub fn survive_graphics_errors(device: &eframe::wgpu::Device, card: String, config: &Path) {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    const WINDOW: Duration = Duration::from_secs(10);
    const TOO_MANY: u32 = 200;
    let log = log_path(config);
    let since = Instant::now();
    let on = card.clone();
    let seen = Mutex::new((Instant::now(), 0u32));
    device.on_uncaptured_error(std::sync::Arc::new(move |e: eframe::wgpu::Error| {
        let count = {
            let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
            if seen.0.elapsed() > WINDOW {
                *seen = (Instant::now(), 0);
            }
            seen.1 += 1;
            seen.1
        };
        if count <= 3 {
            note(&log, &format!("graphics error on {on}: {e}"));
        }
        if count >= TOO_MANY {
            note(&log, "graphics errors kept coming: starting again");
            die_with(LOST_GRAPHICS);
        }
    }));
    let log = log_path(config);
    device.set_device_lost_callback(move |reason, why| {
        if reason != eframe::wgpu::DeviceLostReason::Destroyed {
            note(&log, &format!("the graphics card was lost after {} s: {why}\n{card}", since.elapsed().as_secs()));
            die_with(LOST_GRAPHICS);
        }
    });
}

/// A pane with Claude running in it.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct LivePane {
    pub tab: u64,
    pub pane: usize,
    pub session: Option<String>,
    /// In the middle of a turn.
    pub busy: bool,
}

fn live_path(config: &Path) -> PathBuf {
    config.with_extension("live")
}

pub fn write_live(config: &Path, panes: &[LivePane]) {
    if let Ok(json) = serde_json::to_vec(panes) {
        let _ = write_whole(&live_path(config), &json);
    }
}

/// The panes of a run that was cut short. Empty after a normal exit.
pub fn read_live(config: &Path) -> Vec<LivePane> {
    std::fs::read(live_path(config)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn clear_live(config: &Path) {
    let _ = std::fs::remove_file(live_path(config));
}

/// Replace a file in one step, so that stopping half way leaves the old one rather than part of the new.
pub fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)
}

/// Passed to the copy that replaces a crashed one.
const RECOVERED: &str = "--recovered";
/// Also passed when it keeps crashing: leave the conversations closed, in case one is the reason.
const CLOSED: &str = "--closed-panes";
#[cfg(windows)]
const WATCH: &str = "--watch";

pub fn recovered() -> bool {
    std::env::args().any(|a| a == RECOVERED)
}

pub fn keep_closed() -> bool {
    std::env::args().any(|a| a == CLOSED)
}

/// Did a process that ended with `code` crash? Ending it from outside gives 1 or -1, and Windows
/// uses a few codes of its own for Ctrl+C and for shutting down.
#[cfg(any(windows, test))]
fn is_crash(code: u32) -> bool {
    const CTRL_C: u32 = 0xC000_013A;
    const SHUTTING_DOWN: [u32; 2] = [0xC000_0142, 0xC000_026B];
    code == CRASHED || code == LOST_GRAPHICS || ((0xC000_0000..0xD000_0000).contains(&code) && code != CTRL_C && !SHUTTING_DOWN.contains(&code))
}

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq)]
enum Next {
    Reopen,
    StartClosed,
    GiveUp,
}

/// What to do about a crash at `now`, given the earlier ones. Keeps the list to the last ten minutes.
#[cfg(any(windows, test))]
fn after_crash(crashes: &mut Vec<u64>, now: u64) -> Next {
    crashes.retain(|at| now.saturating_sub(*at) < 600);
    crashes.push(now);
    match crashes.len() {
        0..=2 => Next::Reopen,
        3 => Next::StartClosed,
        _ => Next::GiveUp,
    }
}

/// The same for losing the graphics card. The conversations always come back, and the next start
/// draws another way, so it takes longer to give up.
#[cfg(any(windows, test))]
fn after_loss(losses: &mut Vec<u64>, now: u64) -> Next {
    losses.retain(|at| now.saturating_sub(*at) < 600);
    losses.push(now);
    if losses.len() <= 8 { Next::Reopen } else { Next::GiveUp }
}

#[cfg(windows)]
mod watcher {
    use super::*;
    use std::os::windows::process::CommandExt;

    const DETACHED_PROCESS: u32 = 0x0000_0008;

    /// Start the copy that waits for this process.
    pub fn start(config: &Path) {
        let Ok(exe) = std::env::current_exe() else { return };
        let null = std::process::Stdio::null;
        let _ = std::process::Command::new(exe).args([WATCH, &std::process::id().to_string()]).arg(config).creation_flags(DETACHED_PROCESS).stdin(null()).stdout(null()).stderr(null()).spawn();
    }

    /// Wait for a process to end and give its exit code.
    fn wait_for(pid: u32) -> Option<u32> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject};
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            WaitForSingleObject(process, INFINITE);
            let mut code = 0;
            let read = GetExitCodeProcess(process, &mut code);
            let _ = CloseHandle(process);
            read.ok().map(|_| code)
        }
    }

    /// If this process was started as a watcher, do that job. Returns whether it was.
    pub fn run() -> bool {
        let mut args = std::env::args_os().skip(1);
        if args.next().is_none_or(|a| a != WATCH) {
            return false;
        }
        let pid = args.next().and_then(|a| a.to_str()?.parse().ok());
        let (Some(pid), Some(config), Ok(exe)) = (pid, args.next().map(PathBuf::from), std::env::current_exe()) else { return true };
        let Some(code) = wait_for(pid).filter(|code| is_crash(*code)) else { return true };
        let log = log_path(&config);
        let lost = code == LOST_GRAPHICS;
        let history = config.with_extension(if lost { "graphics-lost" } else { "crashes" });
        let mut crashes: Vec<u64> = std::fs::read(&history).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let next = if lost { after_loss(&mut crashes, now) } else { after_crash(&mut crashes, now) };
        let _ = std::fs::write(&history, serde_json::to_vec(&crashes).unwrap_or_default());
        note(&log, &format!("process {pid} ended with code {code:#x}: {next:?}"));
        let args: &[&str] = match next {
            Next::Reopen => &[RECOVERED],
            Next::StartClosed => &[RECOVERED, CLOSED],
            Next::GiveUp => {
                give_up(&log);
                return true;
            }
        };
        let mut args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        if lost {
            args.push(format!("{}{}", crate::gpu::LOST_ARG, crashes.len()));
            // A driver that is starting again itself needs a moment.
            std::thread::sleep(std::time::Duration::from_secs(crashes.len().min(5) as u64));
        }
        // A build may be writing the file just now: keep trying for a while.
        for _ in 0..60 {
            if std::process::Command::new(&exe).args(&args).creation_flags(DETACHED_PROCESS).spawn().is_ok() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        note(&log, "could not start it again");
        true
    }

    fn give_up(log: &Path) {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        use windows::core::HSTRING;
        let text = HSTRING::from(format!("Coterminal keeps crashing, so it was not started again.\n\nThe reasons are in {}", log.display()));
        unsafe { MessageBoxW(None, &text, &HSTRING::from("Coterminal"), MB_OK | MB_ICONERROR) };
    }
}

#[cfg(windows)]
pub use watcher::{run as run_watcher, start as start_watcher};

/// Elsewhere nothing starts the app again, but its panes still reopen the next time it runs.
#[cfg(not(windows))]
pub fn run_watcher() -> bool {
    false
}

#[cfg(not(windows))]
pub fn start_watcher(_config: &Path) {}


#[cfg(test)]
mod tests {
    #[test]
    fn a_panic_is_written_down() {
        let dir = std::env::temp_dir().join(format!("coterminal-crash-{}", std::process::id()));
        let config = dir.join("state.json");
        super::install(&config);
        let _ = std::thread::Builder::new().name("doomed".into()).spawn(|| panic!("the reason it stopped")).unwrap().join();
        let text = std::fs::read_to_string(super::log_path(&config)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.contains("doomed") && text.contains("the reason it stopped") && text.contains("crash.rs"), "{text}");
    }

    #[test]
    fn only_crashes_are_restarted() {
        for code in [101, 102, 0xC000_0005, 0xC000_0409] {
            assert!(super::is_crash(code), "{code:#x}");
        }
        for code in [0, 1, u32::MAX, 0xC000_013A, 0xC000_0142] {
            assert!(!super::is_crash(code), "{code:#x}");
        }
    }

    #[test]
    fn a_crash_loop_ends() {
        use super::{Next, after_crash};
        let mut crashes = Vec::new();
        let next: Vec<_> = [0, 10, 20, 30].iter().map(|s| after_crash(&mut crashes, 1000 + s)).collect();
        assert_eq!(next, [Next::Reopen, Next::Reopen, Next::StartClosed, Next::GiveUp]);
        assert_eq!(after_crash(&mut crashes, 5000), Next::Reopen, "old crashes are forgotten");
    }

    #[test]
    fn losing_the_graphics_card_keeps_the_conversations() {
        use super::{Next, after_loss};
        let mut losses = Vec::new();
        let next: Vec<_> = (0..9).map(|s| after_loss(&mut losses, 1000 + s)).collect();
        assert!(next[..8].iter().all(|n| *n == Next::Reopen), "{next:?}");
        assert_eq!(next[8], Next::GiveUp);
    }
}
