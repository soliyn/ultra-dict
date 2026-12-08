//! Changing the app's preferences: the one path the `update_settings`
//! command and the tray's "Look up clipboard text" and "Look up word under
//! pointer" checkboxes share. [`change`] saves the change, applies only
//! what it touched (the clipboard hotkey, the hover chord, the tray icon),
//! keeps the tray's checkboxes ticked to match, and tells the windows
//! ([`SETTINGS_CHANGED_EVENT`]).
//!
//! # Threading
//!
//! Everything here runs with the settings unlocked and off the main thread
//! once the app runs: a global shortcut is registered and dropped on the
//! main thread, the tray built there and its checkboxes ticked there, and
//! each of those waits for it. The command runs on Tauri's async pool; the
//! tray's menu handler, which runs on the main thread, hands its change to
//! a thread of its own. Applies run one at a time ([`Active::apply`]), each
//! reading the settings in its turn, so racing changes end on the latest.

use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::hotkey::{Active, ActiveHotkey, ActiveHover, HotkeyStatus, Switch};
use crate::settings::{HotkeySettings, HoverLookupSettings, InterfaceSettings, Settings};
use crate::tray::{self, Checkbox, SETTINGS_CHANGED_EVENT};
use crate::{SharedSettings, lock_settings};

/// A change to the preferences.
#[derive(Debug, Clone)]
pub enum Change {
    /// The groups given replace the saved ones (the Settings pages). A
    /// hotkey given is caught anew even if unchanged, as after a failure;
    /// so is a hover lookup, unless only its OCR switch changed, which the
    /// worker reads as it goes.
    Replace {
        interface: Option<InterfaceSettings>,
        hotkey: Option<HotkeySettings>,
        hover_lookup: Option<HoverLookupSettings>,
    },
    /// A tray checkbox chosen: turns its trigger on if it was off, or off.
    Flip(Checkbox),
}

/// The preferences after a change, with whether the hotkey and the hover
/// chord are caught.
#[derive(Debug, Clone)]
pub struct Applied {
    pub settings: Settings,
    pub hotkey: HotkeyStatus,
    pub hover: HotkeyStatus,
}

/// Saves `change`, applies what it touched, ticks the tray's checkboxes to
/// match and sends [`SETTINGS_CHANGED_EVENT`] to the windows. A change the
/// settings reject, or that can't be saved, changes nothing (the tray's
/// checkboxes are ticked back, since the menu ticks itself) and returns
/// why. A trigger the system refuses stays saved, its status saying why.
/// See the module's threading rules.
pub fn change<R: Runtime>(app: &AppHandle<R>, change: Change) -> Result<Applied, String> {
    let mut apply_hotkey = false;
    let mut apply_hover = false;
    let saved = lock_settings(&app.state::<SharedSettings>())
        .update(|s| match change {
            Change::Replace { interface, hotkey, hover_lookup } => {
                if let Some(interface) = interface {
                    s.interface = interface;
                }
                if let Some(hotkey) = hotkey {
                    s.hotkey = hotkey;
                    apply_hotkey = true;
                }
                if let Some(hover) = hover_lookup {
                    apply_hover = hover.needs_apply(&s.hover_lookup);
                    s.hover_lookup = hover;
                }
            }
            Change::Flip(Checkbox::ClipboardLookup) => {
                s.hotkey.enabled = !s.hotkey.enabled;
                apply_hotkey = true;
            }
            Change::Flip(Checkbox::HoverLookup) => {
                s.hover_lookup.enabled = !s.hover_lookup.enabled;
                apply_hover = true;
            }
        })
        .cloned();
    let settings = match saved {
        Ok(settings) => settings,
        Err(e) => {
            tick_saved(app);
            return Err(e.to_string());
        }
    };
    let hotkey = if apply_hotkey { self::apply_hotkey(app) } else { app.state::<ActiveHotkey>().status() };
    let hover = if apply_hover { self::apply_hover(app) } else { app.state::<ActiveHover>().status() };
    let tray_icon = tray::apply(app, settings.interface.tray_icon);
    // Nothing to do if no window listens.
    let _ = app.emit(SETTINGS_CHANGED_EVENT, ());
    tray_icon.map_err(|e| format!("The setting was saved, but the tray icon couldn't be changed: {e}"))?;
    Ok(Applied { settings, hotkey, hover })
}

/// Ticks both tray checkboxes as the saved settings say.
fn tick_saved<R: Runtime>(app: &AppHandle<R>) {
    let (hotkey, hover) = {
        let state = app.state::<SharedSettings>();
        let settings = lock_settings(&state);
        (settings.get().hotkey.enabled, settings.get().hover_lookup.enabled)
    };
    tray::set_checked(app, Checkbox::ClipboardLookup, hotkey);
    tray::set_checked(app, Checkbox::HoverLookup, hover);
}

/// Catches the saved hotkey (the app's [`ActiveHotkey`] lets go of the old
/// one) and ticks "Look up clipboard text" to match. `setup` calls it
/// before the event loop runs; otherwise see the module's threading rules.
pub(crate) fn apply_hotkey<R: Runtime>(app: &AppHandle<R>) -> HotkeyStatus {
    apply_switch(app, |s| &s.hotkey, Checkbox::ClipboardLookup)
}

/// Catches the saved hover chord and ticks "Look up word under pointer" to
/// match, as [`apply_hotkey`] does.
pub(crate) fn apply_hover<R: Runtime>(app: &AppHandle<R>) -> HotkeyStatus {
    apply_switch(app, |s| &s.hover_lookup, Checkbox::HoverLookup)
}

/// Applies the saved settings `group` through the app's `Active<S>`, and
/// ticks `checkbox` to match.
fn apply_switch<R: Runtime, S: Switch + Clone + 'static>(
    app: &AppHandle<R>,
    group: fn(&Settings) -> &S,
    checkbox: Checkbox,
) -> HotkeyStatus {
    app.state::<Active<S>>().apply(|| {
        let saved = group(lock_settings(&app.state::<SharedSettings>()).get()).clone();
        // In the apply's turn, so racing applies tick it in order too.
        tray::set_checked(app, checkbox, saved.enabled());
        saved
    })
}
