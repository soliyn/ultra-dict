//! The hover chord detector (docs/spec-v2.md, "Hover lookup", "Trigger"):
//! decides, from the keyboard hook's key events alone, when the hover
//! lookup's modifier chord (Ctrl+Alt by default) starts and stops being
//! held. Pure, so it is tested on every platform.

use super::KeyEvent;
use super::detector::vk;
use crate::settings::HoverChord;

/// AltGr reaches Windows as a synthetic Left Ctrl with this scan code (the
/// `scanCode` field itself, not `0x1D` with the extended flag), then Right Alt.
const ALTGR_CTRL_SCAN_CODE: u32 = 0x21D;
const LEFT_ALT: u32 = 0xA4;

/// What the hook tells the hover worker: the chord starting or stopping
/// being held (from [`ChordDetector::feed`]), or another key going down
/// ([`ChordDetector::is_other_key`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChordEvent {
    Pressed,
    Released,
    OtherKey,
}

/// Watches key events for the hover chord.
///
/// The chord is pressed when one of its modifiers goes down leaving exactly
/// its modifiers held (Alt meaning left Alt with right Alt up), and released
/// when they no longer are. Any other key going down, right Alt included,
/// releases it until one of its modifiers is pressed again, so Ctrl+Alt+Del
/// and Ctrl+Alt+D end it. AltGr's synthetic Left Ctrl is ignored, and no
/// chord counts while right Alt is held, so AltGr+Shift isn't Ctrl+Shift. A key held
/// down repeats key-down events: those change nothing.
///
/// As with [`Detector`](super::Detector), which keys are held comes with
/// each event (Windows' own key state), never from the events seen so far.
#[derive(Debug)]
pub struct ChordDetector {
    chord: HoverChord,
    held: bool,
}

impl ChordDetector {
    pub fn new(chord: HoverChord) -> Self {
        Self { chord, held: false }
    }

    /// Feeds one key event; returns whether it presses or releases the chord
    /// (never [`ChordEvent::OtherKey`]).
    pub fn feed(&mut self, event: KeyEvent) -> Option<ChordEvent> {
        if event.vk == vk::CONTROL[1] && event.scan_code == ALTGR_CTRL_SCAN_CODE {
            return None;
        }
        if !self.is_chord_key(event.vk) {
            return if event.down { self.release() } else { None };
        }
        if !event.down {
            return self.release();
        }
        if event.repeat || self.held || !self.exactly_held_after(&event) {
            return None;
        }
        self.held = true;
        Some(ChordEvent::Pressed)
    }

    /// Whether `event` is a key other than the chord's modifiers going down
    /// (auto-repeat included), which hides the hover popup.
    pub fn is_other_key(&self, event: &KeyEvent) -> bool {
        event.down && !self.is_chord_key(event.vk)
    }

    fn release(&mut self) -> Option<ChordEvent> {
        std::mem::take(&mut self.held).then_some(ChordEvent::Released)
    }

    /// Whether `key` is one of the chord's modifier keys.
    fn is_chord_key(&self, key: u32) -> bool {
        let m = self.chord.modifiers();
        (m.ctrl && vk::CONTROL.contains(&key))
            || (m.alt && key == LEFT_ALT)
            || (m.shift && vk::SHIFT.contains(&key))
            || (m.win && vk::WIN.contains(&key))
    }

    /// Whether exactly the chord's modifiers are held once `event`, one of
    /// them going down, has taken effect. Never while right Alt is held:
    /// it may be AltGr, whose synthetic Left Ctrl Windows reports as held.
    fn exactly_held_after(&self, event: &KeyEvent) -> bool {
        if event.right_alt {
            return false;
        }
        let mut held = event.modifiers;
        let key = event.vk;
        held.ctrl |= vk::CONTROL.contains(&key);
        held.shift |= vk::SHIFT.contains(&key);
        held.win |= vk::WIN.contains(&key);
        held.alt = event.left_alt || key == LEFT_ALT;
        held == self.chord.modifiers()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::settings::Modifiers;

    const LCTRL: u32 = 0xA2;
    const RCTRL: u32 = 0xA3;
    const LALT: u32 = 0xA4;
    const RALT: u32 = 0xA5;
    const LSHIFT: u32 = 0xA0;
    const RSHIFT: u32 = 0xA1;
    const LWIN: u32 = 0x5B;
    const D: u32 = 0x44;
    const DEL: u32 = 0x2E;
    /// AltGr's synthetic Left Ctrl, by its scan code.
    const ALTGR_CTRL: (u32, u32) = (LCTRL, 0x21D);

    use ChordEvent::{Pressed, Released};

    /// Plays key events (`vk`, `down`) with ordinary scan codes; see
    /// [`play_scanned`].
    fn play(chord: HoverChord, events: &[(u32, bool)]) -> Vec<(usize, ChordEvent)> {
        let events: Vec<_> = events.iter().map(|&(vk, down)| ((vk, 0x1D), down)).collect();
        play_scanned(chord, &events)
    }

    /// Plays key events ((`vk`, `scan_code`), `down`) as the hook reports
    /// them: with the keys held just before each event (Windows' own key
    /// state, simulated here from the events played). Returns the index of
    /// each event that pressed or released the chord, with what it did.
    fn play_scanned(chord: HoverChord, events: &[((u32, u32), bool)]) -> Vec<(usize, ChordEvent)> {
        let mut detector = ChordDetector::new(chord);
        let mut held: Vec<u32> = Vec::new();
        let mut fired = Vec::new();
        for (i, &((vk, scan_code), down)) in events.iter().enumerate() {
            let has = |keys: &[u32]| keys.iter().any(|k| held.contains(k));
            let event = KeyEvent {
                vk,
                down,
                repeat: down && held.contains(&vk),
                modifiers: Modifiers {
                    ctrl: has(&[LCTRL, RCTRL]),
                    alt: has(&[LALT, RALT]),
                    shift: has(&[LSHIFT, RSHIFT]),
                    win: has(&[LWIN]),
                },
                left_alt: held.contains(&LALT),
                right_alt: held.contains(&RALT),
                scan_code,
                at: Instant::now(),
            };
            held.retain(|&k| k != vk);
            if down {
                held.push(vk);
            }
            if let Some(e) = detector.feed(event) {
                fired.push((i, e));
            }
        }
        fired
    }

    #[test]
    fn each_chord_is_pressed_and_released() {
        let cases = [
            (HoverChord::CtrlAlt, LCTRL, LALT),
            (HoverChord::CtrlShift, RCTRL, LSHIFT),
            (HoverChord::AltShift, LALT, RSHIFT),
            (HoverChord::CtrlWin, LCTRL, LWIN),
        ];
        for (chord, first, second) in cases {
            let events = [(first, true), (second, true), (second, false), (first, false)];
            assert_eq!(play(chord, &events), [(1, Pressed), (2, Released)], "{chord:?}");
            // In either order.
            let events = [(second, true), (first, true), (first, false), (second, false)];
            assert_eq!(play(chord, &events), [(1, Pressed), (2, Released)], "{chord:?}");
        }
    }

    #[test]
    fn half_a_chord_or_another_chord_isnt_pressed() {
        assert_eq!(play(HoverChord::CtrlAlt, &[(LCTRL, true), (LCTRL, false)]), []);
        assert_eq!(play(HoverChord::CtrlAlt, &[(LCTRL, true), (LSHIFT, true)]), []);
        assert_eq!(play(HoverChord::CtrlShift, &[(LCTRL, true), (LALT, true)]), []);
    }

    #[test]
    fn an_extra_modifier_releases_it_until_the_chord_is_pressed_again() {
        let events = [
            (LCTRL, true),
            (LALT, true),
            (LSHIFT, true),
            (LSHIFT, false),
            (LALT, false),
            (LALT, true),
        ];
        assert_eq!(play(HoverChord::CtrlAlt, &events), [(1, Pressed), (2, Released), (5, Pressed)]);
        // Held before the chord, it keeps it from counting.
        let events = [(LSHIFT, true), (LCTRL, true), (LALT, true), (LSHIFT, false)];
        assert_eq!(play(HoverChord::CtrlAlt, &events), []);
    }

    #[test]
    fn another_key_releases_it_until_the_chord_is_pressed_again() {
        // Ctrl+Alt+D (perhaps the clipboard hotkey) and Ctrl+Alt+Del.
        for key in [D, DEL] {
            let events = [
                (LCTRL, true),
                (LALT, true),
                (key, true),
                (key, false),
                (LALT, false),
                (LCTRL, false),
            ];
            assert_eq!(play(HoverChord::CtrlAlt, &events), [(1, Pressed), (2, Released)]);
        }
        let events = [(LCTRL, true), (LALT, true), (D, true), (D, false), (LCTRL, false), (RCTRL, true)];
        assert_eq!(play(HoverChord::CtrlAlt, &events), [(1, Pressed), (2, Released), (5, Pressed)]);
    }

    #[test]
    fn auto_repeat_while_held_changes_nothing() {
        let events = [(LCTRL, true), (LALT, true), (LALT, true), (LALT, true), (LCTRL, true), (LALT, false)];
        assert_eq!(play(HoverChord::CtrlAlt, &events), [(1, Pressed), (5, Released)]);
    }

    #[test]
    fn right_alt_doesnt_count_as_alt() {
        let events = [(LCTRL, true), (RALT, true), (RALT, false), (LCTRL, false)];
        assert_eq!(play(HoverChord::CtrlAlt, &events), []);
        let events = [(RALT, true), (LSHIFT, true)];
        assert_eq!(play(HoverChord::AltShift, &events), []);
        // Pressed while the chord is held, it ends it.
        let events = [(LCTRL, true), (LALT, true), (RALT, true), (RALT, false)];
        assert_eq!(play(HoverChord::CtrlAlt, &events), [(1, Pressed), (2, Released)]);
    }

    #[test]
    fn altgr_never_counts() {
        // AltGr alone, as Ukrainian or Polish layouts send it: a synthetic
        // Left Ctrl, then Right Alt.
        let altgr_down = [(ALTGR_CTRL, true), ((RALT, 0x38), true)];
        let altgr_up = [(ALTGR_CTRL, false), ((RALT, 0x38), false)];
        let typing: Vec<_> = altgr_down.iter().chain(&altgr_up).copied().collect();
        for chord in [HoverChord::CtrlAlt, HoverChord::CtrlShift, HoverChord::AltShift, HoverChord::CtrlWin] {
            assert_eq!(play_scanned(chord, &typing), [], "{chord:?}");
        }
        // With left Alt or Shift held, its synthetic Ctrl would complete
        // Ctrl+Alt or Ctrl+Shift.
        for (chord, modifier) in [(HoverChord::CtrlAlt, LALT), (HoverChord::CtrlShift, LSHIFT)] {
            let mut events = vec![((modifier, 0x38), true)];
            events.extend(altgr_down);
            events.extend(altgr_up);
            assert_eq!(play_scanned(chord, &events), [], "{chord:?}");
        }
    }

    #[test]
    fn altgr_with_another_modifier_never_counts() {
        // Capital letters on Polish or Ukrainian layouts: AltGr and Shift,
        // in either order. Windows still reports AltGr's Left Ctrl as held.
        let altgr_down = [(ALTGR_CTRL, true), ((RALT, 0x38), true)];
        let altgr_up = [(ALTGR_CTRL, false), ((RALT, 0x38), false)];
        let all = [HoverChord::CtrlAlt, HoverChord::CtrlShift, HoverChord::AltShift, HoverChord::CtrlWin];
        for chord in all {
            for modifier in [LSHIFT, RSHIFT, LALT, LWIN] {
                let press = ((modifier, 0x2A), true);
                let lift = ((modifier, 0x2A), false);
                let mut after: Vec<_> = altgr_down.to_vec();
                after.extend([press, lift]);
                after.extend(altgr_up);
                assert_eq!(play_scanned(chord, &after), [], "{chord:?}, AltGr then {modifier:#x}");
                let mut before = vec![press];
                before.extend(altgr_down);
                before.extend(altgr_up);
                before.push(lift);
                assert_eq!(play_scanned(chord, &before), [], "{chord:?}, {modifier:#x} then AltGr");
            }
        }
    }

    #[test]
    fn keys_other_than_the_chords_modifiers_are_other_keys() {
        let detector = ChordDetector::new(HoverChord::CtrlAlt);
        let key = |vk, down, repeat| KeyEvent {
            vk,
            down,
            repeat,
            modifiers: Modifiers::default(),
            left_alt: false,
            right_alt: false,
            scan_code: 0x1D,
            at: Instant::now(),
        };
        for vk in [D, DEL, LSHIFT, RALT, LWIN, 0x1B] {
            assert!(detector.is_other_key(&key(vk, true, false)), "{vk:#x} down");
            assert!(detector.is_other_key(&key(vk, true, true)), "{vk:#x} repeating");
            assert!(!detector.is_other_key(&key(vk, false, false)), "{vk:#x} up");
        }
        for vk in [LCTRL, RCTRL, LALT] {
            assert!(!detector.is_other_key(&key(vk, true, false)), "{vk:#x} is the chord's");
        }
        let shift = ChordDetector::new(HoverChord::CtrlShift);
        assert!(shift.is_other_key(&key(LALT, true, false)));
        assert!(!shift.is_other_key(&key(RSHIFT, true, false)));
    }
}
