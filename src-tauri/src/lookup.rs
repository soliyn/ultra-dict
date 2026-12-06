//! The clipboard lookup and its window (docs/spec-v1.md, "Clipboard hotkey,
//! lookup window and tray").
//!
//! [`look_up_text`] is the one entry point: the hotkey calls it with the
//! clipboard's text, and so do the tests. It turns the text into a query,
//! looks it up as the main window would (the first search result, recorded
//! in the recent lookups if there is one), and shows the word in the
//! lookup window.
//!
//! The lookup window (label [`LABEL`]) also shows the main window's word
//! on Pop out ([`pop_out`]). It is created on first use, then hidden (by
//! Esc, ×, or "Open in main window", each through its page, which blanks
//! itself first; see [`hide`]) and shown again until the app quits. It
//! loads the app's page as `index.html?lookup=<word>`, which renders the
//! article view; later words reach it as [`LOOKUP_EVENT`]s, or wait for
//! [`page_ready`] while the page is still loading. It opens where
//! [`placement`] says, and remembers where the user moves and resizes it
//! (saved to the settings file by [`save_placement`]). Its "Open in main
//! window" is [`open_in_main_window`].
//! `capabilities/lookup.json` grants it only what that view needs.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use serde::Serialize;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalRect, PhysicalSize, Runtime,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use crate::window::{self, MAIN_LABEL};
use crate::settings::{LookupWindowPlacement, Position, Size};
use crate::{SharedLibrary, SharedSettings, lock_library, lock_settings};

/// Label of the lookup window, matched by its capability.
pub const LABEL: &str = "lookup";

/// Event sent to the lookup window with the next word to show (a string).
pub const LOOKUP_EVENT: &str = "lookup";

/// Event asking the lookup window's page to hide the window (on ×): it
/// blanks itself first, so the next word doesn't open on this one's article.
pub const HIDE_EVENT: &str = "lookup-hide";

/// Event asking the main window to open a word in its active tab, sent by
/// "Open in main window" (`{ headword, record }`, see [`open_in_main_window`]).
pub const OPEN_IN_MAIN_EVENT: &str = "open-in-main";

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

/// Shows `word`, the main window's, in the lookup window (its Pop out).
/// Not recorded: it was when the main window looked it up.
pub fn pop_out<R: Runtime>(app: &AppHandle<R>, word: &str) -> Result<(), String> {
    show(app, word).map_err(|e| format!("cannot open the lookup window: {e}"))
}

/// Turns copied text into a query: trimmed of spaces, punctuation and
/// quotes at both ends, inner whitespace collapsed to single spaces. `None`
/// for text that isn't a word or short phrase: empty, over
/// [`MAX_QUERY_CHARS`], or with a line break.
fn query_from(text: &str) -> Option<String> {
    let text = text.trim();
    if text.contains(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']) {
        return None;
    }
    let query = trim_edges(text).split_whitespace().collect::<Vec<_>>().join(" ");
    (!query.is_empty() && query.chars().count() <= MAX_QUERY_CHARS).then_some(query)
}

/// `text` without the whitespace, Unicode punctuation and backticks at
/// either end. Shared by clipboard queries and the hover lookup's word
/// rules (`hover::word_at`).
pub(crate) fn trim_edges(text: &str) -> &str {
    static EDGES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)^[\p{P}`\s]*(.*?)[\p{P}`\s]*$").expect("valid pattern"));
    match EDGES.captures(text).and_then(|c| c.get(1)) {
        Some(inner) => inner.as_str(),
        None => text,
    }
}

/// Shows `word` in the lookup window, creating it the first time, and
/// brings the window to the front with focus.
fn show<R: Runtime>(app: &AppHandle<R>, word: &str) -> tauri::Result<()> {
    let window = match app.get_webview_window(LABEL) {
        Some(window) => {
            send_word(app, word)?;
            // The page retitles it too, but only once it has rendered.
            window.set_title(word)?;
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

/// Creates the lookup window, hidden, on `word`. Like a pop-out, it copies
/// the main window's configuration (see `window::main_config`).
fn create<R: Runtime>(app: &AppHandle<R>, word: &str) -> tauri::Result<WebviewWindow<R>> {
    let main = window::main_config(app);
    let mut config = window::window_config(&main, LABEL, word, page_path(word), (WIDTH, HEIGHT));
    config.visible = false; // shown once placed
    app.manage(LookupState::default());
    let window = WebviewWindowBuilder::from_config(app, &config)?.build()?;
    let (handle, this) = (app.clone(), window.clone());
    window.on_window_event(move |event| {
        // × hides it like Esc: it is reused until the app quits.
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            hide(&handle);
        }
        track_placement(&handle, &this, event);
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
    lock(&app.state::<LookupState>().tracker).placed(rect);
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

/// The window's state when it reports a move or resize.
#[derive(Debug, Clone, Copy)]
struct Shown {
    visible: bool,
    minimized: bool,
    maximized: bool,
}

/// What the user changed since the last save: each `None` if unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct PendingPlacement {
    size: Option<Size>,
    position: Option<Position>,
}

/// Tells the user's moves and resizes of the lookup window from the app's
/// own placement and from minimising or maximising, and keeps them until
/// they are saved.
#[derive(Debug, Default)]
struct Tracker {
    /// Where the app last put the window.
    placed: Option<Rect>,
    pending: PendingPlacement,
}

/// Where Windows reports a minimised window to be.
const MINIMIZED_AT: i32 = -32000;

impl Tracker {
    /// Notes that the app put the window at `rect`.
    fn placed(&mut self, rect: Rect) {
        self.placed = Some(rect);
    }

    /// Notes a move; `true` if it was the user's.
    fn moved(&mut self, position: PhysicalPosition<i32>, shown: Shown) -> bool {
        let user = Self::by_user(shown)
            && position.x > MINIMIZED_AT
            && self.placed.is_none_or(|placed| placed.position != position);
        if user {
            self.pending.position = Some(Position { x: position.x, y: position.y });
        }
        user
    }

    /// Notes a resize; `true` if it was the user's.
    fn resized(&mut self, size: PhysicalSize<u32>, shown: Shown) -> bool {
        let user = Self::by_user(shown)
            && size.width > 0
            && size.height > 0
            && self.placed.is_none_or(|placed| placed.size != size);
        if user {
            self.pending.size = Some(Size { width: size.width, height: size.height });
        }
        user
    }

    /// Only a visible window in its normal state is moved by the user: the
    /// app places it while hidden.
    fn by_user(shown: Shown) -> bool {
        shown.visible && !shown.minimized && !shown.maximized
    }

    /// The changes not saved yet, if any; they count as saved from now on.
    fn take(&mut self) -> Option<PendingPlacement> {
        let pending = std::mem::take(&mut self.pending);
        (pending != PendingPlacement::default()).then_some(pending)
    }
}

/// How long the window must stay still before its placement is saved.
const SAVE_DELAY: Duration = Duration::from_millis(500);

/// The lookup window's state, managed when the window is first created.
#[derive(Default)]
struct LookupState {
    tracker: Mutex<Tracker>,
    /// Wakes the thread that saves the placement once the window is still.
    saver: Mutex<Option<Sender<()>>>,
    page: Mutex<Page>,
}

/// Whether the window's page listens for words yet, and the words sent
/// before it did. The first word travels in the page's URL.
#[derive(Default)]
struct Page {
    ready: bool,
    waiting: Vec<String>,
}

/// Sends `word` to the lookup window's page, or keeps it for the page to
/// take with [`page_ready`] if it is still loading.
fn send_word<R: Runtime>(app: &AppHandle<R>, word: &str) -> tauri::Result<()> {
    let state = app.state::<LookupState>();
    let mut page = lock(&state.page);
    if page.ready {
        app.emit_to(LABEL, LOOKUP_EVENT, word)
    } else {
        page.waiting.push(word.to_owned());
        Ok(())
    }
}

/// Hides the lookup window, as × does: saves its placement, then has its
/// page hide it ([`HIDE_EVENT`]), or hides it at once while the page isn't
/// listening yet.
pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    save_placement(app);
    let ready = app.try_state::<LookupState>().is_some_and(|state| lock(&state.page).ready);
    if !ready || app.emit_to(LABEL, HIDE_EVENT, ()).is_err() {
        let _ = window.hide();
    }
}

/// Marks the lookup window's page as listening for words, and returns
/// those sent while it was loading, oldest first.
pub fn page_ready<R: Runtime>(app: &AppHandle<R>) -> Vec<String> {
    let Some(state) = app.try_state::<LookupState>() else {
        return Vec::new();
    };
    let mut page = lock(&state.page);
    page.ready = true;
    std::mem::take(&mut page.waiting)
}

/// The [`OPEN_IN_MAIN_EVENT`] payload.
#[derive(Clone, Serialize)]
struct OpenInMain<'a> {
    headword: &'a str,
    /// Whether to record it as a lookup: not when it has no article, as
    /// copied text that found nothing stays out of the recent lookups.
    record: bool,
}

/// Shows, unminimises and focuses the main window, even from the tray, and
/// asks it to open `word` in its active tab (as [`OPEN_IN_MAIN_EVENT`]).
pub fn open_in_main_window<R: Runtime>(app: &AppHandle<R>, word: &str) -> Result<(), String> {
    let found = {
        let state = app.state::<SharedLibrary>();
        let library = lock_library(&state);
        !library.article(word).map_err(|e| e.to_string())?.sections.is_empty()
    };
    crate::tray::show_main(app);
    app.emit_to(MAIN_LABEL, OPEN_IN_MAIN_EVENT, OpenInMain { headword: word, record: found })
        .map_err(|e| format!("cannot open the main window: {e}"))
}

/// Tracks the user's moves and resizes of `window` and saves them: once it
/// has been still for [`SAVE_DELAY`], and at once when it loses focus (as
/// when it is hidden).
fn track_placement<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, event: &WindowEvent) {
    let state = app.state::<LookupState>();
    let shown = || Shown {
        visible: window.is_visible().unwrap_or(false),
        minimized: window.is_minimized().unwrap_or(false),
        maximized: window.is_maximized().unwrap_or(false),
    };
    let changed = match event {
        WindowEvent::Moved(position) => lock(&state.tracker).moved(*position, shown()),
        WindowEvent::Resized(size) => lock(&state.tracker).resized(*size, shown()),
        WindowEvent::Focused(false) => {
            save_placement(app);
            false
        }
        _ => false,
    };
    if changed {
        let mut saver = lock(&state.saver);
        let saver = saver.get_or_insert_with(|| spawn_saver(app.clone()));
        let _ = saver.send(());
    }
}

/// Starts the thread that saves the placement [`SAVE_DELAY`] after the last
/// change it is told of.
fn spawn_saver<R: Runtime>(app: AppHandle<R>) -> Sender<()> {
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
            save_placement(&app);
        }
    });
    send
}

/// Saves the user's unsaved moves and resizes of the lookup window to the
/// settings file. Called when the window is still or loses focus, and when
/// the app quits.
pub fn save_placement<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<LookupState>() else {
        return;
    };
    let Some(pending) = lock(&state.tracker).take() else {
        return;
    };
    let settings = app.state::<SharedSettings>();
    let mut settings = lock_settings(&settings);
    let saved = settings.update(|settings| {
        let placement = &mut settings.lookup_window;
        placement.size = pending.size.or(placement.size);
        placement.position = pending.position.or(placement.position);
    });
    if let Err(e) = saved {
        tracing::warn!("cannot save the lookup window's placement: {e}");
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Destroys the lookup window, so a hidden one doesn't keep the app
/// running once the main window is gone. Its placement is saved first.
pub fn close<R: Runtime>(app: &AppHandle<R>) {
    save_placement(app);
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

    const SHOWN: Shown = Shown { visible: true, minimized: false, maximized: false };

    /// A tracker for a window placed by the app at (710, 240), 500x600.
    fn placed_tracker() -> Tracker {
        let mut tracker = Tracker::default();
        tracker.placed(rect(710, 240, 500, 600));
        tracker
    }

    #[test]
    fn a_move_by_the_user_is_remembered_and_a_resize_separately() {
        let mut tracker = placed_tracker();
        assert!(tracker.resized(PhysicalSize::new(700, 650), SHOWN));
        assert_eq!(
            tracker.take(),
            Some(PendingPlacement { size: Some(Size { width: 700, height: 650 }), position: None }),
            "the position stays unset until the window is moved"
        );
        assert_eq!(tracker.take(), None, "taken once");
        assert!(tracker.moved(PhysicalPosition::new(20, 30), SHOWN));
        assert!(tracker.moved(PhysicalPosition::new(-25, 35), SHOWN));
        assert_eq!(
            tracker.take(),
            Some(PendingPlacement { size: None, position: Some(Position { x: -25, y: 35 }) }),
            "the last position"
        );
    }

    #[test]
    fn the_apps_own_placement_is_not_remembered() {
        let mut tracker = Tracker::default();
        let hidden = Shown { visible: false, ..SHOWN };
        // Created hidden, then placed, maybe resized by a change of scale on the way.
        assert!(!tracker.moved(PhysicalPosition::new(100, 100), hidden));
        assert!(!tracker.resized(PhysicalSize::new(750, 900), hidden));
        tracker.placed(rect(710, 240, 500, 600));
        // Shown: events reporting the placement itself.
        assert!(!tracker.moved(PhysicalPosition::new(710, 240), SHOWN));
        assert!(!tracker.resized(PhysicalSize::new(500, 600), SHOWN));
        assert_eq!(tracker.take(), None);
    }

    #[test]
    fn minimising_and_maximising_are_not_remembered() {
        let mut tracker = placed_tracker();
        let minimized = Shown { minimized: true, ..SHOWN };
        assert!(!tracker.moved(PhysicalPosition::new(-32000, -32000), minimized));
        assert!(!tracker.resized(PhysicalSize::new(0, 0), minimized));
        // Some events come before the window reports itself minimised.
        assert!(!tracker.moved(PhysicalPosition::new(-32000, -32000), SHOWN));
        assert!(!tracker.resized(PhysicalSize::new(0, 0), SHOWN));
        let maximized = Shown { maximized: true, ..SHOWN };
        assert!(!tracker.moved(PhysicalPosition::new(-8, -8), maximized));
        assert!(!tracker.resized(PhysicalSize::new(1920, 1000), maximized));
        assert_eq!(tracker.take(), None);
    }
}
