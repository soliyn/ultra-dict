pub mod commands;
pub mod format;
pub mod hotkey;
pub mod library;
pub mod lookup;
pub mod popout;
pub mod protocol;
pub mod settings;
pub mod tray;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Builder, Emitter, Manager, RunEvent, Runtime, WindowEvent};

use crate::commands::{INDEXING_EVENT, IndexingEvent};
use crate::hotkey::{ActiveHotkey, Hotkey, HotkeyError};
use crate::library::{Library, LibraryError};
use crate::settings::SettingsStore;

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
    protocol::register(with_commands(Builder::default()))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        // Pop-outs and the lookup window go with the main window: the app
        // quits when it closes.
        .on_window_event(|window, event| {
            if window.label() == popout::MAIN_LABEL && matches!(event, WindowEvent::Destroyed) {
                popout::close_all(window.app_handle());
                lookup::close(window.app_handle());
            }
        })
        .setup(|app| {
            // The app data folder itself, even with `ULTRA_DICT_LIBRARY` set.
            let settings = SettingsStore::load(app.path().app_data_dir()?.join(SETTINGS_FILE));
            let tray_icon = settings.get().interface.tray_icon;
            app.manage(Mutex::new(settings));
            tray::install(app.handle(), tray_icon)?;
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
            // The app runs without the hotkey if it can't be caught.
            app.manage(ActiveHotkey::default());
            match app.state::<ActiveHotkey>().apply(app.handle(), &Hotkey::default()) {
                Ok(()) | Err(HotkeyError::Unsupported) => {}
                Err(e) => eprintln!("cannot catch the clipboard hotkey: {e}"),
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            // However the app quits, the lookup window's last move is kept.
            if let RunEvent::Exit = event {
                lookup::save_placement(app);
            }
        });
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
/// a [`SharedLibrary`], its indexer (see [`start_indexer`]) and the
/// [`SharedSettings`].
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
        commands::lookup_ready,
        commands::open_in_main_window,
    ])
}
