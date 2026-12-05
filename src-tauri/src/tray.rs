//! The system tray icon (docs/spec-v1.md, "Clipboard hotkey, lookup window
//! and tray"): there while "Enable system tray icon" is on. A left click
//! shows the main window; its menu has Show Ultra Dict, Settings… and Exit.
//! With "Close to system tray" on, × hides the main window here instead of
//! quitting ([`close_main`]).
//!
//! Only the real app has a tray: [`install`] (called by `setup`) turns it
//! on, and until then [`apply`] does nothing, so the tests, which never run
//! `setup`, don't create a real icon.

use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::popout::MAIN_LABEL;
use crate::{SharedSettings, lock_settings};

/// Name of the event that asks the main window to open Settings.
pub const OPEN_SETTINGS_EVENT: &str = "open-settings";

const TRAY_ID: &str = "tray";
const SHOW_ID: &str = "tray-show";
const SETTINGS_ID: &str = "tray-settings";
const EXIT_ID: &str = "tray-exit";

/// Tauri state that marks an app with a tray.
struct HasTray;

/// Gives the app a tray, showing the icon if `enabled`. Call once.
pub fn install<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> tauri::Result<()> {
    app.manage(HasTray);
    // Registered once for the app, so rebuilding the icon adds no listener.
    app.on_menu_event(on_menu_event);
    apply(app, enabled)
}

/// Shows or removes the tray icon. Does nothing in an app without a tray.
pub fn apply<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> tauri::Result<()> {
    if app.try_state::<HasTray>().is_none() {
        return Ok(());
    }
    if !enabled {
        // The icon goes when its last handle is dropped.
        drop(app.remove_tray_by_id(TRAY_ID));
        return Ok(());
    }
    if app.tray_by_id(TRAY_ID).is_some() {
        return Ok(());
    }
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, SHOW_ID, "Show Ultra Dict", true, None::<&str>)?,
            &MenuItem::with_id(app, SETTINGS_ID, "Settings…", true, None::<&str>)?,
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
    Ok(())
}

fn on_menu_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    match event.id().as_ref() {
        SHOW_ID => show_main(app),
        SETTINGS_ID => {
            show_main(app);
            let _ = app.emit_to(MAIN_LABEL, OPEN_SETTINGS_EVENT, ());
        }
        EXIT_ID => quit(app),
        _ => {}
    }
}

/// Quits the app (the tray's Exit and File > Exit), whether the main window
/// is shown or hidden in the tray, closing the pop-outs and the lookup window.
pub fn quit<R: Runtime>(app: &AppHandle<R>) {
    crate::popout::close_all(app);
    crate::lookup::close(app);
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
                eprintln!("cannot save the settings: {e}");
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
        eprintln!("cannot show the tray notice: {e}");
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
