//! The clipboard hotkey (docs/spec-v1.md, "Clipboard hotkey, lookup window
//! and tray"): pressing it in any app looks up the text on the clipboard.
//!
//! The app keeps an [`ActiveHotkey`] as Tauri state; its `apply` lets go
//! of the hotkey caught now and catches the one in the settings, and
//! reports the [`HotkeyStatus`] the Hotkeys page shows. What catching
//! means is given to [`ActiveHotkey::new`]: [`ActiveHotkey::system`]
//! catches it for real, tests give a stand-in, since the real one would
//! install a system-wide keyboard hook.
//!
//! On Windows a double press goes through a passive low-level keyboard
//! hook (`windows.rs`) feeding the pure [`Detector`]; when it fires, a
//! worker thread waits for the copy to reach the clipboard, reads its text
//! and hands it to [`lookup::look_up_text`](crate::lookup::look_up_text).
//! A single chord is a global shortcut (`shortcut.rs`), which the app in
//! front never sees. Other platforms aren't supported yet.

mod detector;
mod keys;
#[cfg(windows)]
mod shortcut;
#[cfg(windows)]
mod windows;

pub use detector::{DOUBLE_PRESS_WINDOW, Detector, KeyEvent};
pub use keys::{UNUSABLE_KEY, virtual_key};
#[cfg(windows)]
pub use shortcut::plugin;

use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tauri::{AppHandle, Runtime};

use crate::settings::{HotkeySettings, Shortcut};

/// Which modifier keys a chord needs (exactly these, no others).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

/// A key with its modifiers, e.g. Ctrl+C, as the keyboard hook sees it.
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

impl Chord {
    /// The chord a saved shortcut stands for; `None` if its key can't be
    /// used (see [`virtual_key`]).
    pub fn from_shortcut(shortcut: &Shortcut) -> Option<Self> {
        let modifiers = Modifiers {
            ctrl: shortcut.ctrl,
            alt: shortcut.alt,
            shift: shortcut.shift,
            win: shortcut.win,
        };
        Some(Self { modifiers, key: virtual_key(&shortcut.key)? })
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

/// Whether the hotkey in the settings is being caught. Serialised for the
/// Hotkeys page as `{ "state": "active" }`, `{ "state": "failed", "reason":
/// "…" }` and so on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum HotkeyStatus {
    /// Turned off in the settings.
    Off,
    Active,
    /// Saved, but the system refused it.
    Failed { reason: String },
    /// No hotkey on this platform, on or off.
    Unsupported,
}

/// Catches a hotkey, returning what keeps it caught.
type Catch = dyn Fn(&HotkeySettings) -> Result<Watcher, HotkeyError> + Send + Sync;

/// The hotkey the app catches now, as Tauri state.
///
/// Catching and letting go may wait for the main thread (a global shortcut
/// is registered there), so [`apply`](Self::apply) must not run on it once
/// the app runs, and holds no lock that the main thread takes: the status
/// has a lock of its own, never held while catching.
pub struct ActiveHotkey {
    catch: Box<Catch>,
    /// What keeps the hotkey caught. Locked for a whole apply, so applies
    /// run one at a time.
    watcher: Mutex<Option<Watcher>>,
    status: Mutex<HotkeyStatus>,
}

impl ActiveHotkey {
    /// Catches hotkeys with `catch`, which is called only for a hotkey
    /// that is on, and only where hotkeys are supported. Nothing is caught
    /// until [`apply`](Self::apply).
    pub fn new(
        catch: impl Fn(&HotkeySettings) -> Result<Watcher, HotkeyError> + Send + Sync + 'static,
    ) -> Self {
        let status = if SUPPORTED { HotkeyStatus::Off } else { HotkeyStatus::Unsupported };
        Self { catch: Box::new(catch), watcher: Mutex::new(None), status: Mutex::new(status) }
    }

    /// Catches hotkeys system-wide, looking up the clipboard text in `app`
    /// when one is pressed.
    pub fn system<R: Runtime>(app: &AppHandle<R>) -> Self {
        let app = app.clone();
        Self::new(move |hotkey| watch(&app, hotkey))
    }

    /// Lets go of the hotkey caught now, then catches the one `saved`
    /// returns if it is on. `saved` is read once this apply's turn comes, so
    /// applies racing each other end on the latest settings. Returns, and
    /// keeps, its status; a hotkey that can't be caught stays saved but
    /// inactive. Not on the main thread once the app runs (see above).
    pub fn apply(&self, saved: impl FnOnce() -> HotkeySettings) -> HotkeyStatus {
        let mut watcher = lock(&self.watcher);
        let hotkey = saved();
        // Let go first: catching the same chord again would fail otherwise.
        *watcher = None;
        let status = if !SUPPORTED {
            HotkeyStatus::Unsupported
        } else if !hotkey.enabled {
            HotkeyStatus::Off
        } else {
            match (self.catch)(&hotkey) {
                Ok(caught) => {
                    *watcher = Some(caught);
                    HotkeyStatus::Active
                }
                Err(HotkeyError::Unsupported) => HotkeyStatus::Unsupported,
                Err(HotkeyError::Failed(reason)) => HotkeyStatus::Failed { reason },
            }
        };
        *lock(&self.status) = status.clone();
        status
    }

    /// The status the last [`apply`](Self::apply) reported. Answers at
    /// once, even while an apply is catching.
    pub fn status(&self) -> HotkeyStatus {
        lock(&self.status).clone()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether this platform has a hotkey.
const SUPPORTED: bool = cfg!(windows);

/// A hotkey being caught; dropping it lets go.
pub struct Watcher(#[allow(dead_code)] Box<dyn Send>);

impl Watcher {
    /// A watcher that lets go by dropping `guard`.
    pub fn new(guard: impl Send + 'static) -> Self {
        Self(Box::new(guard))
    }
}

/// Starts catching `hotkey` (which is on) system-wide, looking up the
/// clipboard text in `app` each time it is pressed.
fn watch<R: Runtime>(app: &AppHandle<R>, hotkey: &HotkeySettings) -> Result<Watcher, HotkeyError> {
    let chord = Chord::from_shortcut(&hotkey.shortcut)
        .ok_or_else(|| HotkeyError::Failed(UNUSABLE_KEY.into()))?;
    #[cfg(windows)]
    {
        if !hotkey.press_twice {
            return shortcut::register(app, &hotkey.shortcut).map(Watcher::new);
        }
        let app = app.clone();
        let hook = windows::Hook::start(Detector::new(chord), move |text| look_up(&app, &text))?;
        Ok(Watcher::new(hook))
    }
    #[cfg(not(windows))]
    {
        let _ = (app, chord);
        Err(HotkeyError::Unsupported)
    }
}

/// Looks up text the hotkey took from the clipboard.
#[cfg(windows)]
fn look_up<R: Runtime>(app: &AppHandle<R>, text: &str) {
    if let Err(e) = crate::lookup::look_up_text(app, text) {
        eprintln!("clipboard lookup failed: {e}");
    }
}
