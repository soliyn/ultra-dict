/// Every command in `src/commands.rs` (as listed in `with_commands`).
/// Declaring them makes Tauri check app commands against the capabilities
/// too: each gets an `allow-<command>` permission, and a window may call
/// only the commands its capabilities grant.
const COMMANDS: &[&str] = &[
    "add_file",
    "add_folder",
    "rescan_folder",
    "reindex_dictionary",
    "cancel_indexing",
    "relocate_dictionary",
    "folders",
    "remove_folder",
    "search",
    "article",
    "record_lookup",
    "recent_lookups",
    "clear_history",
    "set_allow_scripts",
    "pop_out",
    "dictionaries",
    "dictionary_details",
    "set_enabled",
    "rename_dictionary",
    "move_dictionary",
    "remove_dictionary",
    "settings",
    "update_settings",
    "ocr_languages",
    "exit",
    "lookup_ready",
    "lookup_present",
    "lookup_hide",
    "choose_suggestion",
    "open_in_main_window",
    "popup_ready",
    "popup_present",
    "popup_hide",
    "hover_article",
];

fn main() {
    // tauri-build normally embeds the Windows application manifest (which
    // requests Common Controls v6) as a resource of the app binary only.
    // Test binaries that start Tauri's mock runtime need it too, or they
    // fail to load with STATUS_ENTRYPOINT_NOT_FOUND. So embed it through
    // the linker for every target instead (tauri-apps/tauri#13419).
    let mut attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS));
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        attributes = attributes
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
        let manifest = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
            .join("windows-app-manifest.xml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }
    tauri_build::try_build(attributes).expect("tauri-build failed");
}
