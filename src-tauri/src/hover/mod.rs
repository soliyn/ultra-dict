//! Hover lookup (docs/spec-v2.md, "Hover lookup"): holding a modifier chord
//! with the pointer on a word in any app looks the word up.
//!
//! The chord is caught by [`ActiveHover`](crate::hotkey::ActiveHover): while
//! hover lookup is on, the shared keyboard hook feeds a
//! [`ChordDetector`](crate::hotkey::ChordDetector), and its presses and
//! releases reach the hover worker started here, one per apply. The worker
//! ends when the hook lets go (its channel closes). An error from
//! [`start_worker`] becomes the hover status's `failed` reason.
//!
//! The worker polls the pointer every [`POLL`] while the chord is held. A
//! pure [`Tracker`] decides when to read the text under it (on the press,
//! after a rest, and the retries) and which readings to look up; reading
//! goes through UI Automation (`uia.rs`, the only file using the `windows`
//! crate), one reading at a time, and the word comes from our own rules
//! ([`word_at`]). Each word found goes to [`look_up_word`], which the tests
//! call directly.

mod tracker;
#[cfg(windows)]
mod uia;
mod word;

pub use tracker::{Point, Reading, Rect, Tracker};
pub use word::word_at;

use tauri::{AppHandle, Manager, Runtime};

use crate::library::HoverArticle;
use crate::{SharedLibrary, lock_library};

#[cfg(windows)]
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use crate::hotkey::{ChordEvent, HotkeyError};

/// How often the worker reads the pointer while the chord is held.
#[cfg(windows)]
const POLL: Duration = Duration::from_millis(50);

/// Looks up `word`, read under the pointer at `rect` (physical screen
/// pixels), and shows what it finds beside it: the first dictionary's
/// article for the word, matched exactly (see
/// [`Library::hover_article`](crate::library::Library::hover_article)).
/// Nothing is shown, and an open popup stays, if no dictionary has it.
/// Never recorded in the recent lookups. Returns what was shown.
pub fn look_up_word<R: Runtime>(
    app: &AppHandle<R>,
    word: &str,
    rect: Rect,
) -> Result<Option<HoverArticle>, String> {
    let found = {
        let state = app.state::<SharedLibrary>();
        let library = lock_library(&state);
        library.hover_article(word).map_err(|e| e.to_string())?
    };
    match &found {
        Some(found) => show(app, found, rect),
        None => tracing::debug!("hover lookup: no article for {word:?}"),
    }
    Ok(found)
}

/// Shows `found` beside the word at `rect`.
///
/// A stand-in until the popup (#81), which replaces this function: it only
/// logs what the popup would show.
fn show<R: Runtime>(app: &AppHandle<R>, found: &HoverArticle, rect: Rect) {
    let _ = app;
    tracing::debug!(
        "hover lookup: {:?} from {:?} at {rect:?}",
        found.headword,
        found.section.dictionary_title
    );
}

/// Starts the hover worker on its own thread, fed the chord's `events`.
/// Returns once UI Automation is ready there, or why it can't run.
#[cfg(windows)]
pub(crate) fn start_worker<R: Runtime>(
    app: &AppHandle<R>,
    events: Receiver<ChordEvent>,
) -> Result<(), HotkeyError> {
    let app = app.clone();
    let (ready, started) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("hover".into())
        .spawn(move || {
            let reader = match uia::Reader::new() {
                Ok(reader) => reader,
                Err(e) => {
                    let _ = ready.send(Err(e));
                    return;
                }
            };
            let _ = ready.send(Ok(()));
            run(&events, |at| reader.read(at), |word, rect| {
                if let Err(e) = look_up_word(&app, &word, rect) {
                    tracing::error!("hover lookup failed: {e}");
                }
            });
        })
        .map_err(|e| HotkeyError::Failed(e.to_string()))?;
    match started.recv() {
        Ok(result) => result.map_err(HotkeyError::Failed),
        Err(_) => Err(HotkeyError::Failed("the hover lookup stopped while starting".into())),
    }
}

/// The worker's loop, until `events` closes: waits for the chord, then
/// polls the pointer while it is held, reading with `read` where the
/// [`Tracker`] says and handing each new word to `look_up`.
#[cfg(windows)]
fn run(
    events: &Receiver<ChordEvent>,
    mut read: impl FnMut(Point) -> Reading,
    mut look_up: impl FnMut(String, Rect),
) {
    let mut tracker = Tracker::new();
    loop {
        let event = if tracker.held() {
            match events.recv_timeout(POLL) {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match events.recv() {
                Ok(event) => Some(event),
                Err(_) => return,
            }
        };
        if let Some(event) = event {
            tracing::debug!("hover chord {event:?}");
        }
        let Some(pointer) = uia::pointer() else {
            continue;
        };
        let mut next = match event {
            Some(ChordEvent::Pressed) => tracker.press(Instant::now(), pointer),
            Some(ChordEvent::Released) => {
                tracker.release();
                None
            }
            None => tracker.tick(Instant::now(), pointer),
        };
        // One reading at a time; a retry due at once follows straight on.
        while let Some(at) = next {
            let started = Instant::now();
            let reading = read(at);
            tracing::trace!("hover reading at {at:?}: {reading:?} in {:?}", started.elapsed());
            let pointer = uia::pointer().unwrap_or(pointer);
            if let Some((word, rect)) = tracker.read(Instant::now(), at, pointer, reading) {
                look_up(word, rect);
            }
            match events.try_recv() {
                Ok(ChordEvent::Pressed) => next = tracker.press(Instant::now(), pointer),
                Ok(ChordEvent::Released) => {
                    tracker.release();
                    next = None;
                }
                Err(TryRecvError::Empty) => next = tracker.tick(Instant::now(), pointer),
                Err(TryRecvError::Disconnected) => return,
            }
        }
    }
}
