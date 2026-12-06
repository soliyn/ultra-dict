//! What the app's windows share: the main window's label, and the
//! configuration the lookup window copies from it.

use tauri::utils::config::WindowConfig;
use tauri::{AppHandle, Runtime, WebviewUrl};

/// Label of the main window (Tauri's default for the configured window).
pub const MAIN_LABEL: &str = "main";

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_copies_the_main_windows_browser_arguments_but_shows() {
        let main = WindowConfig {
            visible: false,
            additional_browser_args: Some("--args".into()),
            ..WindowConfig::default()
        };
        let config = window_config(&main, "lookup", "go", "index.html?lookup=go".into(), (500.0, 600.0));
        assert!(config.visible);
        assert_eq!(config.label, "lookup");
        assert_eq!(config.additional_browser_args.as_deref(), Some("--args"));
    }
}
