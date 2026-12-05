//! A single-chord hotkey (e.g. Ctrl+Alt+D), registered as a global
//! shortcut through `tauri-plugin-global-shortcut`, so the app in front
//! never sees it. Pressing it looks up the clipboard text as it is.

use std::str::FromStr;

use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Runtime};
use tauri_plugin_global_shortcut::{
    Builder, Code, Error, GlobalShortcutExt, Modifiers, Shortcut as Chord, ShortcutState,
};

use super::HotkeyError;
use crate::settings::Shortcut;

/// The plugin, which `run` adds to the app.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    Builder::new().build()
}

/// A registered shortcut; dropping it unregisters it.
pub struct Registered<R: Runtime> {
    app: AppHandle<R>,
    chord: Chord,
}

impl<R: Runtime> Drop for Registered<R> {
    fn drop(&mut self) {
        let _ = self.app.global_shortcut().unregister(self.chord);
    }
}

/// Registers `shortcut` as a global shortcut that looks up the clipboard
/// text in `app`.
pub fn register<R: Runtime>(
    app: &AppHandle<R>,
    shortcut: &Shortcut,
) -> Result<Registered<R>, HotkeyError> {
    let code = Code::from_str(&shortcut.key)
        .map_err(|_| HotkeyError::Failed(super::UNUSABLE_KEY.into()))?;
    let mut modifiers = Modifiers::empty();
    let held = shortcut.modifiers;
    for (on, modifier) in [
        (held.ctrl, Modifiers::CONTROL),
        (held.alt, Modifiers::ALT),
        (held.shift, Modifiers::SHIFT),
        (held.win, Modifiers::SUPER),
    ] {
        if on {
            modifiers |= modifier;
        }
    }
    let chord = Chord::new(Some(modifiers), code);
    app.global_shortcut()
        .on_shortcut(chord, |app, _, event| {
            if event.state() == ShortcutState::Pressed {
                let app = app.clone();
                // Off the main thread: the clipboard may be busy for a moment.
                std::thread::spawn(move || {
                    if let Some(text) = super::windows::clipboard_text() {
                        super::look_up(&app, &text);
                    }
                });
            }
        })
        .map_err(|e| HotkeyError::Failed(reason(&e)))?;
    Ok(Registered { app: app.clone(), chord })
}

/// Why registering failed, for the Hotkeys page.
fn reason(error: &Error) -> String {
    let text = error.to_string();
    if text.contains("already registered") {
        "Another app already uses this shortcut.".into()
    } else {
        format!("Windows refused this shortcut: {text}")
    }
}
