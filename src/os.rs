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
