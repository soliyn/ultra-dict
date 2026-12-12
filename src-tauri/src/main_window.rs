//! The main window's placement memory (docs/spec-v2.md, "Window and layout
//! memory"): it reopens with the size, position and maximized state it had.
//!
//! [`place`] applies the saved `mainWindow` placement to the hidden window
//! at startup, through the shared rule [`window::placement`] and
//! [`placement`]; [`track`] feeds the window's moves, resizes and
//! maximizing to its [`PlacementMemory`](crate::placement_memory), which
//! has them saved once the window is still, and [`closing`] saves at once
//! (on ×, on hiding to the tray and on quitting).

use tauri::{AppHandle, Manager, PhysicalPosition, Runtime, Window, WindowEvent};

use crate::placement_memory::{Change, Keep, Remembered, WindowState};
use crate::settings::MainWindowPlacement;
use crate::window::{self, MAIN_LABEL, Rect, Screen};
use crate::{SharedSettings, lock_settings};

/// Where the main window opens and whether it is maximized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainPlacement {
    /// Its rectangle in its normal state: the one it restores to.
    pub rect: Rect,
    pub maximized: bool,
}

/// Where the main window opens, given its `saved` placement, its
/// `default_size` in logical pixels, the `screens` and the `pointer`.
///
/// Its normal rectangle follows [`window::placement`]. A window saved
/// maximized opens maximized wherever that rectangle lands, so one whose
/// monitor is gone is maximized on the monitor it is centred on instead.
pub fn placement(
    saved: MainWindowPlacement,
    default_size: (f64, f64),
    screens: &[Screen],
    pointer: PhysicalPosition<f64>,
) -> MainPlacement {
    MainPlacement { rect: window::placement(saved.normal, default_size, screens, pointer), maximized: saved.maximized }
}

/// The main window's placement memory, managed by [`place`].
struct MainWindowState<R: Runtime> {
    placement: Remembered<R>,
}

/// Moves, sizes and maybe maximizes the hidden main window as it was saved,
/// and starts remembering the user's changes. Called by `setup` before the
/// window is first shown, also when the app starts in the tray, so the
/// window looks right when it is shown later.
pub fn place<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(MAIN_LABEL) else {
        return Ok(());
    };
    app.manage(MainWindowState { placement: Remembered::<R>::new(Keep::MainWindow, save) });
    let saved = lock_settings(&app.state::<SharedSettings>()).get().main_window;
    let config = window::main_config(app);
    let placed = placement(saved, (config.width, config.height), &window::screens(&window)?, window.cursor_position()?);
    let state = app.state::<MainWindowState<R>>();
    state.placement.placed(placed.rect, window.scale_factor()?);
    state.placement.placed_maximized(placed.maximized);
    // Position first: moving to a monitor with another scale may resize it.
    // The normal rectangle is set before maximizing, so restoring returns
    // to it. A hidden window maximizes as it is shown.
    window.set_position(placed.rect.position)?;
    window.set_size(placed.rect.size)?;
    if placed.maximized {
        window.maximize()?;
    }
    Ok(())
}

/// Feeds the main window's moves, resizes and focus loss to its placement
/// memory, which has them saved once it is still for
/// [`SAVE_DELAY`](crate::placement_memory::SAVE_DELAY), and at once when it
/// loses focus. Nothing before [`place`].
pub(crate) fn track<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    let change = match event {
        WindowEvent::Moved(position) => Change::Moved(*position),
        WindowEvent::Resized(size) => Change::Resized(*size),
        WindowEvent::Focused(false) => Change::FocusLost,
        _ => return,
    };
    let app = window.app_handle();
    let Some(state) = app.try_state::<MainWindowState<R>>() else {
        return;
    };
    let state_now = WindowState {
        visible: window.is_visible().unwrap_or(false),
        minimized: window.is_minimized().unwrap_or(false),
        maximized: window.is_maximized().unwrap_or(false),
    };
    state.placement.change(app, change, state_now);
}

/// The main window is being closed, hidden to the tray, or the app quits:
/// saves its unsaved placement at once. Call with the settings unlocked.
pub(crate) fn closing<R: Runtime>(app: &AppHandle<R>) {
    if let Some(state) = app.try_state::<MainWindowState<R>>() {
        state.placement.closing(app);
    }
}

/// Saves the user's unsaved changes of the main window to the settings file.
fn save<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<MainWindowState<R>>() else {
        return;
    };
    let Some(pending) = state.placement.take() else {
        return;
    };
    let settings = app.state::<SharedSettings>();
    let mut settings = lock_settings(&settings);
    let saved = settings.update(|settings| {
        let placement = &mut settings.main_window;
        placement.normal.size = pending.size.or(placement.normal.size);
        placement.normal.position = pending.position.or(placement.normal.position);
        placement.maximized = pending.maximized.unwrap_or(placement.maximized);
    });
    if let Err(e) = saved {
        tracing::warn!("cannot save the main window's placement: {e}");
    }
}

#[cfg(test)]
mod tests {
    use tauri::{PhysicalRect, PhysicalSize};

    use super::*;
    use crate::settings::{Position, Size, WindowPlacement};

    /// The main window's default size (tauri.conf.json).
    const MAIN: (f64, f64) = (1000.0, 700.0);

    fn screen(x: i32, y: i32, width: u32, height: u32, scale: f64) -> Screen {
        Screen {
            work_area: PhysicalRect { position: PhysicalPosition::new(x, y), size: PhysicalSize::new(width, height) },
            scale,
        }
    }

    /// A 1920x1040 monitor on the left at 150 %, and a 1920x1000 one at
    /// 100 % on the right with its taskbar on top.
    fn two_monitors() -> Vec<Screen> {
        vec![screen(-1920, 0, 1920, 1040, 1.5), screen(0, 40, 1920, 1000, 1.0)]
    }

    fn normal(x: i32, y: i32, width: u32, height: u32) -> MainPlacement {
        MainPlacement {
            rect: Rect { position: PhysicalPosition::new(x, y), size: PhysicalSize::new(width, height) },
            maximized: false,
        }
    }

    fn maximized(placement: MainPlacement) -> MainPlacement {
        MainPlacement { maximized: true, ..placement }
    }

    const ON_THE_RIGHT: PhysicalPosition<f64> = PhysicalPosition::new(100.0, 500.0);

    #[test]
    fn with_nothing_saved_it_opens_centred_at_1000_by_700() {
        let placed = placement(MainWindowPlacement::default(), MAIN, &two_monitors(), ON_THE_RIGHT);
        assert_eq!(placed, normal(460, 190, 1000, 700));
        // 1000x700 logical on the 150 % monitor under the pointer.
        let left = placement(MainWindowPlacement::default(), MAIN, &two_monitors(), PhysicalPosition::new(-100.0, 10.0));
        assert_eq!(left, normal(-1710, 0, 1500, 1040));
    }

    #[test]
    fn the_saved_rectangle_is_used_as_is_and_maximized_if_it_was() {
        let saved = MainWindowPlacement {
            normal: WindowPlacement {
                size: Some(Size { width: 1200, height: 800 }),
                position: Some(Position { x: -1800, y: 100 }),
            },
            maximized: false,
        };
        assert_eq!(placement(saved, MAIN, &two_monitors(), ON_THE_RIGHT), normal(-1800, 100, 1200, 800));
        let saved = MainWindowPlacement { maximized: true, ..saved };
        assert_eq!(placement(saved, MAIN, &two_monitors(), ON_THE_RIGHT), maximized(normal(-1800, 100, 1200, 800)));
    }

    #[test]
    fn an_off_screen_rectangle_is_centred_on_the_monitor_under_the_pointer() {
        let saved = MainWindowPlacement {
            normal: WindowPlacement {
                size: Some(Size { width: 1200, height: 800 }),
                position: Some(Position { x: 2500, y: 100 }),
            },
            maximized: false,
        };
        assert_eq!(placement(saved, MAIN, &two_monitors(), ON_THE_RIGHT), normal(360, 140, 1200, 800));
    }

    #[test]
    fn an_oversized_rectangle_is_clamped_to_the_work_area() {
        let saved = MainWindowPlacement {
            normal: WindowPlacement {
                size: Some(Size { width: 2500, height: 1400 }),
                position: Some(Position { x: 0, y: 40 }),
            },
            maximized: false,
        };
        assert_eq!(placement(saved, MAIN, &two_monitors(), ON_THE_RIGHT), normal(0, 40, 1920, 1000));
    }

    #[test]
    fn a_maximized_window_whose_monitor_is_gone_is_maximized_where_it_is_centred() {
        let saved = MainWindowPlacement {
            normal: WindowPlacement {
                size: Some(Size { width: 1200, height: 800 }),
                // On a monitor unplugged since.
                position: Some(Position { x: 2500, y: 100 }),
            },
            maximized: true,
        };
        let placed = placement(saved, MAIN, &two_monitors(), PhysicalPosition::new(-100.0, 10.0));
        assert_eq!(placed, maximized(normal(-1560, 120, 1200, 800)));
    }
}
