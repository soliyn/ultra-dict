//! Placement memory: where the user moved and how they resized a window, as
//! opposed to where the app placed it, and what of that gets saved.
//!
//! [`PlacementMemory`] is the pure rule, shared by the lookup window (its
//! position and size, physical), the hover popup (its size, logical at
//! the scale it was placed at) and the main window (its normal position and
//! size, physical, and whether it is maximized). Each window feeds it its moves and resizes
//! and the app's own placements; it answers when to save: once the window
//! has been still for [`SAVE_DELAY`], or at once on focus loss and on
//! hiding or closing. [`Remembered`] is the windows' glue: the memory
//! behind a lock, the thread that saves once the window is still, and the
//! one way to write what is unsaved to the settings file
//! ([`Remembered::save_to_settings`]).

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, Runtime};

use crate::settings::{Position, Settings, Size, WindowPlacement};
use crate::window::Rect;
use crate::{SharedSettings, lock_settings};

/// How long a window must stay still before its placement is saved.
pub(crate) const SAVE_DELAY: Duration = Duration::from_millis(500);

/// Where Windows reports a minimised window to be.
const MINIMIZED_AT: i32 = -32000;

/// What a window remembers of the user's changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keep {
    /// Its position and size, in physical pixels (the lookup window).
    PositionAndSize,
    /// Its size alone, in logical pixels at the scale it was placed at (the
    /// hover popup, whose position follows the word).
    LogicalSize,
    /// Its position and size in its normal state, physical, and whether it
    /// is maximized (the main window). Maximizing and restoring change the
    /// flag alone, so the normal rectangle is the one it restores to.
    MainWindow,
}

/// The window's state when it reports a change.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowState {
    pub visible: bool,
    pub minimized: bool,
    pub maximized: bool,
}

impl WindowState {
    /// Visible in its normal state.
    pub const NORMAL: Self = Self { visible: true, minimized: false, maximized: false };
    pub const HIDDEN: Self = Self { visible: false, minimized: false, maximized: false };
}

/// A change the window reports.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Change {
    Moved(PhysicalPosition<i32>),
    Resized(PhysicalSize<u32>),
    /// It lost focus (as when it is hidden).
    FocusLost,
    /// It is being hidden or closed.
    Closing,
}

/// When to save after a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Save {
    /// Nothing new to save.
    Nothing,
    /// Once the window has been still for [`SAVE_DELAY`].
    Later,
    /// At once.
    Now,
}

/// What the user changed since the last save: each `None` if unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Saved {
    pub size: Option<Size>,
    pub position: Option<Position>,
    /// Whether it is maximized ([`Keep::MainWindow`] only).
    pub maximized: Option<bool>,
}

impl Saved {
    /// Writes the size and position changed over `placement`.
    pub fn apply_to(&self, placement: &mut WindowPlacement) {
        placement.size = self.size.or(placement.size);
        placement.position = self.position.or(placement.position);
    }
}

/// Tells the user's moves and resizes of a window from the app's own
/// placement and from minimising or maximising, and keeps them until they
/// are saved.
#[derive(Debug)]
pub(crate) struct PlacementMemory {
    keep: Keep,
    /// Where the app last put the window.
    placed: Option<Rect>,
    /// The scale of the monitor the app last put it on.
    scale: f64,
    /// Whether the window was last known maximized ([`Keep::MainWindow`]).
    maximized: bool,
    pending: Saved,
}

impl PlacementMemory {
    pub fn new(keep: Keep) -> Self {
        Self { keep, placed: None, scale: 1.0, maximized: false, pending: Saved::default() }
    }

    /// Notes that the app put the window at `rect`, on a monitor of `scale`.
    pub fn placed(&mut self, rect: Rect, scale: f64) {
        self.placed = Some(rect);
        self.scale = scale;
    }

    /// Notes that the app maximized the window, or left it in its normal state.
    pub fn placed_maximized(&mut self, maximized: bool) {
        self.maximized = maximized;
    }

    /// Notes a change the window reports, and says when to save.
    pub fn change(&mut self, change: Change, state: WindowState) -> Save {
        let flag = self.maximizing(change, state);
        let rect = self.rect_change(change, state);
        if flag == Save::Later { flag } else { rect }
    }

    /// Notes the main window being maximized or restored by the user.
    fn maximizing(&mut self, change: Change, state: WindowState) -> Save {
        // Windows reports a window being minimised moved far off and sized
        // to nothing, sometimes before it reports itself minimised (and then
        // not maximized either): those events say nothing about maximizing,
        // no more than losing focus or closing does.
        let says_nothing_of_maximizing = match change {
            Change::Moved(position) => position.x <= MINIMIZED_AT,
            Change::Resized(size) => size.width == 0 || size.height == 0,
            Change::FocusLost | Change::Closing => true,
        };
        if self.keep != Keep::MainWindow
            || says_nothing_of_maximizing
            || !state.visible
            || state.minimized
            || state.maximized == self.maximized
        {
            return Save::Nothing;
        }
        self.maximized = state.maximized;
        self.pending.maximized = Some(state.maximized);
        Save::Later
    }

    /// Notes the user's moves and resizes.
    fn rect_change(&mut self, change: Change, state: WindowState) -> Save {
        // Only a visible window in its normal state is moved or resized by
        // the user: the app places it while hidden.
        let by_user = state.visible && !state.minimized && !state.maximized;
        match change {
            Change::Moved(position) => {
                let user = by_user
                    && self.keep != Keep::LogicalSize
                    && position.x > MINIMIZED_AT
                    && self.placed.is_none_or(|placed| placed.position != position);
                if !user {
                    return Save::Nothing;
                }
                self.pending.position = Some(Position { x: position.x, y: position.y });
                Save::Later
            }
            Change::Resized(size) => {
                let user = by_user
                    && size.width > 0
                    && size.height > 0
                    && self.placed.is_none_or(|placed| placed.size != size);
                if !user {
                    return Save::Nothing;
                }
                self.pending.size = Some(match self.keep {
                    Keep::PositionAndSize | Keep::MainWindow => Size { width: size.width, height: size.height },
                    Keep::LogicalSize => {
                        let logical = size.to_logical::<f64>(self.scale);
                        Size { width: logical.width.round() as u32, height: logical.height.round() as u32 }
                    }
                });
                Save::Later
            }
            Change::FocusLost | Change::Closing if self.pending != Saved::default() => Save::Now,
            Change::FocusLost | Change::Closing => Save::Nothing,
        }
    }

    /// The changes not saved yet, if any; they count as saved from now on.
    pub fn take(&mut self) -> Option<Saved> {
        let pending = std::mem::take(&mut self.pending);
        (pending != Saved::default()).then_some(pending)
    }
}

/// A window's placement memory as the window uses it: behind a lock, with
/// the thread that saves once the window is still.
pub(crate) struct Remembered<R: Runtime> {
    memory: Mutex<PlacementMemory>,
    /// Writes what is unsaved, through [`Self::save_to_settings`].
    save: fn(&AppHandle<R>),
    /// Wakes the thread that saves once the window is still.
    saver: Mutex<Option<Sender<()>>>,
}

impl<R: Runtime> Remembered<R> {
    /// A window's memory of what to `keep`, written by `save`.
    pub fn new(keep: Keep, save: fn(&AppHandle<R>)) -> Self {
        Self { memory: Mutex::new(PlacementMemory::new(keep)), save, saver: Mutex::new(None) }
    }

    /// See [`PlacementMemory::placed`].
    pub fn placed(&self, rect: Rect, scale: f64) {
        lock(&self.memory).placed(rect, scale);
    }

    /// See [`PlacementMemory::placed_maximized`].
    pub fn placed_maximized(&self, maximized: bool) {
        lock(&self.memory).placed_maximized(maximized);
    }

    /// Notes `change`, the window being in `state`, and has it saved when
    /// the memory says: at once, or on a thread once the window has been
    /// still for [`SAVE_DELAY`].
    pub fn change(&self, app: &AppHandle<R>, change: Change, state: WindowState) {
        let when = lock(&self.memory).change(change, state);
        match when {
            Save::Nothing => {}
            Save::Now => (self.save)(app),
            Save::Later => {
                let mut saver = lock(&self.saver);
                let saver = saver.get_or_insert_with(|| spawn_saver(app.clone(), self.save));
                let _ = saver.send(());
            }
        }
    }

    /// The window is being hidden or closed: saves what is unsaved, at once.
    pub fn closing(&self, app: &AppHandle<R>) {
        self.change(app, Change::Closing, WindowState::HIDDEN);
    }

    /// Takes what is unsaved, if anything, and writes it to the settings
    /// file with `apply`; a failure is logged as a warning naming `what`
    /// ("the lookup window's placement"). Call with the settings unlocked.
    pub fn save_to_settings(&self, app: &AppHandle<R>, what: &str, apply: impl FnOnce(&mut Settings, Saved)) {
        let Some(pending) = lock(&self.memory).take() else {
            return;
        };
        let settings = app.state::<SharedSettings>();
        if let Err(e) = lock_settings(&settings).update(|settings| apply(settings, pending)) {
            tracing::warn!("cannot save {what}: {e}");
        }
    }
}

/// Starts a thread that calls `save` [`SAVE_DELAY`] after the last change
/// it is told of (by a send on the result), until the sender is dropped.
fn spawn_saver<R: Runtime>(app: AppHandle<R>, save: fn(&AppHandle<R>)) -> Sender<()> {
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { position: PhysicalPosition::new(x, y), size: PhysicalSize::new(width, height) }
    }

    fn resized(width: u32, height: u32) -> Change {
        Change::Resized(PhysicalSize::new(width, height))
    }

    fn size(width: u32, height: u32) -> Option<Saved> {
        Some(Saved { size: Some(Size { width, height }), ..Saved::default() })
    }

    /// The popup, placed by the app at 420x300 logical pixels at `scale`.
    fn popup(scale: f64) -> PlacementMemory {
        let mut memory = PlacementMemory::new(Keep::LogicalSize);
        let physical = |logical: f64| (logical * scale).round() as u32;
        memory.placed(rect(100, 100, physical(420.0), physical(300.0)), scale);
        memory
    }

    #[test]
    fn the_popups_size_from_the_user_is_saved_in_logical_pixels_once_still() {
        let mut memory = popup(1.0);
        assert_eq!(memory.change(resized(500, 350), WindowState::NORMAL), Save::Later);
        assert_eq!(memory.take(), size(500, 350));
        assert_eq!(memory.take(), None, "taken once");
    }

    #[test]
    fn the_popups_size_from_the_app_is_not_saved() {
        let mut memory = popup(1.5);
        assert_eq!(memory.change(resized(630, 450), WindowState::NORMAL), Save::Nothing);
        assert_eq!(memory.take(), None);
    }

    #[test]
    fn a_zero_size_is_not_saved() {
        let mut memory = popup(1.0);
        assert_eq!(memory.change(resized(0, 0), WindowState::NORMAL), Save::Nothing);
        assert_eq!(memory.change(resized(0, 300), WindowState::NORMAL), Save::Nothing);
        assert_eq!(memory.take(), None);
    }

    #[test]
    fn the_popups_size_is_saved_at_the_scale_it_was_last_placed_at() {
        let mut memory = popup(1.0);
        // Placed again on a 150% monitor, then resized there.
        memory.placed(rect(2000, 100, 630, 450), 1.5);
        assert_eq!(memory.change(resized(750, 600), WindowState::NORMAL), Save::Later);
        assert_eq!(memory.take(), size(500, 400));
    }

    #[test]
    fn the_popup_ignores_moves_and_hidden_resizes() {
        let mut memory = popup(1.0);
        assert_eq!(memory.change(Change::Moved(PhysicalPosition::new(5, 5)), WindowState::NORMAL), Save::Nothing);
        assert_eq!(memory.change(resized(500, 350), WindowState::HIDDEN), Save::Nothing);
        assert_eq!(memory.take(), None);
    }

    #[test]
    fn focus_loss_and_closing_save_at_once_what_is_unsaved() {
        let mut memory = popup(1.0);
        assert_eq!(memory.change(Change::FocusLost, WindowState::NORMAL), Save::Nothing, "nothing to save");
        memory.change(resized(500, 350), WindowState::NORMAL);
        assert_eq!(memory.change(Change::Closing, WindowState::NORMAL), Save::Now);
        assert_eq!(memory.take(), size(500, 350));
        memory.change(resized(520, 350), WindowState::NORMAL);
        assert_eq!(memory.change(Change::FocusLost, WindowState::NORMAL), Save::Now);
    }

    /// The lookup window, placed by the app at (710, 240), 500x600.
    fn lookup() -> PlacementMemory {
        let mut memory = PlacementMemory::new(Keep::PositionAndSize);
        memory.placed(rect(710, 240, 500, 600), 1.0);
        memory
    }

    #[test]
    fn a_move_by_the_user_is_remembered_and_a_resize_separately() {
        let mut memory = lookup();
        assert_eq!(memory.change(resized(700, 650), WindowState::NORMAL), Save::Later);
        assert_eq!(memory.take(), size(700, 650), "the position stays unset until the window is moved");
        assert_eq!(memory.take(), None, "taken once");
        assert_eq!(memory.change(Change::Moved(PhysicalPosition::new(20, 30)), WindowState::NORMAL), Save::Later);
        assert_eq!(memory.change(Change::Moved(PhysicalPosition::new(-25, 35)), WindowState::NORMAL), Save::Later);
        assert_eq!(
            memory.take(),
            Some(Saved { position: Some(Position { x: -25, y: 35 }), ..Saved::default() }),
            "the last position"
        );
    }

    #[test]
    fn the_lookup_windows_size_is_kept_physical_whatever_the_scale() {
        let mut memory = PlacementMemory::new(Keep::PositionAndSize);
        memory.placed(rect(710, 240, 750, 900), 1.5);
        memory.change(resized(900, 900), WindowState::NORMAL);
        assert_eq!(memory.take(), size(900, 900));
    }

    #[test]
    fn the_apps_own_placement_is_not_remembered() {
        let mut memory = PlacementMemory::new(Keep::PositionAndSize);
        // Created hidden, then placed, maybe resized by a change of scale on the way.
        assert_eq!(memory.change(Change::Moved(PhysicalPosition::new(100, 100)), WindowState::HIDDEN), Save::Nothing);
        assert_eq!(memory.change(resized(750, 900), WindowState::HIDDEN), Save::Nothing);
        memory.placed(rect(710, 240, 500, 600), 1.0);
        // WindowState: events reporting the placement itself.
        assert_eq!(memory.change(Change::Moved(PhysicalPosition::new(710, 240)), WindowState::NORMAL), Save::Nothing);
        assert_eq!(memory.change(resized(500, 600), WindowState::NORMAL), Save::Nothing);
        assert_eq!(memory.take(), None);
    }

    #[test]
    fn minimising_and_maximising_are_not_remembered() {
        let mut memory = lookup();
        let moved = |x, y| Change::Moved(PhysicalPosition::new(x, y));
        let minimized = WindowState { minimized: true, ..WindowState::NORMAL };
        assert_eq!(memory.change(moved(-32000, -32000), minimized), Save::Nothing);
        assert_eq!(memory.change(resized(0, 0), minimized), Save::Nothing);
        // Some events come before the window reports itself minimised.
        assert_eq!(memory.change(moved(-32000, -32000), WindowState::NORMAL), Save::Nothing);
        assert_eq!(memory.change(resized(0, 0), WindowState::NORMAL), Save::Nothing);
        let maximized = WindowState { maximized: true, ..WindowState::NORMAL };
        assert_eq!(memory.change(moved(-8, -8), maximized), Save::Nothing);
        assert_eq!(memory.change(resized(1920, 1000), maximized), Save::Nothing);
        assert_eq!(memory.take(), None);
    }

    const MAXIMIZED: WindowState = WindowState { visible: true, minimized: false, maximized: true };
    const MINIMIZED: WindowState = WindowState { visible: true, minimized: true, maximized: false };

    fn moved(x: i32, y: i32) -> Change {
        Change::Moved(PhysicalPosition::new(x, y))
    }

    /// The main window, placed by the app at (460, 190), 1000x700, not maximized.
    fn main_window() -> PlacementMemory {
        let mut memory = PlacementMemory::new(Keep::MainWindow);
        memory.placed(rect(460, 190, 1000, 700), 1.0);
        memory
    }

    #[test]
    fn the_main_windows_moves_and_resizes_are_remembered_physical() {
        let mut memory = main_window();
        assert_eq!(memory.change(moved(100, 80), WindowState::NORMAL), Save::Later);
        assert_eq!(memory.change(resized(1200, 800), WindowState::NORMAL), Save::Later);
        assert_eq!(
            memory.take(),
            Some(Saved {
                size: Some(Size { width: 1200, height: 800 }),
                position: Some(Position { x: 100, y: 80 }),
                maximized: None,
            })
        );
    }

    #[test]
    fn maximizing_saves_the_flag_and_leaves_the_normal_rectangle_alone() {
        let mut memory = main_window();
        memory.change(resized(1200, 800), WindowState::NORMAL);
        assert_eq!(memory.take(), size(1200, 800));
        // Maximized: Windows moves it to (-8, -8) and sizes it to the work area.
        assert_eq!(memory.change(moved(-8, -8), MAXIMIZED), Save::Later);
        assert_eq!(memory.change(resized(1936, 1016), MAXIMIZED), Save::Nothing, "already noted");
        assert_eq!(memory.take(), Some(Saved { maximized: Some(true), ..Saved::default() }));
        // Restored to the last normal rectangle.
        assert_eq!(memory.change(moved(460, 190), WindowState::NORMAL), Save::Later);
        memory.change(resized(1200, 800), WindowState::NORMAL);
        let restored = memory.take().expect("the flag cleared");
        assert_eq!(restored.maximized, Some(false));
        assert_eq!(restored.size, Some(Size { width: 1200, height: 800 }), "the normal size, unchanged");
        assert_eq!(restored.position, None, "where the app put it");
    }

    #[test]
    fn minimizing_is_never_remembered_even_from_maximized() {
        let mut memory = main_window();
        memory.change(moved(-8, -8), MAXIMIZED);
        memory.take();
        // Some events come before the window reports itself minimised, and
        // then it may not report itself maximized either.
        assert_eq!(memory.change(moved(-32000, -32000), WindowState::NORMAL), Save::Nothing);
        assert_eq!(memory.change(resized(0, 0), WindowState::NORMAL), Save::Nothing);
        assert_eq!(memory.change(moved(-32000, -32000), MINIMIZED), Save::Nothing);
        assert_eq!(memory.change(resized(0, 0), MINIMIZED), Save::Nothing);
        assert_eq!(memory.change(Change::Closing, WindowState::HIDDEN), Save::Nothing, "closing from minimized");
        assert_eq!(memory.take(), None);
        // Restored from the taskbar, maximized as before.
        assert_eq!(memory.change(moved(-8, -8), MAXIMIZED), Save::Nothing);
        assert_eq!(memory.change(resized(1936, 1016), MAXIMIZED), Save::Nothing);
        assert_eq!(memory.take(), None);
    }

    #[test]
    fn the_apps_own_maximizing_is_not_remembered() {
        let mut memory = main_window();
        memory.placed_maximized(true);
        assert_eq!(memory.change(resized(1936, 1016), WindowState::HIDDEN), Save::Nothing);
        assert_eq!(memory.change(moved(-8, -8), MAXIMIZED), Save::Nothing);
        assert_eq!(memory.change(resized(1936, 1016), MAXIMIZED), Save::Nothing);
        assert_eq!(memory.take(), None);
        // The user restores it.
        assert_eq!(memory.change(resized(1000, 700), WindowState::NORMAL), Save::Later);
        assert_eq!(memory.take(), Some(Saved { maximized: Some(false), ..Saved::default() }));
    }

    #[test]
    fn hiding_the_main_window_saves_its_maximizing_at_once() {
        let mut memory = main_window();
        memory.change(moved(-8, -8), MAXIMIZED);
        assert_eq!(memory.change(Change::Closing, WindowState::HIDDEN), Save::Now);
        assert_eq!(memory.take(), Some(Saved { maximized: Some(true), ..Saved::default() }));
        // Hidden in the tray, it reports nothing new.
        assert_eq!(memory.change(resized(1936, 1016), WindowState { visible: false, ..MAXIMIZED }), Save::Nothing);
    }

    #[test]
    fn saving_changes_only_what_the_user_changed() {
        let mut placement =
            WindowPlacement { size: Some(Size { width: 500, height: 600 }), position: Some(Position { x: 10, y: 20 }) };
        Saved { size: Some(Size { width: 700, height: 800 }), ..Saved::default() }.apply_to(&mut placement);
        assert_eq!(
            placement,
            WindowPlacement { size: Some(Size { width: 700, height: 800 }), position: Some(Position { x: 10, y: 20 }) }
        );
        Saved { position: Some(Position { x: -5, y: 0 }), ..Saved::default() }.apply_to(&mut placement);
        assert_eq!(placement.position, Some(Position { x: -5, y: 0 }));
        assert_eq!(placement.size, Some(Size { width: 700, height: 800 }));
    }
}
