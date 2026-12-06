//! Hover lookup (docs/spec-v2.md, "Hover lookup"): holding a modifier chord
//! with the pointer on a word in any app looks the word up.
//!
//! The chord is caught by [`ActiveHover`](crate::hotkey::ActiveHover): while
//! hover lookup is on, the shared keyboard hook feeds a
//! [`ChordDetector`](crate::hotkey::ChordDetector), and its presses and
//! releases reach the hover worker started here, one per apply. The worker
//! ends when the chord is let go (its channel closes). An error from
//! [`start_worker`] becomes the hover status's `failed` reason.

#[cfg(windows)]
use std::sync::mpsc::Receiver;

#[cfg(windows)]
use tauri::{AppHandle, Runtime};

#[cfg(windows)]
use crate::hotkey::{ChordEvent, HotkeyError};

/// Starts the hover worker on its own thread, fed the chord's `events`.
/// Returns once it is ready, or why it can't run.
#[cfg(windows)]
pub(crate) fn start_worker<R: Runtime>(
    app: &AppHandle<R>,
    events: Receiver<ChordEvent>,
) -> Result<(), HotkeyError> {
    let app = app.clone();
    std::thread::Builder::new()
        .name("hover".into())
        .spawn(move || {
            // The lookup itself comes next (#80, #81).
            let _app = app;
            for event in events {
                tracing::debug!("hover chord {event:?}");
            }
        })
        .map(|_| ())
        .map_err(|e| HotkeyError::Failed(e.to_string()))
}
