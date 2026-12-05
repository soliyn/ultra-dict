//! The clipboard lookup and its window (docs/spec-v1.md, "Clipboard hotkey,
//! lookup window and tray").
//!
//! [`look_up_text`] is the one entry point: the hotkey calls it with the
//! clipboard's text, and so do the tests. It turns the text into a query,
//! looks it up as the main window would (the first search result, recorded
//! in the recent lookups if there is one), and shows the word in the
//! lookup window.
//!
//! The lookup window (label [`LABEL`]) is created on first use, then hidden
//! (by Esc or ×) and shown again until the app quits. It loads the app's
//! page as `index.html?lookup=<word>`, which renders the pop-out article
//! view; later words reach it as [`LOOKUP_EVENT`]s.
//! `capabilities/lookup.json` grants it only what that view needs.

use std::sync::LazyLock;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use tauri::utils::config::WindowConfig;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalRect, PhysicalSize, Runtime, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use crate::popout::MAIN_LABEL;
use crate::settings::LookupWindowPlacement;
use crate::{SharedLibrary, SharedSettings, lock_library, lock_settings};

/// Label of the lookup window, matched by its capability.
pub const LABEL: &str = "lookup";

/// Event sent to the lookup window with the next word to show (a string).
pub const LOOKUP_EVENT: &str = "lookup";

/// Query parameter carrying the first word to show.
const WORD_PARAM: &str = "lookup";

/// Longest query taken from the clipboard, in characters.
const MAX_QUERY_CHARS: usize = 80;

/// Size the window opens at, in logical pixels.
const WIDTH: f64 = 500.0;
const HEIGHT: f64 = 600.0;

/// Looks up copied `text` and shows the result in the lookup window.
/// Returns the word shown, or `None` if the text was ignored (see
/// [`query_from`]). A word that matches nothing is shown (as "no article",
/// with suggestions) but not recorded.
pub fn look_up_text<R: Runtime>(app: &AppHandle<R>, text: &str) -> Result<Option<String>, String> {
    let Some(query) = query_from(text) else {
        return Ok(None);
    };
    let word = {
        let state = app.state::<SharedLibrary>();
        let mut library = lock_library(&state);
        let page = library.search(&query, 0, 1).map_err(|e| e.to_string())?;
        match page.items.into_iter().next() {
            Some(found) => {
                library.record_lookup(&found).map_err(|e| e.to_string())?;
                found
            }
            None => query,
        }
    };
    show(app, &word).map_err(|e| format!("cannot open the lookup window: {e}"))?;
    Ok(Some(word))
}

/// Turns copied text into a query: trimmed of spaces, punctuation and
/// quotes at both ends, inner whitespace collapsed to single spaces. `None`
/// for text that isn't a word or short phrase: empty, over
/// [`MAX_QUERY_CHARS`], or with a line break.
fn query_from(text: &str) -> Option<String> {
    static EDGES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[\p{P}`\s]+|[\p{P}`\s]+$").expect("valid pattern"));
    let text = text.trim();
    if text.contains(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']) {
        return None;
    }
    let query = EDGES.replace_all(text, "").split_whitespace().collect::<Vec<_>>().join(" ");
    (!query.is_empty() && query.chars().count() <= MAX_QUERY_CHARS).then_some(query)
}

/// Shows `word` in the lookup window, creating it the first time, and
/// brings the window to the front with focus.
fn show<R: Runtime>(app: &AppHandle<R>, word: &str) -> tauri::Result<()> {
    let window = match app.get_webview_window(LABEL) {
        Some(window) => {
            app.emit_to(LABEL, LOOKUP_EVENT, word)?;
            // A lookup while it is open leaves it where it is.
            if !window.is_visible()? {
                place(app, &window)?;
            }
            window
        }
        None => {
            let window = create(app, word)?;
            place(app, &window)?;
            window
        }
    };
    window.show()?;
    window.unminimize()?;
    window.set_focus()
}

/// Creates the lookup window, hidden, on `word`.
///
/// It copies the main window's configuration, as pop-outs do (see
/// `popout::open`): WebView2 refuses a webview with other browser arguments
/// in the same data directory.
fn create<R: Runtime>(app: &AppHandle<R>, word: &str) -> tauri::Result<WebviewWindow<R>> {
    let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN_LABEL)
        .cloned()
        .unwrap_or_else(WindowConfig::default);
    config.label = LABEL.to_owned();
    config.title = word.to_owned();
    config.url = WebviewUrl::App(page_path(word).into());
    config.width = WIDTH;
    config.height = HEIGHT;
    config.x = None;
    config.y = None;
    config.center = false;
    config.visible = false; // shown once placed
    config.focus = true;
    config.always_on_top = false;
    config.create = true;
    let window = WebviewWindowBuilder::from_config(app, &config)?.build()?;
    // × hides it like Esc: it is reused until the app quits.
    let hide = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = hide.hide();
        }
    });
    Ok(window)
}

/// Moves and sizes the hidden `window` where [`placement`] says, from the
/// saved placement, the monitors and the pointer.
fn place<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>) -> tauri::Result<()> {
    let saved = lock_settings(&app.state::<SharedSettings>()).get().lookup_window;
    let screens: Vec<Screen> = window
        .available_monitors()?
        .iter()
        .map(|monitor| Screen { work_area: *monitor.work_area(), scale: monitor.scale_factor() })
        .collect();
    let rect = placement(saved, &screens, window.cursor_position()?);
    // Position first: moving to a monitor with another scale may resize it.
    window.set_position(rect.position)?;
    window.set_size(rect.size)
}

/// The app page that shows `word` in lookup mode.
fn page_path(word: &str) -> String {
    format!("index.html?{WORD_PARAM}={}", utf8_percent_encode(word, NON_ALPHANUMERIC))
}

/// A monitor, as [`placement`] sees it.
#[derive(Debug, Clone, Copy)]
pub struct Screen {
    /// The monitor less its taskbars, in physical pixels.
    pub work_area: PhysicalRect<i32, u32>,
    pub scale: f64,
}

/// A window's outer position and inner size, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub position: PhysicalPosition<i32>,
    pub size: PhysicalSize<u32>,
}

/// How much of a remembered window must still be on a monitor, each way,
/// in physical pixels, for it to open there rather than centred.
const MIN_VISIBLE: u32 = 50;

/// Where the lookup window opens, given its `saved` size and position, the
/// `screens` and the `pointer` (docs/spec-v1.md, "Lookup window").
///
/// The remembered rectangle is used as is while enough of it is on a
/// monitor. Otherwise (the first time, until the user moves the window, or
/// once its monitor is gone) the window is centred on the work area of the
/// monitor under the pointer, or of the nearest one, at the remembered size
/// or 500x600 logical pixels. A size larger than the monitor is clamped to
/// it. With no monitors at all, the saved values or defaults are used.
pub fn placement(
    saved: LookupWindowPlacement,
    screens: &[Screen],
    pointer: PhysicalPosition<f64>,
) -> Rect {
    let default_size = |scale: f64| {
        PhysicalSize::new((WIDTH * scale).round() as u32, (HEIGHT * scale).round() as u32)
    };
    let size = |scale| saved.size.map_or(default_size(scale), |s| PhysicalSize::new(s.width, s.height));
    if let Some(position) = saved.position {
        let position = PhysicalPosition::new(position.x, position.y);
        let wanted = size(1.0);
        let on = screens
            .iter()
            .map(|screen| (screen, overlap(&screen.work_area, position, wanted)))
            .filter(|(_, (w, h))| *w >= MIN_VISIBLE.min(wanted.width) && *h >= MIN_VISIBLE.min(wanted.height))
            .max_by_key(|(_, (w, h))| u64::from(*w) * u64::from(*h));
        match on {
            Some((screen, _)) => {
                return Rect { position, size: clamped(size(screen.scale), &screen.work_area) };
            }
            None if screens.is_empty() => return Rect { position, size: wanted },
            None => {}
        }
    }
    let Some(screen) = screen_near(screens, pointer) else {
        return Rect { position: PhysicalPosition::new(0, 0), size: size(1.0) };
    };
    let size = clamped(size(screen.scale), &screen.work_area);
    Rect { position: centred_in(&screen.work_area, size), size }
}

/// The width and height of the part of a window at `position` of `size`
/// inside `area`.
fn overlap(area: &PhysicalRect<i32, u32>, position: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> (u32, u32) {
    let span = |start: i32, len: u32, area_start: i32, area_len: u32| {
        let (start, area_start) = (i64::from(start), i64::from(area_start));
        let end = (start + i64::from(len)).min(area_start + i64::from(area_len));
        (end - start.max(area_start)).max(0) as u32
    };
    (
        span(position.x, size.width, area.position.x, area.size.width),
        span(position.y, size.height, area.position.y, area.size.height),
    )
}

/// The screen under `pointer`, or else the nearest one.
fn screen_near(screens: &[Screen], pointer: PhysicalPosition<f64>) -> Option<&Screen> {
    let distance = |screen: &Screen| {
        let area = &screen.work_area;
        let gap = |p: f64, start: i32, len: u32| {
            let (start, end) = (f64::from(start), f64::from(start) + f64::from(len));
            if p < start { start - p } else if p >= end { p - end + 1.0 } else { 0.0 }
        };
        gap(pointer.x, area.position.x, area.size.width).hypot(gap(pointer.y, area.position.y, area.size.height))
    };
    screens.iter().min_by(|a, b| distance(a).total_cmp(&distance(b)))
}

/// `size`, no larger than `area`.
fn clamped(size: PhysicalSize<u32>, area: &PhysicalRect<i32, u32>) -> PhysicalSize<u32> {
    PhysicalSize::new(size.width.min(area.size.width), size.height.min(area.size.height))
}

/// Where a window of `size` goes to be centred in `area`.
fn centred_in(area: &PhysicalRect<i32, u32>, size: PhysicalSize<u32>) -> PhysicalPosition<i32> {
    let offset = |area: u32, window: u32| ((i64::from(area) - i64::from(window)) / 2) as i32;
    PhysicalPosition::new(
        area.position.x + offset(area.size.width, size.width),
        area.position.y + offset(area.size.height, size.height),
    )
}

/// Destroys the lookup window, so a hidden one doesn't keep the app
/// running once the main window is gone.
pub fn close<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Position, Size};

    #[test]
    fn page_path_encodes_the_word() {
        assert_eq!(page_path("a b&c"), "index.html?lookup=a%20b%26c");
    }

    fn screen(x: i32, y: i32, width: u32, height: u32, scale: f64) -> Screen {
        Screen {
            work_area: PhysicalRect {
                position: PhysicalPosition::new(x, y),
                size: PhysicalSize::new(width, height),
            },
            scale,
        }
    }

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { position: PhysicalPosition::new(x, y), size: PhysicalSize::new(width, height) }
    }

    /// A 1920x1040 monitor on the left at 150 %, and a 1920x1000 one at
    /// 100 % on the right with its taskbar on top.
    fn two_monitors() -> Vec<Screen> {
        vec![screen(-1920, 0, 1920, 1040, 1.5), screen(0, 40, 1920, 1000, 1.0)]
    }

    #[test]
    fn the_first_time_it_is_centred_on_the_monitor_under_the_pointer() {
        let unset = LookupWindowPlacement::default();
        let right = placement(unset, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(right, rect(710, 240, 500, 600));
        // 500x600 logical at 150 %.
        let left = placement(unset, &two_monitors(), PhysicalPosition::new(-100.0, 10.0));
        assert_eq!(left, rect(-1335, 70, 750, 900));
    }

    #[test]
    fn a_pointer_off_every_monitor_centres_on_the_nearest() {
        let unset = LookupWindowPlacement::default();
        let below_right = placement(unset, &two_monitors(), PhysicalPosition::new(3000.0, 2000.0));
        assert_eq!(below_right, rect(710, 240, 500, 600));
    }

    #[test]
    fn a_remembered_size_is_centred_until_the_window_is_moved() {
        let sized = LookupWindowPlacement { size: Some(Size { width: 800, height: 400 }), position: None };
        let placed = placement(sized, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(placed, rect(560, 340, 800, 400));
    }

    #[test]
    fn a_remembered_rectangle_is_used_as_is() {
        let saved = LookupWindowPlacement {
            size: Some(Size { width: 640, height: 480 }),
            position: Some(Position { x: -1800, y: 100 }),
        };
        // Wherever the pointer is.
        let placed = placement(saved, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(placed, rect(-1800, 100, 640, 480));
        // Partly off its monitor, as the user may leave it, but still reachable.
        let overhanging = LookupWindowPlacement { position: Some(Position { x: 1700, y: 600 }), ..saved };
        let placed = placement(overhanging, &two_monitors(), PhysicalPosition::new(-100.0, 10.0));
        assert_eq!(placed, rect(1700, 600, 640, 480));
    }

    #[test]
    fn a_position_off_every_monitor_falls_back_to_centring() {
        let saved = LookupWindowPlacement {
            size: Some(Size { width: 640, height: 480 }),
            // On a monitor unplugged since.
            position: Some(Position { x: 2500, y: 100 }),
        };
        let placed = placement(saved, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(placed, rect(640, 300, 640, 480));
        // Only a sliver left on a monitor counts as off it.
        let sliver = LookupWindowPlacement { position: Some(Position { x: 1910, y: 100 }), ..saved };
        let placed = placement(sliver, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(placed, rect(640, 300, 640, 480));
    }

    #[test]
    fn a_size_larger_than_the_monitor_is_clamped_to_it() {
        let huge = LookupWindowPlacement { size: Some(Size { width: 3000, height: 700 }), position: None };
        let placed = placement(huge, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(placed, rect(0, 190, 1920, 700));
        let saved = LookupWindowPlacement {
            size: Some(Size { width: 1000, height: 2000 }),
            position: Some(Position { x: 100, y: 100 }),
        };
        let placed = placement(saved, &two_monitors(), PhysicalPosition::new(-100.0, 10.0));
        assert_eq!(placed, rect(100, 100, 1000, 1000));
    }

    #[test]
    fn without_monitors_the_saved_placement_or_the_default_is_used() {
        let unset = LookupWindowPlacement::default();
        assert_eq!(placement(unset, &[], PhysicalPosition::new(0.0, 0.0)), rect(0, 0, 500, 600));
    }
}
