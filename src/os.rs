//! The mouse as Windows sees it. Needed for drags that leave one of our windows:
//! egui only knows the pointer while it is over the window it belongs to.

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

/// Is the left mouse button held right now?
pub fn left_down() -> bool {
    unsafe { GetAsyncKeyState(1) as u16 & 0x8000 != 0 }
}

/// Cursor position on the desktop, in physical pixels.
pub fn cursor() -> Option<(f32, f32)> {
    let mut p = Point { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x as f32, p.y as f32))
}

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
