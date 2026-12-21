//! What the app needs from the operating system directly: the mouse while it is outside our
//! windows (egui only knows the pointer over the window it belongs to), and the file manager.
use std::path::Path;

#[cfg(windows)]
mod imp {
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(key: i32) -> i16;
        fn GetCursorPos(point: *mut Point) -> i32;
    }

    pub fn left_down() -> bool {
        unsafe { GetAsyncKeyState(1) as u16 & 0x8000 != 0 }
    }

    pub fn cursor() -> Option<(f32, f32)> {
        let mut p = Point { x: 0, y: 0 };
        (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x as f32, p.y as f32))
    }

    pub fn reveal(path: &std::path::Path, select: bool) {
        let mut cmd = std::process::Command::new("explorer.exe");
        if select {
            cmd.arg(format!("/select,{}", path.display()));
        } else {
            cmd.arg(path);
        }
        let _ = cmd.spawn();
    }

    pub fn terminal(dir: &std::path::Path, command: &[String]) -> std::io::Result<()> {
        use std::os::windows::process::CommandExt;
        // Windows Terminal when it is there, else a console window of its own.
        let mut wt = std::process::Command::new("wt.exe");
        wt.arg("-d").arg(dir);
        if !command.is_empty() {
            // Through cmd, so the terminal stays open once the command is done.
            wt.arg("cmd.exe").arg("/K").args(command);
        }
        if wt.spawn().is_ok() {
            return Ok(());
        }
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        let mut cmd = std::process::Command::new("cmd.exe");
        if !command.is_empty() {
            cmd.arg("/K").args(command);
        }
        cmd.current_dir(dir).creation_flags(CREATE_NEW_CONSOLE).spawn().map(drop)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;

    #[repr(C)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
        fn CGEventCreate(source: *const c_void) -> *mut c_void;
        fn CGEventGetLocation(event: *const c_void) -> CGPoint;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    pub fn left_down() -> bool {
        // 0: the combined session state; button 0: left.
        unsafe { CGEventSourceButtonState(0, 0) }
    }

    pub fn cursor() -> Option<(f32, f32)> {
        unsafe {
            let event = CGEventCreate(std::ptr::null());
            if event.is_null() {
                return None;
            }
            let p = CGEventGetLocation(event);
            CFRelease(event);
            Some((p.x as f32, p.y as f32))
        }
    }

    pub fn reveal(path: &std::path::Path, select: bool) {
        let mut cmd = std::process::Command::new("open");
        if select {
            cmd.arg("-R");
        }
        let _ = cmd.arg(path).spawn();
    }

    pub fn terminal(dir: &std::path::Path, command: &[String]) -> std::io::Result<()> {
        if command.is_empty() {
            return std::process::Command::new("open").args(["-a", "Terminal"]).arg(dir).spawn().map(drop);
        }
        let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
        let line = format!("cd {} && {}", quote(&dir.to_string_lossy()), command.iter().map(|c| quote(c)).collect::<Vec<_>>().join(" "));
        let script = format!("tell application \"Terminal\"\nactivate\ndo script \"{}\"\nend tell", line.replace('\\', "\\\\").replace('"', "\\\""));
        std::process::Command::new("osascript").args(["-e", &script]).spawn().map(drop)
    }
}

/// Is the left mouse button held right now?
pub fn left_down() -> bool {
    imp::left_down()
}

/// Cursor position on the desktop, from the top-left corner: physical pixels on Windows,
/// points on macOS.
pub fn cursor() -> Option<(f32, f32)> {
    imp::cursor()
}

/// Open `path` in the file manager or its default app; with `select`, show it in its folder.
pub fn reveal(path: &Path, select: bool) {
    imp::reveal(path, select)
}

/// Open a terminal window in `dir`, running `command` there if it is not empty.
pub fn terminal(dir: &Path, command: &[String]) -> std::io::Result<()> {
    imp::terminal(dir, command)
}

/// Shortcut text written the Windows way, as this platform's keyboard has it.
pub fn label(text: &str) -> std::borrow::Cow<'_, str> {
    label_for(text, cfg!(target_os = "macos"))
}

fn label_for(text: &str, mac: bool) -> std::borrow::Cow<'_, str> {
    if !mac {
        return text.into();
    }
    let lower = text.to_ascii_lowercase();
    let starts = |at: usize, word: &str| lower[at..].starts_with(word) && !text[..at].chars().next_back().is_some_and(char::is_alphabetic);
    // Shortcuts that stay on Ctrl on a Mac: the system owns Cmd+Tab, and Ctrl+J is the terminal's newline.
    let stays = |rest: &str| {
        ["+tab", "+shift+tab", "+pg"].iter().any(|k| rest.starts_with(k)) || (rest.starts_with("+j") && !rest[2..].starts_with(|c: char| c.is_alphabetic()))
    };
    let mut out = String::with_capacity(text.len() + 8);
    let mut i = 0;
    while i < text.len() {
        let upper = text[i..].starts_with(char::is_uppercase);
        if starts(i, "ctrl") && !lower[i + 4..].starts_with(char::is_alphabetic) && !stays(&lower[i + 4..]) {
            out.push_str(if upper { "Cmd" } else { "cmd" });
            i += 4;
        } else if starts(i, "alt+") {
            out.push_str(if upper { "Option" } else { "option" });
            i += 3;
        } else {
            let c = text[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_untouched_off_the_mac() {
        for text in ["Ctrl+O", "verbose (ctrl+o)", "Alt+P", "Ctrl+Tab / Ctrl+Shift+Tab"] {
            assert_eq!(label_for(text, false), text);
        }
    }

    #[test]
    fn mac_labels_say_cmd_and_option() {
        assert_eq!(label_for("Ctrl+O", true), "Cmd+O");
        assert_eq!(label_for("verbose (ctrl+o)", true), "verbose (cmd+o)");
        assert_eq!(label_for("Ctrl+1…8, Ctrl+9", true), "Cmd+1…8, Cmd+9");
        assert_eq!(label_for("Smaller (Ctrl −)", true), "Smaller (Cmd −)");
        assert_eq!(label_for("Click to expand · ctrl+click to view the file", true), "Click to expand · cmd+click to view the file");
        assert_eq!(label_for("Alt+P", true), "Option+P");
        assert_eq!(label_for("Shift+Alt+D", true), "Shift+Option+D");
    }

    #[test]
    fn mac_labels_keep_ctrl_where_the_key_stays_ctrl() {
        for text in ["Ctrl+Tab / Ctrl+Shift+Tab", "Ctrl+PgDn / Ctrl+PgUp", "Enter / Shift+Enter, Ctrl+J"] {
            assert_eq!(label_for(text, true), text);
        }
    }

    #[test]
    fn words_that_contain_alt_are_left_alone() {
        assert_eq!(label_for("Alternate salt", true), "Alternate salt");
    }
}

/// The taskbar button and the graphics card's scheduler: Windows only.
#[cfg(windows)]
mod win {
use std::ffi::c_void;

#[link(name = "gdi32")]
unsafe extern "system" {
    fn D3DKMTSetProcessSchedulingPriorityClass(process: *mut c_void, class: i32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
}

/// Ask Windows to schedule this app's drawing ahead of normal-priority apps on the graphics card.
/// A game that keeps the card busy otherwise makes every frame here wait its turn. The app draws
/// little, so the game gives up next to nothing.
pub fn raise_gpu_priority() {
    const HIGH: i32 = 4;
    unsafe { D3DKMTSetProcessSchedulingPriorityClass(GetCurrentProcess(), HIGH) };
}

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumThreadWindows(thread: u32, visit: unsafe extern "system" fn(*mut c_void, isize) -> i32, param: isize) -> i32;
    fn GetWindowTextW(hwnd: *mut c_void, text: *mut u16, max: i32) -> i32;
    fn CreateIcon(instance: *mut c_void, w: i32, h: i32, planes: u8, bpp: u8, and: *const u8, xor: *const u8) -> *mut c_void;
    fn DestroyIcon(icon: *mut c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

struct Find {
    title: Vec<u16>,
    hit: *mut c_void,
}

unsafe extern "system" fn visit(hwnd: *mut c_void, param: isize) -> i32 {
    let find = unsafe { &mut *(param as *mut Find) };
    let mut text = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) }.max(0) as usize;
    if text[..n] == find.title[..] {
        find.hit = hwnd;
        return 0;
    }
    1
}

/// One of our own windows, found by its title. Call from the UI thread.
fn window(title: &str) -> Option<*mut c_void> {
    let mut find = Find { title: title.encode_utf16().collect(), hit: std::ptr::null_mut() };
    unsafe { EnumThreadWindows(GetCurrentThreadId(), visit, &mut find as *mut Find as isize) };
    (!find.hit.is_null()).then_some(find.hit)
}

/// A round dot with a dark rim, as an icon.
fn dot(rgb: [u8; 3]) -> *mut c_void {
    const N: i32 = 32;
    let mut bgra = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let d = (x as f32 + 0.5 - 16.0).hypot(y as f32 + 0.5 - 16.0);
            let fill = (13.0 - d).clamp(0.0, 1.0);
            let alpha = (15.5 - d).clamp(0.0, 1.0);
            let ch = |c: u8| (c as f32 * (0.25 + 0.75 * fill)) as u8;
            bgra.extend([ch(rgb[2]), ch(rgb[1]), ch(rgb[0]), (alpha * 255.0) as u8]);
        }
    }
    let mask = vec![0u8; (N * N / 8) as usize];
    unsafe { CreateIcon(std::ptr::null_mut(), N, N, 1, 32, mask.as_ptr(), bgra.as_ptr()) }
}

/// Put a coloured dot on the taskbar button of the window with this title, or take it off.
/// Call from the UI thread. False when the window or the taskbar could not be reached.
pub fn badge(title: &str, color: Option<[u8; 3]>) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList};
    use windows::Win32::UI::WindowsAndMessaging::HICON;
    thread_local! {
        static TASKBAR: Option<ITaskbarList3> = unsafe {
            let bar: Option<ITaskbarList3> = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok();
            bar.filter(|b| b.HrInit().is_ok())
        };
    }
    let Some(hwnd) = window(title) else { return false };
    TASKBAR.with(|bar| {
        let Some(bar) = bar else { return false };
        let icon = color.map(dot);
        let set = unsafe { bar.SetOverlayIcon(HWND(hwnd), HICON(icon.unwrap_or(std::ptr::null_mut())), windows::core::PCWSTR::null()) };
        if let Some(icon) = icon {
            unsafe { DestroyIcon(icon) };
        }
        set.is_ok()
    })
}
}

#[cfg(windows)]
pub use win::{badge, raise_gpu_priority};

#[cfg(not(windows))]
pub fn raise_gpu_priority() {}

/// Nothing to badge here; true so the caller counts it as done.
#[cfg(not(windows))]
pub fn badge(_title: &str, _color: Option<[u8; 3]>) -> bool {
    true
}
