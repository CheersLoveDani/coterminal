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
