//! Pop-out windows: an article in a window of its own (docs/spec-v1.md,
//! "Layout and navigation").
//!
//! A pop-out loads the app's page with the word in its query string
//! (`index.html?popout=<word>`), which renders the article view alone. Its
//! label starts with [`LABEL_PREFIX`], and `capabilities/popout.json` grants
//! windows with that prefix only what the article view needs.

use std::sync::atomic::{AtomicU64, Ordering};

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use tauri::utils::config::WindowConfig;
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// Label of the main window (Tauri's default for the configured window).
pub const MAIN_LABEL: &str = "main";

/// Label prefix of the pop-out windows, matched by their capability.
pub const LABEL_PREFIX: &str = "popout-";

/// Query parameter carrying the word to show.
const WORD_PARAM: &str = "popout";

const WIDTH: f64 = 640.0;
const HEIGHT: f64 = 700.0;

/// Opens a window showing `word`'s article and returns it.
pub fn open<R: Runtime>(app: &AppHandle<R>, word: &str) -> tauri::Result<WebviewWindow<R>> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let label = format!("{LABEL_PREFIX}{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let config = window_config(&main_config(app), &label, word, page_path(word), (WIDTH, HEIGHT));
    WebviewWindowBuilder::from_config(app, &config)?.build()
}

/// The main window's configuration, which the app's other windows copy:
/// WebView2 refuses a second webview with other browser arguments in the
/// same data directory, and scripted frames need `additionalBrowserArgs`
/// there anyway (see `tauri.conf.json`).
pub(crate) fn main_config<R: Runtime>(app: &AppHandle<R>) -> WindowConfig {
    app.config().app.windows.iter().find(|w| w.label == MAIN_LABEL).cloned().unwrap_or_default()
}

/// The configuration of window `label` titled `title` on app page `page`,
/// `size` logical pixels: the main window's `main`, retitled and resized.
/// Shown at once, though the main window is created hidden (see `setup`).
pub(crate) fn window_config(
    main: &WindowConfig,
    label: &str,
    title: &str,
    page: String,
    (width, height): (f64, f64),
) -> WindowConfig {
    let mut config = main.clone();
    config.label = label.to_owned();
    config.title = title.to_owned();
    config.url = WebviewUrl::App(page.into());
    config.width = width;
    config.height = height;
    config.x = None;
    config.y = None;
    config.center = false;
    config.visible = true;
    config.focus = true;
    config.always_on_top = false;
    config.create = true;
    config
}

/// The app page that shows `word` alone.
fn page_path(word: &str) -> String {
    format!("index.html?{WORD_PARAM}={}", utf8_percent_encode(word, NON_ALPHANUMERIC))
}

/// Closes every pop-out, so they don't keep the app running once the main
/// window is gone.
pub fn close_all<R: Runtime>(app: &AppHandle<R>) {
    for (label, window) in app.webview_windows() {
        if label.starts_with(LABEL_PREFIX) {
            let _ = window.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_path_encodes_the_word() {
        assert_eq!(page_path("go"), "index.html?popout=go");
        assert_eq!(page_path("a b&c=d+é"), "index.html?popout=a%20b%26c%3Dd%2B%C3%A9");
    }

    #[test]
    fn a_pop_out_shows_though_the_main_window_starts_hidden() {
        let main = WindowConfig {
            visible: false,
            additional_browser_args: Some("--args".into()),
            ..WindowConfig::default()
        };
        let config = window_config(&main, "popout-1", "go", page_path("go"), (WIDTH, HEIGHT));
        assert!(config.visible);
        assert_eq!(config.label, "popout-1");
        assert_eq!(config.additional_browser_args.as_deref(), Some("--args"));
    }
}
