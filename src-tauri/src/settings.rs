//! The app's preferences, kept in `settings.json` in the app data folder
//! (docs/spec-v1.md, "Clipboard hotkey, lookup window and tray", and
//! docs/spec-v2.md, "Hover lookup", "Settings and tray").
//!
//! They are not in the library database, so `ULTRA_DICT_LIBRARY` doesn't
//! touch them. A missing or malformed file gives the defaults (a malformed
//! one is replaced on the next save), and saving writes a temporary file
//! that then replaces the real one, so a crash never leaves half a file.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::hotkey::{UNUSABLE_KEY, virtual_key};

/// Everything in `settings.json`. Each group defaults field by field, so a
/// file from an older version gains the new fields' defaults.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub interface: InterfaceSettings,
    pub hotkey: HotkeySettings,
    pub lookup_window: WindowPlacement,
    pub main_window: MainWindowPlacement,
    pub hover_lookup: HoverLookupSettings,
    pub hover_popup: HoverPopupSettings,
    /// Whether the one-time "still running in the system tray" notice was shown.
    pub tray_notice_shown: bool,
}

/// Settings > Interface, "System tray icon".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InterfaceSettings {
    /// "Enable system tray icon".
    pub tray_icon: bool,
    /// "Start to system tray": only while `tray_icon` is on.
    pub start_to_tray: bool,
    /// "Close to system tray": only while `tray_icon` is on.
    pub close_to_tray: bool,
}

impl Default for InterfaceSettings {
    fn default() -> Self {
        Self { tray_icon: true, start_to_tray: false, close_to_tray: true }
    }
}

impl InterfaceSettings {
    /// Whether the app starts with the main window hidden in the tray.
    pub fn starts_in_tray(&self) -> bool {
        self.tray_icon && self.start_to_tray
    }

    /// Whether × on the main window hides it in the tray instead of quitting.
    pub fn closes_to_tray(&self) -> bool {
        self.tray_icon && self.close_to_tray
    }
}

/// Settings > Hotkeys: the clipboard lookup hotkey.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HotkeySettings {
    /// "Look up clipboard text".
    pub enabled: bool,
    pub shortcut: Shortcut,
    /// "Press twice": the chord pressed twice quickly (Ctrl+C, Ctrl+C), or once.
    pub press_twice: bool,
}

impl Default for HotkeySettings {
    fn default() -> Self {
        Self { enabled: true, shortcut: Shortcut::default(), press_twice: true }
    }
}

/// A chord: modifiers and one key. Saved flat: `{ ctrl, alt, shift, win, key }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shortcut {
    #[serde(flatten)]
    pub modifiers: Modifiers,
    /// The key, as a W3C `KeyboardEvent.code` (`"KeyC"`, `"Digit1"`, `"F5"`)
    /// standing for its US-layout meaning (see [`crate::hotkey::virtual_key`]).
    pub key: String,
}

impl Default for Shortcut {
    /// Ctrl+C.
    fn default() -> Self {
        Self { modifiers: Modifiers { ctrl: true, ..Modifiers::default() }, key: "KeyC".into() }
    }
}

/// Which modifier keys a chord needs (exactly these, no others).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Windows key.
    pub win: bool,
}

/// Settings > Hotkeys, "Look up word under pointer".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HoverLookupSettings {
    /// Off by default: reading other apps' text isn't switched on silently.
    pub enabled: bool,
    pub chord: HoverChord,
    /// "Recognise text in apps that don't expose it (OCR)": the OCR
    /// fallback (docs/spec-v2.md, "OCR fallback"). Read by the hover worker
    /// as it goes, so it needs no apply.
    pub ocr: bool,
}

impl Default for HoverLookupSettings {
    fn default() -> Self {
        Self { enabled: false, chord: HoverChord::default(), ocr: true }
    }
}

impl HoverLookupSettings {
    /// Whether replacing `old` with these settings needs the chord caught
    /// anew: always, unless only `ocr` changed, which the worker reads as it
    /// goes.
    pub fn needs_apply(&self, old: &Self) -> bool {
        let only_ocr = self.ocr != old.ocr && Self { ocr: old.ocr, ..*self } == *old;
        !only_ocr
    }
}

/// The modifier chord held over a word to look it up. Alt means left Alt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HoverChord {
    #[default]
    CtrlAlt,
    CtrlShift,
    AltShift,
    CtrlWin,
}

impl HoverChord {
    /// The names `settings.json` gives the chords.
    const NAMES: [&str; 4] = ["ctrlAlt", "ctrlShift", "altShift", "ctrlWin"];

    /// Exactly the modifiers it needs.
    pub fn modifiers(self) -> Modifiers {
        let none = Modifiers::default();
        match self {
            Self::CtrlAlt => Modifiers { ctrl: true, alt: true, ..none },
            Self::CtrlShift => Modifiers { ctrl: true, shift: true, ..none },
            Self::AltShift => Modifiers { alt: true, shift: true, ..none },
            Self::CtrlWin => Modifiers { ctrl: true, win: true, ..none },
        }
    }
}

/// The hover popup's last size, in logical pixels (so it looks the same at
/// every monitor scale); absent until resized.
/// Its position always follows the word, so it isn't kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HoverPopupSettings {
    pub size: Option<Size>,
}

/// A window's last size and position, in physical pixels (the lookup
/// window's). Each is absent until set; the position only once the user has
/// moved the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowPlacement {
    pub size: Option<Size>,
    pub position: Option<Position>,
}

/// The main window's last size and position in its normal state, in
/// physical pixels, and whether it was maximized. Each is absent (or off)
/// until set; the position only once the user has moved the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MainWindowPlacement {
    /// Its rectangle in its normal state, as `size` and `position` beside
    /// `maximized` in the file.
    #[serde(flatten)]
    pub normal: WindowPlacement,
    pub maximized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}

/// The settings and the file they live in.
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
    settings: Settings,
}

impl SettingsStore {
    /// Reads the settings from `path`. A missing or malformed file gives the
    /// defaults.
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let settings = read(&path).unwrap_or_default().made_coherent();
        Self { path, settings }
    }

    pub fn get(&self) -> &Settings {
        &self.settings
    }

    /// Changes the settings with `change` and saves them. Nothing changes,
    /// in memory or on disk, if the result is invalid or can't be saved.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings)) -> Result<&Settings, SettingsError> {
        let mut settings = self.settings.clone();
        change(&mut settings);
        settings.validate()?;
        write(&self.path, &settings)?;
        self.settings = settings;
        Ok(&self.settings)
    }
}

impl Settings {
    /// Checks the rules the Settings pages also enforce.
    fn validate(&self) -> Result<(), SettingsError> {
        let i = &self.interface;
        if !i.tray_icon && (i.start_to_tray || i.close_to_tray) {
            return Err(SettingsError::TrayNeeded);
        }
        if !self.hotkey.shortcut.has_modifier() {
            return Err(SettingsError::NoModifier);
        }
        if !self.hotkey.shortcut.has_usable_key() {
            return Err(SettingsError::UnusableKey);
        }
        if self.hotkey.takes_copy() {
            return Err(SettingsError::CopyPressedOnce);
        }
        Ok(())
    }

    /// Makes settings read from a file valid, so a hand-edited file can't
    /// leave the app unreachable or take over ordinary typing.
    fn made_coherent(mut self) -> Self {
        if !self.interface.tray_icon {
            self.interface.start_to_tray = false;
            self.interface.close_to_tray = false;
        }
        let shortcut = &self.hotkey.shortcut;
        if !shortcut.has_modifier() || !shortcut.has_usable_key() {
            self.hotkey.shortcut = Shortcut::default();
        }
        if self.hotkey.takes_copy() {
            self.hotkey.press_twice = true;
        }
        self
    }
}

impl HotkeySettings {
    /// Whether it is Ctrl+C pressed once, which as a global shortcut would
    /// swallow copy in every app.
    pub fn takes_copy(&self) -> bool {
        !self.press_twice && self.shortcut == Shortcut::default()
    }
}

impl Shortcut {
    /// Whether it has Ctrl, Alt or Win (Shift alone would capture typing).
    pub fn has_modifier(&self) -> bool {
        let m = self.modifiers;
        m.ctrl || m.alt || m.win
    }

    /// Whether its key is one a hotkey can use (see [`virtual_key`]).
    pub fn has_usable_key(&self) -> bool {
        virtual_key(&self.key).is_some()
    }
}

/// Why the settings couldn't be changed. The messages are shown as they are.
#[derive(Debug)]
pub enum SettingsError {
    /// Start or close to tray without the tray icon.
    TrayNeeded,
    /// A shortcut without Ctrl, Alt or Win.
    NoModifier,
    /// A shortcut on a key a hotkey can't use.
    UnusableKey,
    /// Ctrl+C pressed once (see [`HotkeySettings::takes_copy`]).
    CopyPressedOnce,
    /// The file couldn't be written.
    Save(std::io::Error),
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TrayNeeded => {
                f.write_str("Start to system tray and Close to system tray need the system tray icon.")
            }
            Self::NoModifier => f.write_str("A shortcut needs Ctrl, Alt or Win."),
            Self::UnusableKey => f.write_str(UNUSABLE_KEY),
            Self::CopyPressedOnce => f.write_str(
                "Ctrl+C can't be pressed once: that would stop copying everywhere. Turn on Press twice.",
            ),
            Self::Save(e) => write!(f, "Couldn't save the settings: {e}"),
        }
    }
}

impl std::error::Error for SettingsError {}

fn read(path: &Path) -> Option<Settings> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut value: serde_json::Value = serde_json::from_str(&text).ok()?;
    // A chord this version doesn't know, or an OCR switch that isn't one,
    // falls back to the default alone, rather than failing the whole file.
    if let Some(hover) = value.get_mut("hoverLookup").and_then(|v| v.as_object_mut()) {
        if !hover.get("chord").and_then(|c| c.as_str()).is_some_and(|c| HoverChord::NAMES.contains(&c)) {
            hover.remove("chord");
        }
        if hover.get("ocr").is_some_and(|o| !o.is_boolean()) {
            hover.remove("ocr");
        }
    }
    // A main window placement that isn't one falls back field by field.
    if let Some(object) = value.as_object_mut()
        && let Some(main) = object.get_mut("mainWindow")
    {
        match main.as_object_mut() {
            Some(fields) => fields.retain(|name, field| {
                let field = field.clone();
                match name.as_str() {
                    "size" => serde_json::from_value::<Option<Size>>(field).is_ok(),
                    "position" => serde_json::from_value::<Option<Position>>(field).is_ok(),
                    "maximized" => field.is_boolean(),
                    _ => true,
                }
            }),
            None => {
                object.remove("mainWindow");
            }
        }
    }
    serde_json::from_value(value).ok()
}

/// Writes `settings` to a temporary file beside `path`, then renames it over
/// `path`, so the file is always either the old settings or the new ones.
fn write(path: &Path, settings: &Settings) -> Result<(), SettingsError> {
    let save = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            // With `ULTRA_DICT_LIBRARY` set, nothing else creates the folder.
            std::fs::create_dir_all(dir)?;
        }
        let mut temp = path.as_os_str().to_owned();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        let json = serde_json::to_string_pretty(settings).map_err(std::io::Error::other)?;
        std::fs::write(&temp, json)?;
        std::fs::rename(&temp, path)
    };
    save().map_err(SettingsError::Save)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_options_apply_only_with_the_tray_icon() {
        let with = |tray_icon, start_to_tray, close_to_tray| InterfaceSettings {
            tray_icon,
            start_to_tray,
            close_to_tray,
        };
        assert!(with(true, true, false).starts_in_tray());
        assert!(!with(true, false, true).starts_in_tray());
        assert!(!with(false, true, true).starts_in_tray());
        assert!(with(true, false, true).closes_to_tray());
        assert!(!with(true, true, false).closes_to_tray());
        assert!(!with(false, true, true).closes_to_tray());
    }

    #[test]
    fn the_chord_names_are_the_saved_ones() {
        for (name, chord) in HoverChord::NAMES.iter().zip([
            HoverChord::CtrlAlt,
            HoverChord::CtrlShift,
            HoverChord::AltShift,
            HoverChord::CtrlWin,
        ]) {
            assert_eq!(serde_json::to_value(chord).unwrap(), *name);
        }
    }

    fn loaded(file: serde_json::Value) -> Settings {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, file.to_string()).unwrap();
        SettingsStore::load(path).get().clone()
    }

    #[test]
    fn the_main_windows_placement_defaults_field_by_field() {
        assert_eq!(Settings::default().main_window, MainWindowPlacement::default());
        assert_eq!(
            MainWindowPlacement::default(),
            MainWindowPlacement { normal: WindowPlacement { size: None, position: None }, maximized: false }
        );
        let file = serde_json::json!({ "mainWindow": { "maximized": true } });
        assert_eq!(loaded(file).main_window, MainWindowPlacement { maximized: true, ..Default::default() });
        let saved = MainWindowPlacement {
            normal: WindowPlacement {
                size: Some(Size { width: 1200, height: 800 }),
                position: Some(Position { x: -1800, y: 100 }),
            },
            maximized: true,
        };
        assert_eq!(
            serde_json::to_value(saved).unwrap(),
            serde_json::json!({
                "size": { "width": 1200, "height": 800 },
                "position": { "x": -1800, "y": 100 },
                "maximized": true,
            })
        );
        assert_eq!(loaded(serde_json::json!({ "mainWindow": saved })).main_window, saved);
    }

    #[test]
    fn a_malformed_main_window_placement_falls_back_alone() {
        let interface = serde_json::json!({ "trayIcon": true, "startToTray": true, "closeToTray": true });
        let maximized = MainWindowPlacement { maximized: true, ..Default::default() };
        let sized = MainWindowPlacement {
            normal: WindowPlacement { size: Some(Size { width: 1200, height: 800 }), position: None },
            ..Default::default()
        };
        for (main_window, expected) in [
            (serde_json::json!("big"), MainWindowPlacement::default()),
            (serde_json::json!({ "size": { "width": -5, "height": 800 }, "maximized": true }), maximized),
            (serde_json::json!({ "position": "left", "maximized": true }), maximized),
            (serde_json::json!({ "maximized": "yes", "size": { "width": 1200, "height": 800 } }), sized),
        ] {
            let settings = loaded(serde_json::json!({ "interface": interface, "mainWindow": main_window }));
            assert!(settings.interface.starts_in_tray(), "the rest is kept: {main_window}");
            assert_eq!(settings.main_window, expected, "{main_window}");
        }
    }
}
