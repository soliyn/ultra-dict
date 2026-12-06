//! The double-press detector: decides, from the keyboard hook's key events
//! alone, when a chord has been pressed twice in a row within
//! [`DOUBLE_PRESS_WINDOW`]. Pure, so it is tested on every platform.

use std::time::{Duration, Instant};

use super::{Chord, Modifiers};

/// The longest gap between the two presses of a double press (fixed).
pub const DOUBLE_PRESS_WINDOW: Duration = Duration::from_millis(500);

/// Windows virtual-key codes of the modifier keys. A low-level hook reports
/// the left- and right-hand codes; the generic ones are listed too.
pub(super) mod vk {
    pub const SHIFT: [u32; 3] = [0x10, 0xA0, 0xA1];
    pub const CONTROL: [u32; 3] = [0x11, 0xA2, 0xA3];
    pub const ALT: [u32; 3] = [0x12, 0xA4, 0xA5];
    pub const WIN: [u32; 2] = [0x5B, 0x5C];
}

/// One key going down or up, as the hook sees it.
#[derive(Debug, Clone, Copy)]
pub struct KeyEvent {
    /// Windows virtual-key code.
    pub vk: u32,
    pub down: bool,
    /// A key-down of a key already held: auto-repeat.
    pub repeat: bool,
    /// The modifiers held as the event happened, before it took effect.
    pub modifiers: Modifiers,
    /// Which Alt keys were held then (`modifiers.alt` is either): the hover
    /// chord counts left Alt only, since right Alt is AltGr on many layouts.
    pub left_alt: bool,
    pub right_alt: bool,
    /// The hook's scan code (`KBDLLHOOKSTRUCT.scanCode`): AltGr's synthetic
    /// Left Ctrl has `0x21D`.
    pub scan_code: u32,
    pub at: Instant,
}

/// Watches key events for a chord pressed twice.
///
/// A press counts only with exactly the chord's modifiers held. Any other
/// key pressed in between, or the chord key with other modifiers, starts
/// over; modifiers alone don't, so Ctrl may stay held or be pressed again
/// between the two presses. A key held down repeats key-down events: those
/// are ignored, so holding the chord is one press.
///
/// Which keys are held comes with each event (Windows' own key state), not
/// from the events seen so far: a low-level hook misses some of them.
#[derive(Debug)]
pub struct Detector {
    chord: Chord,
    /// When the first press of a possible double press happened.
    first: Option<Instant>,
}

impl Detector {
    pub fn new(chord: Chord) -> Self {
        Self { chord, first: None }
    }

    /// Feeds one key event; returns whether it completes a double press.
    pub fn feed(&mut self, event: KeyEvent) -> bool {
        if !event.down || event.repeat || is_modifier(event.vk) {
            return false;
        }
        if event.vk != self.chord.key || event.modifiers != self.chord.modifiers {
            self.first = None;
            return false;
        }
        match self.first.take() {
            Some(first) if event.at.duration_since(first) <= DOUBLE_PRESS_WINDOW => true,
            _ => {
                self.first = Some(event.at);
                false
            }
        }
    }
}

/// Whether `key` is a modifier key.
fn is_modifier(key: u32) -> bool {
    [&vk::CONTROL[..], &vk::ALT, &vk::SHIFT, &vk::WIN].iter().any(|keys| keys.contains(&key))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LCTRL: u32 = 0xA2;
    const RCTRL: u32 = 0xA3;
    const LSHIFT: u32 = 0xA0;
    const C: u32 = 0x43;
    const V: u32 = 0x56;

    /// Plays key events at millisecond offsets, as the hook reports them:
    /// with the keys held just before each event (Windows' own key state,
    /// simulated here from the events played). Returns the offsets at which
    /// the detector fired.
    fn play(events: &[(u64, u32, bool)]) -> Vec<u64> {
        let mut held = Vec::new();
        let events: Vec<_> = events
            .iter()
            .map(|&(ms, vk, down)| {
                let event = (ms, vk, down, held.contains(&vk), modifiers_of(&held));
                held.retain(|&k| k != vk);
                if down {
                    held.push(vk);
                }
                event
            })
            .collect();
        play_reported(&events)
    }

    /// Plays events exactly as given: (ms, vk, down, repeat, modifiers).
    fn play_reported(events: &[(u64, u32, bool, bool, Modifiers)]) -> Vec<u64> {
        let start = Instant::now();
        let mut detector = Detector::new(Chord::default());
        events
            .iter()
            .filter(|&&(ms, vk, down, repeat, modifiers)| {
                let at = start + Duration::from_millis(ms);
                let (left_alt, right_alt, scan_code) = (false, false, 0);
                detector.feed(KeyEvent { vk, down, repeat, modifiers, left_alt, right_alt, scan_code, at })
            })
            .map(|&(ms, ..)| ms)
            .collect()
    }

    fn modifiers_of(held: &[u32]) -> Modifiers {
        let mut modifiers = Modifiers::default();
        for &key in held {
            match key {
                LCTRL | RCTRL => modifiers.ctrl = true,
                LSHIFT => modifiers.shift = true,
                _ => {}
            }
        }
        modifiers
    }

    /// Ctrl held, C tapped at each offset, Ctrl released after.
    fn ctrl_c_taps(taps: &[u64]) -> Vec<(u64, u32, bool)> {
        let mut events = vec![(0, LCTRL, true)];
        for &at in taps {
            events.push((at, C, true));
            events.push((at + 30, C, false));
        }
        events.push((taps.last().unwrap() + 60, LCTRL, false));
        events
    }

    #[test]
    fn two_presses_within_500_ms_fire() {
        assert_eq!(play(&ctrl_c_taps(&[10, 300])), [300]);
        assert_eq!(play(&ctrl_c_taps(&[10, 510])), [510], "exactly 500 ms still counts");
    }

    #[test]
    fn ctrl_may_be_released_between_the_presses() {
        let events = [
            (0, LCTRL, true),
            (10, C, true),
            (40, C, false),
            (60, LCTRL, false),
            (200, RCTRL, true),
            (220, C, true),
        ];
        assert_eq!(play(&events), [220]);
    }

    #[test]
    fn slower_presses_dont_fire() {
        assert_eq!(play(&ctrl_c_taps(&[10, 511])), Vec::<u64>::new());
        // ...but the slow second press can start a new double press.
        assert_eq!(play(&ctrl_c_taps(&[10, 700, 900])), [900]);
    }

    #[test]
    fn a_third_press_starts_over() {
        assert_eq!(play(&ctrl_c_taps(&[10, 200, 300, 400])), [200, 400]);
    }

    #[test]
    fn a_key_in_between_resets_it() {
        let events = [
            (0, LCTRL, true),
            (10, C, true),
            (40, C, false),
            (100, V, true),
            (130, V, false),
            (200, C, true),
        ];
        assert_eq!(play(&events), Vec::<u64>::new());
    }

    #[test]
    fn auto_repeat_while_held_doesnt_count_as_two_presses() {
        let events = [
            (0, LCTRL, true),
            (10, C, true),
            (300, C, true),
            (330, C, true),
            (360, C, true),
            (400, C, false),
        ];
        assert_eq!(play(&events), Vec::<u64>::new());
        // Holding the chord the second time is still one press.
        let events = [
            (0, LCTRL, true),
            (10, C, true),
            (40, C, false),
            (100, C, true),
            (400, C, true),
            (430, C, true),
        ];
        assert_eq!(play(&events), [100]);
    }

    #[test]
    fn key_ups_the_hook_never_saw_dont_swallow_the_next_presses() {
        // Windows doesn't always pass every event to a low-level hook (seen
        // when the lookup window is shown): here the key-ups of C and Ctrl
        // after a double press go missing, yet Windows' key state says both
        // are up when the next double press starts.
        let ctrl = Modifiers { ctrl: true, ..Modifiers::default() };
        let none = Modifiers::default();
        let events = [
            (0, LCTRL, true, false, none),
            (10, C, true, false, ctrl),
            (40, C, false, true, ctrl),
            (200, C, true, false, ctrl),
            // C and Ctrl released, unseen.
            (3000, LCTRL, true, false, none),
            (3010, C, true, false, ctrl),
            (3040, C, false, true, ctrl),
            (3200, C, true, false, ctrl),
        ];
        assert_eq!(play_reported(&events), [200, 3200]);
    }

    #[test]
    fn a_missing_modifier_doesnt_fire() {
        let events = [(0, LCTRL, true), (10, C, true), (40, C, false), (50, LCTRL, false), (100, C, true)];
        assert_eq!(play(&events), Vec::<u64>::new());
        let plain_c_twice = [(10, C, true), (40, C, false), (100, C, true)];
        assert_eq!(play(&plain_c_twice), Vec::<u64>::new());
    }

    #[test]
    fn an_extra_modifier_doesnt_fire() {
        let events = [
            (0, LCTRL, true),
            (10, C, true),
            (40, C, false),
            (60, LSHIFT, true),
            (100, C, true),
        ];
        assert_eq!(play(&events), Vec::<u64>::new());
    }
}
