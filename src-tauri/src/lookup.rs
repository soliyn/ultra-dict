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
use crate::{SharedLibrary, lock_library};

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
            if !window.is_visible()? {
                centre_on_pointer_monitor(&window, window.outer_size()?)?;
            }
            window
        }
        None => {
            let window = create(app, word)?;
            let scale = window.scale_factor()?;
            let size = PhysicalSize::new(WIDTH * scale, HEIGHT * scale).cast();
            centre_on_pointer_monitor(&window, size)?;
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

/// The app page that shows `word` in lookup mode.
fn page_path(word: &str) -> String {
    format!("index.html?{WORD_PARAM}={}", utf8_percent_encode(word, NON_ALPHANUMERIC))
}

/// Moves `window`, resized to `size`, to the middle of the work area of the
/// monitor under the mouse pointer (or of the window's own monitor).
fn centre_on_pointer_monitor<R: Runtime>(
    window: &WebviewWindow<R>,
    size: PhysicalSize<u32>,
) -> tauri::Result<()> {
    let pointer = window.cursor_position()?;
    let under_pointer = window.available_monitors()?.into_iter().find(|monitor| {
        let area = monitor.work_area();
        let (x, y) = (area.position.x as f64, area.position.y as f64);
        (x..x + area.size.width as f64).contains(&pointer.x)
            && (y..y + area.size.height as f64).contains(&pointer.y)
    });
    let Some(monitor) = under_pointer.or(window.current_monitor()?) else {
        return Ok(());
    };
    // Position first: moving to a monitor with another scale may resize it.
    window.set_position(centred_in(monitor.work_area(), size))?;
    window.set_size(size)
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

    #[test]
    fn page_path_encodes_the_word() {
        assert_eq!(page_path("a b&c"), "index.html?lookup=a%20b%26c");
    }

    #[test]
    fn centred_in_the_work_area() {
        let area = PhysicalRect {
            position: PhysicalPosition::new(-1920, 40),
            size: PhysicalSize::new(1920, 1000),
        };
        assert_eq!(centred_in(&area, PhysicalSize::new(500, 600)), PhysicalPosition::new(-1210, 240));
        // A window larger than the area overhangs both sides equally.
        assert_eq!(centred_in(&area, PhysicalSize::new(2000, 600)), PhysicalPosition::new(-1960, 240));
    }
}
