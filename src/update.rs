//! Restarting into a newer build, and fetching one from GitHub Releases.
//!
//! Windows will not overwrite a running exe but will rename one. So the running copy is moved
//! aside (`coterminal.old-<pid>.exe`) and the new one takes its place; a watcher notices that the
//! file on disk is no longer the one that is running and the UI offers a restart. A local
//! `cargo build` and a downloaded release both arrive that way.
#[cfg(windows)]
mod imp {
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASE_API: &str = "https://api.github.com/repos/CheersLoveDani/coterminal/releases/latest";
const AGENT: &str = "coterminal-updater";
const EXE_ASSET: &str = "coterminal.exe";
const DLL_ASSET: &str = "coterminal_shell.dll";
const MAX_DOWNLOAD: u64 = 300 * 1024 * 1024;
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// A newer build is on disk. `version` is set when it came from a release.
#[derive(Clone)]
pub struct Ready {
    pub version: Option<String>,
}

#[derive(Default)]
struct Shared {
    ready: Mutex<Option<Ready>>,
    auto: AtomicBool,
}

pub struct Updater {
    shared: Arc<Shared>,
    exe: Option<PathBuf>,
    /// Running out of a cargo `target` folder: never replaced by a release.
    pub dev: bool,
}

type Stamp = (SystemTime, u64);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn aside(path: &Path) -> PathBuf {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("exe");
    path.with_extension(format!("old-{}.{ext}", std::process::id()))
}

/// Delete copies that earlier runs moved aside. One that is still running stays put.
fn sweep(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("coterminal") && (name.contains(".old-") || name.contains(".new.")) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Move the running file aside and leave a copy under its own name, so a build can write there.
fn detach(path: &Path) -> bool {
    let old = aside(path);
    if std::fs::rename(path, &old).is_err() {
        return false;
    }
    if std::fs::copy(&old, path).is_err() {
        let _ = std::fs::rename(&old, path);
        return false;
    }
    true
}

/// Put `new` where `path` is, moving whatever is running from there aside.
fn swap_in(new: &Path, path: &Path) -> bool {
    let old = aside(path);
    let _ = std::fs::remove_file(&old);
    if path.exists() && std::fs::rename(path, &old).is_err() {
        return false;
    }
    if std::fs::rename(new, path).is_err() {
        let _ = std::fs::rename(&old, path);
        return false;
    }
    true
}

fn numbers(version: &str) -> Vec<u64> {
    version.trim().trim_start_matches('v').split(['.', '-', '+']).map_while(|p| p.parse().ok()).collect()
}

fn newer(candidate: &str, than: &str) -> bool {
    let (a, b) = (numbers(candidate), numbers(than));
    !a.is_empty() && a > b
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    let response = ureq::get(url).header("User-Agent", AGENT).header("Accept", "application/octet-stream, application/vnd.github+json").call().ok()?;
    let mut bytes = Vec::new();
    response.into_body().into_reader().take(MAX_DOWNLOAD + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_DOWNLOAD).then_some(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Download a release file and check it against the SHA-256 GitHub lists for it.
fn download(asset: &serde_json::Value, to: &Path) -> bool {
    use sha2::Digest;
    let (Some(url), Some(want)) = (
        asset.get("browser_download_url").and_then(|v| v.as_str()).filter(|u| u.starts_with("https://github.com/")),
        asset.get("digest").and_then(|v| v.as_str()).and_then(|d| d.strip_prefix("sha256:")),
    ) else {
        return false;
    };
    let Some(bytes) = fetch(url) else { return false };
    if !hex(&sha2::Sha256::digest(&bytes)).eq_ignore_ascii_case(want) {
        return false;
    }
    std::fs::write(to, bytes).is_ok()
}

/// Look for a newer release and put it in place. Returns its version when one was installed.
fn install_latest(exe: &Path) -> Option<String> {
    let release: serde_json::Value = serde_json::from_slice(&fetch(RELEASE_API)?).ok()?;
    let tag = release.get("tag_name")?.as_str()?;
    if !newer(tag, VERSION) {
        return None;
    }
    let assets = release.get("assets")?.as_array()?;
    let named = |name: &str| assets.iter().find(|a| a.get("name").and_then(|n| n.as_str()) == Some(name));
    let new_exe = exe.with_extension("new.exe");
    if !download(named(EXE_ASSET)?, &new_exe) {
        let _ = std::fs::remove_file(&new_exe);
        return None;
    }
    // The Explorer menu handler is optional: only refresh it where one is installed.
    let dll = exe.with_file_name(DLL_ASSET);
    if let Some(asset) = named(DLL_ASSET).filter(|_| dll.exists()) {
        let new_dll = dll.with_extension("new.dll");
        if !download(asset, &new_dll) || !swap_in(&new_dll, &dll) {
            let _ = std::fs::remove_file(&new_dll);
        }
    }
    if !swap_in(&new_exe, exe) {
        let _ = std::fs::remove_file(&new_exe);
        return None;
    }
    Some(tag.trim_start_matches('v').to_string())
}

impl Updater {
    pub fn start(ctx: &egui::Context, auto: bool) -> Self {
        let shared = Arc::new(Shared::default());
        shared.auto.store(auto, Ordering::Relaxed);
        let Ok(exe) = std::env::current_exe() else { return Self { shared, exe: None, dev: false } };
        let dev = exe.components().any(|c| c.as_os_str().eq_ignore_ascii_case("target"));
        if let Some(dir) = exe.parent() {
            sweep(dir);
        }
        if dev {
            detach(&exe);
        }
        let running = stamp(&exe);

        let (path, out, repaint) = (exe.clone(), shared.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut last = running;
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let now = stamp(&path);
                // Wait for the same stamp twice and a readable file: the linker may still be writing.
                let settled = now.is_some() && now == last && now != running && std::fs::File::open(&path).is_ok();
                last = now;
                if settled {
                    let mut ready = out.ready.lock().unwrap_or_else(|e| e.into_inner());
                    if ready.is_none() {
                        *ready = Some(Ready { version: None });
                        repaint.request_repaint();
                    }
                }
            }
        });

        if !dev {
            let (path, out, repaint) = (exe.clone(), shared.clone(), ctx.clone());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(20));
                loop {
                    if out.auto.load(Ordering::Relaxed) && out.ready.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
                        if let Some(version) = install_latest(&path) {
                            *out.ready.lock().unwrap_or_else(|e| e.into_inner()) = Some(Ready { version: Some(version) });
                            repaint.request_repaint();
                        }
                    }
                    std::thread::sleep(CHECK_EVERY);
                }
            });
        }
        Self { shared, exe: Some(exe), dev }
    }

    pub fn ready(&self) -> Option<Ready> {
        self.shared.ready.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_auto(&self, on: bool) {
        self.shared.auto.store(on, Ordering::Relaxed);
    }

    /// Start the build that is on disk now. The caller closes this window once it returns true.
    pub fn relaunch(&self) -> bool {
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        let Some(exe) = self.exe.as_ref() else { return false };
        std::process::Command::new(exe).arg(RESTARTED).creation_flags(DETACHED_PROCESS).spawn().is_ok()
    }
}

/// Passed to the new process by `relaunch`: wait for the old window to go, then reopen its panes.
pub const RESTARTED: &str = "--restarted";

pub fn restarted() -> bool {
    std::env::args().any(|a| a == RESTARTED)
}

fn marker(config: &Path) -> PathBuf {
    config.with_extension("restart")
}

/// Note which panes (tab id, pane index) had Claude running, for the next process to reopen.
pub fn remember_panes(config: &Path, panes: &[(u64, usize)]) {
    if let Ok(json) = serde_json::to_string(panes) {
        let _ = std::fs::write(marker(config), json);
    }
}

/// The panes noted by the process that restarted into this one.
pub fn take_panes(config: &Path) -> Vec<(u64, usize)> {
    let path = marker(config);
    let panes = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let _ = std::fs::remove_file(&path);
    if restarted() { panes } else { Vec::new() }
}
}

/// Other systems: nothing to restart into and nothing to fetch yet.
#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    pub const VERSION: &str = env!("CARGO_PKG_VERSION");

    #[derive(Clone)]
    pub struct Ready {
        pub version: Option<String>,
    }

    pub struct Updater {
        pub dev: bool,
    }

    impl Updater {
        pub fn start(_ctx: &egui::Context, _auto: bool) -> Self {
            Self { dev: false }
        }

        pub fn ready(&self) -> Option<Ready> {
            None
        }

        pub fn set_auto(&self, _on: bool) {}

        pub fn relaunch(&self) -> bool {
            false
        }
    }

    pub fn restarted() -> bool {
        false
    }

    pub fn remember_panes(_config: &Path, _panes: &[(u64, usize)]) {}

    pub fn take_panes(_config: &Path) -> Vec<(u64, usize)> {
        Vec::new()
    }
}

pub use imp::*;
