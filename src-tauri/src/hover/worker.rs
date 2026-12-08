//! The hover worker's loop (docs/spec-v2.md, "How it's built"): waits for
//! the chord, then polls the pointer while it is held, reading where the
//! [`Tracker`] says and looking up each new word; and while the popup is
//! shown, hides it when the [`Dismissal`] rules or another key say so.
//!
//! Everything it touches goes through a [`Port`]: the chord's events, the
//! clock, the pointer and mouse buttons, UI Automation, OCR, the library
//! and the popup. The Windows adapter is `Worker` in `mod.rs`; the tests
//! here drive the loop through a scripted one, on every platform.
//!
//! The loop's own rules, which the `Tracker` and `Dismissal` can't hold:
//! - one reading at a time; the keys pressed meanwhile are handled before
//!   its word, so a word read after the chord was let go is dropped;
//! - the pointer is read again after each reading and after OCR;
//! - OCR runs only when a reading gave no word, the `Tracker` calls for it
//!   and the setting is on; UI Automation's retries resume after it;
//! - of the words OCR gives, the first a dictionary has goes through the
//!   `Tracker` like a UI Automation word, so a stale one is dropped. Only
//!   that word counts as the last one looked up (a UI Automation word
//!   counts whether or not a dictionary has it);
//! - each word shown gets fresh dismissal rules; any other key hides it.

use std::time::{Duration, Instant};

use super::popup::Shown;
use super::{Dismissal, Ocr, Point, Reading, Rect, Tracker};
use crate::hotkey::ChordEvent;

/// How often the worker reads the pointer while the chord is held or the
/// popup is shown.
pub const POLL: Duration = Duration::from_millis(50);

/// How long [`Port::event`] may wait for the next chord event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// Until one comes (nothing to poll).
    Forever,
    /// At most [`POLL`].
    Poll,
    /// Not at all: only one already waiting.
    Peek,
}

/// What [`Port::event`] gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Event(ChordEvent),
    /// None came in the time allowed.
    Nothing,
    /// The hook let go of the worker: the loop ends.
    Closed,
}

/// What the loop works on: the system and the app.
pub trait Port {
    /// What a dictionary found for a word.
    type Found;

    /// The next event from the hook, waiting as `wait` allows.
    fn event(&mut self, wait: Wait) -> Next;
    fn now(&self) -> Instant;
    /// The pointer, in physical screen pixels, if it can be read.
    fn pointer(&mut self) -> Option<Point>;
    /// Whether a mouse button is down.
    fn button_down(&mut self) -> bool;
    /// Reads the text under `at` through UI Automation.
    fn read(&mut self, at: Point) -> Reading;
    /// The chord was pressed: OCR is set up afresh the first time this
    /// press needs it.
    fn pressed(&mut self);
    /// Whether the OCR fallback is on, read each time it is called for.
    fn ocr_enabled(&mut self) -> bool;
    /// Reads the screen as `ocr` asks: the words to try there, in order,
    /// with their boxes.
    fn read_screen(&mut self, ocr: &Ocr) -> Vec<(String, Rect)>;
    /// What a dictionary has for `word`, if any.
    fn find(&mut self, word: &str) -> Result<Option<Self::Found>, String>;
    /// Shows what was found for the word at `rect` in the popup.
    fn show(&mut self, found: &Self::Found, rect: Rect);
    /// The word the popup shows, if it is shown.
    fn shown(&mut self) -> Option<Shown>;
    /// Hides the popup if it still shows the word numbered `seq`.
    fn dismiss(&mut self, seq: u64);
}

/// Runs the loop until the hook lets go ([`Next::Closed`]).
pub fn run<P: Port>(port: &mut P) {
    let mut tracker = Tracker::new();
    // The dismissal rules of the word shown, by its number.
    let mut dismissal: Option<(u64, Dismissal)> = None;
    loop {
        let wait = if tracker.held() || port.shown().is_some() { Wait::Poll } else { Wait::Forever };
        let event = match port.event(wait) {
            Next::Event(event) => Some(event),
            Next::Nothing => None,
            Next::Closed => return,
        };
        let Some(mut pointer) = port.pointer() else {
            continue;
        };
        let mut next = match event {
            Some(event) => on_event(port, &mut tracker, event, pointer),
            None => tracker.tick(port.now(), pointer),
        };
        // One reading at a time; a retry due at once follows straight on.
        while let Some(at) = next {
            let started = port.now();
            let reading = port.read(at);
            tracing::trace!("hover reading at {at:?}: {reading:?} in {:?}", port.now() - started);
            // The keys pressed meanwhile come first: a word read after the
            // chord was let go is dropped.
            pointer = port.pointer().unwrap_or(pointer);
            let Ok(mut queued) = catch_up(port, &mut tracker, pointer) else {
                return;
            };
            if let Some((word, rect)) = tracker.read(port.now(), at, pointer, reading) {
                look_up(port, [(word, rect)], |_, _, _| true);
            } else if let Some(ocr) = tracker.take_ocr()
                && port.ocr_enabled()
            {
                // OCR runs here, at once; the retries resume after it.
                let started = port.now();
                let words = port.read_screen(&ocr);
                tracing::trace!("hover OCR at {:?}: {words:?} in {:?}", ocr.at, port.now() - started);
                pointer = port.pointer().unwrap_or(pointer);
                match catch_up(port, &mut tracker, pointer) {
                    Ok(more) => queued = more.or(queued),
                    Err(Closed) => return,
                }
                // The first word a dictionary has goes through the tracker
                // like a UI Automation word, so a stale one is dropped.
                look_up(port, words, |now, word, rect| {
                    let reading = Reading::Word { word: word.to_owned(), rect };
                    tracker.read(now, ocr.at, pointer, reading).is_some()
                });
            }
            next = queued.or_else(|| tracker.tick(port.now(), pointer));
        }
        let Some(shown) = port.shown() else {
            dismissal = None;
            continue;
        };
        let button = port.button_down();
        let rules = match &mut dismissal {
            Some((seq, rules)) if *seq == shown.seq => rules,
            _ => &mut dismissal.insert((shown.seq, Dismissal::new(shown.word, button))).1,
        };
        if rules.poll(port.now(), pointer, shown.popup, tracker.held(), button) {
            port.dismiss(shown.seq);
        }
    }
}

/// The hook let go of the worker.
struct Closed;

/// Handles the events that came while reading, in order. Returns where to
/// read next if one of them says so.
fn catch_up<P: Port>(port: &mut P, tracker: &mut Tracker, pointer: Point) -> Result<Option<Point>, Closed> {
    let mut next = None;
    loop {
        match port.event(Wait::Peek) {
            Next::Event(event) => next = on_event(port, tracker, event, pointer).or(next),
            Next::Nothing => return Ok(next),
            Next::Closed => return Err(Closed),
        }
    }
}

/// Handles one event from the hook; returns where to read, if anywhere.
fn on_event<P: Port>(port: &mut P, tracker: &mut Tracker, event: ChordEvent, pointer: Point) -> Option<Point> {
    if event != ChordEvent::OtherKey {
        tracing::debug!("hover chord {event:?}");
    }
    match event {
        ChordEvent::Pressed => {
            port.pressed();
            tracker.press(port.now(), pointer)
        }
        ChordEvent::Released => {
            tracker.release();
            None
        }
        ChordEvent::OtherKey => {
            // Any other key hides the popup (it still reaches the app).
            if let Some(shown) = port.shown() {
                port.dismiss(shown.seq);
            }
            tracker.tick(port.now(), pointer)
        }
    }
}

/// Looks up each of `words` in turn and shows the first a dictionary has,
/// if `wanted` (asked with the time) still wants it then: it may be stale
/// by now. Later words aren't tried once one is found.
fn look_up<P: Port>(
    port: &mut P,
    words: impl IntoIterator<Item = (String, Rect)>,
    wanted: impl FnOnce(Instant, &str, Rect) -> bool,
) {
    for (word, rect) in words {
        let found = match port.find(&word) {
            Ok(Some(found)) => found,
            Ok(None) => {
                tracing::debug!("hover lookup: no article for {word:?}");
                continue;
            }
            Err(e) => {
                tracing::error!("hover lookup failed: {e}");
                return;
            }
        };
        if !wanted(port.now(), &word, rect) {
            tracing::debug!("hover lookup: {word:?} came too late");
            return;
        }
        port.show(&found, rect);
        return;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    const fn pt(x: i32, y: i32) -> Point {
        Point { x, y }
    }

    const fn rect(left: i32, top: i32) -> Rect {
        Rect { left, top, width: 50, height: 20 }
    }

    fn word(word: &str, rect: Rect) -> Reading {
        Reading::Word { word: word.into(), rect }
    }

    /// The popup's rectangle for a word shown at `word`: below it.
    fn popup_for(word: Rect) -> Rect {
        Rect { left: word.left, top: word.bottom(), width: 420, height: 300 }
    }

    type ReadFn = Box<dyn FnMut(Point, u64) -> (Reading, u64)>;
    type ScreenFn = Box<dyn FnMut(&Ocr) -> (Vec<(String, Rect)>, u64)>;

    /// A scripted system, its time in milliseconds from the start. Events
    /// come at their times; the pointer and the buttons change at theirs;
    /// a reading or OCR takes the time it says. Once the events are used up
    /// the hook lets go: at once if nothing is polled, else at `until`.
    struct Script {
        t0: Instant,
        now: Instant,
        events: VecDeque<(u64, ChordEvent)>,
        until: u64,
        pointer: Vec<(u64, Point)>,
        buttons: Vec<(u64, bool)>,
        reading: ReadFn,
        ocr: bool,
        screen: ScreenFn,
        dictionary: Vec<&'static str>,
        library_fails: bool,
        shown: Option<Shown>,
        seq: u64,
        // What happened, for the tests to check.
        finds: Vec<String>,
        shows: Vec<(String, Rect, u64)>,
        screen_reads: Vec<(Point, u64)>,
        dismissed: Vec<(u64, u64)>,
    }

    impl Script {
        fn new() -> Self {
            let t0 = Instant::now();
            Self {
                t0,
                now: t0,
                events: VecDeque::new(),
                until: 0,
                pointer: vec![(0, pt(10, 10))],
                buttons: Vec::new(),
                reading: Box::new(|_, _| (Reading::Nothing, 10)),
                ocr: true,
                screen: Box::new(|_| (Vec::new(), 10)),
                dictionary: Vec::new(),
                library_fails: false,
                shown: None,
                seq: 0,
                finds: Vec::new(),
                shows: Vec::new(),
                screen_reads: Vec::new(),
                dismissed: Vec::new(),
            }
        }

        fn event(mut self, at: u64, event: ChordEvent) -> Self {
            self.events.push_back((at, event));
            self
        }

        fn pointer_at(mut self, at: u64, point: Point) -> Self {
            self.pointer.push((at, point));
            self
        }

        fn until(mut self, until: u64) -> Self {
            self.until = until;
            self
        }

        fn reading(mut self, reading: impl FnMut(Point, u64) -> (Reading, u64) + 'static) -> Self {
            self.reading = Box::new(reading);
            self
        }

        fn screen(mut self, screen: impl FnMut(&Ocr) -> (Vec<(String, Rect)>, u64) + 'static) -> Self {
            self.screen = Box::new(screen);
            self
        }

        fn ocr(mut self, on: bool) -> Self {
            self.ocr = on;
            self
        }

        fn dictionary(mut self, words: &[&'static str]) -> Self {
            self.dictionary = words.to_vec();
            self
        }

        fn run(mut self) -> Self {
            run(&mut self);
            self
        }

        fn ms(&self) -> u64 {
            (self.now - self.t0).as_millis() as u64
        }

        fn advance(&mut self, ms: u64) {
            self.now += Duration::from_millis(ms);
        }

        fn advance_to(&mut self, ms: u64) {
            self.now = self.now.max(self.t0 + Duration::from_millis(ms));
        }

        /// The value of a timeline at the present time.
        fn at<T: Copy>(&self, timeline: &[(u64, T)], default: T) -> T {
            let now = self.ms();
            timeline.iter().filter(|(t, _)| *t <= now).last().map_or(default, |(_, v)| *v)
        }

        fn shown_words(&self) -> Vec<&str> {
            self.shows.iter().map(|(w, _, _)| w.as_str()).collect()
        }
    }

    impl Port for Script {
        type Found = String;

        fn event(&mut self, wait: Wait) -> Next {
            let due = self.events.front().map(|(t, _)| *t);
            match (wait, due) {
                (Wait::Forever, Some(t)) => self.advance_to(t),
                (Wait::Forever, None) => return Next::Closed,
                (Wait::Poll, Some(t)) if t <= self.ms() + POLL.as_millis() as u64 => self.advance_to(t),
                (Wait::Poll, _) if self.events.is_empty() && self.ms() >= self.until => return Next::Closed,
                (Wait::Poll, _) => {
                    self.advance(POLL.as_millis() as u64);
                    return Next::Nothing;
                }
                (Wait::Peek, Some(t)) if t <= self.ms() => {}
                (Wait::Peek, _) => return Next::Nothing,
            }
            Next::Event(self.events.pop_front().expect("due").1)
        }

        fn now(&self) -> Instant {
            self.now
        }

        fn pointer(&mut self) -> Option<Point> {
            Some(self.at(&self.pointer, pt(0, 0)))
        }

        fn button_down(&mut self) -> bool {
            self.at(&self.buttons, false)
        }

        fn read(&mut self, at: Point) -> Reading {
            let now = self.ms();
            let (reading, takes) = (self.reading)(at, now);
            self.advance(takes);
            reading
        }

        fn pressed(&mut self) {}

        fn ocr_enabled(&mut self) -> bool {
            self.ocr
        }

        fn read_screen(&mut self, ocr: &Ocr) -> Vec<(String, Rect)> {
            self.screen_reads.push((ocr.at, self.ms()));
            let (words, takes) = (self.screen)(ocr);
            self.advance(takes);
            words
        }

        fn find(&mut self, word: &str) -> Result<Option<String>, String> {
            self.finds.push(word.to_owned());
            if self.library_fails {
                return Err("the library is locked".into());
            }
            Ok(self.dictionary.contains(&word).then(|| word.to_owned()))
        }

        fn show(&mut self, found: &String, rect: Rect) {
            self.seq += 1;
            self.shown = Some(Shown { seq: self.seq, word: rect, popup: popup_for(rect) });
            self.shows.push((found.clone(), rect, self.ms()));
        }

        fn shown(&mut self) -> Option<Shown> {
            self.shown
        }

        fn dismiss(&mut self, seq: u64) {
            if self.shown.is_some_and(|shown| shown.seq == seq) {
                self.shown = None;
                self.dismissed.push((seq, self.ms()));
            }
        }
    }

    use ChordEvent::{OtherKey, Pressed, Released};

    #[test]
    fn a_word_under_the_pointer_is_shown_on_the_press() {
        let script = Script::new()
            .event(0, Pressed)
            .event(100, Released)
            .dictionary(&["fox"])
            .reading(|_, _| (word("fox", rect(0, 0)), 20))
            .run();
        assert_eq!(script.shown_words(), ["fox"]);
    }

    #[test]
    fn the_chord_released_during_a_slow_reading_shows_nothing() {
        let script = Script::new()
            .event(0, Pressed)
            .event(100, Released)
            .dictionary(&["fox"])
            .reading(|_, _| (word("fox", rect(0, 0)), 200))
            .run();
        assert_eq!(script.shows, []);
        assert_eq!(script.screen_reads, [], "and no OCR either");
    }

    #[test]
    fn an_ocr_word_read_after_the_pointer_moved_is_dropped() {
        // OCR takes 100 ms; the pointer moves away 40 ms in. (Resting at the
        // new spot calls for OCR again there, which finds nothing.)
        let ocr_word = |ocr: &Ocr| {
            let words = if ocr.at == pt(10, 10) { vec![("bank".to_owned(), rect(0, 0))] } else { Vec::new() };
            (words, 100)
        };
        let moved = Script::new()
            .event(0, Pressed)
            .event(2000, Released)
            .pointer_at(50, pt(30, 10))
            .dictionary(&["bank"])
            .screen(ocr_word)
            .run();
        assert_eq!(moved.screen_reads[0], (pt(10, 10), 10));
        assert_eq!(moved.finds, ["bank"], "a dictionary has it");
        assert_eq!(moved.shows, [], "but it came too late");

        let stayed = Script::new()
            .event(0, Pressed)
            .event(2000, Released)
            .pointer_at(50, pt(12, 12))
            .dictionary(&["bank"])
            .screen(ocr_word)
            .run();
        assert_eq!(stayed.shown_words(), ["bank"], "within 3 px it still counts");
    }

    #[test]
    fn of_the_ocr_words_the_first_a_dictionary_has_is_shown() {
        let script = Script::new()
            .event(0, Pressed)
            .event(2000, Released)
            .dictionary(&["bank", "banks"])
            .screen(|_| {
                let words = ["bamk", "bank", "banks"].map(|w| (w.to_owned(), rect(0, 0)));
                (words.to_vec(), 50)
            })
            .run();
        assert_eq!(script.finds, ["bamk", "bank"]);
        assert_eq!(script.shown_words(), ["bank"]);
    }

    #[test]
    fn another_key_while_the_popup_is_shown_hides_it() {
        let script = Script::new()
            .event(0, Pressed)
            .event(100, Released)
            .event(500, OtherKey)
            .until(1000)
            .dictionary(&["fox"])
            .reading(|_, _| (word("fox", rect(0, 0)), 20))
            .run();
        assert_eq!(script.shown_words(), ["fox"]);
        assert_eq!(script.dismissed, [(1, 500)]);
    }

    #[test]
    fn the_popup_stays_while_the_pointer_stays_on_the_word() {
        let script = Script::new()
            .event(0, Pressed)
            .event(100, Released)
            .until(5000)
            .dictionary(&["fox"])
            .reading(|_, _| (word("fox", rect(0, 0)), 20))
            .run();
        assert_eq!(script.dismissed, []);
        assert!(script.shown.is_some());
    }

    #[test]
    fn each_word_shown_gets_fresh_dismissal_rules() {
        // Entering the popup keeps it open however long the pointer is away
        // afterwards; a new word shown forgets that.
        let script = Script::new()
            .event(0, Pressed)
            .pointer_at(200, pt(100, 100)) // into the first word's popup
            .event(300, Released)
            .pointer_at(900, pt(600, 600))
            .event(1000, Pressed)
            .event(1100, Released)
            .pointer_at(1200, pt(2000, 2000)) // away from both
            .until(4000)
            .dictionary(&["fox", "dog"])
            .reading(|at, _| match at {
                Point { x: 10, y: 10 } => (word("fox", rect(0, 0)), 20),
                Point { x: 600, y: 600 } => (word("dog", rect(580, 590)), 20),
                _ => (Reading::Refused, 20),
            })
            .run();
        assert_eq!(script.shown_words(), ["fox", "dog"]);
        let (seq, at) = *script.dismissed.first().expect("the second word's popup hid");
        assert_eq!(seq, 2);
        assert!((2700..=2800).contains(&at), "1.5 s after the pointer left both, not {at}");
    }

    #[test]
    fn a_reading_with_no_word_calls_for_ocr_once_per_press_or_rest() {
        let script = Script::new()
            .event(0, Pressed)
            .pointer_at(1000, pt(200, 10))
            .event(2000, Released)
            .event(2500, Pressed)
            .event(3500, Released)
            .run();
        let ats: Vec<_> = script.screen_reads.iter().map(|(at, _)| *at).collect();
        assert_eq!(ats, [pt(10, 10), pt(200, 10), pt(200, 10)], "the press, the rest, the next press");
    }

    #[test]
    fn no_ocr_while_it_is_off() {
        let script = Script::new().event(0, Pressed).event(2000, Released).ocr(false).run();
        assert_eq!(script.screen_reads, []);
    }

    #[test]
    fn no_ocr_over_a_password_field() {
        let script =
            Script::new().event(0, Pressed).event(2000, Released).reading(|_, _| (Reading::Password, 10)).run();
        assert_eq!(script.screen_reads, []);
    }

    #[test]
    fn retries_resume_after_ocr_and_can_find_the_word() {
        let mut readings = 0;
        let script = Script::new()
            .event(0, Pressed)
            .event(2000, Released)
            .dictionary(&["fox"])
            .reading(move |_, _| {
                readings += 1;
                if readings < 3 { (Reading::Nothing, 10) } else { (word("fox", rect(0, 0)), 10) }
            })
            .run();
        assert_eq!(script.screen_reads.len(), 1);
        assert_eq!(script.shown_words(), ["fox"]);
    }

    #[test]
    fn a_ui_automation_word_counts_as_looked_up_even_if_no_dictionary_has_it() {
        // Read on the press, then again after moving off and back: the same
        // word in the same place isn't looked up a second time.
        let script = Script::new()
            .event(0, Pressed)
            .pointer_at(50, pt(100, 10))
            .pointer_at(400, pt(10, 10))
            .event(2000, Released)
            .ocr(false)
            .reading(|at, _| match at {
                Point { x: 10, y: 10 } => (word("bank", rect(0, 0)), 10),
                _ => (Reading::Refused, 10),
            })
            .run();
        assert_eq!(script.finds, ["bank"]);
    }

    #[test]
    fn an_ocr_word_counts_as_looked_up_only_once_a_dictionary_has_it() {
        // OCR gives "bank" (no dictionary has it), then a retry reads it
        // through UI Automation at the same place: it is looked up again.
        let mut readings = 0;
        let script = Script::new()
            .event(0, Pressed)
            .event(2000, Released)
            .screen(|_| (vec![("bank".to_owned(), rect(0, 0))], 10))
            .reading(move |_, _| {
                readings += 1;
                if readings < 2 { (Reading::Nothing, 10) } else { (word("bank", rect(0, 0)), 10) }
            })
            .run();
        assert_eq!(script.finds, ["bank", "bank"]);
    }

    #[test]
    fn a_failed_lookup_tries_no_further_words() {
        let mut script = Script::new()
            .event(0, Pressed)
            .event(2000, Released)
            .screen(|_| (["one", "two"].map(|w| (w.to_owned(), rect(0, 0))).to_vec(), 10));
        script.library_fails = true;
        let script = script.run();
        assert_eq!(script.finds, ["one"]);
        assert_eq!(script.shows, []);
    }

    #[test]
    fn the_loop_ends_when_the_hook_lets_go() {
        // Nothing held, nothing shown, no events: it returns at once.
        let script = Script::new().run();
        assert_eq!(script.ms(), 0);
    }
}
