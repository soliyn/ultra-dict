//! The Windows side of the hotkey: a passive low-level keyboard hook
//! (`WH_KEYBOARD_LL`) and a clipboard reader.
//!
//! The hook runs on a thread of its own, which must pump messages for
//! Windows to call it. It never swallows a key (it always passes it on with
//! `CallNextHookEx`), and never blocks: Windows silently removes a hook
//! that takes too long. So it only feeds the [`Detector`], and when that
//! fires, signals a worker thread, which waits for the copy and reads the
//! clipboard.

use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
    OpenClipboard,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_QUIT,
    WM_SYSKEYDOWN, WM_USER,
};

use super::{Detector, HotkeyError, KeyEvent, Modifiers};

/// How long to wait, after the second press, for its copy to change the
/// clipboard before reading it anyway (the first press copied the same).
const COPY_WAIT: Duration = Duration::from_millis(300);
const POLL: Duration = Duration::from_millis(20);

/// A press of the hotkey, with the clipboard's sequence number then.
struct Fired {
    clipboard_sequence: u32,
}

thread_local! {
    /// The hook thread's detector and where to signal a press.
    static STATE: RefCell<Option<(Detector, Sender<Fired>)>> = const { RefCell::new(None) };
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let key = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let down = matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        // Windows' key state, not one rebuilt from the events: a low-level
        // hook doesn't see every event (some key-ups go missing when the
        // lookup window is shown), and a key-up never seen would leave a key
        // held for good. The hook is called before the state takes in its
        // event, so a key already down at its key-down is auto-repeat.
        let event = KeyEvent {
            vk: key.vkCode,
            down,
            repeat: down && is_held(key.vkCode as i32),
            modifiers: Modifiers {
                ctrl: is_held(VK_CONTROL.into()),
                alt: is_held(VK_MENU.into()),
                shift: is_held(VK_SHIFT.into()),
                win: is_held(VK_LWIN.into()) || is_held(VK_RWIN.into()),
            },
            at: Instant::now(),
        };
        STATE.with_borrow_mut(|state| {
            if let Some((detector, fired)) = state
                && detector.feed(event)
            {
                // SAFETY: no preconditions.
                let clipboard_sequence = unsafe { GetClipboardSequenceNumber() };
                let _ = fired.send(Fired { clipboard_sequence });
            }
        });
    }
    // Always pass the key on.
    // SAFETY: forwards the arguments Windows gave us.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// Whether the key with virtual-key code `vk` is down.
fn is_held(vk: i32) -> bool {
    // SAFETY: no preconditions. The high bit says whether the key is down.
    (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
}

/// The running hook and its worker; dropping it removes the hook.
pub struct Hook {
    thread_id: u32,
    hook_thread: Option<JoinHandle<()>>,
}

impl Hook {
    /// Installs the hook; `on_text` gets the clipboard text after each
    /// press (on the worker thread).
    pub fn start(
        detector: Detector,
        on_text: impl Fn(String) + Send + 'static,
    ) -> Result<Self, HotkeyError> {
        let (fired_send, fired) = mpsc::channel();
        let (ready_send, ready) = mpsc::channel();
        let hook_thread = thread::Builder::new()
            .name("hotkey-hook".into())
            .spawn(move || run_hook(detector, fired_send, ready_send))
            .map_err(|e| HotkeyError::Failed(e.to_string()))?;
        let thread_id = match ready.recv() {
            Ok(Ok(id)) => id,
            Ok(Err(e)) => return Err(HotkeyError::Failed(e)),
            Err(_) => return Err(HotkeyError::Failed("the hook thread stopped".into())),
        };
        let hook = Self { thread_id, hook_thread: Some(hook_thread) };
        thread::Builder::new()
            .name("hotkey-clipboard".into())
            .spawn(move || run_worker(fired, on_text))
            .map_err(|e| HotkeyError::Failed(e.to_string()))?;
        Ok(hook)
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: posting to a thread id; fails harmlessly if it has gone.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
        // The hook thread only pumps messages, so it ends at once.
        if let Some(thread) = self.hook_thread.take() {
            let _ = thread.join();
        }
        // Its end drops the sender, which ends the worker after any lookup
        // under way. Not joined: that lookup may be waiting for the main
        // thread, which may be waiting for this drop.

    }
}

fn run_hook(detector: Detector, fired: Sender<Fired>, ready: Sender<Result<u32, String>>) {
    // SAFETY: plain Win32 calls on this thread; the hook is removed before
    // the thread ends.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        // Creates this thread's message queue, so WM_QUIT can be posted.
        PeekMessageW(&mut msg, std::ptr::null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
        STATE.set(Some((detector, fired)));
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), std::ptr::null_mut(), 0);
        if hook.is_null() {
            let error = std::io::Error::last_os_error();
            let _ = ready.send(Err(format!("cannot install the keyboard hook: {error}")));
            return;
        }
        let _ = ready.send(Ok(GetCurrentThreadId()));
        // 0 is WM_QUIT, -1 an error.
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
        UnhookWindowsHookEx(hook);
        STATE.set(None);
    }
}

fn run_worker(fired: Receiver<Fired>, on_text: impl Fn(String)) {
    for press in fired {
        let deadline = Instant::now() + COPY_WAIT;
        // SAFETY: no preconditions.
        while unsafe { GetClipboardSequenceNumber() } == press.clipboard_sequence
            && Instant::now() < deadline
        {
            thread::sleep(POLL);
        }
        if let Some(text) = clipboard_text() {
            on_text(text);
        }
    }
}

/// The clipboard's text, if it has any.
pub(super) fn clipboard_text() -> Option<String> {
    struct Opened;
    impl Drop for Opened {
        fn drop(&mut self) {
            // SAFETY: only built after OpenClipboard succeeded.
            unsafe { CloseClipboard() };
        }
    }
    // SAFETY: the clipboard is open while its data is read, and the data
    // (owned by the clipboard) is only read, within its GlobalSize.
    unsafe {
        // Another app may hold it for a moment right after copying.
        let mut tries = 0;
        while OpenClipboard(std::ptr::null_mut()) == 0 {
            tries += 1;
            if tries == 10 {
                return None;
            }
            thread::sleep(POLL);
        }
        let _opened = Opened;
        if IsClipboardFormatAvailable(CF_UNICODETEXT as u32) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT as u32);
        if handle.is_null() {
            return None;
        }
        let data = GlobalLock(handle) as *const u16;
        if data.is_null() {
            return None;
        }
        let max = GlobalSize(handle) / 2;
        let len = (0..max).take_while(|&i| *data.add(i) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(data, len));
        GlobalUnlock(handle);
        Some(text)
    }
}
