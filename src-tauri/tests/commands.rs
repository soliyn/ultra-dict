//! The Tauri commands, called through the IPC layer of Tauri's mock runtime
//! exactly as the frontend's `invoke(name, args)` would: argument names,
//! result JSON and error strings included.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets};
use tauri::webview::InvokeRequest;
use tauri::{App, Context, Emitter, Listener, Manager, WebviewWindow, WebviewWindowBuilder};
use tempfile::TempDir;
use ultra_dict_lib::commands::INDEXING_EVENT;
use ultra_dict_lib::library::Library;
use ultra_dict_lib::hotkey::{ActiveHotkey, ActiveHover, HotkeyError, Watcher};
use ultra_dict_lib::hover::{Rect, popup};
use ultra_dict_lib::settings::{HotkeySettings, HoverLookupSettings, SettingsStore};
use ultra_dict_lib::preferences::{self, Change};
use ultra_dict_lib::tray::{Checkbox, MainClose, SETTINGS_CHANGED_EVENT, Ticks, close_main};

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(rel)
}

struct TestApp {
    _dir: TempDir,
    app: App<MockRuntime>,
    webview: WebviewWindow<MockRuntime>,
    /// Payloads of the indexer's events, as the frontend receives them.
    indexing: Receiver<Value>,
    /// The tray checkboxes' ticks, in order, through a fake tray.
    ticks: Arc<Mutex<Vec<(Checkbox, bool)>>>,
    /// One message per `settings-changed` event the main window got.
    settings_changed: Receiver<()>,
    /// One message per [`SENTINEL`] event, see [`TestApp::flush_events`].
    sentinels: Receiver<()>,
}

/// The event [`TestApp::flush_events`] emits to itself.
const SENTINEL: &str = "test-sentinel";

impl TestApp {
    /// An app without access control: every window may call every command.
    fn new() -> Self {
        Self::with_context(mock_context(noop_assets()))
    }

    /// An app with the real app's configuration and capabilities.
    fn with_app_capabilities() -> Self {
        Self::with_context(tauri::generate_context!(test = true))
    }

    /// An app on the app data folder `dir`, as a restart would open it.
    fn in_dir(dir: TempDir) -> Self {
        Self::with_context_in(mock_context(noop_assets()), dir)
    }

    /// Quits this app and starts a new one on the same app data folder.
    fn restart(self) -> Self {
        let Self { _dir: dir, app, .. } = self;
        drop(app);
        Self::in_dir(dir)
    }

    fn with_context(context: Context<MockRuntime>) -> Self {
        Self::with_context_in(context, tempfile::tempdir().unwrap())
    }

    /// An app whose hotkey is caught by `catch` instead of the system.
    fn with_hotkey(
        catch: impl Fn(&HotkeySettings) -> Result<Watcher, HotkeyError> + Send + Sync + 'static,
    ) -> Self {
        let hover = ActiveHover::new(|_| Ok(Watcher::new(())));
        Self::build(mock_context(noop_assets()), tempfile::tempdir().unwrap(), ActiveHotkey::new(catch), hover)
    }

    /// An app whose hover chord is caught by `catch` instead of the system.
    fn with_hover(
        catch: impl Fn(&HoverLookupSettings) -> Result<Watcher, HotkeyError> + Send + Sync + 'static,
    ) -> Self {
        let hotkey = ActiveHotkey::new(|_| Ok(Watcher::new(())));
        Self::build(mock_context(noop_assets()), tempfile::tempdir().unwrap(), hotkey, ActiveHover::new(catch))
    }

    fn with_context_in(context: Context<MockRuntime>, dir: TempDir) -> Self {
        // Never the system's hotkey or chord: that would install a real
        // keyboard hook.
        let hotkey = ActiveHotkey::new(|_| Ok(Watcher::new(())));
        let hover = ActiveHover::new(|_| Ok(Watcher::new(())));
        Self::build(context, dir, hotkey, hover)
    }

    fn build(context: Context<MockRuntime>, dir: TempDir, hotkey: ActiveHotkey, hover: ActiveHover) -> Self {
        let library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
        let settings = SettingsStore::load(dir.path().join("settings.json"));
        // As `setup` does: catch the saved hotkey and hover chord.
        hotkey.apply(|| settings.get().hotkey.clone());
        hover.apply(|| settings.get().hover_lookup);
        let app = ultra_dict_lib::with_commands(mock_builder())
            .manage(Mutex::new(library))
            .manage(Mutex::new(settings))
            .manage(hotkey)
            .manage(hover)
            .build(context)
            .expect("build app");
        let ticks = Arc::new(Mutex::new(Vec::new()));
        let ticked = ticks.clone();
        app.manage(Ticks::new(move |checkbox, on| ticked.lock().unwrap().push((checkbox, on))));
        let (send, sentinels) = mpsc::channel();
        app.listen_any(SENTINEL, move |_| {
            let _ = send.send(());
        });
        let (send, indexing) = mpsc::channel();
        app.listen_any(INDEXING_EVENT, move |event| {
            let _ = send.send(serde_json::from_str(event.payload()).unwrap());
        });
        ultra_dict_lib::start_indexer(app.handle()).expect("start indexer");
        let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        // As `setup` does: place the main window as it was saved.
        ultra_dict_lib::main_window::place(app.handle()).expect("place the main window");
        let (send, settings_changed) = mpsc::channel();
        webview.listen(SETTINGS_CHANGED_EVENT, move |_| {
            let _ = send.send(());
        });
        Self { _dir: dir, app, webview, indexing, ticks, settings_changed, sentinels }
    }

    /// Delivers every event emitted so far. Tauri runs an emit's handlers
    /// only if it gets their lock at once; otherwise it queues the emit
    /// until a later emit runs a handler. An emit to this app's own
    /// [`SENTINEL`] listener runs one, so once a sentinel arrives, every
    /// event emitted before it has reached its listeners.
    fn flush_events(&self) {
        while self.sentinels.try_recv().is_ok() {}
        for _ in 0..50 {
            self.app.emit(SENTINEL, ()).unwrap();
            if self.sentinels.recv_timeout(Duration::from_millis(100)).is_ok() {
                return;
            }
        }
        panic!("the sentinel event never arrived");
    }

    /// Every payload `received` got, once every event emitted so far is
    /// delivered.
    fn received(&self, received: &Receiver<Value>) -> Vec<Value> {
        self.flush_events();
        received.try_iter().collect()
    }

    /// The next payload `received` gets, flushing events (see
    /// [`TestApp::flush_events`]) while it waits.
    fn next_event(&self, received: &Receiver<Value>) -> Value {
        for _ in 0..50 {
            if let Ok(payload) = received.recv_timeout(Duration::from_millis(100)) {
                return payload;
            }
            self.flush_events();
        }
        panic!("no event arrived");
    }

    /// The tray checkboxes' ticks since the last call.
    fn ticks(&self) -> Vec<(Checkbox, bool)> {
        std::mem::take(&mut *self.ticks.lock().unwrap())
    }

    /// How many `settings-changed` events the main window got since the
    /// last call.
    fn settings_changes(&self) -> usize {
        self.flush_events();
        self.settings_changed.try_iter().count()
    }

    /// Chooses tray checkbox `checkbox`, as the menu's handler does (off the
    /// main thread).
    fn choose_in_tray(&self, checkbox: Checkbox) -> Result<(), String> {
        preferences::change(self.app.handle(), Change::Flip(checkbox)).map(drop)
    }

    /// Waits for the indexer to finish with dictionary `id` and returns the
    /// events it sent until then.
    fn wait_for_indexing(&self, id: &Value) -> Vec<Value> {
        let mut seen = Vec::new();
        loop {
            let event = self.indexing.recv_timeout(Duration::from_secs(30)).expect("indexing event");
            let done = event["dictionaryId"] == *id && event["finished"] == true;
            seen.push(event);
            if done {
                return seen;
            }
        }
    }

    /// Dictionary `id` as `dictionaries` lists it.
    fn dictionary(&self, id: &Value) -> Value {
        let list = self.invoke("dictionaries", json!({})).unwrap();
        list.as_array().unwrap().iter().find(|d| d["id"] == *id).expect("listed").clone()
    }

    /// `invoke(cmd, args)` in the main window: the resolved value, or the
    /// rejected one.
    fn invoke(&self, cmd: &str, args: Value) -> Result<Value, Value> {
        invoke_in(&self.webview, cmd, args)
    }

    /// Adds fixture `rel`, waits until it is indexed, and returns it.
    fn add(&self, rel: &str) -> Value {
        let added = self
            .invoke("add_file", json!({ "path": fixture(rel) }))
            .unwrap_or_else(|e| panic!("add_file {rel}: {e}"));
        self.wait_for_indexing(&added["id"]);
        self.dictionary(&added["id"])
    }
}

/// `invoke(cmd, args)` in `webview`: the resolved value, or the rejected one.
fn invoke_in(webview: &WebviewWindow<MockRuntime>, cmd: &str, args: Value) -> Result<Value, Value> {
        let url = if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" };
        get_ipc_response(
            webview,
            InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: url.parse().unwrap(),
                body: InvokeBody::Json(args),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_owned(),
            },
        )
        .map(|body| body.deserialize::<Value>().unwrap())
}

#[test]
fn add_file_returns_the_dictionary_and_indexes_it_in_the_background() {
    let app = TestApp::new();
    let added = app
        .invoke("add_file", json!({ "path": fixture("basic/basic.mdx") }))
        .unwrap();
    assert!(added["id"].is_i64(), "{added}");
    assert_eq!(added["status"], "indexing");
    assert_eq!(added["title"], "basic");
    let id = added["id"].clone();
    let events = app.wait_for_indexing(&id);
    assert_eq!(
        events,
        [
            json!({ "dictionaryId": id, "finished": false, "done": 0, "total": 19 }),
            json!({ "dictionaryId": id, "finished": true, "done": 0, "total": 0 }),
        ]
    );

    let info = app.dictionary(&id);
    assert_eq!(Path::new(info["path"].as_str().unwrap()), fixture("basic/basic.mdx"));
    assert_eq!(info["title"], "Basic Test Dictionary");
    assert_eq!(info["position"], 0);
    assert_eq!(info["enabled"], true);
    assert_eq!(info["status"], "ready");
    assert_eq!(info["error"], Value::Null);
    assert_eq!(info["allowScripts"], false);
    assert_eq!(info["headwordCount"], 19);
    assert_eq!(info["hasIcon"], false);
}

#[test]
fn unusable_dictionary_is_added_with_a_readable_error() {
    let app = TestApp::new();
    let info = app.add("encrypted/encrypted.mdx");
    assert_eq!(info["status"], "error");
    assert_eq!(info["error"], "unsupported: needs registration key");
}

#[test]
fn search_returns_a_page_and_the_total() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    let page = app
        .invoke("search", json!({ "query": "pol", "offset": 0, "limit": 1 }))
        .unwrap();
    assert_eq!(page, json!({ "items": ["Polish"], "totalCount": 2, "suggestions": [] }));
}

#[test]
fn search_without_matches_returns_suggestions() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    let page = app
        .invoke("search", json!({ "query": "helo", "offset": 0, "limit": 10 }))
        .unwrap();
    assert_eq!(page, json!({ "items": [], "totalCount": 0, "suggestions": ["hello"] }));
}

#[test]
fn article_returns_sections_with_entries() {
    let app = TestApp::new();
    let id = app.add("basic/basic.mdx")["id"].clone();
    let article = app.invoke("article", json!({ "headword": "bank" })).unwrap();
    let section = &article["sections"][0];
    assert_eq!(section["dictionaryId"], id);
    assert_eq!(section["dictionaryTitle"], "Basic Test Dictionary");
    assert_eq!(section["error"], Value::Null);
    assert_eq!(section["allowScripts"], false);
    assert_eq!(section["redirect"], Value::Null);
    let entries = section["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries[0].as_str().unwrap().contains("<sup>1</sup>"));

    let unknown = app.invoke("article", json!({ "headword": "nope" })).unwrap();
    assert_eq!(unknown, json!({ "sections": [], "seeAlso": [] }));
}

#[test]
fn article_lists_see_also() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    let article = app.invoke("article", json!({ "headword": "resume" })).unwrap();
    assert_eq!(article["seeAlso"], json!(["résumé"]));
}

#[test]
fn article_follows_redirects() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    let article = app.invoke("article", json!({ "headword": "went" })).unwrap();
    let section = &article["sections"][0];
    assert_eq!(section["redirect"], "go");
    assert!(section["entries"][0].as_str().unwrap().contains("<b>go</b>"));
}

#[test]
fn bad_arguments_reject_with_a_message() {
    let app = TestApp::new();
    let error = app.invoke("search", json!({ "query": "a" })).unwrap_err();
    let message = error.as_str().unwrap_or_default();
    assert!(message.contains("offset"), "{error}");
}

#[test]
fn set_allow_scripts_returns_the_updated_dictionary() {
    let app = TestApp::new();
    let id = app.add("basic/basic.mdx")["id"].clone();
    let info = app
        .invoke("set_allow_scripts", json!({ "dictionaryId": id, "allow": true }))
        .unwrap();
    assert_eq!(info["allowScripts"], true);
    let article = app.invoke("article", json!({ "headword": "go" })).unwrap();
    assert_eq!(article["sections"][0]["allowScripts"], true);

    let error = app
        .invoke("set_allow_scripts", json!({ "dictionaryId": 999, "allow": true }))
        .unwrap_err();
    assert_eq!(error, "no dictionary with id 999 in the library");
}

#[test]
fn dictionaries_lists_the_library_in_order() {
    let app = TestApp::new();
    assert_eq!(app.invoke("dictionaries", json!({})).unwrap(), json!([]));
    let basic = app.add("basic/basic.mdx");
    let encrypted = app.add("encrypted/encrypted.mdx");
    assert_eq!(app.invoke("dictionaries", json!({})).unwrap(), json!([basic, encrypted]));
    assert_eq!(basic["fileTitle"], "Basic Test Dictionary");
}

#[test]
fn folder_commands() {
    let app = TestApp::new();
    assert_eq!(app.invoke("folders", json!({})).unwrap(), json!([]));

    let scan = app.invoke("add_folder", json!({ "path": fixture("multivolume") })).unwrap();
    let folder = scan["folder"].clone();
    assert!(folder["id"].is_i64(), "{scan}");
    assert_eq!(
        std::fs::canonicalize(folder["path"].as_str().unwrap()).unwrap(),
        std::fs::canonicalize(fixture("multivolume")).unwrap()
    );
    let added = scan["added"].as_array().unwrap();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0]["status"], "indexing");
    app.wait_for_indexing(&added[0]["id"]);
    let info = app.dictionary(&added[0]["id"]);
    assert_eq!(info["title"], "Multi-volume Test Dictionary");
    assert_eq!(info["status"], "ready");
    assert_eq!(app.invoke("folders", json!({})).unwrap(), json!([folder]));

    let rescan = app.invoke("rescan_folder", json!({ "folderId": folder["id"] })).unwrap();
    assert_eq!(rescan, json!({ "folder": folder, "added": [] }));

    let error = app.invoke("rescan_folder", json!({ "folderId": 999 })).unwrap_err();
    assert_eq!(error, "no folder with id 999 in the library");
    let error = app
        .invoke("add_folder", json!({ "path": fixture("no-such-folder") }))
        .unwrap_err();
    assert!(error.as_str().unwrap().starts_with("cannot read folder"), "{error}");

    let remaining = app.invoke("remove_folder", json!({ "folderId": folder["id"] })).unwrap();
    assert_eq!(remaining, json!([]));
    assert_eq!(app.invoke("dictionaries", json!({})).unwrap().as_array().unwrap().len(), 1);
}

#[test]
fn library_management_commands() {
    let app = TestApp::new();
    let basic = app.add("basic/basic.mdx");
    let id = basic["id"].clone();
    let untitled_id = app.add("untitled/untitled.mdx")["id"].clone();

    let info = app.invoke("set_enabled", json!({ "dictionaryId": id, "enabled": false })).unwrap();
    assert_eq!(info["enabled"], false);
    let page = app.invoke("search", json!({ "query": "go", "offset": 0, "limit": 10 })).unwrap();
    assert_eq!(page["totalCount"], 0);

    let info = app.invoke("rename_dictionary", json!({ "dictionaryId": id, "name": "Mine" })).unwrap();
    assert_eq!((&info["title"], &info["fileTitle"]), (&json!("Mine"), &json!("Basic Test Dictionary")));

    let listed = app
        .invoke("move_dictionary", json!({ "dictionaryId": untitled_id, "position": 0 }))
        .unwrap();
    let order: Vec<_> = listed.as_array().unwrap().iter().map(|d| d["id"].clone()).collect();
    assert_eq!(order, [untitled_id.clone(), id.clone()]);

    let listed = app.invoke("remove_dictionary", json!({ "dictionaryId": untitled_id })).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], id);
    assert_eq!(listed[0]["position"], 0);

    let error = app.invoke("remove_dictionary", json!({ "dictionaryId": 999 })).unwrap_err();
    assert_eq!(error, "no dictionary with id 999 in the library");
}

#[test]
fn reindex_and_cancel_commands() {
    let app = TestApp::new();
    let basic = app.add("basic/basic.mdx");
    let id = basic["id"].clone();

    let reindexing = app.invoke("reindex_dictionary", json!({ "dictionaryId": id })).unwrap();
    assert_eq!(reindexing["status"], "indexing");
    assert_eq!(reindexing["headwordCount"], 0);
    app.wait_for_indexing(&id);
    assert_eq!(app.dictionary(&id), basic);

    // Nothing under way: cancelling changes nothing.
    let info = app.invoke("cancel_indexing", json!({ "dictionaryId": id })).unwrap();
    assert_eq!(info, basic);

    for cmd in ["reindex_dictionary", "cancel_indexing"] {
        let error = app.invoke(cmd, json!({ "dictionaryId": 999 })).unwrap_err();
        assert_eq!(error, "no dictionary with id 999 in the library", "{cmd}");
    }
}

#[test]
fn relocate_dictionary_points_it_at_another_file() {
    let app = TestApp::new();
    let id = app.add("basic/basic.mdx")["id"].clone();
    app.invoke("rename_dictionary", json!({ "dictionaryId": id, "name": "Mine" })).unwrap();

    let path = fixture("multivolume/multi.mdx");
    let relocating = app
        .invoke("relocate_dictionary", json!({ "dictionaryId": id, "path": path }))
        .unwrap();
    assert_eq!(relocating["status"], "indexing");
    assert_eq!(Path::new(relocating["path"].as_str().unwrap()), path);
    app.wait_for_indexing(&id);
    let info = app.dictionary(&id);
    assert_eq!((&info["status"], &info["title"]), (&json!("ready"), &json!("Mine")));

    let untitled = app.add("untitled/untitled.mdx");
    let error = app
        .invoke("relocate_dictionary", json!({ "dictionaryId": id, "path": untitled["path"] }))
        .unwrap_err();
    let taken = untitled["path"].as_str().unwrap();
    assert_eq!(error, format!("{taken} is already in the library as \"untitled\""));
}

#[test]
fn dictionary_details_reports_the_file() {
    let app = TestApp::new();
    let id = app.add("basic/basic.mdx")["id"].clone();
    let details = app.invoke("dictionary_details", json!({ "dictionaryId": id })).unwrap();
    assert_eq!(details["dictionary"]["id"], id);
    assert!(details["fileSize"].as_u64().unwrap() > 0, "{details}");
    assert!(details["fileModified"].as_f64().unwrap() > 0.0, "{details}");
    assert_eq!(details["description"], "Fixture for ultra-dict automated tests.");
    assert_eq!(
        details["declared"],
        json!({
            "format": "MDict 2.0",
            "requiredVersion": "2.0",
            "created": null,
            "encoding": "UTF-8",
            "contentFormat": null,
            "caseSensitiveKeys": false,
            "encryption": "none",
            "hasStylesheet": false,
            "other": [["StripKey", "No"]],
        })
    );
    assert_eq!(details["companions"].as_array().unwrap().len(), 1);
    assert_eq!(details["unreadable"], Value::Null);

    let error = app.invoke("dictionary_details", json!({ "dictionaryId": 999 })).unwrap_err();
    assert_eq!(error, "no dictionary with id 999 in the library");
}

#[test]
fn history_commands() {
    let app = TestApp::new();
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!([]));
    for word in ["go", "bank", "go"] {
        assert_eq!(app.invoke("record_lookup", json!({ "headword": word })).unwrap(), Value::Null);
    }
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!(["go", "bank"]));
    assert_eq!(app.invoke("clear_history", json!({})).unwrap(), Value::Null);
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!([]));
}

#[test]
fn pop_out_shows_the_word_in_the_lookup_window_unrecorded() {
    // The main window's word was recorded when it was looked up there.
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    app.invoke("pop_out", json!({ "headword": "a b&c" })).unwrap();
    let window = lookup_window(&app).expect("the lookup window opens");
    assert!(window.url().unwrap().as_str().ends_with("/index.html?lookup"));

    app.invoke("pop_out", json!({ "headword": "go" })).unwrap();
    look_up_clipboard(&app, "hello");
    let others: Vec<_> = app.app.webview_windows().into_keys().filter(|label| label != "main").collect();
    assert_eq!(others, ["lookup"], "pop-outs and the hotkey share one window");
    let waiting = invoke_in(&window, "lookup_ready", json!({})).unwrap();
    assert_eq!(waiting, json!({ "seq": 3, "word": "hello" }));
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!(["hello"]), "only the hotkey's word");
}

/// The settings a fresh app data folder gives.
fn default_settings() -> Value {
    let hotkey = json!({
        "enabled": true,
        "shortcut": { "ctrl": true, "alt": false, "shift": false, "win": false, "key": "KeyC" },
        "pressTwice": true,
    });
    let hover = json!({ "enabled": false, "chord": "ctrlAlt", "ocr": true });
    json!({
        "interface": { "trayIcon": true, "startToTray": false, "closeToTray": true },
        "hotkey": hotkey,
        "hotkeyStatus": status("active"),
        // For "Reset to default".
        "defaultHotkey": hotkey,
        "hoverLookup": hover,
        "hoverStatus": status("off"),
        "defaultHoverLookup": hover,
    })
}

/// The hotkey status reported on this platform for one that is `state` on
/// Windows (the only platform with a hotkey yet).
fn status(state: &str) -> Value {
    if cfg!(windows) { json!({ "state": state }) } else { json!({ "state": "unsupported" }) }
}

/// The default hotkey with `change` applied.
fn hotkey_with(change: impl FnOnce(&mut Value)) -> Value {
    let mut hotkey = default_settings()["hotkey"].clone();
    change(&mut hotkey);
    hotkey
}

/// Ctrl+Alt+D, pressed once.
fn ctrl_alt_d() -> Value {
    hotkey_with(|h| {
        h["shortcut"] = json!({ "ctrl": true, "alt": true, "shift": false, "win": false, "key": "KeyD" });
        h["pressTwice"] = json!(false);
    })
}

#[test]
fn the_settings_report_whether_the_hotkey_is_caught() {
    let app = TestApp::new();
    assert_eq!(app.invoke("settings", json!({})).unwrap()["hotkeyStatus"], status("active"));

    let off = hotkey_with(|h| h["enabled"] = json!(false));
    let updated = app.invoke("update_settings", json!({ "hotkey": off })).unwrap();
    assert_eq!(updated["hotkeyStatus"], status("off"));
    assert_eq!(app.invoke("settings", json!({})).unwrap()["hotkeyStatus"], status("off"));
}

#[test]
fn a_hotkey_that_cant_be_caught_is_saved_and_reported_with_the_reason() {
    let app = TestApp::with_hotkey(|_| {
        Err(HotkeyError::Failed("Another app already uses this shortcut.".into()))
    });
    let updated = app.invoke("update_settings", json!({ "hotkey": ctrl_alt_d() })).unwrap();
    assert_eq!(updated["hotkey"], ctrl_alt_d());
    let failed = if cfg!(windows) {
        json!({ "state": "failed", "reason": "Another app already uses this shortcut." })
    } else {
        json!({ "state": "unsupported" })
    };
    assert_eq!(updated["hotkeyStatus"], failed);

    let app = app.restart();
    assert_eq!(app.invoke("settings", json!({})).unwrap()["hotkey"], ctrl_alt_d());
}

#[test]
fn a_changed_hotkey_is_caught_at_once_and_the_old_one_let_go() {
    /// Logs being let go, as dropping a real watcher stops catching.
    struct Caught(String, Arc<Mutex<Vec<String>>>);
    impl Drop for Caught {
        fn drop(&mut self) {
            self.1.lock().unwrap().push(format!("let go {}", self.0));
        }
    }
    let log = Arc::new(Mutex::new(Vec::new()));
    let catches = log.clone();
    let app = TestApp::with_hotkey(move |hotkey| {
        let twice = if hotkey.press_twice { " twice" } else { "" };
        let name = format!("{}{twice}", hotkey.shortcut.key);
        catches.lock().unwrap().push(format!("catch {name}"));
        Ok(Watcher::new(Caught(name, catches.clone())))
    });
    let taken = || std::mem::take(&mut *log.lock().unwrap());
    let expected = |events: &[&str]| -> Vec<String> {
        // Nothing is caught where hotkeys aren't supported.
        if cfg!(windows) { events.iter().map(|e| e.to_string()).collect() } else { Vec::new() }
    };
    assert_eq!(taken(), expected(&["catch KeyC twice"]));

    app.invoke("update_settings", json!({ "hotkey": ctrl_alt_d() })).unwrap();
    assert_eq!(taken(), expected(&["let go KeyC twice", "catch KeyD"]));

    app.invoke("update_settings", json!({ "interface": default_settings()["interface"] })).unwrap();
    assert_eq!(taken(), expected(&[]), "an Interface change leaves the hotkey alone");

    let off = hotkey_with(|h| h["enabled"] = json!(false));
    app.invoke("update_settings", json!({ "hotkey": off })).unwrap();
    assert_eq!(taken(), expected(&["let go KeyD"]));
}

#[test]
fn the_settings_answer_while_a_hotkey_is_being_caught() {
    // Registering a global shortcut waits for the main thread, which may
    // itself be reading the hotkey's status: catching must not lock it.
    let (started, catching) = mpsc::channel();
    let (finish, finished) = mpsc::channel::<()>();
    let finished = Mutex::new(finished);
    let app = TestApp::with_hotkey(move |hotkey| {
        if hotkey.shortcut.key == "KeyD" {
            let _ = started.send(());
            let _ = finished.lock().unwrap().recv_timeout(Duration::from_secs(10));
        }
        Ok(Watcher::new(()))
    });
    let webview = app.webview.clone();
    let update = std::thread::spawn(move || {
        invoke_in(&webview, "update_settings", json!({ "hotkey": ctrl_alt_d() })).unwrap();
    });
    let mut update = Some(update);
    if cfg!(windows) {
        catching.recv_timeout(Duration::from_secs(10)).expect("catching starts");
    } else if let Some(update) = update.take() {
        // Nothing is caught here, so nothing blocks: let the update land first.
        update.join().unwrap();
    }

    let (send, answered) = mpsc::channel();
    let webview = app.webview.clone();
    std::thread::spawn(move || {
        let _ = send.send(invoke_in(&webview, "settings", json!({})).unwrap());
    });
    let settings = answered.recv_timeout(Duration::from_secs(5)).expect("settings answer at once");
    let _ = finish.send(());
    if let Some(update) = update {
        update.join().unwrap();
    }
    assert_eq!(settings["hotkey"], ctrl_alt_d(), "the new hotkey is already saved");
}

#[test]
fn a_fresh_app_data_folder_gives_the_default_settings() {
    let app = TestApp::new();
    assert_eq!(app.invoke("settings", json!({})).unwrap(), default_settings());
}

#[test]
fn updated_settings_are_read_back_after_a_restart() {
    let app = TestApp::new();
    let interface = json!({ "trayIcon": false, "startToTray": false, "closeToTray": false });
    let hotkey = json!({
        "enabled": false,
        "shortcut": { "ctrl": true, "alt": true, "shift": false, "win": false, "key": "KeyD" },
        "pressTwice": false,
    });
    let updated = app.invoke("update_settings", json!({ "interface": interface })).unwrap();
    assert_eq!(updated["interface"], interface);
    assert_eq!(updated["hotkey"], default_settings()["hotkey"]);
    let updated = app.invoke("update_settings", json!({ "hotkey": hotkey })).unwrap();
    let expected = json!({
        "interface": interface,
        "hotkey": hotkey,
        "hotkeyStatus": status("off"),
        "defaultHotkey": default_settings()["hotkey"],
        "hoverLookup": default_settings()["hoverLookup"],
        "hoverStatus": status("off"),
        "defaultHoverLookup": default_settings()["hoverLookup"],
    });
    assert_eq!(updated, expected);

    let app = app.restart();
    assert_eq!(app.invoke("settings", json!({})).unwrap(), expected);
}

#[test]
fn a_malformed_settings_file_gives_the_defaults_and_is_replaced_on_save() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.json"), "{ not json").unwrap();
    let app = TestApp::in_dir(dir);
    assert_eq!(app.invoke("settings", json!({})).unwrap(), default_settings());

    let interface = json!({ "trayIcon": true, "startToTray": true, "closeToTray": true });
    app.invoke("update_settings", json!({ "interface": interface })).unwrap();
    let app = app.restart();
    assert_eq!(app.invoke("settings", json!({})).unwrap()["interface"], interface);
}

#[test]
fn an_incoherent_settings_file_is_made_coherent() {
    let dir = tempfile::tempdir().unwrap();
    let file = json!({
        "interface": { "trayIcon": false, "closeToTray": true },
        "hotkey": {
            "shortcut": { "ctrl": false, "alt": false, "shift": true, "win": false, "key": "KeyX" },
            // Ctrl+C once, once the shortcut falls back to the default.
            "pressTwice": false,
        },
    });
    std::fs::write(dir.path().join("settings.json"), file.to_string()).unwrap();
    let app = TestApp::in_dir(dir);
    let settings = app.invoke("settings", json!({})).unwrap();
    assert_eq!(
        settings["interface"],
        json!({ "trayIcon": false, "startToTray": false, "closeToTray": false })
    );
    assert_eq!(settings["hotkey"], default_settings()["hotkey"]);
}

#[test]
fn only_the_main_window_may_read_and_change_settings() {
    let app = TestApp::with_app_capabilities();
    app.invoke("settings", json!({})).expect("the main window may read the settings");
    let interface = default_settings()["interface"].clone();
    app.invoke("update_settings", json!({ "interface": interface }))
        .expect("the main window may change the settings");

    app.invoke("pop_out", json!({ "headword": "hello" })).unwrap();
    let lookup = lookup_window(&app).expect("the lookup window opens");
    for (cmd, args) in [("settings", json!({})), ("update_settings", json!({ "interface": interface }))] {
        let denied = invoke_in(&lookup, cmd, args).expect_err(cmd);
        assert!(denied.to_string().contains("not allowed"), "{cmd}: {denied}");
    }
}

#[test]
fn incoherent_settings_are_rejected_with_a_message() {
    let app = TestApp::new();
    for interface in [
        json!({ "trayIcon": false, "startToTray": true, "closeToTray": false }),
        json!({ "trayIcon": false, "startToTray": false, "closeToTray": true }),
    ] {
        let error = app.invoke("update_settings", json!({ "interface": interface })).unwrap_err();
        assert_eq!(error, "Start to system tray and Close to system tray need the system tray icon.");
    }

    let no_modifier = json!({
        "enabled": true,
        "shortcut": { "ctrl": false, "alt": false, "shift": true, "win": false, "key": "KeyC" },
        "pressTwice": true,
    });
    let error = app.invoke("update_settings", json!({ "hotkey": no_modifier })).unwrap_err();
    assert_eq!(error, "A shortcut needs Ctrl, Alt or Win.");

    // Nothing was changed by the rejected updates.
    assert_eq!(app.invoke("settings", json!({})).unwrap(), default_settings());
}

#[test]
fn a_shortcut_on_a_key_a_hotkey_cant_use_is_rejected() {
    let app = TestApp::new();
    for key in ["ControlLeft", "Fn", "KeyCC", ""] {
        let hotkey = json!({
            "enabled": true,
            "shortcut": { "ctrl": true, "alt": false, "shift": false, "win": false, "key": key },
            "pressTwice": true,
        });
        let error = app.invoke("update_settings", json!({ "hotkey": hotkey })).unwrap_err();
        assert_eq!(error, "A shortcut can't use that key.", "{key}");
    }
    assert_eq!(app.invoke("settings", json!({})).unwrap(), default_settings());
}

#[test]
fn ctrl_c_pressed_once_is_rejected_since_it_would_take_copy_away() {
    let app = TestApp::new();
    let once = hotkey_with(|h| h["pressTwice"] = json!(false));
    let error = app.invoke("update_settings", json!({ "hotkey": once })).unwrap_err();
    assert_eq!(error, "Ctrl+C can't be pressed once: that would stop copying everywhere. Turn on Press twice.");
    assert_eq!(app.invoke("settings", json!({})).unwrap(), default_settings());

    // With another modifier, it is an ordinary chord.
    let ctrl_alt_c = hotkey_with(|h| {
        h["pressTwice"] = json!(false);
        h["shortcut"]["alt"] = json!(true);
    });
    app.invoke("update_settings", json!({ "hotkey": ctrl_alt_c })).unwrap();
}

#[test]
fn hover_lookup_is_saved_caught_and_reported() {
    let app = TestApp::new();
    let hover = json!({ "enabled": true, "chord": "ctrlShift", "ocr": true });
    let updated = app.invoke("update_settings", json!({ "hoverLookup": hover })).unwrap();
    assert_eq!(updated["hoverLookup"], hover);
    assert_eq!(updated["hoverStatus"], status("active"));
    assert_eq!(updated["hotkey"], default_settings()["hotkey"], "the hotkey is left as it was");

    let app = app.restart();
    let settings = app.invoke("settings", json!({})).unwrap();
    assert_eq!(settings["hoverLookup"], hover);
    assert_eq!(settings["hoverStatus"], status("active"), "caught again at start");
}

#[test]
fn ocr_is_on_by_default_and_turned_off_and_on_without_catching_the_chord_anew() {
    let catch_count = Arc::new(Mutex::new(0));
    let catches = catch_count.clone();
    let app = TestApp::with_hover(move |_| {
        *catches.lock().unwrap() += 1;
        Ok(Watcher::new(()))
    });
    assert_eq!(app.invoke("settings", json!({})).unwrap()["hoverLookup"]["ocr"], true);
    let on = json!({ "enabled": true, "chord": "ctrlShift", "ocr": true });
    app.invoke("update_settings", json!({ "hoverLookup": on })).unwrap();
    let caught = *catch_count.lock().unwrap();

    let no_ocr = json!({ "enabled": true, "chord": "ctrlShift", "ocr": false });
    let updated = app.invoke("update_settings", json!({ "hoverLookup": no_ocr })).unwrap();
    assert_eq!(updated["hoverLookup"], no_ocr);
    assert_eq!(updated["hoverStatus"], status("active"));
    assert_eq!(*catch_count.lock().unwrap(), caught, "the worker keeps running: OCR is read as it goes");

    let app = app.restart();
    assert_eq!(app.invoke("settings", json!({})).unwrap()["hoverLookup"], no_ocr);
    app.invoke("update_settings", json!({ "hoverLookup": on })).unwrap();
    let app = app.restart();
    assert_eq!(app.invoke("settings", json!({})).unwrap()["hoverLookup"], on);
}

#[test]
fn the_installed_ocr_languages_are_listed_by_name_for_the_main_window_only() {
    let app = TestApp::with_app_capabilities();
    let languages = app.invoke("ocr_languages", json!({})).unwrap();
    let names = languages.as_array().expect("a list");
    assert!(names.iter().all(|n| n.as_str().is_some_and(|n| !n.trim().is_empty())), "{languages}");
    if !cfg!(windows) {
        assert!(names.is_empty(), "no text recognition off Windows");
    }

    app.invoke("pop_out", json!({ "headword": "hello" })).unwrap();
    let lookup = lookup_window(&app).expect("the lookup window opens");
    let denied = invoke_in(&lookup, "ocr_languages", json!({})).expect_err("not for the lookup window");
    assert!(denied.to_string().contains("not allowed"), "{denied}");
}

#[test]
fn every_chord_can_be_chosen_and_others_are_rejected() {
    let app = TestApp::new();
    for chord in ["ctrlAlt", "ctrlShift", "altShift", "ctrlWin"] {
        let hover = json!({ "enabled": true, "chord": chord });
        let updated = app.invoke("update_settings", json!({ "hoverLookup": hover })).unwrap();
        assert_eq!(updated["hoverLookup"]["chord"], chord);
    }
    for chord in [json!("ctrlAltShift"), json!("CtrlAlt"), json!(1)] {
        let hover = json!({ "enabled": false, "chord": chord });
        app.invoke("update_settings", json!({ "hoverLookup": hover })).expect_err("unknown chord");
    }
    let settings = app.invoke("settings", json!({})).unwrap();
    assert_eq!(settings["hoverLookup"], json!({ "enabled": true, "chord": "ctrlWin", "ocr": true }));
}

#[test]
fn a_hover_chord_that_cant_be_caught_is_saved_and_reported_with_the_reason() {
    let app = TestApp::with_hover(|_| Err(HotkeyError::Failed("UI Automation is unavailable.".into())));
    let hover = json!({ "enabled": true, "chord": "ctrlAlt", "ocr": true });
    let updated = app.invoke("update_settings", json!({ "hoverLookup": hover })).unwrap();
    assert_eq!(updated["hoverLookup"], hover);
    let failed = if cfg!(windows) {
        json!({ "state": "failed", "reason": "UI Automation is unavailable." })
    } else {
        json!({ "state": "unsupported" })
    };
    assert_eq!(updated["hoverStatus"], failed);
    assert_eq!(app.invoke("settings", json!({})).unwrap()["hoverStatus"], failed);
    assert_eq!(updated["hotkeyStatus"], status("active"), "the hotkey is still caught");
}

#[test]
fn the_hover_chord_is_caught_anew_only_when_its_settings_change() {
    /// Logs being let go, as dropping a real watcher stops catching.
    struct Caught(String, Arc<Mutex<Vec<String>>>);
    impl Drop for Caught {
        fn drop(&mut self) {
            self.1.lock().unwrap().push(format!("let go {}", self.0));
        }
    }
    let log = Arc::new(Mutex::new(Vec::new()));
    let catches = log.clone();
    let app = TestApp::with_hover(move |hover| {
        let name = format!("{:?}", hover.chord);
        catches.lock().unwrap().push(format!("catch {name}"));
        Ok(Watcher::new(Caught(name, catches.clone())))
    });
    let taken = || std::mem::take(&mut *log.lock().unwrap());
    let expected = |events: &[&str]| -> Vec<String> {
        if cfg!(windows) { events.iter().map(|e| e.to_string()).collect() } else { Vec::new() }
    };
    assert_eq!(taken(), expected(&[]), "off by default");

    let on = |chord: &str| json!({ "hoverLookup": { "enabled": true, "chord": chord } });
    app.invoke("update_settings", on("ctrlAlt")).unwrap();
    assert_eq!(taken(), expected(&["catch CtrlAlt"]));
    app.invoke("update_settings", on("altShift")).unwrap();
    assert_eq!(taken(), expected(&["let go CtrlAlt", "catch AltShift"]));

    app.invoke("update_settings", json!({ "hotkey": ctrl_alt_d() })).unwrap();
    assert_eq!(taken(), expected(&[]), "a hotkey change leaves the chord alone");

    let off = json!({ "hoverLookup": { "enabled": false, "chord": "altShift" } });
    app.invoke("update_settings", off).unwrap();
    assert_eq!(taken(), expected(&["let go AltShift"]));
}

/// Logs catching and letting go of a trigger, as a stand-in for the system.
struct CatchLog(Arc<Mutex<Vec<String>>>);

impl CatchLog {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Vec::new())))
    }

    /// A stand-in catch that logs `catch <name>`, and `let go <name>` when
    /// let go, as dropping a real watcher stops catching.
    fn catcher<S>(
        &self,
        name: impl Fn(&S) -> String + Send + Sync + 'static,
    ) -> impl Fn(&S) -> Result<Watcher, HotkeyError> + Send + Sync + 'static {
        struct Caught(String, Arc<Mutex<Vec<String>>>);
        impl Drop for Caught {
            fn drop(&mut self) {
                self.1.lock().unwrap().push(format!("let go {}", self.0));
            }
        }
        let log = self.0.clone();
        move |settings| {
            let name = name(settings);
            log.lock().unwrap().push(format!("catch {name}"));
            Ok(Watcher::new(Caught(name, log.clone())))
        }
    }

    /// The events since the last call.
    fn taken(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

/// `events` where triggers are caught (Windows), none elsewhere.
fn caught(events: &[&str]) -> Vec<String> {
    if cfg!(windows) { events.iter().map(|e| e.to_string()).collect() } else { Vec::new() }
}

#[test]
fn the_tray_checkbox_turns_hover_lookup_on_and_off() {
    let log = CatchLog::new();
    let app = TestApp::with_hover(log.catcher(|h: &HoverLookupSettings| format!("{:?}", h.chord)));
    app.ticks();
    app.settings_changes();

    app.choose_in_tray(Checkbox::HoverLookup).unwrap();
    let settings = app.invoke("settings", json!({})).unwrap();
    assert_eq!(settings["hoverLookup"]["enabled"], true, "saved");
    assert_eq!(settings["hoverStatus"], status("active"));
    assert_eq!(log.taken(), caught(&["catch CtrlAlt"]));
    assert_eq!(app.ticks(), [(Checkbox::HoverLookup, true)]);
    assert_eq!(app.settings_changes(), 1, "the Settings pages are told");

    app.choose_in_tray(Checkbox::HoverLookup).unwrap();
    assert_eq!(app.invoke("settings", json!({})).unwrap()["hoverLookup"]["enabled"], false);
    assert_eq!(log.taken(), caught(&["let go CtrlAlt"]));
    assert_eq!(app.ticks(), [(Checkbox::HoverLookup, false)]);
    assert_eq!(app.settings_changes(), 1);

    let app = app.restart();
    assert_eq!(app.invoke("settings", json!({})).unwrap()["hoverLookup"]["enabled"], false);
}

#[test]
fn the_tray_checkbox_turns_the_clipboard_hotkey_off_and_on() {
    let log = CatchLog::new();
    let app = TestApp::with_hotkey(log.catcher(|h: &HotkeySettings| h.shortcut.key.clone()));
    assert_eq!(log.taken(), caught(&["catch KeyC"]));
    app.ticks();
    app.settings_changes();

    app.choose_in_tray(Checkbox::ClipboardLookup).unwrap();
    let settings = app.invoke("settings", json!({})).unwrap();
    assert_eq!(settings["hotkey"]["enabled"], false, "saved");
    assert_eq!(settings["hotkeyStatus"], status("off"));
    assert_eq!(log.taken(), caught(&["let go KeyC"]));
    assert_eq!(app.ticks(), [(Checkbox::ClipboardLookup, false)]);
    assert_eq!(app.settings_changes(), 1, "the Settings pages are told");

    app.choose_in_tray(Checkbox::ClipboardLookup).unwrap();
    assert_eq!(app.invoke("settings", json!({})).unwrap()["hotkeyStatus"], status("active"));
    assert_eq!(log.taken(), caught(&["catch KeyC"]));
    assert_eq!(app.ticks(), [(Checkbox::ClipboardLookup, true)]);
    assert_eq!(app.settings_changes(), 1);
}

#[test]
fn a_change_in_settings_ticks_the_tray_checkboxes_and_tells_the_windows() {
    let app = TestApp::new();
    app.ticks();
    app.settings_changes();

    let hover = json!({ "enabled": true, "chord": "ctrlAlt", "ocr": true });
    app.invoke("update_settings", json!({ "hoverLookup": hover })).unwrap();
    assert_eq!(app.ticks(), [(Checkbox::HoverLookup, true)]);
    assert_eq!(app.settings_changes(), 1);

    let off = hotkey_with(|h| h["enabled"] = json!(false));
    app.invoke("update_settings", json!({ "hotkey": off })).unwrap();
    assert_eq!(app.ticks(), [(Checkbox::ClipboardLookup, false)]);
    assert_eq!(app.settings_changes(), 1);

    app.invoke("update_settings", json!({ "interface": default_settings()["interface"] })).unwrap();
    assert_eq!(app.ticks(), [], "an Interface change leaves the checkboxes alone");
}

#[test]
fn a_rejected_change_in_settings_leaves_everything_as_it_was() {
    let log = CatchLog::new();
    let app = TestApp::with_hotkey(log.catcher(|h: &HotkeySettings| h.shortcut.key.clone()));
    log.taken();
    app.ticks();
    app.settings_changes();

    let mut hotkey = ctrl_alt_d();
    hotkey["shortcut"]["key"] = json!("Fn");
    let hover = json!({ "enabled": true, "chord": "ctrlAlt", "ocr": true });
    app.invoke("update_settings", json!({ "hotkey": hotkey, "hoverLookup": hover })).unwrap_err();

    assert_eq!(app.invoke("settings", json!({})).unwrap(), default_settings());
    assert_eq!(log.taken(), caught(&[]), "the hotkey is still caught, untouched");
    let ticks = app.ticks();
    assert!(
        ticks.iter().all(|t| matches!(t, (Checkbox::ClipboardLookup, true) | (Checkbox::HoverLookup, false))),
        "the checkboxes stay as saved: {ticks:?}"
    );
    assert_eq!(app.settings_changes(), 0);
}

#[test]
fn a_tray_change_that_cant_be_saved_puts_the_checkbox_back() {
    let log = CatchLog::new();
    let app = TestApp::with_hover(log.catcher(|h: &HoverLookupSettings| format!("{:?}", h.chord)));
    app.ticks();
    app.settings_changes();
    // The save writes this file first; a folder in its way makes it fail.
    std::fs::create_dir(app._dir.path().join("settings.json.tmp")).unwrap();

    app.choose_in_tray(Checkbox::HoverLookup).expect_err("cannot be saved");
    assert_eq!(app.invoke("settings", json!({})).unwrap(), default_settings());
    assert_eq!(log.taken(), caught(&[]), "the chord isn't caught");
    let ticks = app.ticks();
    assert!(ticks.contains(&(Checkbox::HoverLookup, false)), "the menu's own tick is undone: {ticks:?}");
    assert!(!ticks.contains(&(Checkbox::HoverLookup, true)), "{ticks:?}");
    assert!(!ticks.contains(&(Checkbox::ClipboardLookup, false)), "{ticks:?}");
    assert_eq!(app.settings_changes(), 0);
}

#[test]
fn a_hand_edited_hover_chord_and_ocr_fall_back_to_their_defaults_alone() {
    let dir = tempfile::tempdir().unwrap();
    let file = json!({
        "hotkey": { "pressTwice": false, "shortcut": { "ctrl": true, "alt": true, "key": "KeyD" } },
        "hoverLookup": { "enabled": true, "chord": "ctrlAltShift", "ocr": "yes" },
        "hoverPopup": { "size": { "width": 700, "height": 500 } },
    });
    std::fs::write(dir.path().join("settings.json"), file.to_string()).unwrap();
    let app = TestApp::in_dir(dir);
    let settings = app.invoke("settings", json!({})).unwrap();
    assert_eq!(settings["hoverLookup"], json!({ "enabled": true, "chord": "ctrlAlt", "ocr": true }));
    assert_eq!(settings["hotkey"], ctrl_alt_d(), "the rest of the file is kept");
}

/// The lookup window, if it has been opened.
fn lookup_window(app: &TestApp) -> Option<WebviewWindow<MockRuntime>> {
    app.app.get_webview_window(ultra_dict_lib::lookup::LABEL)
}

/// Looks up `text` as if it had been copied and the hotkey pressed;
/// returns the word the lookup window was given.
fn look_up_clipboard(app: &TestApp, text: &str) -> Option<String> {
    ultra_dict_lib::lookup::look_up_text(app.app.handle(), text).unwrap()
}

#[test]
fn clipboard_text_is_trimmed_of_punctuation_and_spaces() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    for (text, word) in [
        ("bank", "bank"),
        ("  bank\t", "bank"),
        ("\"bank,\"", "bank"),
        ("«Bank»!", "bank"),
        ("(hello)...", "hello"),
        ("\u{201C}hello\u{201D}", "hello"),
        ("¿hello?", "hello"),
        ("\u{a0}take \t  off\u{a0}", "take off"),
        ("rock 'n' roll", "rock 'n' roll"),
    ] {
        assert_eq!(look_up_clipboard(&app, text).as_deref(), Some(word), "{text:?}");
    }
}

#[test]
fn unusable_clipboard_text_is_ignored() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    let long = "word ".repeat(17); // 84 characters once trimmed
    for text in ["", "   ", "\"...\"", "!?", "hello\nworld", "hello\r\nworld", long.as_str()] {
        assert_eq!(look_up_clipboard(&app, text), None, "{text:?}");
    }
    let eighty = "a".repeat(80);
    assert_eq!(look_up_clipboard(&app, &eighty), Some(eighty.clone()), "80 characters are fine");
    assert_eq!(look_up_clipboard(&app, &"a".repeat(81)), None, "81 aren't");
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!([]));
}

#[test]
fn ignored_clipboard_text_opens_no_window() {
    let app = TestApp::new();
    assert_eq!(look_up_clipboard(&app, "a\nb"), None);
    assert!(lookup_window(&app).is_none());
}

#[test]
fn a_clipboard_lookup_opens_the_first_result_and_records_it() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    assert_eq!(look_up_clipboard(&app, "BANK").as_deref(), Some("bank"));
    assert_eq!(look_up_clipboard(&app, "pol").as_deref(), Some("Polish"));
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!(["Polish", "bank"]));
}

#[test]
fn a_clipboard_lookup_that_finds_nothing_shows_the_text_unrecorded() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    assert_eq!(look_up_clipboard(&app, "helo,").as_deref(), Some("helo"));
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!([]));
    let window = lookup_window(&app).expect("the lookup window opens");
    let waiting = invoke_in(&window, "lookup_ready", json!({})).unwrap();
    assert_eq!(waiting, json!({ "seq": 1, "word": "helo" }));
}

#[test]
fn the_lookup_window_is_opened_once_and_then_given_each_word() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    look_up_clipboard(&app, "a b&c");
    let window = lookup_window(&app).expect("the lookup window opens");
    assert!(window.url().unwrap().as_str().ends_with("/index.html?lookup"), "{}", window.url().unwrap());
    let words = listen_to(&app, &window, ultra_dict_lib::lookup::LOOKUP_EVENT);

    look_up_clipboard(&app, "hello");
    look_up_clipboard(&app, "\"went\"");
    let lookups: Vec<_> = app
        .app
        .webview_windows()
        .into_keys()
        .filter(|label| label != "main")
        .collect();
    assert_eq!(lookups, ["lookup"], "one lookup window, reused");
    let waiting = invoke_in(&window, "lookup_ready", json!({})).unwrap();
    assert_eq!(waiting, json!({ "seq": 3, "word": "went" }), "the latest sent while the page loaded");

    look_up_clipboard(&app, "bank");
    assert_eq!(app.received(&words), [json!({ "seq": 4, "word": "bank" })], "sent once it is ready");
}

#[test]
fn words_sent_while_the_lookup_window_loads_wait_until_it_is_ready() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    look_up_clipboard(&app, "hello");
    let window = lookup_window(&app).expect("the lookup window opens");
    let words = listen_to(&app, &window, ultra_dict_lib::lookup::LOOKUP_EVENT);

    // Still loading: its listener isn't up yet.
    look_up_clipboard(&app, "went");
    look_up_clipboard(&app, "bank");
    assert_eq!(app.received(&words), [] as [Value; 0], "nothing sent before the page is ready");
    let waiting = invoke_in(&window, "lookup_ready", json!({})).unwrap();
    assert_eq!(waiting, json!({ "seq": 3, "word": "bank" }), "the page takes the latest once it listens");
    assert_eq!(ultra_dict_lib::lookup::shown(app.app.handle()), None, "shown once presented");
    invoke_in(&window, "lookup_present", json!({ "seq": 3 })).unwrap();
    assert_eq!(ultra_dict_lib::lookup::shown(app.app.handle()), Some(3));

    look_up_clipboard(&app, "Polish");
    assert_eq!(app.next_event(&words), json!({ "seq": 4, "word": "Polish" }));
    assert_eq!(app.received(&words), [] as [Value; 0]);
    let waiting = invoke_in(&window, "lookup_ready", json!({})).unwrap();
    assert_eq!(waiting, Value::Null, "each word is given once");
}

#[test]
fn closing_the_lookup_window_asks_its_page_to_hide_it() {
    // The page blanks itself before it hides the window, so the next word
    // doesn't open on the last one's article.
    let app = TestApp::new();
    look_up_clipboard(&app, "hello");
    let window = lookup_window(&app).expect("the lookup window opens");
    let hides = listen_to(&app, &window, ultra_dict_lib::lookup::HIDE_EVENT);
    invoke_in(&window, "lookup_ready", json!({})).unwrap();
    invoke_in(&window, "lookup_present", json!({ "seq": 1 })).unwrap();

    ultra_dict_lib::lookup::dismiss(app.app.handle()); // as × does
    let hide = app.next_event(&hides);
    assert_eq!(hide, json!(1), "the word shown");
    invoke_in(&window, "lookup_hide", json!({ "seq": 1 })).unwrap();
    assert_eq!(ultra_dict_lib::lookup::shown(app.app.handle()), None);
    assert!(lookup_window(&app).is_some(), "the window is kept for the next word");
}

#[test]
fn an_outdated_present_or_hide_of_the_lookup_window_is_ignored() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    let shown = || ultra_dict_lib::lookup::shown(app.app.handle());
    look_up_clipboard(&app, "hello");
    let window = lookup_window(&app).expect("the lookup window opens");
    invoke_in(&window, "lookup_ready", json!({})).unwrap();
    look_up_clipboard(&app, "bank");
    invoke_in(&window, "lookup_present", json!({ "seq": 1 })).unwrap();
    assert_eq!(shown(), None, "a newer word is on its way");
    invoke_in(&window, "lookup_present", json!({ "seq": 2 })).unwrap();
    assert_eq!(shown(), Some(2));
    invoke_in(&window, "lookup_hide", json!({ "seq": 1 })).unwrap();
    assert_eq!(shown(), Some(2), "hiding an older word");
    invoke_in(&window, "lookup_hide", json!({ "seq": 2 })).unwrap();
    assert_eq!(shown(), None, "Esc hides it");
}

#[test]
fn the_lookup_window_opens_its_word_in_the_main_window() {
    let app = TestApp::with_app_capabilities();
    app.add("basic/basic.mdx");
    let opened = listen_to(&app, &app.webview, ultra_dict_lib::lookup::OPEN_IN_MAIN_EVENT);
    // Hidden, as in the tray.
    app.webview.hide().unwrap();
    look_up_clipboard(&app, "hello");
    let lookup = lookup_window(&app).expect("the lookup window opens");

    // The clipboard lookup recorded "hello": start from an empty history.
    app.invoke("clear_history", json!({})).unwrap();
    invoke_in(&lookup, "open_in_main_window", json!({ "headword": "hello" })).unwrap();
    // A word without an article opens unrecorded, as the lookup left it.
    invoke_in(&lookup, "open_in_main_window", json!({ "headword": "zzzz" })).unwrap();
    assert_eq!(app.received(&opened), [json!({ "headword": "hello" }), json!({ "headword": "zzzz" })]);
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!(["hello"]), "only the word with an article");
}

#[test]
fn a_suggestion_chosen_in_the_lookup_window_is_recorded() {
    let app = TestApp::with_app_capabilities();
    app.add("basic/basic.mdx");
    look_up_clipboard(&app, "helo");
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!([]), "the miss isn't recorded");
    let lookup = lookup_window(&app).expect("the lookup window opens");

    invoke_in(&lookup, "choose_suggestion", json!({ "query": "helo", "headword": "hello" })).unwrap();
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!(["hello"]));
}

#[test]
fn a_word_that_isnt_among_the_querys_suggestions_is_not_recorded() {
    let app = TestApp::with_app_capabilities();
    app.add("basic/basic.mdx");
    look_up_clipboard(&app, "helo");
    let lookup = lookup_window(&app).expect("the lookup window opens");

    // "bank" is a headword, but not a "did you mean" for "helo".
    let refused = invoke_in(&lookup, "choose_suggestion", json!({ "query": "helo", "headword": "bank" }));
    assert!(refused.is_err(), "{refused:?}");
    // A query that finds something has no suggestions at all.
    let refused = invoke_in(&lookup, "choose_suggestion", json!({ "query": "hello", "headword": "hello" }));
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!([]));
}

#[test]
fn the_lookup_window_may_only_read_articles_and_choose_suggestions() {
    let app = TestApp::with_app_capabilities();
    let id = app.add("basic/basic.mdx")["id"].clone();
    look_up_clipboard(&app, "hello");
    let lookup = lookup_window(&app).expect("the lookup window opens");

    let article = invoke_in(&lookup, "article", json!({ "headword": "hello" })).unwrap();
    assert_eq!(article["sections"].as_array().unwrap().len(), 1);
    let page = invoke_in(&lookup, "search", json!({ "query": "helo", "offset": 0, "limit": 1 })).unwrap();
    assert_eq!(page["suggestions"], json!(["hello"]));
    invoke_in(&lookup, "choose_suggestion", json!({ "query": "helo", "headword": "hello" })).unwrap();
    invoke_in(&lookup, "set_allow_scripts", json!({ "dictionaryId": id, "allow": true })).unwrap();
    invoke_in(&lookup, "lookup_ready", json!({})).unwrap();
    invoke_in(&lookup, "lookup_present", json!({ "seq": 1 })).unwrap();
    invoke_in(&lookup, "lookup_hide", json!({ "seq": 1 })).expect("Esc hides it");

    for (cmd, args) in [
        ("plugin:window|hide", json!({ "label": "lookup" })),
        ("popup_present", json!({ "seq": 1 })),
        ("add_file", json!({ "path": fixture("basic/basic.mdx") })),
        ("remove_dictionary", json!({ "dictionaryId": id })),
        ("set_enabled", json!({ "dictionaryId": id, "enabled": false })),
        ("dictionary_details", json!({ "dictionaryId": id })),
        ("record_lookup", json!({ "headword": "bank" })),
        ("recent_lookups", json!({})),
        ("clear_history", json!({})),
        ("pop_out", json!({ "headword": "hello" })),
        ("plugin:window|close", json!({ "label": "lookup" })),
        ("exit", json!({})),
    ] {
        let denied = invoke_in(&lookup, cmd, args).expect_err(cmd);
        assert!(denied.to_string().contains("not allowed"), "{cmd}: {denied}");
    }
    assert_eq!(app.dictionary(&id)["status"], "ready", "the dictionary is still there");
}

/// The mock runtime can't show more: it ignores moving, sizing and
/// maximizing a window, reports every window at (0, 0), 0x0, never
/// maximized, with no monitors, and has no way to send a window event. So
/// the placement rule and the memory of the user's changes are covered by
/// `window`'s, `main_window`'s and `placement_memory`'s unit tests instead.
#[test]
fn the_main_windows_saved_placement_is_kept_across_restarts_and_closing() {
    let dir = tempfile::tempdir().unwrap();
    let main_window = json!({
        "size": { "width": 1200, "height": 800 },
        "position": { "x": -1800, "y": 100 },
        "maximized": true,
    });
    std::fs::write(dir.path().join("settings.json"), json!({ "mainWindow": main_window }).to_string()).unwrap();
    let app = TestApp::in_dir(dir);
    // Hidden to the tray and shown again, then quit, with nothing changed
    // by the user: what was saved stays.
    assert_eq!(close_main(app.app.handle()), MainClose::Hide { first_time: true });
    ultra_dict_lib::tray::show_main(app.app.handle());
    let app = app.restart();
    let saved = || -> Value {
        let text = std::fs::read_to_string(app._dir.path().join("settings.json")).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()["mainWindow"].clone()
    };
    assert_eq!(saved(), main_window);
    let interface = json!({ "trayIcon": true, "startToTray": true, "closeToTray": false });
    app.invoke("update_settings", json!({ "interface": interface })).unwrap();
    assert_eq!(close_main(app.app.handle()), MainClose::Quit);
    assert_eq!(saved(), main_window, "kept by every save");
}

#[test]
fn closing_the_main_window_hides_it_to_the_tray_with_a_notice_the_first_time_only() {
    let app = TestApp::new(); // the defaults: tray icon and close to tray on
    assert_eq!(close_main(app.app.handle()), MainClose::Hide { first_time: true });
    assert_eq!(close_main(app.app.handle()), MainClose::Hide { first_time: false });

    // The notice is never shown again, after a restart either.
    let app = app.restart();
    assert_eq!(close_main(app.app.handle()), MainClose::Hide { first_time: false });
}

#[test]
fn closing_the_main_window_quits_without_close_to_tray() {
    let app = TestApp::new();
    for interface in [
        json!({ "trayIcon": true, "startToTray": false, "closeToTray": false }),
        json!({ "trayIcon": false, "startToTray": false, "closeToTray": false }),
    ] {
        app.invoke("update_settings", json!({ "interface": interface })).unwrap();
        assert_eq!(close_main(app.app.handle()), MainClose::Quit, "{interface}");
    }
}

// --- hover lookup ------------------------------------------------------------

/// Looks up `word` as the hover worker would with the pointer on it;
/// returns the headword found and its dictionary's id.
fn hover(app: &TestApp, word: &str) -> Option<(String, Value)> {
    let rect = Rect { left: 100, top: 200, width: 60, height: 20 };
    let found = ultra_dict_lib::hover::look_up_word(app.app.handle(), word, rect).unwrap()?;
    Some((found.headword, json!(found.section.dictionary_id.to_raw())))
}

#[test]
fn a_hover_lookup_finds_the_folded_word_exactly() {
    let app = TestApp::new();
    let basic = app.add("basic/basic.mdx");
    assert_eq!(hover(&app, "BANK"), Some(("bank".into(), basic["id"].clone())));
    assert_eq!(hover(&app, "went"), Some(("went".into(), basic["id"].clone())));
    assert_eq!(hover(&app, "ban"), None, "not a prefix match");
}

#[test]
fn a_hover_lookup_takes_the_first_enabled_dictionary_in_list_order() {
    let app = TestApp::new();
    let basic = app.add("basic/basic.mdx");
    let dsl = app.add("dsl/basic.dsl");
    assert_eq!(hover(&app, "bank").unwrap().1, basic["id"]);
    app.invoke("move_dictionary", json!({ "dictionaryId": dsl["id"], "position": 0 })).unwrap();
    assert_eq!(hover(&app, "bank").unwrap().1, dsl["id"]);
    app.invoke("set_enabled", json!({ "dictionaryId": dsl["id"], "enabled": false })).unwrap();
    assert_eq!(hover(&app, "bank").unwrap().1, basic["id"]);
}

#[test]
fn a_hover_lookup_is_not_recorded_and_opens_no_lookup_window() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    assert!(hover(&app, "hello").is_some());
    assert_eq!(hover(&app, "nope"), None);
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!([]));
    assert!(lookup_window(&app).is_none());
}

// --- the hover popup ----------------------------------------------------------

/// The hover popup, if it has been opened.
fn popup_window(app: &TestApp) -> Option<WebviewWindow<MockRuntime>> {
    app.app.get_webview_window(popup::LABEL)
}

/// Looks up `word` as the hover worker would with it at `rect`; returns the
/// headword found.
fn hover_at(app: &TestApp, word: &str, rect: Rect) -> Option<String> {
    ultra_dict_lib::hover::look_up_word(app.app.handle(), word, rect).unwrap().map(|found| found.headword)
}

/// Collects the payloads of `event` sent to `window`. The listener is in
/// place once this returns (Tauri may queue adding it, see
/// [`TestApp::flush_events`]).
fn listen_to(app: &TestApp, window: &WebviewWindow<MockRuntime>, event: &str) -> Receiver<Value> {
    let (send, received) = mpsc::channel();
    window.listen(event, move |event| {
        let _ = send.send(serde_json::from_str::<Value>(event.payload()).unwrap());
    });
    app.flush_events();
    received
}

const WORD: Rect = Rect { left: 100, top: 200, width: 60, height: 20 };

#[test]
fn a_hover_lookup_opens_the_popup_once_and_sends_it_each_article() {
    let app = TestApp::new();
    let basic = app.add("basic/basic.mdx");
    assert_eq!(hover_at(&app, "hello", WORD).as_deref(), Some("hello"));
    let window = popup_window(&app).expect("the popup opens");
    assert!(window.url().unwrap().as_str().ends_with("/index.html?popup"), "{}", window.url().unwrap());
    let shown = listen_to(&app, &window, popup::SHOW_EVENT);

    // Only the latest word waits while the page loads.
    hover_at(&app, "BANK", WORD);
    let waiting = invoke_in(&window, "popup_ready", json!({})).unwrap();
    assert_eq!(waiting["seq"], 2);
    assert_eq!(waiting["fresh"], true);
    assert_eq!(waiting["article"]["headword"], "bank");
    assert_eq!(waiting["article"]["hasIcon"], false);
    assert_eq!(waiting["article"]["section"]["dictionaryId"], basic["id"]);
    assert!(!waiting["article"]["section"]["entries"].as_array().unwrap().is_empty());
    assert_eq!(app.received(&shown), [] as [Value; 0], "nothing sent before the page is ready");

    hover_at(&app, "went", WORD);
    let sent = app.next_event(&shown);
    assert_eq!(sent["seq"], 3);
    assert_eq!(sent["article"]["section"]["redirect"], "go");
    assert_eq!(app.received(&shown), [] as [Value; 0], "sent once");
    assert_eq!(hover_at(&app, "nope", WORD), None);
    assert_eq!(app.received(&shown), [] as [Value; 0], "nothing found: the popup stays as it is");
    let others: Vec<_> = app.app.webview_windows().into_keys().filter(|label| label != "main").collect();
    assert_eq!(others, ["popup"], "one popup, reused");
}

#[test]
fn the_chord_over_the_popups_own_text_replaces_its_article_in_place() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    hover_at(&app, "hello", WORD);
    let window = popup_window(&app).expect("the popup opens");
    invoke_in(&window, "popup_ready", json!({})).unwrap();
    let shown = listen_to(&app, &window, popup::SHOW_EVENT);
    // Not shown yet (the page shows it once it has rendered the word), so
    // a word anywhere opens afresh.
    hover_at(&app, "bank", Rect { left: 150, top: 300, width: 40, height: 20 });
    assert_eq!(app.next_event(&shown)["fresh"], true);
    invoke_in(&window, "popup_present", json!({ "seq": 2 })).unwrap();
    let popup = popup::shown(app.app.handle()).expect("shown");
    // Without monitors (the mock runtime has none), just below the word.
    assert_eq!(popup.popup, Rect { left: 150, top: 320, width: 420, height: 300 });

    hover_at(&app, "went", Rect { left: 200, top: 400, width: 40, height: 20 });
    assert_eq!(app.next_event(&shown)["fresh"], false, "inside the popup: a back step");
    invoke_in(&window, "popup_present", json!({ "seq": 3 })).unwrap();
    assert_eq!(popup::shown(app.app.handle()).unwrap().popup, popup.popup, "it stays put");

    hover_at(&app, "hello", WORD);
    assert_eq!(app.next_event(&shown)["fresh"], true, "outside it: a new popup");
    invoke_in(&window, "popup_present", json!({ "seq": 4 })).unwrap();
    assert_eq!(popup::shown(app.app.handle()).unwrap().popup, Rect { left: 100, top: 220, width: 420, height: 300 });
}

#[test]
fn an_outdated_present_or_hide_is_ignored() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    hover_at(&app, "hello", WORD);
    let window = popup_window(&app).expect("the popup opens");
    invoke_in(&window, "popup_ready", json!({})).unwrap();
    hover_at(&app, "bank", WORD);
    invoke_in(&window, "popup_present", json!({ "seq": 1 })).unwrap();
    assert!(popup::shown(app.app.handle()).is_none(), "a newer word is on its way");
    invoke_in(&window, "popup_present", json!({ "seq": 2 })).unwrap();
    invoke_in(&window, "popup_hide", json!({ "seq": 1 })).unwrap();
    assert_eq!(popup::shown(app.app.handle()).map(|s| s.seq), Some(2), "hiding an older word");
    invoke_in(&window, "popup_hide", json!({ "seq": 2 })).unwrap();
    assert!(popup::shown(app.app.handle()).is_none(), "× hides it");
}

#[test]
fn dismissing_the_popup_asks_its_page_to_blank_and_hide_it() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    hover_at(&app, "hello", WORD);
    let window = popup_window(&app).expect("the popup opens");
    invoke_in(&window, "popup_ready", json!({})).unwrap();
    invoke_in(&window, "popup_present", json!({ "seq": 1 })).unwrap();
    let hides = listen_to(&app, &window, popup::HIDE_EVENT);

    popup::dismiss(app.app.handle(), 7);
    assert!(popup::shown(app.app.handle()).is_some(), "not the word shown");
    popup::dismiss(app.app.handle(), 1);
    assert_eq!(app.next_event(&hides), json!(1));
    assert!(popup::shown(app.app.handle()).is_none(), "the worker stops watching at once");
    assert!(popup_window(&app).is_some(), "the window is kept for the next word");
}

#[test]
fn the_popup_looks_up_entry_links_as_the_hover_lookup_does() {
    let app = TestApp::new();
    app.add("basic/basic.mdx");
    let found = app.invoke("hover_article", json!({ "headword": "BANK" })).unwrap();
    assert_eq!(found["headword"], "bank");
    assert_eq!(app.invoke("hover_article", json!({ "headword": "ban" })).unwrap(), Value::Null);
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!([]), "not recorded");
}

#[test]
fn the_popup_refetches_a_step_from_the_dictionary_it_showed() {
    let app = TestApp::new();
    let basic = app.add("basic/basic.mdx");
    let dsl = app.add("dsl/basic.dsl");
    let from = |dictionary: &Value| {
        let found = app.invoke("hover_article", json!({ "headword": "bank", "dictionaryId": dictionary })).unwrap();
        found["section"]["dictionaryId"].clone()
    };
    // The second in list order, as the step showed it.
    assert_eq!(from(&dsl["id"]), dsl["id"]);
    // Gone from the lookup since: the hover lookup's own choice.
    app.invoke("set_enabled", json!({ "dictionaryId": dsl["id"], "enabled": false })).unwrap();
    assert_eq!(from(&dsl["id"]), basic["id"]);
    app.invoke("remove_dictionary", json!({ "dictionaryId": dsl["id"] })).unwrap();
    assert_eq!(from(&dsl["id"]), basic["id"]);
}

#[test]
fn the_popup_opens_its_word_in_the_main_window_recorded() {
    let app = TestApp::with_app_capabilities();
    app.add("basic/basic.mdx");
    let opened = listen_to(&app, &app.webview, ultra_dict_lib::lookup::OPEN_IN_MAIN_EVENT);
    hover_at(&app, "hello", WORD);
    let window = popup_window(&app).expect("the popup opens");
    invoke_in(&window, "open_in_main_window", json!({ "headword": "hello" })).unwrap();
    assert_eq!(app.received(&opened), [json!({ "headword": "hello" })]);
    assert_eq!(app.invoke("recent_lookups", json!({})).unwrap(), json!(["hello"]));
}

#[test]
fn the_popup_may_only_show_hover_articles() {
    let app = TestApp::with_app_capabilities();
    let id = app.add("basic/basic.mdx")["id"].clone();
    hover_at(&app, "hello", WORD);
    let window = popup_window(&app).expect("the popup opens");

    invoke_in(&window, "popup_ready", json!({})).unwrap();
    invoke_in(&window, "popup_present", json!({ "seq": 1 })).unwrap();
    invoke_in(&window, "hover_article", json!({ "headword": "bank" })).unwrap();
    invoke_in(&window, "popup_hide", json!({ "seq": 1 })).unwrap();

    for (cmd, args) in [
        ("article", json!({ "headword": "hello" })),
        ("search", json!({ "query": "hel", "offset": 0, "limit": 1 })),
        ("record_lookup", json!({ "headword": "bank" })),
        ("choose_suggestion", json!({ "query": "helo", "headword": "hello" })),
        ("set_allow_scripts", json!({ "dictionaryId": id, "allow": true })),
        ("lookup_ready", json!({})),
        ("lookup_present", json!({ "seq": 1 })),
        ("lookup_hide", json!({ "seq": 1 })),
        ("pop_out", json!({ "headword": "hello" })),
        ("settings", json!({})),
        ("add_file", json!({ "path": fixture("basic/basic.mdx") })),
        ("plugin:window|hide", json!({ "label": "popup" })),
        ("plugin:window|set_focus", json!({ "label": "popup" })),
        ("plugin:window|close", json!({ "label": "popup" })),
        ("exit", json!({})),
    ] {
        let denied = invoke_in(&window, cmd, args).expect_err(cmd);
        assert!(denied.to_string().contains("not allowed"), "{cmd}: {denied}");
    }
    assert_eq!(app.dictionary(&id)["allowScripts"], false);
}
