//! The plain Win32 calls of the hover lookup: the pointer and the mouse
//! buttons the worker polls, and showing and hiding the popup without
//! activating it, kept out of screen captures. With `uia.rs` and
//! `recognise.rs`, the only files using the `windows` crate.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetWindowDisplayAffinity, GetWindowLongPtrW, SW_HIDE, SW_SHOWNOACTIVATE,
    SetWindowDisplayAffinity, SetWindowLongPtrW, ShowWindow, WDA_EXCLUDEFROMCAPTURE,
    WS_EX_NOACTIVATE,
};

use super::Point;

/// The pointer's position on the screen, in physical pixels (the process
/// is per-monitor DPI aware); `None` if it can't be read (e.g. on the
/// secure desktop).
pub fn pointer() -> Option<Point> {
    let mut point = POINT::default();
    // SAFETY: `point` is a valid, writable POINT.
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some(Point { x: point.x, y: point.y })
}

/// Whether the left, right or middle mouse button is down, or was pressed
/// since the last call (a quick click can fall between two polls).
pub fn button_down() -> bool {
    // Every button is asked, so each one's "pressed since" bit is reset.
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().fold(false, |down, vk| {
        // SAFETY: no preconditions. The high bit says whether it is down,
        // the low bit whether it was pressed since the last call.
        let state = unsafe { GetAsyncKeyState(i32::from(vk.0)) } as u16;
        down | (state & 0x8001 != 0)
    })
}

/// Shows the window `hwnd` without activating it, so the app in front
/// keeps its caret and keyboard. Makes sure it has `WS_EX_NOACTIVATE`,
/// without which a click in it would activate it. Call on the window's
/// thread.
pub fn show_without_activating(hwnd: isize) {
    let hwnd = HWND(hwnd as *mut c_void);
    // SAFETY: plain calls on a window handle; they fail harmlessly if the
    // window has gone.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if style & WS_EX_NOACTIVATE.0 as isize == 0 {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize);
        }
        // Kept out of screen captures, so the OCR fallback never reads it.
        let mut affinity = 0;
        if GetWindowDisplayAffinity(hwnd, &mut affinity).is_ok()
            && affinity != WDA_EXCLUDEFROMCAPTURE.0
            && let Err(e) = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)
        {
            tracing::debug!("the hover popup can't be kept out of captures: {e}");
        }
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

/// Hides the window `hwnd`. Call on the window's thread.
pub fn hide(hwnd: isize) {
    // SAFETY: as above.
    unsafe {
        let _ = ShowWindow(HWND(hwnd as *mut c_void), SW_HIDE);
    }
}
