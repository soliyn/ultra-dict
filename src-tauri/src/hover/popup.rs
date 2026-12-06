//! The hover popup (docs/spec-v2.md, "Hover lookup", "Popup"): a small
//! window (label [`LABEL`]) beside the word, with one dictionary's article.
//!
//! It never takes focus, so the app being read keeps its caret and
//! keyboard: it is created unfocusable (`WS_EX_NOACTIVATE`) with an
//! unfocused webview, and always shown with `SW_SHOWNOACTIVATE`
//! (`win32.rs`), never through Tauri's `show`. Frameless, always on top, no
//! taskbar entry; created hidden on first use, then hidden and reused until
//! the app quits ([`close`]). `capabilities/popup.json` grants its page
//! only what it calls.
//!
//! Each word found ([`show`]) gets a sequence number and goes to the page
//! ([`SHOW_EVENT`], or kept for [`page_ready`] while the page loads), with
//! where the popup should go: [`placement`] below the word, or where it is
//! if the word is inside the popup itself (the chord over its own text,
//! which the page adds as a back step). The page renders the word, then
//! calls [`present`], which moves and shows the window, so it never shows
//! the last word's article. Hiding works the other way round: a dismissal
//! ([`dismiss`], from the hover worker) asks the page ([`HIDE_EVENT`]),
//! which blanks itself and then calls [`hide`], as × and "Open in main
//! window" do. Calls for a word older than the latest are ignored.
//!
//! The size the user gives it by its corner grip is saved to
//! `hoverPopup.size`, in logical pixels at the scale of the monitor it was
//! placed on, so it looks the same on every monitor; its position always
//! follows the word.

use std::sync::mpsc::Sender;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Runtime, State, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

use super::placement::{HEIGHT, WIDTH, placement, word_screen};
use super::{Point, Rect};
use crate::commands::HoverArticle;
use crate::library;
use crate::settings::Size;
use crate::window::{self, Rect as WindowRect};
use crate::{SharedSettings, lock_settings};

/// Label of the popup window, matched by its capability.
pub const LABEL: &str = "popup";

/// Event sent to the popup's page with the next word to show (a
/// [`PopupWord`]).
pub const SHOW_EVENT: &str = "popup-show";

/// Event asking the popup's page to blank itself and then hide the popup,
/// with the sequence number of the word to hide.
pub const HIDE_EVENT: &str = "popup-hide";

/// The app page in popup mode.
const PAGE: &str = "index.html?popup";

/// Smallest size the corner grip leaves it, in logical pixels.
const MIN_WIDTH: f64 = 240.0;
const MIN_HEIGHT: f64 = 140.0;

/// A word for the popup's page.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PopupWord {
    /// Numbers the words shown, newest highest; [`present`] and [`hide`]
    /// name the word they are for.
    pub seq: u64,
    /// Whether the popup opens afresh; otherwise the word replaces the one
    /// shown, as a back step (it was read in the popup itself).
    pub fresh: bool,
    pub article: HoverArticle,
}

/// The popup on screen, as the hover worker's dismissal rules see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    /// The word shown.
    pub seq: u64,
    /// Where the word was read, in physical screen pixels.
    pub word: Rect,
    /// The popup's rectangle, in physical screen pixels.
    pub popup: Rect,
}

/// The popup's state, managed when it is first needed.
#[derive(Default)]
struct PopupState {
    inner: Mutex<Inner>,
    /// Wakes the thread that saves the size once the popup is still.
    saver: Mutex<Option<Sender<()>>>,
}

#[derive(Default)]
struct Inner {
    /// The latest word's number.
    seq: u64,
    /// Whether the page listens for words yet.
    ready: bool,
    /// The word sent while the page was loading.
    waiting: Option<PopupWord>,
    /// The latest word, until the page presents it.
    pending: Option<Pending>,
    /// The popup on screen, if it is.
    shown: Option<Shown>,
    /// The size the app last gave it, to tell the user's resizes from it.
    placed_size: Option<PhysicalSize<u32>>,
    /// The scale of the monitor the app last placed it on.
    placed_scale: Option<f64>,
    /// A size the user gave it, not saved yet.
    unsaved_size: Option<Size>,
}

#[derive(Debug, Clone, Copy)]
struct Pending {
    seq: u64,
    word: Rect,
    /// Where it goes.
    at: WindowRect,
    /// The scale of the monitor it goes on.
    scale: f64,
    /// Whether it stays where it is instead, if it is still shown.
    stay: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn state<R: Runtime>(app: &AppHandle<R>) -> State<'_, PopupState> {
    if app.try_state::<PopupState>().is_none() {
        app.manage(PopupState::default());
    }
    app.state()
}

/// Sends `found`, read at `word` (physical screen pixels), to the popup,
/// creating the popup the first time. The page shows it once rendered.
pub(super) fn show<R: Runtime>(app: &AppHandle<R>, found: &library::HoverArticle, word: Rect) -> tauri::Result<()> {
    let window = match app.get_webview_window(LABEL) {
        Some(window) => window,
        None => create(app)?,
    };
    // Read before locking: these wait for the main thread, which takes the
    // lock for the window's events.
    let size = lock_settings(&app.state::<SharedSettings>()).get().hover_popup.size;
    let screens = window::screens(&window)?;
    let state = state(app);
    let mut inner = lock(&state.inner);
    inner.seq += 1;
    let seq = inner.seq;
    let centre = Point { x: word.left + word.width / 2, y: word.top + word.height / 2 };
    let in_place = inner.shown.is_some_and(|shown| shown.popup.contains(centre));
    let at = placement(word, size, &screens);
    let scale = word_screen(word, &screens).map_or(1.0, |screen| screen.scale);
    inner.pending = Some(Pending { seq, word, at, scale, stay: in_place });
    let payload = PopupWord { seq, fresh: !in_place, article: found.clone().into() };
    if inner.ready {
        app.emit_to(LABEL, SHOW_EVENT, payload)?;
    } else {
        inner.waiting = Some(payload);
    }
    Ok(())
}

/// Marks the popup's page as listening, and returns the word sent while it
/// was loading, if any.
pub fn page_ready<R: Runtime>(app: &AppHandle<R>) -> Option<PopupWord> {
    let state = state(app);
    let mut inner = lock(&state.inner);
    inner.ready = true;
    inner.waiting.take()
}

/// The page has rendered word `seq`: moves the popup where it goes and
/// shows it without activating it. Ignored unless `seq` is the latest word.
pub fn present<R: Runtime>(app: &AppHandle<R>, seq: u64) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let state = state(app);
    let mut inner = lock(&state.inner);
    let Some(pending) = inner.pending.filter(|pending| pending.seq == seq && seq == inner.seq) else {
        return;
    };
    inner.pending = None;
    let popup = match inner.shown {
        Some(shown) if pending.stay => shown.popup,
        _ => {
            let at = pending.at;
            inner.placed_size = Some(at.size);
            inner.placed_scale = Some(pending.scale);
            // Position first: moving to a monitor with another scale may
            // resize it. Neither waits for the main thread.
            let _ = window.set_position(at.position);
            let _ = window.set_size(at.size);
            rect_of(at)
        }
    };
    inner.shown = Some(Shown { seq, word: pending.word, popup });
    drop(inner);
    show_window(&window);
}

/// The page has blanked itself to hide word `seq` (after ×, "Open in main
/// window" or a dismissal): hides the popup. Ignored if a newer word came
/// since.
pub fn hide<R: Runtime>(app: &AppHandle<R>, seq: u64) {
    {
        let state = state(app);
        let mut inner = lock(&state.inner);
        if seq != inner.seq {
            return;
        }
        inner.shown = None;
        inner.pending = None;
    }
    hide_window(app);
    save_size(app);
}

/// Hides the popup showing word `seq` (a dismissal rule fired): at once as
/// far as [`shown`] goes, and on screen once its page has blanked itself.
/// Ignored if it isn't showing the latest word.
pub fn dismiss<R: Runtime>(app: &AppHandle<R>, seq: u64) {
    let Some(state) = app.try_state::<PopupState>() else {
        return;
    };
    let ready = {
        let mut inner = lock(&state.inner);
        if seq != inner.seq || inner.shown.is_none() {
            return;
        }
        inner.shown = None;
        inner.ready
    };
    if !ready || app.emit_to(LABEL, HIDE_EVENT, seq).is_err() {
        hide_window(app);
    }
}

/// The popup on screen, if it is.
pub fn shown<R: Runtime>(app: &AppHandle<R>) -> Option<Shown> {
    lock(&app.try_state::<PopupState>()?.inner).shown
}

/// Destroys the popup, so a hidden one doesn't keep the app running once
/// the main window is gone. Its size is saved first.
pub fn close<R: Runtime>(app: &AppHandle<R>) {
    save_size(app);
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.destroy();
    }
}

/// Creates the popup, hidden. Like the lookup window, it copies the main
/// window's configuration (see `window::main_config`).
fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<WebviewWindow<R>> {
    let main = window::main_config(app);
    let mut config = window::window_config(&main, LABEL, "Ultra Dict", PAGE.into(), (WIDTH, HEIGHT));
    config.visible = false;
    // Unfocused at creation (the webview too: by default it focuses itself
    // and activates the hidden window), and never activated by a click.
    config.focus = false;
    config.focusable = false;
    config.decorations = false;
    config.shadow = true;
    config.skip_taskbar = true;
    config.always_on_top = true;
    config.resizable = true;
    config.maximizable = false;
    config.minimizable = false;
    config.min_width = Some(MIN_WIDTH);
    config.min_height = Some(MIN_HEIGHT);
    config.max_width = None;
    config.max_height = None;
    state(app);
    let window = WebviewWindowBuilder::from_config(app, &config)?.focused(false).build()?;
    let handle = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let seq = lock(&state(&handle).inner).seq;
            dismiss(&handle, seq);
        }
        WindowEvent::Resized(size) => resized(&handle, *size),
        WindowEvent::Moved(position) => moved(&handle, *position),
        _ => {}
    });
    Ok(window)
}

/// The popup was resized (by the user's grip, or by the app): keeps the
/// dismissal rules' rectangle current, and saves a size the user gave it
/// once it is still.
fn resized<R: Runtime>(app: &AppHandle<R>, size: PhysicalSize<u32>) {
    let state = state(app);
    let by_user = {
        let mut inner = lock(&state.inner);
        let Some(shown) = &mut inner.shown else {
            return;
        };
        shown.popup.width = size.width as i32;
        shown.popup.height = size.height as i32;
        let by_user = size.width > 0 && size.height > 0 && inner.placed_size != Some(size);
        if by_user {
            let logical = size.to_logical::<f64>(inner.placed_scale.unwrap_or(1.0));
            inner.unsaved_size =
                Some(Size { width: logical.width.round() as u32, height: logical.height.round() as u32 });
        }
        by_user
    };
    if by_user {
        let mut saver = lock(&state.saver);
        let saver = saver.get_or_insert_with(|| window::spawn_saver(app.clone(), save_size));
        let _ = saver.send(());
    }
}

/// The popup moved (placed, or by a change of monitor scale).
fn moved<R: Runtime>(app: &AppHandle<R>, position: PhysicalPosition<i32>) {
    let state = state(app);
    let mut inner = lock(&state.inner);
    if let Some(shown) = &mut inner.shown {
        shown.popup.left = position.x;
        shown.popup.top = position.y;
    }
}

/// Saves the size the user gave the popup, if not saved yet.
fn save_size<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<PopupState>() else {
        return;
    };
    let Some(size) = lock(&state.inner).unsaved_size.take() else {
        return;
    };
    let settings = app.state::<SharedSettings>();
    if let Err(e) = lock_settings(&settings).update(|settings| settings.hover_popup.size = Some(size)) {
        tracing::warn!("cannot save the hover popup's size: {e}");
    }
}

fn rect_of(rect: WindowRect) -> Rect {
    Rect {
        left: rect.position.x,
        top: rect.position.y,
        width: rect.size.width as i32,
        height: rect.size.height as i32,
    }
}

/// Shows the popup without activating it, on the main thread, after the
/// moves and resizes already asked for.
fn show_window<R: Runtime>(window: &WebviewWindow<R>) {
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        let hwnd = hwnd.0 as isize;
        let _ = window.run_on_main_thread(move || super::win32::show_without_activating(hwnd));
    }
    #[cfg(not(windows))]
    let _ = window.show();
}

/// Hides the popup, on the main thread. Not through Tauri's `hide`, which
/// keeps track of a visibility that [`show_window`] bypasses.
fn hide_window<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        let hwnd = hwnd.0 as isize;
        let _ = window.run_on_main_thread(move || super::win32::hide(hwnd));
    }
    #[cfg(not(windows))]
    let _ = window.hide();
}
