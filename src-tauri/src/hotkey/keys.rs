//! The keys a hotkey may use, named as settings store them: by their W3C
//! `KeyboardEvent.code` (`"KeyC"`, `"Digit1"`, `"F5"`). Pure, so it is
//! tested on every platform.
//!
//! The names stand for the key's US-layout meaning, which is also how
//! Windows names keys (virtual-key codes): `"KeyC"` is whatever key types C
//! on the user's layout, so Ctrl+C means copy everywhere. The Hotkeys page
//! records letters and digits by the character typed, other keys by
//! position. The global-shortcut plugin maps the same names to the same
//! virtual keys.

/// Why a shortcut's key was refused, shown as it is.
pub const UNUSABLE_KEY: &str = "A shortcut can't use that key.";

/// The Windows virtual-key code of the key `code` names, or `None` if a
/// hotkey can't use it (unknown, or a modifier key).
pub fn virtual_key(code: &str) -> Option<u32> {
    if let Some(letter) = code.strip_prefix("Key") {
        return single(letter, 'A'..='Z');
    }
    if let Some(digit) = code.strip_prefix("Digit") {
        return single(digit, '0'..='9');
    }
    if let Some(digit) = code.strip_prefix("Numpad")
        && let Some(vk) = single(digit, '0'..='9')
    {
        return Some(vk - 0x30 + 0x60);
    }
    if let Some(n) = code.strip_prefix('F').and_then(|n| n.parse::<u32>().ok())
        && (1..=24).contains(&n)
        && !code.starts_with("F0")
    {
        return Some(0x6F + n);
    }
    Some(match code {
        "Backspace" => 0x08,
        "Tab" => 0x09,
        "Enter" | "NumpadEnter" => 0x0D,
        "Pause" => 0x13,
        "CapsLock" => 0x14,
        "Escape" => 0x1B,
        "Space" => 0x20,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "End" => 0x23,
        "Home" => 0x24,
        "ArrowLeft" => 0x25,
        "ArrowUp" => 0x26,
        "ArrowRight" => 0x27,
        "ArrowDown" => 0x28,
        "PrintScreen" => 0x2C,
        "Insert" => 0x2D,
        "Delete" => 0x2E,
        "NumpadMultiply" => 0x6A,
        "NumpadAdd" => 0x6B,
        "NumpadSubtract" => 0x6D,
        "NumpadDecimal" => 0x6E,
        "NumpadDivide" => 0x6F,
        "NumLock" => 0x90,
        "ScrollLock" => 0x91,
        "Semicolon" => 0xBA,
        "Equal" => 0xBB,
        "Comma" => 0xBC,
        "Minus" => 0xBD,
        "Period" => 0xBE,
        "Slash" => 0xBF,
        "Backquote" => 0xC0,
        "BracketLeft" => 0xDB,
        "Backslash" => 0xDC,
        "BracketRight" => 0xDD,
        "Quote" => 0xDE,
        _ => return None,
    })
}

/// The code of `text` if it is one character in `range` (whose virtual-key
/// codes are their ASCII codes).
fn single(text: &str, range: std::ops::RangeInclusive<char>) -> Option<u32> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if range.contains(&c) => Some(c as u32),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_digits_are_their_ascii_codes() {
        assert_eq!(virtual_key("KeyA"), Some(0x41));
        assert_eq!(virtual_key("KeyC"), Some(0x43));
        assert_eq!(virtual_key("KeyZ"), Some(0x5A));
        assert_eq!(virtual_key("Digit0"), Some(0x30));
        assert_eq!(virtual_key("Digit9"), Some(0x39));
    }

    #[test]
    fn other_keys_have_their_windows_codes() {
        assert_eq!(virtual_key("F1"), Some(0x70));
        assert_eq!(virtual_key("F12"), Some(0x7B));
        assert_eq!(virtual_key("F24"), Some(0x87));
        assert_eq!(virtual_key("Numpad0"), Some(0x60));
        assert_eq!(virtual_key("Numpad7"), Some(0x67));
        assert_eq!(virtual_key("Space"), Some(0x20));
        assert_eq!(virtual_key("Insert"), Some(0x2D));
        assert_eq!(virtual_key("Semicolon"), Some(0xBA));
        assert_eq!(virtual_key("Quote"), Some(0xDE));
    }

    #[test]
    fn unknown_names_and_modifier_keys_are_refused() {
        for code in [
            "", "Key", "KeyAB", "Keya", "Digit10", "F0", "F25", "F01", "ControlLeft", "AltRight",
            "ShiftLeft", "MetaLeft", "Fn", "Unidentified",
        ] {
            assert_eq!(virtual_key(code), None, "{code}");
        }
    }
}
