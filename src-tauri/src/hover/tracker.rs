//! When the hover worker reads the word under the pointer, and which
//! readings it looks up (docs/spec-v2.md, "Trigger", "Reading the word
//! under the pointer" and "How it's built"). Pure, so it is unit-tested on
//! every platform; the worker feeds it the time and the pointer.

use std::time::{Duration, Instant};

/// A point on the screen, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    /// Whether `other` is within [`REST_RADIUS`] of this point each way.
    fn near(self, other: Point) -> bool {
        (self.x - other.x).abs() <= REST_RADIUS && (self.y - other.y).abs() <= REST_RADIUS
    }
}

/// A word's rectangle on the screen, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    /// Whether `point` is inside, counting the left and top edges only.
    pub fn contains(&self, point: Point) -> bool {
        (self.left..self.left + self.width).contains(&point.x)
            && (self.top..self.top + self.height).contains(&point.y)
    }

    /// The first column right of the rectangle.
    pub fn right(&self) -> i32 {
        self.left + self.width
    }

    /// The first row below the rectangle.
    pub fn bottom(&self) -> i32 {
        self.top + self.height
    }

    /// The rectangle from `left`, `top` up to (not including) `right`,
    /// `bottom`.
    pub fn from_edges(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, width: right - left, height: bottom - top }
    }

    /// The smallest rectangle holding both.
    pub fn union(self, other: Rect) -> Rect {
        Rect::from_edges(
            self.left.min(other.left),
            self.top.min(other.top),
            self.right().max(other.right()),
            self.bottom().max(other.bottom()),
        )
    }
}

/// What reading the text under a point gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reading {
    /// A word, by our rules, and the rectangle of the text under the point.
    Word { word: String, rect: Rect },
    /// No word there, or not yet: worth trying again while the pointer
    /// stays (Chromium answers late or wrongly at first).
    Nothing,
    /// No word yet, as [`Reading::Nothing`], from a text element known only
    /// by its whole `text` holding more than one word (Qt WebEngine): OCR
    /// may find a word there, which must be one of these.
    Words { text: String },
    /// No word, and no point trying again: the app didn't answer in time.
    Refused,
    /// A password field, never read in any way.
    Password,
}

impl Reading {
    /// What an element's `IsPassword` check (`None` if it failed) means for
    /// the reading: a password field is refused, and an element we can't
    /// check is read as nothing yet, so its text is never read but the
    /// retries still apply. `None` if the element may be read.
    pub fn password_check(is_password: Option<bool>) -> Option<Reading> {
        match is_password {
            Some(false) => None,
            Some(true) => Some(Reading::Password),
            None => Some(Reading::Nothing),
        }
    }
}

/// How far the pointer may drift and still count as resting, in pixels.
pub const REST_RADIUS: i32 = 3;

/// How long the pointer rests on a spot, the chord held, before the word
/// there is read.
pub const REST: Duration = Duration::from_millis(300);

/// How often a reading that found nothing is tried again, after the first
/// retry at once.
pub const RETRY_EVERY: Duration = Duration::from_millis(100);

/// How long a spot that gives nothing keeps being tried.
pub const RETRY_FOR: Duration = Duration::from_secs(3);

/// A call for the OCR fallback (docs/spec-v2.md, "OCR fallback"): read the
/// screen around `at`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ocr {
    pub at: Point,
    /// The whole text of the text element there, if UI Automation gave one
    /// ([`Reading::Words`]): a word OCR finds must be one of its words.
    pub text: Option<String>,
}

/// The hover worker's decisions: feed it the chord's presses and releases,
/// the pointer at each poll, and each reading's outcome; it says where to
/// read next, when to read the screen instead ([`Tracker::take_ocr`]) and
/// which words to look up.
#[derive(Debug, Default)]
pub struct Tracker {
    held: bool,
    /// Where the pointer is resting, and since when.
    rest: Option<Rest>,
    /// The spot that gave nothing and is being tried again.
    retry: Option<Retry>,
    /// The last word looked up since the chord was pressed, and where.
    last: Option<(String, Rect)>,
    /// The OCR fallback, called for and not taken yet.
    ocr: Option<Ocr>,
}

#[derive(Debug, Clone, Copy)]
struct Rest {
    at: Point,
    since: Instant,
    /// Whether this spot has been read already.
    read: bool,
    /// Whether a reading of this spot has come back.
    answered: bool,
}

#[derive(Debug, Clone, Copy)]
struct Retry {
    at: Point,
    first: Instant,
    next: Instant,
}

impl Tracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the chord is held, so the pointer needs polling.
    pub fn held(&self) -> bool {
        self.held
    }

    /// The chord is pressed with the pointer at `pointer`: read there at
    /// once. Returns where to read.
    pub fn press(&mut self, now: Instant, pointer: Point) -> Option<Point> {
        *self = Self {
            held: true,
            rest: Some(Rest { at: pointer, since: now, read: true, answered: false }),
            retry: None,
            last: None,
            ocr: None,
        };
        Some(pointer)
    }

    /// The chord is let go: nothing more is read until it is pressed again.
    pub fn release(&mut self) {
        self.held = false;
        self.rest = None;
        self.retry = None;
        self.ocr = None;
    }

    /// The pointer is at `pointer` at `now`. Returns where to read, if the
    /// pointer has come to rest on a new spot or a retry is due.
    pub fn tick(&mut self, now: Instant, pointer: Point) -> Option<Point> {
        if !self.held {
            return None;
        }
        let rest = match &mut self.rest {
            Some(rest) if rest.at.near(pointer) => rest,
            _ => {
                // Moved: a new spot to rest on, and nothing to retry.
                self.retry = None;
                self.ocr = None;
                self.rest.insert(Rest { at: pointer, since: now, read: false, answered: false })
            }
        };
        if !rest.read && now.duration_since(rest.since) >= REST {
            rest.read = true;
            return Some(rest.at);
        }
        let retry = self.retry?;
        if now.duration_since(retry.first) > RETRY_FOR {
            self.retry = None;
            return None;
        }
        (now >= retry.next).then_some(retry.at)
    }

    /// Where to read the screen, once per resting spot (or press) whose
    /// first reading found no word, whatever the reason but a password
    /// field. The retries resume after it; a word OCR finds goes to
    /// [`Tracker::read`] like any other, so a stale one is dropped.
    pub fn take_ocr(&mut self) -> Option<Ocr> {
        self.ocr.take()
    }

    /// The reading started at `at` gave `reading`, and the pointer is now at
    /// `pointer`. Returns the word to look up and its rectangle, if any:
    /// none once the chord has been let go (releasing it stops looking,
    /// however late the reading comes back), or if the pointer has left the
    /// spot.
    pub fn read(&mut self, now: Instant, at: Point, pointer: Point, reading: Reading) -> Option<(String, Rect)> {
        if !self.held || !at.near(pointer) {
            self.retry = None;
            return None;
        }
        if let Some(rest) = &mut self.rest
            && rest.at == at
            && !std::mem::replace(&mut rest.answered, true)
        {
            self.ocr = match &reading {
                Reading::Nothing | Reading::Refused => Some(Ocr { at, text: None }),
                Reading::Words { text } => Some(Ocr { at, text: Some(text.clone()) }),
                _ => None,
            };
        }
        match reading {
            Reading::Word { word, rect } => {
                self.retry = None;
                let found = (word, rect);
                if self.last.as_ref() == Some(&found) {
                    return None;
                }
                self.last = Some(found.clone());
                Some(found)
            }
            Reading::Nothing | Reading::Words { .. } => {
                self.retry = Some(match self.retry {
                    // The first retry comes at once.
                    None => Retry { at, first: now, next: now },
                    Some(retry) => Retry { next: now + RETRY_EVERY, ..retry },
                });
                None
            }
            Reading::Refused | Reading::Password => {
                self.retry = None;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn pt(x: i32, y: i32) -> Point {
        Point { x, y }
    }

    const RECT: Rect = Rect { left: 0, top: 0, width: 50, height: 20 };
    const OTHER_RECT: Rect = Rect { left: 60, top: 0, width: 50, height: 20 };

    fn word(word: &str, rect: Rect) -> Reading {
        Reading::Word { word: word.into(), rect }
    }

    #[test]
    fn a_password_field_is_refused_and_a_failed_check_retried() {
        assert_eq!(Reading::password_check(Some(true)), Some(Reading::Password));
        assert_eq!(Reading::password_check(None), Some(Reading::Nothing));
        assert_eq!(Reading::password_check(Some(false)), None);
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// A tracker whose chord was pressed at `t0` with the pointer at
    /// (10, 10), and whose first reading gave `first`.
    fn pressed(t0: Instant, first: Reading) -> (Tracker, Option<(String, Rect)>) {
        let mut tracker = Tracker::new();
        assert_eq!(tracker.press(t0, pt(10, 10)), Some(pt(10, 10)));
        let found = tracker.read(t0, pt(10, 10), pt(10, 10), first);
        (tracker, found)
    }

    #[test]
    fn pressing_reads_at_once_and_looks_the_word_up() {
        let t0 = Instant::now();
        let (tracker, found) = pressed(t0, word("brown", RECT));
        assert_eq!(found, Some(("brown".into(), RECT)));
        assert!(tracker.held());
    }

    #[test]
    fn resting_on_a_new_spot_reads_it_once() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, word("brown", RECT));
        assert_eq!(tracker.tick(t0 + ms(50), pt(70, 10)), None, "moved");
        assert_eq!(tracker.tick(t0 + ms(200), pt(72, 12)), None, "drifting within 3 px");
        assert_eq!(tracker.tick(t0 + ms(350), pt(73, 13)), Some(pt(70, 10)), "rested 300 ms");
        assert_eq!(tracker.read(t0 + ms(360), pt(70, 10), pt(73, 13), word("fox", OTHER_RECT)), Some(("fox".into(), OTHER_RECT)));
        assert_eq!(tracker.tick(t0 + ms(700), pt(73, 13)), None, "read once");
    }

    #[test]
    fn moving_more_than_three_pixels_restarts_the_rest() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, word("brown", RECT));
        tracker.tick(t0 + ms(50), pt(70, 10));
        assert_eq!(tracker.tick(t0 + ms(300), pt(74, 10)), None);
        assert_eq!(tracker.tick(t0 + ms(550), pt(74, 10)), None);
        assert_eq!(tracker.tick(t0 + ms(600), pt(74, 10)), Some(pt(74, 10)));
    }

    #[test]
    fn the_word_looked_up_last_is_not_looked_up_again() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, word("brown", RECT));
        tracker.tick(t0 + ms(50), pt(30, 10));
        let at = tracker.tick(t0 + ms(400), pt(30, 10)).expect("rested");
        assert_eq!(tracker.read(t0 + ms(400), at, pt(30, 10), word("brown", RECT)), None, "same word, same place");
        tracker.tick(t0 + ms(450), pt(130, 10));
        let at = tracker.tick(t0 + ms(800), pt(130, 10)).expect("rested");
        let elsewhere = Rect { left: 120, ..RECT };
        assert_eq!(tracker.read(t0 + ms(800), at, pt(130, 10), word("brown", elsewhere)), Some(("brown".into(), elsewhere)), "same word elsewhere");
    }

    #[test]
    fn pressing_again_looks_up_the_same_word_again() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, word("brown", RECT));
        tracker.release();
        assert_eq!(tracker.press(t0 + ms(500), pt(10, 10)), Some(pt(10, 10)));
        assert_eq!(tracker.read(t0 + ms(500), pt(10, 10), pt(10, 10), word("brown", RECT)), Some(("brown".into(), RECT)));
    }

    #[test]
    fn nothing_is_read_once_the_chord_is_let_go() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, word("brown", RECT));
        tracker.release();
        assert!(!tracker.held());
        tracker.tick(t0 + ms(50), pt(70, 10));
        assert_eq!(tracker.tick(t0 + ms(500), pt(70, 10)), None);
    }

    #[test]
    fn a_word_found_after_the_chord_was_let_go_is_dropped() {
        let t0 = Instant::now();
        let mut tracker = Tracker::new();
        tracker.press(t0, pt(10, 10));
        tracker.release();
        assert_eq!(tracker.read(t0 + ms(40), pt(10, 10), pt(10, 10), word("bank", RECT)), None);
        assert_eq!(tracker.take_ocr(), None);
    }

    #[test]
    fn a_reading_after_the_pointer_moved_away_is_dropped() {
        let t0 = Instant::now();
        let mut tracker = Tracker::new();
        tracker.press(t0, pt(10, 10));
        assert_eq!(tracker.read(t0 + ms(20), pt(10, 10), pt(14, 10), word("brown", RECT)), None);
        assert_eq!(tracker.tick(t0 + ms(50), pt(14, 10)), None, "and not retried");
        let mut tracker = Tracker::new();
        tracker.press(t0, pt(10, 10));
        assert!(tracker.read(t0 + ms(20), pt(10, 10), pt(13, 7), word("brown", RECT)).is_some(), "3 px is still there");
    }

    #[test]
    fn nothing_is_retried_at_once_then_every_100_ms_for_3_s() {
        let t0 = Instant::now();
        let (mut tracker, found) = pressed(t0, Reading::Nothing);
        assert_eq!(found, None);
        let here = pt(10, 10);
        assert_eq!(tracker.tick(t0 + ms(5), here), Some(here), "at once");
        tracker.read(t0 + ms(10), here, here, Reading::Nothing);
        assert_eq!(tracker.tick(t0 + ms(50), here), None);
        assert_eq!(tracker.tick(t0 + ms(110), here), Some(here), "100 ms after the last");
        tracker.read(t0 + ms(115), here, here, Reading::Nothing);
        assert_eq!(tracker.tick(t0 + ms(200), here), None);
        assert_eq!(tracker.tick(t0 + ms(220), here), Some(here));
        tracker.read(t0 + ms(2950), here, here, Reading::Nothing);
        assert_eq!(tracker.tick(t0 + ms(3000), here), None, "not due yet");
        assert_eq!(tracker.tick(t0 + ms(3060), here), None, "3 s are up");
        assert_eq!(tracker.tick(t0 + ms(4000), here), None);
    }

    #[test]
    fn a_retry_that_finds_the_word_looks_it_up() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, Reading::Nothing);
        let here = pt(10, 10);
        let at = tracker.tick(t0 + ms(5), here).expect("retry");
        assert_eq!(tracker.read(t0 + ms(10), at, here, word("brown", RECT)), Some(("brown".into(), RECT)));
        assert_eq!(tracker.tick(t0 + ms(200), here), None, "no more retries");
    }

    #[test]
    fn retries_stop_when_the_pointer_moves_or_the_chord_is_let_go() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, Reading::Nothing);
        assert_eq!(tracker.tick(t0 + ms(5), pt(20, 10)), None, "moved");
        let (mut tracker, _) = pressed(t0, Reading::Nothing);
        tracker.release();
        assert_eq!(tracker.tick(t0 + ms(5), pt(10, 10)), None, "let go");
    }

    #[test]
    fn a_refusal_is_not_retried() {
        let t0 = Instant::now();
        let (mut tracker, found) = pressed(t0, Reading::Refused);
        assert_eq!(found, None);
        assert_eq!(tracker.tick(t0 + ms(5), pt(10, 10)), None);
        assert_eq!(tracker.tick(t0 + ms(500), pt(10, 10)), None);
    }

    fn ocr_at(at: Point, text: Option<&str>) -> Option<Ocr> {
        Some(Ocr { at, text: text.map(str::to_owned) })
    }

    #[test]
    fn a_first_reading_with_no_word_calls_for_ocr_once() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, Reading::Nothing);
        assert_eq!(tracker.take_ocr(), ocr_at(pt(10, 10), None));
        assert_eq!(tracker.take_ocr(), None, "once");
        let (mut tracker, _) = pressed(t0, Reading::Refused);
        assert_eq!(tracker.take_ocr(), ocr_at(pt(10, 10), None), "the app didn't answer");
    }

    #[test]
    fn ocr_gets_the_text_element_s_whole_text() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, Reading::Words { text: "fish abound in the lake".into() });
        assert_eq!(tracker.take_ocr(), ocr_at(pt(10, 10), Some("fish abound in the lake")));
    }

    #[test]
    fn no_ocr_after_a_word_or_over_a_password_field() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, word("brown", RECT));
        assert_eq!(tracker.take_ocr(), None);
        let (mut tracker, _) = pressed(t0, Reading::Password);
        assert_eq!(tracker.take_ocr(), None);
        assert_eq!(tracker.tick(t0 + ms(5), pt(10, 10)), None, "and no retry");
    }

    #[test]
    fn retries_go_on_after_ocr_without_calling_for_it_again() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, Reading::Nothing);
        assert!(tracker.take_ocr().is_some());
        let here = pt(10, 10);
        assert_eq!(tracker.tick(t0 + ms(30), here), Some(here), "the retry");
        tracker.read(t0 + ms(35), here, here, Reading::Nothing);
        assert_eq!(tracker.take_ocr(), None);
        assert_eq!(tracker.read(t0 + ms(140), here, here, word("brown", RECT)), Some(("brown".into(), RECT)));
    }

    #[test]
    fn a_word_from_ocr_ends_the_retries() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, Reading::Nothing);
        let ocr = tracker.take_ocr().expect("ocr");
        assert_eq!(tracker.read(t0 + ms(30), ocr.at, pt(11, 11), word("bank", RECT)), Some(("bank".into(), RECT)));
        assert_eq!(tracker.tick(t0 + ms(40), pt(11, 11)), None);
        assert_eq!(tracker.tick(t0 + ms(500), pt(11, 11)), None);
    }

    #[test]
    fn each_new_rest_or_press_may_call_for_ocr_again() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, Reading::Nothing);
        tracker.take_ocr();
        tracker.tick(t0 + ms(50), pt(70, 10));
        let at = tracker.tick(t0 + ms(400), pt(70, 10)).expect("rested");
        tracker.read(t0 + ms(405), at, at, Reading::Nothing);
        assert_eq!(tracker.take_ocr(), ocr_at(pt(70, 10), None));
        tracker.release();
        tracker.press(t0 + ms(600), pt(70, 10));
        tracker.read(t0 + ms(605), pt(70, 10), pt(70, 10), Reading::Nothing);
        assert_eq!(tracker.take_ocr(), ocr_at(pt(70, 10), None));
    }

    #[test]
    fn no_ocr_once_the_pointer_moved_or_the_chord_was_let_go() {
        let t0 = Instant::now();
        let mut tracker = Tracker::new();
        tracker.press(t0, pt(10, 10));
        tracker.read(t0 + ms(20), pt(10, 10), pt(30, 10), Reading::Nothing);
        assert_eq!(tracker.take_ocr(), None, "the reading was stale");
        let (mut tracker, _) = pressed(t0, Reading::Nothing);
        tracker.tick(t0 + ms(5), pt(30, 10));
        assert_eq!(tracker.take_ocr(), None, "moved");
        let (mut tracker, _) = pressed(t0, Reading::Nothing);
        tracker.release();
        assert_eq!(tracker.take_ocr(), None, "let go");
    }

    #[test]
    fn a_spot_that_gave_nothing_is_read_again_after_moving_away_and_back() {
        let t0 = Instant::now();
        let (mut tracker, _) = pressed(t0, Reading::Refused);
        tracker.tick(t0 + ms(50), pt(70, 10));
        tracker.tick(t0 + ms(100), pt(10, 10));
        assert_eq!(tracker.tick(t0 + ms(400), pt(10, 10)), Some(pt(10, 10)));
    }
}
