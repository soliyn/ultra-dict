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
//! The worker polls the pointer every [`POLL`] while the chord is held or
//! the popup is shown. A pure [`Tracker`] decides when to read the text
//! under it (on the press, after a rest, and the retries) and which
//! readings to look up; reading goes through UI Automation (`uia.rs`), one
//! reading at a time, and the word comes from our own rules ([`word_at`]).
//! The keys pressed during a reading are handled before its word, so one
//! read after the chord was let go is dropped. Each word found goes to
//! [`look_up_word`], which the tests call directly, and on to the
//! [`popup`]. While the popup is shown, the pure
//! [`Dismissal`] decides from the same polls (the pointer and the mouse
//! buttons) when it hides, and any other key the hook sees hides it too.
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

pub use dismiss::Dismissal;
pub use tracker::{Ocr, Point, Reading, Rect, Tracker};
pub use word::{named_reading, reading, word_at};

use tauri::{AppHandle, Manager, Runtime};

use crate::library::HoverArticle;
#[cfg(windows)]
use crate::{SharedSettings, lock_settings};
use crate::{SharedLibrary, lock_library};

#[cfg(windows)]
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use crate::hotkey::{ChordEvent, HotkeyError};

/// How often the worker reads the pointer while the chord is held or the
/// popup is shown.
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
    look_up_first(app, [(word.to_owned(), rect)], |_, _| true)
}

/// Looks up each of `words` (with their rectangles) in turn, as
/// [`look_up_word`] does one, and shows the first a dictionary has if
/// `wanted` still wants it then (it may be stale by now). Returns what was
/// shown.
fn look_up_first<R: Runtime>(
    app: &AppHandle<R>,
    words: impl IntoIterator<Item = (String, Rect)>,
    wanted: impl FnOnce(&str, Rect) -> bool,
) -> Result<Option<HoverArticle>, String> {
    for (word, rect) in words {
        let found = {
            let state = app.state::<SharedLibrary>();
            let library = lock_library(&state);
            library.hover_article(&word).map_err(|e| e.to_string())?
        };
        let Some(found) = found else {
            tracing::debug!("hover lookup: no article for {word:?}");
            continue;
        };
        if !wanted(&word, rect) {
            tracing::debug!("hover lookup: {word:?} came too late");
            return Ok(None);
        }
        tracing::debug!(
            "hover lookup: {:?} from {:?} at {rect:?}",
            found.headword,
            found.section.dictionary_title
        );
        if let Err(e) = popup::show(app, &found, rect) {
            tracing::error!("cannot show the hover popup: {e}");
        }
        return Ok(Some(found));
    }
    Ok(None)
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
            run(&events, &mut Worker { app, reader, recogniser: None, recogniser_tried: false });
        })
        .map_err(|e| HotkeyError::Failed(e.to_string()))?;
    match started.recv() {
        Ok(result) => result.map_err(HotkeyError::Failed),
        Err(_) => Err(HotkeyError::Failed("the hover lookup stopped while starting".into())),
    }
}

/// What the worker's loop works on: the system and the app.
#[cfg(windows)]
struct Worker<R: Runtime> {
    app: AppHandle<R>,
    reader: uia::Reader,
    /// The OCR engines, set up the first time a press needs them, so a
    /// language added since the last press is read.
    recogniser: Option<recognise::Recogniser>,
    /// Whether this press has tried to set them up already.
    recogniser_tried: bool,
}

#[cfg(windows)]
impl<R: Runtime> Worker<R> {
    fn read(&self, at: Point) -> Reading {
        self.reader.read(at)
    }

    /// The chord is pressed: the OCR engines are set up afresh the first
    /// time this press needs them.
    fn pressed(&mut self) {
        self.recogniser = None;
        self.recogniser_tried = false;
    }

    /// Reads the screen as `ocr` asks; returns the words to try there, in
    /// order, with their boxes.
    fn words_on_screen(&mut self, ocr: &Ocr) -> Vec<(String, Rect)> {
        if !std::mem::replace(&mut self.recogniser_tried, true) {
            self.recogniser =
                recognise::Recogniser::new().inspect_err(|e| tracing::warn!("hover lookup: {e}")).ok();
        }
        let Some(recogniser) = &self.recogniser else {
            return Vec::new();
        };
        let started = Instant::now();
        let readings = recogniser.read(ocr.at);
        let candidates = ocr::candidates(&readings, ocr.at, ocr.text.as_deref());
        tracing::trace!("hover OCR at {:?}: {candidates:?} in {:?}", ocr.at, started.elapsed());
        candidates
    }

    /// Looks up the first of `words` a dictionary has, as
    /// [`look_up_first`] does.
    fn look_up(&self, words: impl IntoIterator<Item = (String, Rect)>, wanted: impl FnOnce(&str, Rect) -> bool) {
        if let Err(e) = look_up_first(&self.app, words, wanted) {
            tracing::error!("hover lookup failed: {e}");
        }
    }

    fn shown(&self) -> Option<popup::Shown> {
        popup::shown(&self.app)
    }

    fn dismiss(&self, seq: u64) {
        popup::dismiss(&self.app, seq);
    }
}

/// The worker's loop, until `events` closes: waits for the chord, then
/// polls the pointer while it is held, reading where the [`Tracker`] says
/// and looking up each new word; and while the popup is shown, hides it
/// when the [`Dismissal`] rules or another key say so.
#[cfg(windows)]
fn run<R: Runtime>(events: &Receiver<ChordEvent>, worker: &mut Worker<R>) {
    let mut tracker = Tracker::new();
    // The dismissal rules of the word shown, by its number.
    let mut dismissal: Option<(u64, Dismissal)> = None;
    loop {
        let event = if tracker.held() || worker.shown().is_some() {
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
        let Some(mut pointer) = win32::pointer() else {
            continue;
        };
        let mut next = match event {
            Some(event) => on_event(event, &mut tracker, pointer, worker),
            None => tracker.tick(Instant::now(), pointer),
        };
        // One reading at a time; a retry due at once follows straight on.
        while let Some(at) = next {
            let started = Instant::now();
            let reading = worker.read(at);
            tracing::trace!("hover reading at {at:?}: {reading:?} in {:?}", started.elapsed());
            // The keys pressed meanwhile come first: a word read after the
            // chord was let go is dropped.
            pointer = win32::pointer().unwrap_or(pointer);
            let Ok(mut queued) = catch_up(events, &mut tracker, pointer, worker) else {
                return;
            };
            if let Some((word, rect)) = tracker.read(Instant::now(), at, pointer, reading) {
                worker.look_up([(word, rect)], |_, _| true);
            } else if let Some(ocr) = tracker.take_ocr()
                && ocr_enabled(&worker.app)
            {
                // OCR runs here, at once; the retries resume after it.
                let words = worker.words_on_screen(&ocr);
                pointer = win32::pointer().unwrap_or(pointer);
                match catch_up(events, &mut tracker, pointer, worker) {
                    Ok(more) => queued = more.or(queued),
                    Err(Disconnected) => return,
                }
                // The first word a dictionary has goes through the tracker
                // like a UI Automation word, so a stale one is dropped.
                worker.look_up(words, |word, rect| {
                    let reading = Reading::Word { word: word.to_owned(), rect };
                    tracker.read(Instant::now(), ocr.at, pointer, reading).is_some()
                });
            }
            next = queued.or_else(|| tracker.tick(Instant::now(), pointer));
        }
        let Some(shown) = worker.shown() else {
            dismissal = None;
            continue;
        };
        let button = win32::button_down();
        let rules = match &mut dismissal {
            Some((seq, rules)) if *seq == shown.seq => rules,
            _ => &mut dismissal.insert((shown.seq, Dismissal::new(shown.word, button))).1,
        };
        if rules.poll(Instant::now(), pointer, shown.popup, tracker.held(), button) {
            worker.dismiss(shown.seq);
        }
    }
}

/// The hook let go of the worker: its channel closed.
#[cfg(windows)]
struct Disconnected;

/// Handles the events that came while reading, in order. Returns where to
/// read next if one of them says so.
#[cfg(windows)]
fn catch_up<R: Runtime>(
    events: &Receiver<ChordEvent>,
    tracker: &mut Tracker,
    pointer: Point,
    worker: &mut Worker<R>,
) -> Result<Option<Point>, Disconnected> {
    let mut next = None;
    loop {
        match events.try_recv() {
            Ok(event) => next = on_event(event, tracker, pointer, worker).or(next),
            Err(TryRecvError::Empty) => return Ok(next),
            Err(TryRecvError::Disconnected) => return Err(Disconnected),
        }
    }
}

/// Handles one event from the hook; returns where to read, if anywhere.
#[cfg(windows)]
fn on_event<R: Runtime>(
    event: ChordEvent,
    tracker: &mut Tracker,
    pointer: Point,
    worker: &mut Worker<R>,
) -> Option<Point> {
    if event != ChordEvent::OtherKey {
        tracing::debug!("hover chord {event:?}");
    }
    match event {
        ChordEvent::Pressed => {
            worker.pressed();
            tracker.press(Instant::now(), pointer)
        }
        ChordEvent::Released => {
            tracker.release();
            None
        }
        ChordEvent::OtherKey => {
            // Any other key hides the popup (it still reaches the app).
            if let Some(shown) = worker.shown() {
                worker.dismiss(shown.seq);
            }
            tracker.tick(Instant::now(), pointer)
        }
    }
}
