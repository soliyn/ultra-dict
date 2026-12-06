//! The keyboard triggers: the clipboard hotkey (docs/spec-v1.md, "Clipboard
//! hotkey, lookup window and tray"), pressed in any app to look up the text
//! on the clipboard, and the hover lookup's chord (docs/spec-v2.md, "Hover
//! lookup"), held over a word in any app.
//!
//! The app keeps an [`ActiveHotkey`] and an [`ActiveHover`] as Tauri state;
//! each one's `apply` lets go of what it catches now and catches what its
//! settings say, and reports the [`HotkeyStatus`] the Hotkeys page shows.
//! What catching means is given to [`Active::new`]: `system` catches it for
//! real, tests give a stand-in, since the real one would install a
//! system-wide keyboard hook.
//!
//! On Windows one passive low-level keyboard hook (`windows.rs`) runs while
//! either needs it. A double press feeds the pure [`Detector`]; when it
//! fires, a worker thread waits for the copy to reach the clipboard, reads
//! its text and hands it to [`lookup::look_up_text`](crate::lookup::look_up_text).
//! A single chord is a global shortcut (`shortcut.rs`), which the app in
//! front never sees. The hover chord feeds the pure [`ChordDetector`], whose
//! presses and releases go to the hover worker ([`crate::hover`]). Other
//! platforms aren't supported yet.

mod chord;
mod detector;
mod keys;
#[cfg(windows)]
mod shortcut;
#[cfg(windows)]
mod windows;

pub use chord::{ChordDetector, ChordEvent};
pub use detector::{DOUBLE_PRESS_WINDOW, Detector, KeyEvent};
pub use keys::{UNUSABLE_KEY, virtual_key};
#[cfg(windows)]
pub use shortcut::plugin;

use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tauri::{AppHandle, Runtime};

pub use crate::settings::Modifiers;
use crate::settings::{HotkeySettings, HoverLookupSettings, Shortcut};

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
        Some(Self { modifiers: shortcut.modifiers, key: virtual_key(&shortcut.key)? })
    }
}

/// Why a hotkey (or the hover chord) can't be caught.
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

/// Whether the hotkey (or hover lookup) in the settings is being caught.
/// Serialised for the Hotkeys page as `{ "state": "active" }`, `{ "state":
/// "failed", "reason": "…" }` and so on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum HotkeyStatus {
    /// Turned off in the settings.
    Off,
    Active,
    /// Saved, but the system refused it.
    Failed { reason: String },
    /// Not on this platform, on or off.
    Unsupported,
}

/// A settings group that turns a trigger on and off.
pub trait Switch {
    fn enabled(&self) -> bool;
}

impl Switch for HotkeySettings {
    fn enabled(&self) -> bool {
        self.enabled
    }
}

impl Switch for HoverLookupSettings {
    fn enabled(&self) -> bool {
        self.enabled
    }
}

/// Catches a trigger, returning what keeps it caught.
type Catch<S> = dyn Fn(&S) -> Result<Watcher, HotkeyError> + Send + Sync;

/// The trigger the app catches now for settings `S`, as Tauri state.
///
/// Catching and letting go may wait for the main thread (a global shortcut
/// is registered there), so [`apply`](Self::apply) must not run on it once
/// the app runs, and holds no lock that the main thread takes: the status
/// has a lock of its own, never held while catching.
pub struct Active<S> {
    catch: Box<Catch<S>>,
    /// What keeps the trigger caught. Locked for a whole apply, so applies
    /// run one at a time.
    watcher: Mutex<Option<Watcher>>,
    status: Mutex<HotkeyStatus>,
}

/// The clipboard hotkey.
pub type ActiveHotkey = Active<HotkeySettings>;

/// The hover lookup's chord.
pub type ActiveHover = Active<HoverLookupSettings>;

impl<S: Switch> Active<S> {
    /// Catches with `catch`, which is called only for settings that are on,
    /// and only where they are supported. Nothing is caught until
    /// [`apply`](Self::apply).
    pub fn new(catch: impl Fn(&S) -> Result<Watcher, HotkeyError> + Send + Sync + 'static) -> Self {
        let status = if SUPPORTED { HotkeyStatus::Off } else { HotkeyStatus::Unsupported };
        Self { catch: Box::new(catch), watcher: Mutex::new(None), status: Mutex::new(status) }
    }

    /// Lets go of what is caught now, then catches what `saved` returns if
    /// it is on. `saved` is read once this apply's turn comes, so applies
    /// racing each other end on the latest settings. Returns, and keeps, its
    /// status; settings that can't be caught stay saved but inactive. Not
    /// on the main thread once the app runs (see above).
    pub fn apply(&self, saved: impl FnOnce() -> S) -> HotkeyStatus {
        let mut watcher = lock(&self.watcher);
        let settings = saved();
        // Let go first: catching the same chord again would fail otherwise.
        *watcher = None;
        let status = if !SUPPORTED {
            HotkeyStatus::Unsupported
        } else if !settings.enabled() {
            HotkeyStatus::Off
        } else {
            match (self.catch)(&settings) {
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

impl ActiveHotkey {
    /// Catches hotkeys system-wide, looking up the clipboard text in `app`
    /// when one is pressed.
    pub fn system<R: Runtime>(app: &AppHandle<R>) -> Self {
        let app = app.clone();
        Self::new(move |hotkey| watch(&app, hotkey))
    }
}

impl ActiveHover {
    /// Catches the hover chord system-wide, handing its presses and
    /// releases to the hover worker in `app`.
    pub fn system<R: Runtime>(app: &AppHandle<R>) -> Self {
        let app = app.clone();
        Self::new(move |hover| watch_hover(&app, hover))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether this platform has the hotkey and the hover lookup.
const SUPPORTED: bool = cfg!(windows);

/// A trigger being caught; dropping it lets go.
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
        let listening = windows::watch_double_press(Detector::new(chord), move |text| look_up(&app, &text))?;
        Ok(Watcher::new(listening))
    }
    #[cfg(not(windows))]
    {
        let _ = (app, chord);
        Err(HotkeyError::Unsupported)
    }
}

/// Starts catching the hover chord of `hover` (which is on) system-wide,
/// sending its presses and releases to a new hover worker in `app`.
fn watch_hover<R: Runtime>(app: &AppHandle<R>, hover: &HoverLookupSettings) -> Result<Watcher, HotkeyError> {
    #[cfg(windows)]
    {
        let (send, events) = std::sync::mpsc::channel();
        crate::hover::start_worker(app, events)?;
        // Dropping it drops the sender, which ends the worker.
        let listening = windows::watch_chord(ChordDetector::new(hover.chord), send)?;
        Ok(Watcher::new(listening))
    }
    #[cfg(not(windows))]
    {
        let _ = (app, hover);
        Err(HotkeyError::Unsupported)
    }
}

/// Looks up text the hotkey took from the clipboard.
#[cfg(windows)]
fn look_up<R: Runtime>(app: &AppHandle<R>, text: &str) {
    if let Err(e) = crate::lookup::look_up_text(app, text) {
        tracing::error!("clipboard lookup failed: {e}");
    }
}
