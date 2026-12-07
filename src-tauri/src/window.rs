//! What the app's windows share: the main window's label, the
//! configuration the lookup window and the hover popup copy from it, and
//! the geometry their placements use.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use tauri::utils::config::WindowConfig;
use tauri::{AppHandle, PhysicalPosition, PhysicalRect, PhysicalSize, Runtime, WebviewUrl, WebviewWindow};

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

/// A monitor, as a placement sees it.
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

/// The monitors `window` could be placed on.
pub(crate) fn screens<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<Vec<Screen>> {
    Ok(window
        .available_monitors()?
        .iter()
        .map(|monitor| Screen { work_area: *monitor.work_area(), scale: monitor.scale_factor() })
        .collect())
}

/// The screen under `point`, or else the nearest one.
pub(crate) fn screen_near(screens: &[Screen], point: PhysicalPosition<f64>) -> Option<&Screen> {
    let distance = |screen: &Screen| {
        let area = &screen.work_area;
        let gap = |p: f64, start: i32, len: u32| {
            let (start, end) = (f64::from(start), f64::from(start) + f64::from(len));
            if p < start { start - p } else if p >= end { p - end + 1.0 } else { 0.0 }
        };
        gap(point.x, area.position.x, area.size.width).hypot(gap(point.y, area.position.y, area.size.height))
    };
    screens.iter().min_by(|a, b| distance(a).total_cmp(&distance(b)))
}

/// `size`, no larger than `area`.
pub(crate) fn clamped(size: PhysicalSize<u32>, area: &PhysicalRect<i32, u32>) -> PhysicalSize<u32> {
    PhysicalSize::new(size.width.min(area.size.width), size.height.min(area.size.height))
}

/// How long a window must stay still before its placement is saved.
pub(crate) const SAVE_DELAY: Duration = Duration::from_millis(500);

/// Starts a thread that calls `save` [`SAVE_DELAY`] after the last change
/// it is told of (by a send on the result), until the sender is dropped.
pub(crate) fn spawn_saver<R: Runtime>(app: AppHandle<R>, save: fn(&AppHandle<R>)) -> Sender<()> {
    let (send, changes) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        while changes.recv().is_ok() {
            loop {
                match changes.recv_timeout(SAVE_DELAY) {
                    Ok(()) => {}
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            save(&app);
        }
    });
    send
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
