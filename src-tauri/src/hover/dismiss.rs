//! When the hover popup hides on its own (docs/spec-v2.md, "Hover lookup",
//! "Popup", Dismissal): a mouse click outside it, or the pointer staying
//! away from both the word and the popup for [`AWAY`] after the chord is
//! released, unless it has entered the popup since it opened. (A key press
//! hides it too, but needs no state.) Pure, so it is unit-tested on every
//! platform; the hover worker feeds it each poll while the popup is shown.

use std::time::{Duration, Instant};

use super::{Point, Rect};

/// How long the pointer may stay away from the word and the popup, once
/// the chord is released, before the popup hides.
pub const AWAY: Duration = Duration::from_millis(1500);

/// How far past its inner rectangle the popup's window reaches on the
/// right and at the bottom, in physical pixels: its resize borders (and the
/// corner grip by them) count as inside. Not above, where the word is.
pub const EDGE: i32 = 24;

/// The dismissal state of one popup showing one word.
#[derive(Debug, Clone)]
pub struct Dismissal {
    /// The word's rectangle, in physical screen pixels.
    word: Rect,
    /// Whether the pointer has been inside the popup since it opened.
    entered: bool,
    /// Since when the pointer has been away from the word and the popup.
    away_since: Option<Instant>,
    /// Whether a mouse button was down at the last poll.
    button_down: bool,
}

impl Dismissal {
    /// The popup opened for the word at `word`, with a mouse button down or
    /// not (a button already down when it opens isn't a click).
    pub fn new(word: Rect, button_down: bool) -> Self {
        Self { word, entered: false, away_since: None, button_down }
    }

    /// One poll at `now`: the pointer at `pointer`, the popup at `popup`,
    /// whether the chord is held and whether a mouse button is down.
    /// Returns whether the popup should hide.
    pub fn poll(&mut self, now: Instant, pointer: Point, popup: Rect, held: bool, button_down: bool) -> bool {
        let edges = Rect { width: popup.width + EDGE, height: popup.height + EDGE, ..popup };
        let inside = popup.contains(pointer) || (edges.contains(pointer) && !self.word.contains(pointer));
        let pressed = button_down && !self.button_down;
        self.button_down = button_down;
        if pressed && !inside {
            return true;
        }
        self.entered |= inside;
        if held || self.entered || self.word.contains(pointer) {
            self.away_since = None;
            return false;
        }
        let since = *self.away_since.get_or_insert(now);
        now.duration_since(since) >= AWAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORD: Rect = Rect { left: 100, top: 200, width: 60, height: 20 };
    const POPUP: Rect = Rect { left: 100, top: 220, width: 420, height: 300 };
    const ON_WORD: Point = Point { x: 120, y: 210 };
    const IN_POPUP: Point = Point { x: 300, y: 400 };
    const AWAY_FROM_BOTH: Point = Point { x: 900, y: 900 };

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_click_outside_hides_it_and_a_click_inside_doesnt() {
        let t0 = Instant::now();
        let mut popup = Dismissal::new(WORD, false);
        assert!(!popup.poll(t0, IN_POPUP, POPUP, false, true), "inside");
        assert!(!popup.poll(t0 + ms(50), IN_POPUP, POPUP, false, false));
        assert!(popup.poll(t0 + ms(100), ON_WORD, POPUP, true, true), "on the word, chord held, is still outside");
    }

    #[test]
    fn a_button_held_since_before_it_opened_is_not_a_click() {
        let t0 = Instant::now();
        let mut popup = Dismissal::new(WORD, true);
        assert!(!popup.poll(t0, ON_WORD, POPUP, true, true));
        assert!(!popup.poll(t0 + ms(50), ON_WORD, POPUP, true, false));
        assert!(popup.poll(t0 + ms(100), ON_WORD, POPUP, true, true), "pressed again");
    }

    #[test]
    fn the_pointer_away_for_1_5_s_after_the_chord_is_released_hides_it() {
        let t0 = Instant::now();
        let mut popup = Dismissal::new(WORD, false);
        assert!(!popup.poll(t0, AWAY_FROM_BOTH, POPUP, true, false), "chord held");
        assert!(!popup.poll(t0 + ms(2000), AWAY_FROM_BOTH, POPUP, true, false), "still held");
        assert!(!popup.poll(t0 + ms(2050), AWAY_FROM_BOTH, POPUP, false, false), "released: counting starts");
        assert!(!popup.poll(t0 + ms(3500), AWAY_FROM_BOTH, POPUP, false, false));
        assert!(popup.poll(t0 + ms(3550), AWAY_FROM_BOTH, POPUP, false, false), "1.5 s away");
    }

    #[test]
    fn coming_back_to_the_word_starts_the_count_again() {
        let t0 = Instant::now();
        let mut popup = Dismissal::new(WORD, false);
        assert!(!popup.poll(t0, AWAY_FROM_BOTH, POPUP, false, false));
        assert!(!popup.poll(t0 + ms(1000), ON_WORD, POPUP, false, false));
        assert!(!popup.poll(t0 + ms(1100), AWAY_FROM_BOTH, POPUP, false, false));
        assert!(!popup.poll(t0 + ms(2500), AWAY_FROM_BOTH, POPUP, false, false));
        assert!(popup.poll(t0 + ms(2600), AWAY_FROM_BOTH, POPUP, false, false));
    }

    #[test]
    fn entering_the_popup_cancels_the_count_for_good() {
        let t0 = Instant::now();
        let mut popup = Dismissal::new(WORD, false);
        assert!(!popup.poll(t0, AWAY_FROM_BOTH, POPUP, false, false));
        assert!(!popup.poll(t0 + ms(500), IN_POPUP, POPUP, false, false));
        assert!(!popup.poll(t0 + ms(600), AWAY_FROM_BOTH, POPUP, false, false));
        assert!(!popup.poll(t0 + ms(10_000), AWAY_FROM_BOTH, POPUP, false, false));
        assert!(popup.poll(t0 + ms(10_050), AWAY_FROM_BOTH, POPUP, false, true), "a click outside still hides it");
    }

    #[test]
    fn the_popups_edge_counts_as_inside() {
        // Its window reaches past its inner rectangle (the resize borders
        // around the corner grip).
        let t0 = Instant::now();
        let mut popup = Dismissal::new(WORD, false);
        let grip = Point { x: 100 + 420 + 10, y: 220 + 300 + 5 };
        assert!(!popup.poll(t0, grip, POPUP, false, true), "pressing the grip");
        assert!(!popup.poll(t0 + ms(2000), Point { x: 900, y: 900 }, POPUP, false, true), "entered");
        let mut popup = Dismissal::new(WORD, false);
        assert!(popup.poll(t0, Point { x: 100 + 420 + 30, y: 400 }, POPUP, false, true), "beyond the edge");
    }

    #[test]
    fn the_word_never_counts_as_the_popup() {
        // Flipped above the word, its bottom edge reaches over it.
        let above = Rect { left: 100, top: -100, width: 420, height: 300 };
        let t0 = Instant::now();
        let mut popup = Dismissal::new(WORD, false);
        assert!(!popup.poll(t0, ON_WORD, above, false, false));
        assert!(!popup.poll(t0 + ms(100), AWAY_FROM_BOTH, above, false, false), "not entered");
        assert!(popup.poll(t0 + ms(1600), AWAY_FROM_BOTH, above, false, false));
    }
}
