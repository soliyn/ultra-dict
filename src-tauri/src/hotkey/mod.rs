//! The clipboard hotkey (docs/spec-v1.md, "Clipboard hotkey, lookup window
//! and tray"): pressing it in any app looks up the text just copied.
//!
//! [`watch`] starts catching a [`Hotkey`]; dropping the [`Watcher`] it
//! returns stops it. The app keeps its watcher in [`ActiveHotkey`] state,
//! whose `apply` swaps it for another hotkey's. Until the Hotkeys page
//! exists, `setup` applies `Hotkey::default()` (Ctrl+C twice). On Windows a double press goes through a passive
//! low-level keyboard hook (`windows.rs`) feeding the pure [`Detector`];
//! when it fires, a worker thread waits for the copy to reach the
//! clipboard, reads its text and hands it to
//! [`lookup::look_up_text`](crate::lookup::look_up_text). Other platforms
//! aren't supported yet.

mod detector;
#[cfg(windows)]
mod windows;

pub use detector::{DOUBLE_PRESS_WINDOW, Detector, KeyEvent};

use std::sync::{Mutex, PoisonError};

use tauri::{AppHandle, Runtime};

/// Which modifier keys a chord needs (exactly these, no others).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

/// A key with its modifiers, e.g. Ctrl+C.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    pub modifiers: Modifiers,
    /// Windows virtual-key code of the key.
    pub key: u32,
}

impl Default for Chord {
    /// Ctrl+C.
    fn default() -> Self {
        Self { modifiers: Modifiers { ctrl: true, ..Modifiers::default() }, key: 0x43 }
    }
}

/// The clipboard hotkey setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub enabled: bool,
    pub chord: Chord,
    /// Whether the chord must be pressed twice (within
    /// [`DOUBLE_PRESS_WINDOW`]).
    pub press_twice: bool,
}

impl Default for Hotkey {
    /// Ctrl+C pressed twice, on.
    fn default() -> Self {
        Self { enabled: true, chord: Chord::default(), press_twice: true }
    }
}

/// Why a hotkey can't be caught.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyError {
    /// Not on this platform (yet).
    Unsupported,
    /// The system refused it; the reason is readable.
    Failed(String),
}

impl std::fmt::Display for HotkeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("not supported on this platform yet"),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for HotkeyError {}

/// The hotkey the app catches now, as Tauri state.
#[derive(Default)]
pub struct ActiveHotkey(Mutex<Option<Watcher>>);

impl ActiveHotkey {
    /// Stops catching the current hotkey, then starts catching `hotkey`.
    /// On an error, no hotkey is caught.
    pub fn apply<R: Runtime>(&self, app: &AppHandle<R>, hotkey: &Hotkey) -> Result<(), HotkeyError> {
        let mut active = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *active = None;
        *active = watch(app, hotkey)?;
        Ok(())
    }
}

/// A hotkey being caught; dropping it stops.
pub struct Watcher {
    #[cfg(windows)]
    _hook: windows::Hook,
}

/// Starts catching `hotkey`, looking up the clipboard text in `app` each
/// time it is pressed. `Ok(None)` when the hotkey is off.
pub fn watch<R: Runtime>(app: &AppHandle<R>, hotkey: &Hotkey) -> Result<Option<Watcher>, HotkeyError> {
    if !hotkey.enabled {
        return Ok(None);
    }
    if !hotkey.press_twice {
        // A single chord is a global shortcut (#73).
        return Err(HotkeyError::Failed("a single-press hotkey isn't supported yet".into()));
    }
    #[cfg(windows)]
    {
        let app = app.clone();
        let hook = windows::Hook::start(Detector::new(hotkey.chord), move |text| {
            if let Err(e) = crate::lookup::look_up_text(&app, &text) {
                eprintln!("clipboard lookup failed: {e}");
            }
        })?;
        Ok(Some(Watcher { _hook: hook }))
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err(HotkeyError::Unsupported)
    }
}
