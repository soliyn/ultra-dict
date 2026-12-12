//! What the app's windows share: the main window's label, the
//! configuration the lookup window and the hover popup copy from it, the
//! geometry their placements use, and the rule for where a window that
//! remembers its place opens ([`placement`]).

use tauri::utils::config::WindowConfig;
use tauri::{AppHandle, PhysicalPosition, PhysicalRect, PhysicalSize, Runtime, WebviewUrl, WebviewWindow};

use crate::settings::WindowPlacement;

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

/// How much of a remembered window must still be on a monitor, each way,
/// in physical pixels, for it to open there rather than centred.
const MIN_VISIBLE: u32 = 50;

/// Where a window opens, given its `saved` size and position, its
/// `default_size` in logical pixels, the `screens` and the `pointer` (the
/// lookup window's rule, docs/spec-v1.md, "Lookup window").
///
/// The remembered rectangle is used as is while enough of it is on a
/// monitor. Otherwise (the first time, until the user moves the window, or
/// once its monitor is gone) the window is centred on the work area of the
/// monitor under the pointer, or of the nearest one, at the remembered size
/// or `default_size`. A size larger than the monitor is clamped to it. With
/// no monitors at all, the saved values or defaults are used.
pub fn placement(
    saved: WindowPlacement,
    (width, height): (f64, f64),
    screens: &[Screen],
    pointer: PhysicalPosition<f64>,
) -> Rect {
    let default_size = |scale: f64| {
        PhysicalSize::new((width * scale).round() as u32, (height * scale).round() as u32)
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

/// Where a window of `size` goes to be centred in `area`.
fn centred_in(area: &PhysicalRect<i32, u32>, size: PhysicalSize<u32>) -> PhysicalPosition<i32> {
    let offset = |area: u32, window: u32| ((i64::from(area) - i64::from(window)) / 2) as i32;
    PhysicalPosition::new(
        area.position.x + offset(area.size.width, size.width),
        area.position.y + offset(area.size.height, size.height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Position, Size};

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

    /// The lookup window's default size.
    const LOOKUP: (f64, f64) = (500.0, 600.0);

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
        let unset = WindowPlacement::default();
        let right = placement(unset, LOOKUP, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(right, rect(710, 240, 500, 600));
        // 500x600 logical at 150 %.
        let left = placement(unset, LOOKUP, &two_monitors(), PhysicalPosition::new(-100.0, 10.0));
        assert_eq!(left, rect(-1335, 70, 750, 900));
    }

    #[test]
    fn a_pointer_off_every_monitor_centres_on_the_nearest() {
        let unset = WindowPlacement::default();
        let below_right = placement(unset, LOOKUP, &two_monitors(), PhysicalPosition::new(3000.0, 2000.0));
        assert_eq!(below_right, rect(710, 240, 500, 600));
    }

    #[test]
    fn a_remembered_size_is_centred_until_the_window_is_moved() {
        let sized = WindowPlacement { size: Some(Size { width: 800, height: 400 }), position: None };
        let placed = placement(sized, LOOKUP, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(placed, rect(560, 340, 800, 400));
    }

    #[test]
    fn a_remembered_rectangle_is_used_as_is() {
        let saved = WindowPlacement {
            size: Some(Size { width: 640, height: 480 }),
            position: Some(Position { x: -1800, y: 100 }),
        };
        // Wherever the pointer is.
        let placed = placement(saved, LOOKUP, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(placed, rect(-1800, 100, 640, 480));
        // Partly off its monitor, as the user may leave it, but still reachable.
        let overhanging = WindowPlacement { position: Some(Position { x: 1700, y: 600 }), ..saved };
        let placed = placement(overhanging, LOOKUP, &two_monitors(), PhysicalPosition::new(-100.0, 10.0));
        assert_eq!(placed, rect(1700, 600, 640, 480));
    }

    #[test]
    fn a_position_off_every_monitor_falls_back_to_centring() {
        let saved = WindowPlacement {
            size: Some(Size { width: 640, height: 480 }),
            // On a monitor unplugged since.
            position: Some(Position { x: 2500, y: 100 }),
        };
        let placed = placement(saved, LOOKUP, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(placed, rect(640, 300, 640, 480));
        // Only a sliver left on a monitor counts as off it.
        let sliver = WindowPlacement { position: Some(Position { x: 1910, y: 100 }), ..saved };
        let placed = placement(sliver, LOOKUP, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(placed, rect(640, 300, 640, 480));
    }

    #[test]
    fn a_size_larger_than_the_monitor_is_clamped_to_it() {
        let huge = WindowPlacement { size: Some(Size { width: 3000, height: 700 }), position: None };
        let placed = placement(huge, LOOKUP, &two_monitors(), PhysicalPosition::new(100.0, 500.0));
        assert_eq!(placed, rect(0, 190, 1920, 700));
        let saved = WindowPlacement {
            size: Some(Size { width: 1000, height: 2000 }),
            position: Some(Position { x: 100, y: 100 }),
        };
        let placed = placement(saved, LOOKUP, &two_monitors(), PhysicalPosition::new(-100.0, 10.0));
        assert_eq!(placed, rect(100, 100, 1000, 1000));
    }

    #[test]
    fn without_monitors_the_saved_placement_or_the_default_is_used() {
        let unset = WindowPlacement::default();
        assert_eq!(placement(unset, LOOKUP, &[], PhysicalPosition::new(0.0, 0.0)), rect(0, 0, 500, 600));
    }
}
