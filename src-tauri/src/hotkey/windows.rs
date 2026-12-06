//! The Windows side of the hotkeys: one passive low-level keyboard hook
//! (`WH_KEYBOARD_LL`) shared by the clipboard hotkey and the hover chord,
//! and a clipboard reader.
//!
//! The hook runs on a thread of its own, which must pump messages for
//! Windows to call it, while anything listens to it. It never swallows a
//! key (it always passes it on with `CallNextHookEx`), and never blocks:
//! Windows silently removes a hook that takes too long. So its listeners
//! only feed a detector and signal a thread, which does the rest.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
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
    GetAsyncKeyState, VK_CONTROL, VK_LMENU, VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_QUIT,
    WM_SYSKEYDOWN, WM_USER,
};

use super::{ChordDetector, ChordEvent, Detector, HotkeyError, KeyEvent, Modifiers};

/// How long to wait, after the second press, for its copy to change the
/// clipboard before reading it anyway (the first press copied the same).
const COPY_WAIT: Duration = Duration::from_millis(300);
const POLL: Duration = Duration::from_millis(20);

/// Something fed every key event, on the hook thread. Must return at once.
type Listener = Box<dyn FnMut(KeyEvent) + Send>;

/// The listeners the hook calls. Locked only briefly, never while the hook
/// thread starts or stops.
static LISTENERS: Mutex<Vec<(u64, Listener)>> = Mutex::new(Vec::new());

/// The running hook thread, if any, and the next listener's id. Locked
/// while listeners come and go, so the hook starts and stops with them.
static CONTROL: Mutex<Control> = Mutex::new(Control { hook: None, next_id: 0 });

struct Control {
    hook: Option<HookThread>,
    next_id: u64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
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
            left_alt: is_held(VK_LMENU.into()),
            right_alt: is_held(VK_RMENU.into()),
            scan_code: key.scanCode,
            at: Instant::now(),
        };
        for (_, listener) in lock(&LISTENERS).iter_mut() {
            listener(event);
        }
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

/// A listener of the shared hook; dropping it stops listening, and removes
/// the hook if nothing else listens.
pub struct Listening(u64);

/// Feeds every key event to `listener` (on the hook thread), installing the
/// hook if it isn't yet.
fn listen(listener: Listener) -> Result<Listening, HotkeyError> {
    let mut control = lock(&CONTROL);
    if control.hook.is_none() {
        control.hook = Some(HookThread::start()?);
    }
    let id = control.next_id;
    control.next_id += 1;
    lock(&LISTENERS).push((id, listener));
    Ok(Listening(id))
}

impl Drop for Listening {
    fn drop(&mut self) {
        let mut control = lock(&CONTROL);
        let mut listeners = lock(&LISTENERS);
        let removed = listeners.iter().position(|(id, _)| *id == self.0).map(|i| listeners.remove(i));
        let last = listeners.is_empty();
        // Unlocked before the hook thread is joined: the hook may be
        // waiting for the lock to call the listeners.
        drop(listeners);
        // Dropping it ends its channel, and so its thread.
        drop(removed);
        if last {
            control.hook = None;
        }
    }
}

/// The hook's thread; dropping it removes the hook.
struct HookThread {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl HookThread {
    fn start() -> Result<Self, HotkeyError> {
        let (ready_send, ready) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("hotkey-hook".into())
            .spawn(move || run_hook(ready_send))
            .map_err(|e| HotkeyError::Failed(e.to_string()))?;
        match ready.recv() {
            Ok(Ok(thread_id)) => Ok(Self { thread_id, thread: Some(thread) }),
            Ok(Err(e)) => Err(HotkeyError::Failed(e)),
            Err(_) => Err(HotkeyError::Failed("the hook thread stopped".into())),
        }
    }
}

impl Drop for HookThread {
    fn drop(&mut self) {
        // SAFETY: posting to a thread id; fails harmlessly if it has gone.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
        // The hook thread only pumps messages, so it ends at once.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run_hook(ready: Sender<Result<u32, String>>) {
    // SAFETY: plain Win32 calls on this thread; the hook is removed before
    // the thread ends.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        // Creates this thread's message queue, so WM_QUIT can be posted.
        PeekMessageW(&mut msg, std::ptr::null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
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
    }
}

/// A press of the clipboard hotkey, with the clipboard's sequence number then.
struct Fired {
    clipboard_sequence: u32,
}

/// Listens for the clipboard hotkey's double press; `on_text` gets the
/// clipboard text after each one, on a worker thread. Dropping the result
/// stops listening, which ends the worker after any lookup under way. The
/// worker isn't joined: that lookup may be waiting for the main thread,
/// which may be waiting for the drop.
pub fn watch_double_press(
    mut detector: Detector,
    on_text: impl Fn(String) + Send + 'static,
) -> Result<Listening, HotkeyError> {
    let (fired_send, fired) = mpsc::channel();
    thread::Builder::new()
        .name("hotkey-clipboard".into())
        .spawn(move || run_clipboard_worker(fired, on_text))
        .map_err(|e| HotkeyError::Failed(e.to_string()))?;
    listen(Box::new(move |event| {
        if detector.feed(event) {
            // SAFETY: no preconditions.
            let clipboard_sequence = unsafe { GetClipboardSequenceNumber() };
            let _ = fired_send.send(Fired { clipboard_sequence });
        }
    }))
}

/// Listens for the hover chord, sending each press and release to `events`
/// from the hook thread, and each press of another key (which hides the
/// hover popup; the key still reaches the app). Dropping the result stops
/// listening and drops the sender, which ends the receiver's loop.
pub fn watch_chord(
    mut detector: ChordDetector,
    events: Sender<ChordEvent>,
) -> Result<Listening, HotkeyError> {
    listen(Box::new(move |event| {
        if let Some(chord) = detector.feed(event) {
            let _ = events.send(chord);
        }
        if detector.is_other_key(&event) {
            let _ = events.send(ChordEvent::OtherKey);
        }
    }))
}

fn run_clipboard_worker(fired: Receiver<Fired>, on_text: impl Fn(String)) {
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
