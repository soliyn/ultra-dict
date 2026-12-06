//! The system tray icon (docs/spec-v1.md, "Clipboard hotkey, lookup window
//! and tray"): there while "Enable system tray icon" is on. A left click
//! shows the main window; its menu has Show Ultra Dict, Settings…, "Look up
//! clipboard text" and "Look up word under pointer" checkboxes kept in step
//! with the hotkey and hover lookup settings, and Exit.
//! With "Close to system tray" on, × hides the main window here instead of
//! quitting ([`close_main`]).
//!
//! Only the real app has a tray: [`install`] (called by `setup`) turns it
//! on, and until then [`apply`] does nothing, so the tests, which never run
//! `setup`, don't create a real icon.

use std::sync::{Mutex, PoisonError};

use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::window::MAIN_LABEL;
use crate::settings::Settings;
use crate::{SharedSettings, lock_settings};

/// Name of the event that asks the main window to open Settings.
pub const OPEN_SETTINGS_EVENT: &str = "open-settings";

/// Name of the event that tells the main window the settings were changed
/// from the tray, so the Settings pages show them anew.
pub const SETTINGS_CHANGED_EVENT: &str = "settings-changed";

const TRAY_ID: &str = "tray";
const SHOW_ID: &str = "tray-show";
const SETTINGS_ID: &str = "tray-settings";
const HOTKEY_ID: &str = "tray-hotkey";
const HOVER_ID: &str = "tray-hover";
const EXIT_ID: &str = "tray-exit";

/// Tauri state that marks an app with a tray. Locked by [`apply`], so two
/// calls can't both find the icon missing and build one each.
struct HasTray(Mutex<()>);

/// The menu's checkboxes while the icon is there, as Tauri state, so they
/// can be kept in step with the Hotkeys page.
struct Checkboxes<R: Runtime>(Mutex<Option<Items<R>>>);

struct Items<R: Runtime> {
    /// "Look up clipboard text".
    hotkey: CheckMenuItem<R>,
    /// "Look up word under pointer".
    hover: CheckMenuItem<R>,
}

// Not derived: that would need `R: Clone`.
impl<R: Runtime> Clone for Items<R> {
    fn clone(&self) -> Self {
        Self { hotkey: self.hotkey.clone(), hover: self.hover.clone() }
    }
}

/// Gives the app a tray, showing the icon if `enabled`. Call once, with
/// the settings managed.
pub fn install<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> tauri::Result<()> {
    app.manage(HasTray(Mutex::new(())));
    app.manage(Checkboxes::<R>(Mutex::new(None)));
    // Registered once for the app, so rebuilding the icon adds no listener.
    app.on_menu_event(on_menu_event);
    apply(app, enabled)
}

/// Shows or removes the tray icon. Does nothing in an app without a tray.
/// Not on the main thread once the app runs: building the icon waits for
/// it, while holding the lock that keeps calls one at a time.
pub fn apply<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> tauri::Result<()> {
    let Some(has_tray) = app.try_state::<HasTray>() else {
        return Ok(());
    };
    let _one_at_a_time = has_tray.0.lock().unwrap_or_else(PoisonError::into_inner);
    if !enabled {
        // The icon goes when its last handle is dropped.
        drop(app.remove_tray_by_id(TRAY_ID));
        *checkboxes(app) = None;
        return Ok(());
    }
    if app.tray_by_id(TRAY_ID).is_some() {
        return Ok(());
    }
    let (hotkey_on, hover_on) = {
        let state = app.state::<SharedSettings>();
        let settings = lock_settings(&state);
        (settings.get().hotkey.enabled, settings.get().hover_lookup.enabled)
    };
    let hotkey =
        CheckMenuItem::with_id(app, HOTKEY_ID, "Look up clipboard text", true, hotkey_on, None::<&str>)?;
    let hover =
        CheckMenuItem::with_id(app, HOVER_ID, "Look up word under pointer", true, hover_on, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, SHOW_ID, "Show Ultra Dict", true, None::<&str>)?,
            &MenuItem::with_id(app, SETTINGS_ID, "Settings…", true, None::<&str>)?,
            &hotkey,
            &hover,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, EXIT_ID, "Exit", true, None::<&str>)?,
        ],
    )?;
    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Ultra Dict")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    *checkboxes(app) = Some(Items { hotkey, hover });
    Ok(())
}

/// Ticks or clears the menu's "Look up clipboard text". Does nothing
/// without the icon.
pub fn set_hotkey_checked<R: Runtime>(app: &AppHandle<R>, on: bool) {
    set_checked(app, |items| &items.hotkey, on);
}

/// Ticks or clears the menu's "Look up word under pointer". Does nothing
/// without the icon.
pub fn set_hover_checked<R: Runtime>(app: &AppHandle<R>, on: bool) {
    set_checked(app, |items| &items.hover, on);
}

fn set_checked<R: Runtime>(app: &AppHandle<R>, item: fn(&Items<R>) -> &CheckMenuItem<R>, on: bool) {
    if app.try_state::<HasTray>().is_none() {
        return;
    }
    // Unlocked while it changes, which happens on the main thread.
    let items = checkboxes(app).clone();
    if let Some(items) = items {
        let _ = item(&items).set_checked(on);
    }
}

fn checkboxes<R: Runtime>(app: &AppHandle<R>) -> std::sync::MutexGuard<'_, Option<Items<R>>> {
    app.state::<Checkboxes<R>>().inner().0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One of the menu's checkboxes: the setting it flips, how to apply that,
/// and how to tick the checkbox.
struct Toggle<R: Runtime> {
    enabled: fn(&Settings) -> bool,
    set_enabled: fn(&mut Settings, bool),
    apply: fn(&AppHandle<R>),
    set_checked: fn(&AppHandle<R>, bool),
    what: &'static str,
}

/// "Look up clipboard text" chosen: turns the hotkey on or off.
fn toggle_hotkey<R: Runtime>(app: &AppHandle<R>) {
    toggle(
        app,
        Toggle {
            enabled: |s| s.hotkey.enabled,
            set_enabled: |s, on| s.hotkey.enabled = on,
            apply: |app| drop(crate::apply_hotkey(app)),
            set_checked: set_hotkey_checked,
            what: "the clipboard hotkey",
        },
    );
}

/// "Look up word under pointer" chosen: turns hover lookup on or off.
fn toggle_hover<R: Runtime>(app: &AppHandle<R>) {
    toggle(
        app,
        Toggle {
            enabled: |s| s.hover_lookup.enabled,
            set_enabled: |s, on| s.hover_lookup.enabled = on,
            apply: |app| drop(crate::apply_hover(app)),
            set_checked: set_hover_checked,
            what: "hover lookup",
        },
    );
}

/// Flips the saved setting, then applies it and tells the main window; if
/// it can't be saved, puts the checkbox back.
fn toggle<R: Runtime>(app: &AppHandle<R>, toggle: Toggle<R>) {
    let saved = lock_settings(&app.state::<SharedSettings>())
        .update(|s| (toggle.set_enabled)(s, !(toggle.enabled)(s)))
        .map(|_| ());
    match saved {
        // Unlocked, and off the main thread this handler runs on: see
        // `crate::apply_hotkey`.
        Ok(()) => {
            let app = app.clone();
            std::thread::spawn(move || {
                (toggle.apply)(&app);
                let _ = app.emit_to(MAIN_LABEL, SETTINGS_CHANGED_EVENT, ());
            });
        }
        Err(e) => {
            tracing::error!("cannot change {}: {e}", toggle.what);
            // The menu ticked itself; put it back.
            let on = (toggle.enabled)(lock_settings(&app.state::<SharedSettings>()).get());
            (toggle.set_checked)(app, on);
        }
    }
}

fn on_menu_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    match event.id().as_ref() {
        SHOW_ID => show_main(app),
        SETTINGS_ID => {
            show_main(app);
            let _ = app.emit_to(MAIN_LABEL, OPEN_SETTINGS_EVENT, ());
        }
        HOTKEY_ID => toggle_hotkey(app),
        HOVER_ID => toggle_hover(app),
        EXIT_ID => quit(app),
        _ => {}
    }
}

/// Quits the app (the tray's Exit and File > Exit), whether the main window
/// is shown or hidden in the tray, closing the lookup window and the hover
/// popup.
pub fn quit<R: Runtime>(app: &AppHandle<R>) {
    crate::lookup::close(app);
    crate::hover::popup::close(app);
    app.exit(0);
}

/// What × on the main window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainClose {
    /// The window closes and the app quits.
    Quit,
    /// The window was hidden to the tray; `first_time` if it never was before,
    /// so the "still running" notice is due.
    Hide { first_time: bool },
}

/// Handles × on the main window: with "Close to system tray" on, hides the
/// window (the caller must then prevent the close) and records that the
/// notice is shown; otherwise the window may close.
pub fn close_main<R: Runtime>(app: &AppHandle<R>) -> MainClose {
    let first_time = {
        let state = app.state::<SharedSettings>();
        let mut settings = lock_settings(&state);
        let current = settings.get();
        if !current.interface.closes_to_tray() {
            return MainClose::Quit;
        }
        let first_time = !current.tray_notice_shown;
        if first_time {
            // Not saved: the notice shows again next time, which is harmless.
            if let Err(e) = settings.update(|s| s.tray_notice_shown = true) {
                tracing::warn!("cannot save the settings: {e}");
            }
        }
        first_time
    };
    if let Some(window) = app.get_webview_window(MAIN_LABEL) {
        let _ = window.hide();
    }
    MainClose::Hide { first_time }
}

/// Tells the user, once, that × left the app running in the tray.
pub fn show_tray_notice<R: Runtime>(app: &AppHandle<R>) {
    use tauri_plugin_notification::NotificationExt;
    let shown = app
        .notification()
        .builder()
        .title("Ultra Dict")
        .body("Ultra Dict is still running in the system tray.")
        .show();
    if let Err(e) = shown {
        tracing::warn!("cannot show the tray notice: {e}");
    }
}

/// Shows, unminimises and focuses the main window.
pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(MAIN_LABEL) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
