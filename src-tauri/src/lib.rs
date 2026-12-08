pub mod commands;
pub mod dto;
pub mod format;
mod handshake;
pub mod hotkey;
pub mod hover;
pub mod library;
pub mod logging;
pub mod lookup;
pub mod window;
pub mod protocol;
pub mod settings;
pub mod tray;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Builder, Emitter, Manager, RunEvent, Runtime, WindowEvent};

use crate::commands::{INDEXING_EVENT, IndexingEvent};
use crate::hotkey::{Active, ActiveHotkey, ActiveHover, HotkeyStatus, Switch};
use crate::library::{Library, LibraryError};
use crate::settings::{Settings, SettingsStore};

/// The library as Tauri state, shared by the commands and the `dict` scheme.
pub type SharedLibrary = Mutex<Library>;

/// Locks the shared library. A panic mid-call can't leave the database
/// inconsistent (writes are transactional), so keep serving after one.
pub(crate) fn lock_library(library: &SharedLibrary) -> MutexGuard<'_, Library> {
    library.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The app's preferences as Tauri state.
pub type SharedSettings = Mutex<SettingsStore>;

/// Locks the shared settings, recovering from a panic mid-call as
/// [`lock_library`] does: a save replaces the file whole, or not at all.
pub(crate) fn lock_settings(settings: &SharedSettings) -> MutexGuard<'_, SettingsStore> {
    settings.lock().unwrap_or_else(PoisonError::into_inner)
}

/// File name of the settings inside the app data directory.
const SETTINGS_FILE: &str = "settings.json";

/// File name of the library database inside the app data directory.
const LIBRARY_FILE: &str = "library.sqlite3";

/// Environment variable naming another library database to open instead,
/// so manual checks can run without touching the user's own library.
/// Honoured by debug builds only.
const LIBRARY_ENV: &str = "ULTRA_DICT_LIBRARY";

fn library_override() -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        std::env::var_os(LIBRARY_ENV).map(PathBuf::from)
    } else {
        None
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Registered first, so a second copy of the app exits before anything
    // else starts: it shows the running copy's main window instead.
    let builder = Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| tray::show_main(app)))
        // No raw input. By default tao registers the keyboard for raw input
        // while one of our windows has focus, and then our own low-level
        // keyboard hook misses (at least injected) keys while our window is
        // in front, so the hover chord never fired over our own windows.
        // Nothing here uses device events.
        .device_event_filter(tauri::DeviceEventFilter::Always);
    let builder = protocol::register(with_commands(builder))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init());
    // Single-chord hotkeys.
    #[cfg(windows)]
    let builder = builder.plugin(hotkey::plugin());
    builder
        .on_window_event(|window, event| {
            if window.label() != window::MAIN_LABEL {
                return;
            }
            match event {
                // × hides the main window instead with "Close to system tray" on.
                WindowEvent::CloseRequested { api, .. } => {
                    if let tray::MainClose::Hide { first_time } = tray::close_main(window.app_handle()) {
                        api.prevent_close();
                        if first_time {
                            tray::show_tray_notice(window.app_handle());
                        }
                    }
                }
                // The lookup window and the hover popup go with the main
                // window: the app quits when it closes.
                WindowEvent::Destroyed => {
                    lookup::close(window.app_handle());
                    hover::popup::close(window.app_handle());
                }
                _ => {}
            }
        })
        .setup(|app| {
            // First, so everything after it is logged.
            app.manage(logging::init(&app.path().app_log_dir()?));
            // The app data folder itself, even with `ULTRA_DICT_LIBRARY` set.
            let settings = SettingsStore::load(app.path().app_data_dir()?.join(SETTINGS_FILE));
            let interface = settings.get().interface;
            app.manage(Mutex::new(settings));
            // The app runs without a tray if it can't have one.
            let has_tray = match tray::install(app.handle(), interface.tray_icon) {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("cannot create the tray icon: {e}");
                    false
                }
            };
            // The main window is created hidden (tauri.conf.json), so starting
            // to the tray never flashes it on screen. Without a tray it shows.
            if !(interface.starts_in_tray() && has_tray)
                && let Some(main) = app.get_webview_window(window::MAIN_LABEL)
            {
                main.show()?;
            }
            let path = match library_override() {
                Some(path) => path,
                None => app.path().app_data_dir()?.join(LIBRARY_FILE),
            };
            let mut library = Library::open(&path)
                .map_err(|e| format!("cannot open the library at {}: {e}", path.display()))?;
            // Files changed since the last run are queued for the indexer.
            library
                .check_files()
                .map_err(|e| format!("cannot check the dictionary files: {e}"))?;
            app.manage(Mutex::new(library));
            start_indexer(app.handle()).map_err(|e| format!("cannot start indexing: {e}"))?;
            // The app runs without the hotkey if it can't be caught; the
            // Hotkeys page shows why.
            // On the main thread, but before the event loop runs, so nothing
            // else can be waiting for the hotkey yet.
            app.manage(ActiveHotkey::system(app.handle()));
            apply_hotkey(app.handle());
            // Likewise the hover chord.
            app.manage(ActiveHover::system(app.handle()));
            apply_hover(app.handle());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if let RunEvent::Exit = event
                && let Some(log) = app.try_state::<logging::LogGuard>()
            {
                log.finish();
            }
        });
}

/// Catches the saved hotkey (the app's [`ActiveHotkey`] lets go of the old
/// one) and ticks the tray menu's "Look up clipboard text" to match.
///
/// Call with the settings unlocked, and not on the main thread once the app
/// runs: a global shortcut is registered on the main thread, and the tray
/// menu changed there, so the call waits for it.
pub(crate) fn apply_hotkey<R: Runtime>(app: &AppHandle<R>) -> HotkeyStatus {
    apply_switch(app, |s| &s.hotkey, tray::set_hotkey_checked)
}

/// Catches the saved hover chord (the app's [`ActiveHover`] lets go of the
/// old one) and ticks the tray menu's "Look up word under pointer" to
/// match. Called as [`apply_hotkey`] is.
pub(crate) fn apply_hover<R: Runtime>(app: &AppHandle<R>) -> HotkeyStatus {
    apply_switch(app, |s| &s.hover_lookup, tray::set_hover_checked)
}

/// Applies the saved settings `group` through the app's `Active<S>`, and
/// ticks the tray checkbox `set_checked` ticks to match.
fn apply_switch<R: Runtime, S: Switch + Clone + 'static>(
    app: &AppHandle<R>,
    group: fn(&Settings) -> &S,
    set_checked: fn(&AppHandle<R>, bool),
) -> HotkeyStatus {
    app.state::<Active<S>>().apply(|| {
        let saved = group(lock_settings(&app.state::<SharedSettings>()).get()).clone();
        // In the apply's turn, so racing applies tick it in order too.
        set_checked(app, saved.enabled());
        saved
    })
}

/// Starts the background indexer over the app's [`SharedLibrary`] (which
/// must be managed already) and manages its handle, which the commands use
/// to wake it. Its events go to every window as [`INDEXING_EVENT`].
pub fn start_indexer<R: Runtime>(app: &AppHandle<R>) -> Result<(), LibraryError> {
    let indexer = lock_library(&app.state::<SharedLibrary>()).indexer()?;
    let emitter = app.clone();
    let handle = indexer.spawn(move |event| {
        // Nothing to do if no window listens any more.
        let _ = emitter.emit(INDEXING_EVENT, IndexingEvent::from(event));
    });
    app.manage(handle);
    Ok(())
}

/// Registers every frontend-callable command. The app's state must include
/// a [`SharedLibrary`], its indexer (see [`start_indexer`]), the
/// [`SharedSettings`], an [`ActiveHotkey`] and an [`ActiveHover`].
///
/// Adding a command: write it in [`commands`] and list it here.
pub fn with_commands<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder.invoke_handler(tauri::generate_handler![
        commands::add_file,
        commands::add_folder,
        commands::rescan_folder,
        commands::reindex_dictionary,
        commands::cancel_indexing,
        commands::relocate_dictionary,
        commands::dictionary_details,
        commands::folders,
        commands::remove_folder,
        commands::search,
        commands::article,
        commands::record_lookup,
        commands::recent_lookups,
        commands::clear_history,
        commands::set_allow_scripts,
        commands::pop_out,
        commands::dictionaries,
        commands::set_enabled,
        commands::rename_dictionary,
        commands::move_dictionary,
        commands::remove_dictionary,
        commands::settings,
        commands::update_settings,
        commands::ocr_languages,
        commands::exit,
        commands::lookup_ready,
        commands::lookup_present,
        commands::lookup_hide,
        commands::choose_suggestion,
        commands::open_in_main_window,
        commands::popup_ready,
        commands::popup_present,
        commands::popup_hide,
        commands::hover_article,
    ])
}
