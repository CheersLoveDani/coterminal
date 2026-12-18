//! One window per state file, and the Explorer "Open in Coterminal" entry.
//!
//! When a folder is opened while the app is already running, the new process drops a small
//! request file next to the state file and exits; the running app picks it up and opens a tab.
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
#[cfg(windows)]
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
    lock(&config.with_extension("lock"))
}

#[cfg(windows)]
fn lock(path: &Path) -> bool {
    match std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(path) {
        Ok(file) => {
            std::mem::forget(file);
            true
        }
        Err(_) => false,
    }
}

#[cfg(unix)]
fn lock(path: &Path) -> bool {
    use std::os::unix::io::AsRawFd;
    match std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(path) {
        Ok(file) if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 => {
            std::mem::forget(file);
            true
        }
        _ => false,
    }
}

/// Where state went while the package still had its AppData writes redirected by Windows.
#[cfg(windows)]
fn redirected_state() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join(r"Packages\Coterminal_szph9wpcx5gz6\LocalCache\Roaming\coterminal\state.json"))
}

#[cfg(not(windows))]
fn redirected_state() -> Option<PathBuf> {
    None
}

/// Settle which state file this run uses, and whether it is the first to use it. `wait` is for a
/// copy that is taking over from one that is still closing.
pub fn open_state(wait: bool) -> (PathBuf, bool) {
    let redirected = redirected_state();
    let chosen = std::env::var_os("COTERMINAL_CONFIG").or_else(|| std::env::var_os("CLAUDE_GRID_CONFIG")).map(PathBuf::from);
    match chosen {
        Some(path) if Some(&path) != redirected.as_ref() => {
            let claimed = claim_soon(&path, wait);
            (path, claimed)
        }
        _ => settle(crate::app::default_state(), redirected, wait),
    }
}

/// Everything belongs in `home`. Move what an older run left at `old` there, unless a window is using it.
fn settle(home: PathBuf, old: Option<PathBuf>, wait: bool) -> (PathBuf, bool) {
    if let Some(old) = old.filter(|p| p.exists()) {
        if !claim_soon(&old, wait) {
            return (old, false);
        }
        return if claim(&home) && adopt(&old, &home) { (home, true) } else { (old, true) };
    }
    let claimed = claim_soon(&home, wait);
    (home, claimed)
}

fn claim_soon(config: &Path, wait: bool) -> bool {
    let started = std::time::Instant::now();
    loop {
        if claim(config) {
            return true;
        }
        if !wait || started.elapsed().as_secs() >= 15 {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Move the state at `old` to `home`, keeping what was there as `state.before-move.json`.
fn adopt(old: &Path, home: &Path) -> bool {
    let kept = home.with_extension("before-move.json");
    let had = home.exists();
    if had && std::fs::rename(home, &kept).is_err() {
        return false;
    }
    if std::fs::rename(old, home).is_err() {
        if had {
            let _ = std::fs::rename(&kept, home);
        }
        return false;
    }
    for ext in ["restart", "live", "crash.log"] {
        let _ = std::fs::rename(old.with_extension(ext), home.with_extension(ext));
    }
    true
}

/// Asks the running window to come to the front, in place of a folder.
const SHOW: &str = "--show";

/// Ask the running instance to come to the front.
pub fn show(config: &Path) -> bool {
    // This process was just started by the user, so it may hand the foreground on.
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
    }
    send(config, Path::new(SHOW))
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
                    if text.trim() == SHOW {
                        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
                        found = true;
                    }
                    let folder = PathBuf::from(text.trim());
                    if folder.is_dir() {
                        out.lock().unwrap_or_else(|e| e.into_inner()).push(folder);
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

#[cfg(windows)]
mod menu {
    use super::*;

    /// Right-clicking a folder, and right-clicking the empty space inside one.
    const MENU_KEYS: [(&str, &str); 2] = [(r"HKCU\Software\Classes\Directory\shell\Coterminal", "%1"), (r"HKCU\Software\Classes\Directory\Background\shell\Coterminal", "%V")];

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

    /// Where the identity package for the Windows 11 menu is unpacked.
    fn package_dir() -> Option<PathBuf> {
        Some(dirs::data_local_dir()?.join("coterminal").join("package"))
    }

    fn powershell(script: &str) -> bool {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    fn quoted(path: &Path) -> String {
        format!("'{}'", path.display().to_string().replace('\'', "''"))
    }

    /// Register the entry in the Windows 11 menu. That menu only lists apps with a package identity,
    /// so this registers a small package that points back at the folder the app runs from. It needs
    /// `coterminal_shell.dll` beside the exe, and Developer Mode, since the package is unsigned.
    fn install_package() -> bool {
        let (Ok(exe), Some(dir)) = (std::env::current_exe(), package_dir()) else { return false };
        let Some(bin) = exe.parent() else { return false };
        if !bin.join("coterminal_shell.dll").exists() {
            return false;
        }
        let files: [(&str, &[u8]); 4] = [
            ("AppxManifest.xml", include_bytes!("../package/AppxManifest.xml")),
            ("Assets/logo44.png", include_bytes!("../package/Assets/logo44.png")),
            ("Assets/logo150.png", include_bytes!("../package/Assets/logo150.png")),
            ("Assets/store.png", include_bytes!("../package/Assets/store.png")),
        ];
        if std::fs::create_dir_all(dir.join("Assets")).is_err() || files.iter().any(|(name, bytes)| std::fs::write(dir.join(name), bytes).is_err()) {
            return false;
        }
        let _ = std::fs::write(bin.join("coterminal.ico"), include_bytes!("../package/coterminal.ico"));
        let script = format!("Add-AppxPackage -Register {} -ExternalLocation {} -ErrorAction Stop", quoted(&dir.join("AppxManifest.xml")), quoted(bin));
        let ok = powershell(&script);
        if !ok {
            let _ = std::fs::remove_dir_all(&dir);
        }
        ok
    }

    fn package_installed() -> bool {
        package_dir().is_some_and(|dir| dir.join("AppxManifest.xml").exists())
    }

    pub fn menu_registered() -> bool {
        package_installed() || reg(&["query", MENU_KEYS[0].0])
    }

    fn set_classic_menu(on: bool) -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let exe = exe.display().to_string();
        MENU_KEYS.iter().all(|(key, arg)| {
            if on {
                reg(&["add", key, "/ve", "/d", "Open in Coterminal", "/f"])
                    && reg(&["add", key, "/v", "Icon", "/d", &exe, "/f"])
                    && reg(&["add", &format!(r"{key}\command"), "/ve", "/d", &format!("\"{exe}\" \"{arg}\""), "/f"])
            } else {
                reg(&["delete", key, "/f"]) || !reg(&["query", key])
            }
        })
    }

    /// Add or remove the Explorer entry for the current user. Returns whether it worked.
    /// Prefers the Windows 11 menu and falls back to the classic one ("Show more options").
    pub fn set_menu(on: bool) -> bool {
        if on {
            if install_package() {
                set_classic_menu(false);
                return true;
            }
            return set_classic_menu(true);
        }
        if package_installed() {
            if !powershell("Get-AppxPackage -Name Coterminal | Remove-AppxPackage -ErrorAction Stop") {
                return false;
            }
            if let Some(dir) = package_dir() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
        set_classic_menu(false)
    }
}

#[cfg(windows)]
pub use menu::{menu_registered, set_menu};

/// Is the Finder entry there for this copy of the app?
#[cfg(not(windows))]
pub fn menu_registered() -> bool {
    crate::finder::installed()
}

/// Add or remove the Finder entry for the current user. Returns whether it worked.
#[cfg(not(windows))]
pub fn set_menu(on: bool) -> bool {
    crate::finder::set(on)
}

#[cfg(test)]
mod tests {
    #[test]
    fn redirected_state_moves_home_once() {
        let dir = std::env::temp_dir().join(format!("coterminal-move-{}", std::process::id()));
        let (old, home) = (dir.join("old").join("state.json"), dir.join("home").join("state.json"));
        for (path, text) in [(&old, "real"), (&home, "stale")] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        std::fs::write(old.with_extension("restart"), "[]").unwrap();
        assert_eq!(super::settle(home.clone(), Some(old.clone()), false), (home.clone(), true));
        let read = |p: &std::path::Path| std::fs::read_to_string(p).unwrap();
        assert_eq!(read(&home), "real");
        assert_eq!(read(&home.with_extension("before-move.json")), "stale");
        assert!(home.with_extension("restart").exists() && !old.exists());
        // This process holds the lock now, so a second launch is told so and moves nothing.
        assert_eq!(super::settle(home.clone(), Some(old), false), (home.clone(), false));
        assert_eq!(read(&home), "real");
    }

    #[test]
    fn state_in_use_stays_where_it_is() {
        let dir = std::env::temp_dir().join(format!("coterminal-busy-{}", std::process::id()));
        let (old, home) = (dir.join("old").join("state.json"), dir.join("home").join("state.json"));
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "real").unwrap();
        assert!(super::claim(&old));
        assert_eq!(super::settle(home.clone(), Some(old.clone()), false), (old.clone(), false));
        assert!(old.exists() && !home.exists());
    }
}
