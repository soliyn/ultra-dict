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
//! The worker's loop is `worker.rs`, generic over a `Port` so its tests
//! drive it on every platform; `Worker` here is its Windows adapter. It
//! polls the pointer every 50 ms while the chord is held or the
//! popup is shown. A pure [`Tracker`] decides when to read the text under
//! it (on the press, after a rest, and the retries) and which readings to
//! look up; reading goes through UI Automation (`uia.rs`), one reading at a
//! time, and the word comes from our own rules ([`word_at`]). The keys
//! pressed during a reading are handled before its word, so one read after
//! the chord was let go is dropped. Each word a dictionary has goes to the
//! [`popup`], as [`look_up_word`] (which the tests call directly) does.
//! While the popup is shown, the pure [`Dismissal`] decides from the same
//! polls (the pointer and the mouse buttons) when it hides, and any other
//! key the hook sees hides it too.
//!
//! Where UI Automation's first reading at a spot finds no word, the
//! [`Tracker`] calls for the OCR fallback once ([`Tracker::take_ocr`]),
//! which runs at once on the worker (UI Automation's retries resume after
//! it): `recognise.rs` captures a band around the pointer and runs Windows'
//! OCR engines (set up afresh the first time each press needs them), the
//! pure `ocr.rs` picks the words to try from their readings, and the first
//! that a dictionary has goes back through the `Tracker` like a UI
//! Automation word. Whether OCR runs at all is [`ocr_enabled`].
//! `uia.rs`, `recognise.rs` and `win32.rs` are the only files using the
//! `windows` crate.

mod dismiss;
// Used by the Windows worker only, and by its tests everywhere.
#[cfg_attr(not(windows), allow(dead_code))]
mod ocr;
mod placement;
pub mod popup;
#[cfg(windows)]
mod recognise;
mod tracker;
#[cfg(windows)]
mod uia;
#[cfg(windows)]
mod win32;
mod word;
// Run by the Windows worker only, and by its tests everywhere.
#[cfg_attr(not(windows), allow(dead_code))]
mod worker;

use dismiss::Dismissal;
use tracker::Tracker;
pub use tracker::{Ocr, Point, Reading, Rect};
pub use word::{named_reading, reading, word_at};

use tauri::{AppHandle, Manager, Runtime};

use crate::library::HoverArticle;
#[cfg(windows)]
use crate::{SharedSettings, lock_settings};
use crate::{SharedLibrary, lock_library};

#[cfg(windows)]
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
#[cfg(windows)]
use std::time::Instant;

#[cfg(windows)]
use crate::hotkey::{ChordEvent, HotkeyError};
#[cfg(windows)]
use worker::{Next, POLL, Port, Wait};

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
    let found = find(app, word)?;
    if let Some(found) = &found {
        show(app, found, rect);
    }
    Ok(found)
}

/// The first dictionary's article for `word`, if any.
fn find<R: Runtime>(app: &AppHandle<R>, word: &str) -> Result<Option<HoverArticle>, String> {
    let state = app.state::<SharedLibrary>();
    let library = lock_library(&state);
    let found = library.hover_article(word).map_err(|e| e.to_string())?;
    if found.is_none() {
        tracing::debug!("hover lookup: no article for {word:?}");
    }
    Ok(found)
}

/// Shows `found`, read at `rect`, in the popup.
fn show<R: Runtime>(app: &AppHandle<R>, found: &HoverArticle, rect: Rect) {
    tracing::debug!("hover lookup: {:?} from {:?} at {rect:?}", found.headword, found.section.dictionary_title);
    if let Err(e) = popup::show(app, found, rect) {
        tracing::error!("cannot show the hover popup: {e}");
    }
}

/// Whether the hover lookup reads the screen where UI Automation finds no
/// word (docs/spec-v2.md, "OCR fallback"): the saved `hoverLookup.ocr`,
/// read each time, so turning it off or on needs no apply.
#[cfg(windows)]
fn ocr_enabled<R: Runtime>(app: &AppHandle<R>) -> bool {
    lock_settings(&app.state::<SharedSettings>()).get().hover_lookup.ocr
}

/// The display names of the installed OCR languages among the user's
/// Windows languages, in the user's order: the languages the OCR fallback
/// reads. Empty off Windows.
pub fn ocr_languages() -> Vec<String> {
    #[cfg(windows)]
    {
        recognise::languages()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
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
            worker::run(&mut Worker { app, events, reader, recogniser: None, recogniser_tried: false });
        })
        .map_err(|e| HotkeyError::Failed(e.to_string()))?;
    match started.recv() {
        Ok(result) => result.map_err(HotkeyError::Failed),
        Err(_) => Err(HotkeyError::Failed("the hover lookup stopped while starting".into())),
    }
}

/// The worker loop's Windows [`Port`]: the hook's events, the system and
/// the app.
#[cfg(windows)]
struct Worker<R: Runtime> {
    app: AppHandle<R>,
    events: Receiver<ChordEvent>,
    reader: uia::Reader,
    /// The OCR engines, set up the first time a press needs them, so a
    /// language added since the last press is read.
    recogniser: Option<recognise::Recogniser>,
    /// Whether this press has tried to set them up already.
    recogniser_tried: bool,
}

#[cfg(windows)]
impl<R: Runtime> Port for Worker<R> {
    type Found = HoverArticle;

    fn event(&mut self, wait: Wait) -> Next {
        let event = match wait {
            Wait::Forever => self.events.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Wait::Poll => self.events.recv_timeout(POLL),
            Wait::Peek => self.events.try_recv().map_err(|e| match e {
                TryRecvError::Empty => RecvTimeoutError::Timeout,
                TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
            }),
        };
        match event {
            Ok(event) => Next::Event(event),
            Err(RecvTimeoutError::Timeout) => Next::Nothing,
            Err(RecvTimeoutError::Disconnected) => Next::Closed,
        }
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn pointer(&mut self) -> Option<Point> {
        win32::pointer()
    }

    fn button_down(&mut self) -> bool {
        win32::button_down()
    }

    fn read(&mut self, at: Point) -> Reading {
        self.reader.read(at)
    }

    fn pressed(&mut self) {
        self.recogniser = None;
        self.recogniser_tried = false;
    }

    fn ocr_enabled(&mut self) -> bool {
        ocr_enabled(&self.app)
    }

    fn read_screen(&mut self, ocr: &Ocr) -> Vec<(String, Rect)> {
        if !std::mem::replace(&mut self.recogniser_tried, true) {
            self.recogniser =
                recognise::Recogniser::new().inspect_err(|e| tracing::warn!("hover lookup: {e}")).ok();
        }
        let Some(recogniser) = &self.recogniser else {
            return Vec::new();
        };
        let started = Instant::now();
        let candidates = ocr::candidates(&recogniser.read(ocr.at), ocr.at, ocr.text.as_deref());
        tracing::trace!("hover OCR at {:?}: {candidates:?} in {:?}", ocr.at, started.elapsed());
        candidates
    }

    fn find(&mut self, word: &str) -> Result<Option<HoverArticle>, String> {
        find(&self.app, word)
    }

    fn show(&mut self, found: &HoverArticle, rect: Rect) {
        show(&self.app, found, rect);
    }

    fn shown(&mut self) -> Option<popup::Shown> {
        popup::shown(&self.app)
    }

    fn dismiss(&mut self, seq: u64) {
        popup::dismiss(&self.app, seq);
    }
}
