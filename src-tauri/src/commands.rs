//! Tauri commands: thin pass-throughs to the [`Library`].
//!
//! Each command locks the shared library, makes one call, and converts the
//! result into a serializable shape for the frontend (camelCase fields).
//! Errors reach the frontend as readable strings: the rejected value of
//! `invoke`.
//!
//! The commands are `async` so that Tauri runs them off the main thread and
//! a folder scan does not freeze the window. Indexing itself runs on the
//! background indexer (see `start_indexer` in `lib.rs`): the commands that
//! give it work wake it, and it reports through [`INDEXING_EVENT`].

use std::path::PathBuf;

use serde::Serialize;
use tauri::{AppHandle, Runtime, State};

use crate::hotkey::{ActiveHotkey, ActiveHover, HotkeyStatus};
use crate::library::{self, DictionaryId, FolderId, IndexerHandle, Library, LibraryError};
use crate::settings::{HotkeySettings, HoverLookupSettings, InterfaceSettings, Settings};
use crate::{SharedLibrary, SharedSettings, lock_library, lock_settings};

/// Name of the event the background indexer emits, with an
/// [`IndexingEvent`] payload.
pub const INDEXING_EVENT: &str = "indexing";

/// Adds one dictionary file, to be indexed in the background
/// (`status: "indexing"`). Only library failures reject.
#[tauri::command]
pub async fn add_file(
    library: State<'_, SharedLibrary>,
    indexer: State<'_, IndexerHandle>,
    path: PathBuf,
) -> Result<DictionaryInfo, String> {
    let added = with_library(&library, |lib| lib.add_file(&path)).map(DictionaryInfo::from);
    indexer.wake();
    added
}

/// Adds every dictionary in a folder (recursively), to be indexed in the
/// background, and remembers the folder. Rejects if the folder can't be read.
#[tauri::command]
pub async fn add_folder(
    library: State<'_, SharedLibrary>,
    indexer: State<'_, IndexerHandle>,
    path: PathBuf,
) -> Result<FolderScan, String> {
    let scan = with_library(&library, |lib| lib.add_folder(&path)).map(FolderScan::from);
    indexer.wake();
    scan
}

/// Adds the dictionaries placed in a remembered folder since it was scanned.
#[tauri::command]
pub async fn rescan_folder(
    library: State<'_, SharedLibrary>,
    indexer: State<'_, IndexerHandle>,
    folder_id: i64,
) -> Result<FolderScan, String> {
    let id = FolderId::from_raw(folder_id);
    let scan = with_library(&library, |lib| lib.rescan_folder(id)).map(FolderScan::from);
    indexer.wake();
    scan
}

/// Indexes a dictionary again from its file, in the background.
#[tauri::command]
pub async fn reindex_dictionary(
    library: State<'_, SharedLibrary>,
    indexer: State<'_, IndexerHandle>,
    dictionary_id: i64,
) -> Result<DictionaryInfo, String> {
    let id = DictionaryId::from_raw(dictionary_id);
    let info = with_library(&library, |lib| lib.reindex(id)).map(DictionaryInfo::from);
    indexer.wake();
    info
}

/// Points a dictionary (one whose file went missing, say) at another file
/// and indexes it from there in the background, keeping its settings.
#[tauri::command]
pub async fn relocate_dictionary(
    library: State<'_, SharedLibrary>,
    indexer: State<'_, IndexerHandle>,
    dictionary_id: i64,
    path: PathBuf,
) -> Result<DictionaryInfo, String> {
    let id = DictionaryId::from_raw(dictionary_id);
    let info = with_library(&library, |lib| lib.relocate(id, &path)).map(DictionaryInfo::from);
    indexer.wake();
    info
}

/// Stops indexing a dictionary; it is left needing reindexing.
#[tauri::command]
pub async fn cancel_indexing(
    library: State<'_, SharedLibrary>,
    dictionary_id: i64,
) -> Result<DictionaryInfo, String> {
    let id = DictionaryId::from_raw(dictionary_id);
    with_library(&library, |lib| lib.cancel_indexing(id)).map(DictionaryInfo::from)
}

/// Every remembered folder.
#[tauri::command]
pub async fn folders(library: State<'_, SharedLibrary>) -> Result<Vec<FolderInfo>, String> {
    with_library(&library, |lib| lib.folders()).map(folder_list)
}

/// Forgets a folder (its dictionaries stay); returns the remaining folders.
#[tauri::command]
pub async fn remove_folder(
    library: State<'_, SharedLibrary>,
    folder_id: i64,
) -> Result<Vec<FolderInfo>, String> {
    let id = FolderId::from_raw(folder_id);
    with_library(&library, |lib| lib.remove_folder(id)).map(folder_list)
}

/// One page of headwords matching `query`.
#[tauri::command]
pub async fn search(
    library: State<'_, SharedLibrary>,
    query: String,
    offset: usize,
    limit: usize,
) -> Result<SearchPage, String> {
    with_library(&library, |lib| lib.search(&query, offset, limit)).map(SearchPage::from)
}

/// Every entry for exactly `headword`, grouped by dictionary.
#[tauri::command]
pub async fn article(
    library: State<'_, SharedLibrary>,
    headword: String,
) -> Result<Article, String> {
    with_library(&library, |lib| lib.article(&headword)).map(Article::from)
}

/// Records a lookup in the persistent history, as the most recent.
#[tauri::command]
pub async fn record_lookup(
    library: State<'_, SharedLibrary>,
    headword: String,
) -> Result<(), String> {
    with_library(&library, |lib| lib.record_lookup(&headword))
}

/// The recent lookups, most recent first, each word once.
#[tauri::command]
pub async fn recent_lookups(library: State<'_, SharedLibrary>) -> Result<Vec<String>, String> {
    with_library(&library, |lib| lib.recent_lookups(library::MAX_HISTORY))
}

/// Forgets every recorded lookup.
#[tauri::command]
pub async fn clear_history(library: State<'_, SharedLibrary>) -> Result<(), String> {
    with_library(&library, |lib| lib.clear_history())
}

/// Lets a dictionary's own JavaScript run in its articles, or stops it.
#[tauri::command]
pub async fn set_allow_scripts(
    library: State<'_, SharedLibrary>,
    dictionary_id: i64,
    allow: bool,
) -> Result<DictionaryInfo, String> {
    let id = DictionaryId::from_raw(dictionary_id);
    with_library(&library, |lib| lib.set_allow_scripts(id, allow)).map(DictionaryInfo::from)
}

/// Shows `headword`'s article in the lookup window (the toolbar's Pop
/// out). Async so it runs off the main thread: creating a window from a
/// synchronous command deadlocks on Windows.
#[tauri::command]
pub async fn pop_out<R: Runtime>(app: AppHandle<R>, headword: String) -> Result<(), String> {
    crate::lookup::pop_out(&app, &headword)
}

/// Quits the app (File > Exit), even with "Close to system tray" on.
#[tauri::command]
pub async fn exit<R: Runtime>(app: AppHandle<R>) {
    crate::tray::quit(&app);
}

/// Called by the lookup window's page once it listens for words: returns
/// the words sent while it was still loading, oldest first.
#[tauri::command]
pub async fn lookup_ready<R: Runtime>(app: AppHandle<R>) -> Vec<String> {
    crate::lookup::page_ready(&app)
}

/// Shows the main window (from the tray too) and opens `headword` in its
/// active tab, as the lookup window's "Open in main window" does; recorded
/// as a lookup only if it has an article.
#[tauri::command]
pub async fn open_in_main_window<R: Runtime>(app: AppHandle<R>, headword: String) -> Result<(), String> {
    crate::lookup::open_in_main_window(&app, &headword)
}

/// Called by the hover popup's page once it listens for words: returns the
/// word sent while it was still loading, if any.
#[tauri::command]
pub async fn popup_ready<R: Runtime>(app: AppHandle<R>) -> Option<crate::hover::popup::PopupWord> {
    crate::hover::popup::page_ready(&app)
}

/// Called by the hover popup's page once it has rendered word `seq`: shows
/// the popup there, without taking focus.
#[tauri::command]
pub async fn popup_present<R: Runtime>(app: AppHandle<R>, seq: u64) {
    crate::hover::popup::present(&app, seq);
}

/// Called by the hover popup's page once it has blanked itself (on ×,
/// "Open in main window" or a dismissal): hides the popup, unless a newer
/// word than `seq` has come since.
#[tauri::command]
pub async fn popup_hide<R: Runtime>(app: AppHandle<R>, seq: u64) {
    crate::hover::popup::hide(&app, seq);
}

/// What a hover lookup finds for `headword` (the hover popup's entry
/// links): the first dictionary's article, matched exactly. Not recorded.
#[tauri::command]
pub async fn hover_article(
    library: State<'_, SharedLibrary>,
    headword: String,
) -> Result<Option<HoverArticle>, String> {
    with_library(&library, |lib| lib.hover_article(&headword)).map(|found| found.map(HoverArticle::from))
}

/// Every dictionary, in library order.
#[tauri::command]
pub async fn dictionaries(library: State<'_, SharedLibrary>) -> Result<Vec<DictionaryInfo>, String> {
    with_library(&library, |lib| lib.dictionaries()).map(list)
}

/// Everything known about one dictionary, for its information panel. Reads
/// what its file declares; a file that can't be read is reported in the
/// result (`unreadable`), not as a rejection.
#[tauri::command]
pub async fn dictionary_details(
    library: State<'_, SharedLibrary>,
    dictionary_id: i64,
) -> Result<DictionaryDetails, String> {
    let id = DictionaryId::from_raw(dictionary_id);
    with_library(&library, |lib| lib.details(id)).map(DictionaryDetails::from)
}

/// Includes a dictionary in search and articles, or leaves it out.
#[tauri::command]
pub async fn set_enabled(
    library: State<'_, SharedLibrary>,
    dictionary_id: i64,
    enabled: bool,
) -> Result<DictionaryInfo, String> {
    let id = DictionaryId::from_raw(dictionary_id);
    with_library(&library, |lib| lib.set_enabled(id, enabled)).map(DictionaryInfo::from)
}

/// Gives a dictionary the user's own name; an empty name restores the
/// file's title.
#[tauri::command]
pub async fn rename_dictionary(
    library: State<'_, SharedLibrary>,
    dictionary_id: i64,
    name: String,
) -> Result<DictionaryInfo, String> {
    let id = DictionaryId::from_raw(dictionary_id);
    with_library(&library, |lib| lib.rename(id, &name)).map(DictionaryInfo::from)
}

/// Moves a dictionary to `position` in the library order; returns the new
/// listing.
#[tauri::command]
pub async fn move_dictionary(
    library: State<'_, SharedLibrary>,
    dictionary_id: i64,
    position: u32,
) -> Result<Vec<DictionaryInfo>, String> {
    let id = DictionaryId::from_raw(dictionary_id);
    with_library(&library, |lib| lib.move_dictionary(id, position)).map(list)
}

/// Takes a dictionary out of the library (the file stays); returns the new
/// listing.
#[tauri::command]
pub async fn remove_dictionary(
    library: State<'_, SharedLibrary>,
    dictionary_id: i64,
) -> Result<Vec<DictionaryInfo>, String> {
    let id = DictionaryId::from_raw(dictionary_id);
    with_library(&library, |lib| lib.remove(id)).map(list)
}

/// The Interface and Hotkeys settings, and whether the hotkey and the
/// hover chord are caught.
#[tauri::command]
pub async fn settings(
    settings: State<'_, SharedSettings>,
    hotkey: State<'_, ActiveHotkey>,
    hover: State<'_, ActiveHover>,
) -> Result<SettingsInfo, String> {
    let statuses = Statuses { hotkey: hotkey.status(), hover: hover.status() };
    Ok(SettingsInfo::new(lock_settings(&settings).get(), statuses))
}

/// The installed OCR languages among the user's, by their display names, as
/// the hover section's "Text recognition" line lists them. Empty off
/// Windows.
#[tauri::command]
pub async fn ocr_languages() -> Vec<String> {
    crate::hover::ocr_languages()
}

/// Replaces the groups given (Interface, Hotkeys, hover lookup), saves the
/// settings, applies them (the tray icon appears or goes, the hotkey or the
/// hover chord is caught anew) and returns them. Rejects an invalid
/// combination, changing nothing. A hotkey or chord the system refuses
/// stays saved, its status saying why.
#[tauri::command]
pub async fn update_settings<R: Runtime>(
    app: AppHandle<R>,
    settings: State<'_, SharedSettings>,
    active: State<'_, ActiveHotkey>,
    active_hover: State<'_, ActiveHover>,
    interface: Option<InterfaceSettings>,
    hotkey: Option<HotkeySettings>,
    hover_lookup: Option<HoverLookupSettings>,
) -> Result<SettingsInfo, String> {
    let hotkey_changed = hotkey.is_some();
    // Sent again unchanged, the chord is caught anew (as after a failure);
    // only an OCR switch leaves it be, since the worker reads that as it goes.
    let mut hover_changed = false;
    let updated = lock_settings(&settings)
        .update(|s| {
            if let Some(interface) = interface {
                s.interface = interface;
            }
            if let Some(hotkey) = hotkey {
                s.hotkey = hotkey;
            }
            if let Some(hover) = hover_lookup {
                let only_ocr = hover.ocr != s.hover_lookup.ocr && !hover.catches_differently(&s.hover_lookup);
                hover_changed = !only_ocr;
                s.hover_lookup = hover;
            }
        })
        .map_err(|e| e.to_string())?
        .clone();
    // Unlocked: the tray is built on the main thread, and a global shortcut
    // registered there, which may want the settings.
    let hotkey_status = if hotkey_changed {
        crate::apply_hotkey(&app)
    } else {
        active.status()
    };
    let hover_status = if hover_changed {
        crate::apply_hover(&app)
    } else {
        active_hover.status()
    };
    crate::tray::apply(&app, updated.interface.tray_icon)
        .map_err(|e| format!("The setting was saved, but the tray icon couldn't be changed: {e}"))?;
    Ok(SettingsInfo::new(&updated, Statuses { hotkey: hotkey_status, hover: hover_status }))
}

fn list(infos: Vec<library::DictionaryInfo>) -> Vec<DictionaryInfo> {
    infos.into_iter().map(DictionaryInfo::from).collect()
}

fn folder_list(folders: Vec<library::FolderInfo>) -> Vec<FolderInfo> {
    folders.into_iter().map(FolderInfo::from).collect()
}

fn with_library<T>(
    library: &SharedLibrary,
    call: impl FnOnce(&mut Library) -> Result<T, LibraryError>,
) -> Result<T, String> {
    let mut library = lock_library(library);
    call(&mut library).map_err(|e| e.to_string())
}

/// Everything known about one dictionary: see `Library::details`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictionaryDetails {
    pub dictionary: DictionaryInfo,
    /// The main file's size in bytes now (absent if it can't be read).
    pub file_size: Option<u64>,
    /// Its modification time now, in milliseconds since the Unix epoch.
    pub file_modified: Option<f64>,
    /// The description the file gives (may contain HTML).
    pub description: Option<String>,
    /// What the file declares (absent if it couldn't be opened).
    pub declared: Option<DeclaredDetails>,
    /// The other files the dictionary reads, in order.
    pub companions: Vec<CompanionFile>,
    /// Why the file couldn't be opened, if it couldn't.
    pub unreadable: Option<String>,
}

/// What a dictionary file declares about itself.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclaredDetails {
    /// Format and version, e.g. `"MDict 2.0"`.
    pub format: String,
    pub required_version: Option<String>,
    /// As the file writes it.
    pub created: Option<String>,
    pub encoding: Option<String>,
    pub content_format: Option<String>,
    pub case_sensitive_keys: bool,
    /// `"none"`, `"index"` (headword index only) or `"needsKey"`.
    pub encryption: &'static str,
    pub has_stylesheet: bool,
    /// The file's other declared properties, `[name, value]`, as written.
    pub other: Vec<(String, String)>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionFile {
    pub path: String,
    pub size: Option<u64>,
}

impl From<library::DictionaryDetails> for DictionaryDetails {
    fn from(details: library::DictionaryDetails) -> Self {
        Self {
            dictionary: details.info.into(),
            file_size: details.file.map(|f| f.size),
            file_modified: details.file.and_then(|f| {
                let since = f.modified.duration_since(std::time::UNIX_EPOCH).ok()?;
                Some(since.as_millis() as f64)
            }),
            description: details.description,
            declared: details.declared.map(|d| DeclaredDetails {
                format: d.format,
                required_version: d.required_version,
                created: d.created,
                encoding: d.encoding,
                content_format: d.content_format,
                case_sensitive_keys: d.case_sensitive_keys,
                encryption: match d.encryption {
                    library::Encryption::None => "none",
                    library::Encryption::Index => "index",
                    library::Encryption::NeedsKey => "needsKey",
                },
                has_stylesheet: d.has_stylesheet,
                other: d.other,
            }),
            companions: details
                .companions
                .into_iter()
                .map(|c| CompanionFile {
                    path: c.path.to_string_lossy().into_owned(),
                    size: c.size,
                })
                .collect(),
            unreadable: details.unreadable,
        }
    }
}

/// A dictionary in the library.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictionaryInfo {
    pub id: i64,
    pub path: String,
    /// Display name: the user's rename, else `file_title`.
    pub title: String,
    /// The title read from the file.
    pub file_title: String,
    pub position: u32,
    pub enabled: bool,
    /// `"indexing"`, `"ready"`, `"needs_reindex"`, `"missing"` or `"error"`.
    pub status: &'static str,
    /// Why the dictionary can't be used, when `status` is `"error"`.
    pub error: Option<String>,
    pub allow_scripts: bool,
    pub headword_count: u64,
    /// Whether the `dict` scheme serves an icon for it (`icon/<id>`).
    pub has_icon: bool,
}

impl From<library::DictionaryInfo> for DictionaryInfo {
    fn from(info: library::DictionaryInfo) -> Self {
        let (status, error) = match info.status {
            library::Status::Indexing => ("indexing", None),
            library::Status::Ready => ("ready", None),
            library::Status::NeedsReindex => ("needs_reindex", None),
            library::Status::Missing => ("missing", None),
            library::Status::Error(message) => ("error", Some(message)),
        };
        Self {
            id: info.id.to_raw(),
            path: info.path.to_string_lossy().into_owned(),
            title: info.title,
            file_title: info.file_title,
            position: info.position,
            enabled: info.enabled,
            status,
            error,
            allow_scripts: info.allow_scripts,
            headword_count: info.headword_count,
            has_icon: info.has_icon,
        }
    }
}

/// The payload of [`INDEXING_EVENT`]: how far indexing a dictionary has got,
/// or (`finished`) that the indexer is done with it, whatever the outcome.
/// The dictionary's new state is in the library.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexingEvent {
    pub dictionary_id: i64,
    pub finished: bool,
    /// Headwords written so far (0 when finished).
    pub done: u64,
    /// Headwords expected (0 when finished).
    pub total: u64,
}

impl From<library::IndexEvent> for IndexingEvent {
    fn from(event: library::IndexEvent) -> Self {
        match event {
            library::IndexEvent::Progress { dictionary, progress } => Self {
                dictionary_id: dictionary.to_raw(),
                finished: false,
                done: progress.done,
                total: progress.total,
            },
            library::IndexEvent::Finished { dictionary } => Self {
                dictionary_id: dictionary.to_raw(),
                finished: true,
                done: 0,
                total: 0,
            },
        }
    }
}

/// A folder the user added.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderInfo {
    pub id: i64,
    pub path: String,
}

impl From<library::FolderInfo> for FolderInfo {
    fn from(folder: library::FolderInfo) -> Self {
        Self {
            id: folder.id.to_raw(),
            path: folder.path.to_string_lossy().into_owned(),
        }
    }
}

/// What adding or rescanning a folder did: `added` lists only the
/// dictionaries new to the library.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderScan {
    pub folder: FolderInfo,
    pub added: Vec<DictionaryInfo>,
}

impl From<library::FolderScan> for FolderScan {
    fn from(scan: library::FolderScan) -> Self {
        Self {
            folder: scan.folder.into(),
            added: list(scan.added),
        }
    }
}

/// One page of search results.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    pub items: Vec<String>,
    pub total_count: u64,
    /// "Did you mean": close headwords when nothing matches.
    pub suggestions: Vec<String>,
}

impl From<library::SearchPage> for SearchPage {
    fn from(page: library::SearchPage) -> Self {
        Self {
            items: page.items,
            total_count: page.total_count,
            suggestions: page.suggestions,
        }
    }
}

/// What the library has for one headword.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Article {
    pub sections: Vec<ArticleSection>,
    /// Other spellings of the headword differing only in case or diacritics.
    pub see_also: Vec<String>,
}

/// One dictionary's part of an [`Article`]: either `entries` (raw HTML, in
/// file order) or `error`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleSection {
    pub dictionary_id: i64,
    pub dictionary_title: String,
    /// Whether the dictionary's JavaScript may run in its frame.
    pub allow_scripts: bool,
    /// The headword whose entries are shown, when the one looked up
    /// redirects there (`went` -> `go`).
    pub redirect: Option<String>,
    pub entries: Vec<String>,
    pub error: Option<String>,
}

impl From<library::ArticleSection> for ArticleSection {
    fn from(section: library::ArticleSection) -> Self {
        let (entries, error) = match section.entries {
            Ok(entries) => (entries, None),
            Err(message) => (Vec::new(), Some(message)),
        };
        Self {
            dictionary_id: section.dictionary_id.to_raw(),
            dictionary_title: section.dictionary_title,
            allow_scripts: section.allow_scripts,
            redirect: section.redirect,
            entries,
            error,
        }
    }
}

impl From<library::Article> for Article {
    fn from(article: library::Article) -> Self {
        let sections = article.sections.into_iter().map(ArticleSection::from).collect();
        Self { sections, see_also: article.see_also }
    }
}

/// What a hover lookup shows: one dictionary's section for the headword.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HoverArticle {
    /// The headword found, in the dictionary's spelling.
    pub headword: String,
    /// Whether the dictionary has an icon.
    pub has_icon: bool,
    pub section: ArticleSection,
}

impl From<library::HoverArticle> for HoverArticle {
    fn from(found: library::HoverArticle) -> Self {
        Self { headword: found.headword, has_icon: found.has_icon, section: found.section.into() }
    }
}

/// The settings the Settings pages show and change.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsInfo {
    pub interface: InterfaceSettings,
    pub hotkey: HotkeySettings,
    /// Whether `hotkey` is being caught.
    pub hotkey_status: HotkeyStatus,
    /// The hotkey "Reset to default" restores.
    pub default_hotkey: HotkeySettings,
    pub hover_lookup: HoverLookupSettings,
    /// Whether `hover_lookup`'s chord is being caught.
    pub hover_status: HotkeyStatus,
    /// What the hover section's "Reset to default" restores.
    pub default_hover_lookup: HoverLookupSettings,
}

/// The clipboard hotkey's and the hover chord's statuses.
struct Statuses {
    hotkey: HotkeyStatus,
    hover: HotkeyStatus,
}

impl SettingsInfo {
    /// The settings with the hotkey's and the hover chord's statuses.
    fn new(settings: &Settings, statuses: Statuses) -> Self {
        Self {
            interface: settings.interface,
            hotkey: settings.hotkey.clone(),
            hotkey_status: statuses.hotkey,
            default_hotkey: HotkeySettings::default(),
            hover_lookup: settings.hover_lookup,
            hover_status: statuses.hover,
            default_hover_lookup: HoverLookupSettings::default(),
        }
    }
}
