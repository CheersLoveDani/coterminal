//! One window per state file, and the Explorer "Open in Claude Grid" entry.
//!
//! When a folder is opened while the app is already running, the new process drops a small
//! request file next to the state file and exits; the running app picks it up and opens a tab.
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub type Inbox = Arc<Mutex<Vec<PathBuf>>>;

fn inbox_dir(config: &Path) -> PathBuf {
    config.with_extension("inbox")
}

/// The folder named on the command line, if any.
pub fn folder_arg() -> Option<PathBuf> {
    std::env::args().skip(1).filter(|a| !a.starts_with("--")).map(|a| PathBuf::from(a.trim_end_matches('"'))).find(|p| p.is_dir())
}

/// True if this is the first instance using `config`. The lock lasts until the process ends.
pub fn claim(config: &Path) -> bool {
    if let Some(dir) = config.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(config.with_extension("lock")) {
        Ok(file) => {
            std::mem::forget(file);
            true
        }
        Err(_) => false,
    }
}

/// Ask the running instance to open `folder`.
pub fn send(config: &Path, folder: &Path) -> bool {
    let dir = inbox_dir(config);
    std::fs::create_dir_all(&dir).is_ok() && std::fs::write(dir.join(format!("{}.txt", uuid::Uuid::new_v4())), folder.to_string_lossy().as_bytes()).is_ok()
}

/// Watch for folders sent by later launches and wake the UI when one arrives.
pub fn watch(config: &Path, ctx: &egui::Context) -> Inbox {
    let inbox: Inbox = Default::default();
    let (dir, ctx, out) = (inbox_dir(config), ctx.clone(), inbox.clone());
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            let mut found = false;
            for entry in entries.flatten() {
                let path = entry.path();
                if let Ok(text) = std::fs::read_to_string(&path) {
                    let folder = PathBuf::from(text.trim());
                    if folder.is_dir() {
                        out.lock().unwrap().push(folder);
                        found = true;
                    }
                }
                let _ = std::fs::remove_file(&path);
            }
            if found {
                ctx.request_repaint();
            }
        }
    });
    inbox
}

/// Right-clicking a folder, and right-clicking the empty space inside one.
const MENU_KEYS: [(&str, &str); 2] = [(r"HKCU\Software\Classes\Directory\shell\ClaudeGrid", "%1"), (r"HKCU\Software\Classes\Directory\Background\shell\ClaudeGrid", "%V")];

fn reg(args: &[&str]) -> bool {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("reg")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn menu_registered() -> bool {
    reg(&["query", MENU_KEYS[0].0])
}

/// Add or remove the Explorer entry for the current user. Returns whether it worked.
pub fn set_menu(on: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe = exe.display().to_string();
    MENU_KEYS.iter().all(|(key, arg)| {
        if on {
            reg(&["add", key, "/ve", "/d", "Open in Claude Grid", "/f"])
                && reg(&["add", key, "/v", "Icon", "/d", &exe, "/f"])
                && reg(&["add", &format!(r"{key}\command"), "/ve", "/d", &format!("\"{exe}\" \"{arg}\""), "/f"])
        } else {
            reg(&["delete", key, "/f"]) || !reg(&["query", key])
        }
    })
}
