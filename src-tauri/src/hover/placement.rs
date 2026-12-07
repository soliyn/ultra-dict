//! Where the hover popup goes (docs/spec-v2.md, "Hover lookup", "Popup"):
//! just below the word, its left edge at the word's, above the word if
//! there is no room below, always inside the work area of the word's
//! monitor. Pure, so it is unit-tested; the popup module feeds it the
//! monitors.

use tauri::{PhysicalPosition, PhysicalSize};

use super::Rect as WordRect;
use crate::settings::Size;
use crate::window::{Rect, Screen, clamped, screen_near};

/// The popup's size until the user resizes it, in logical pixels.
pub const WIDTH: f64 = 420.0;
pub const HEIGHT: f64 = 300.0;

/// Where the popup opens for the word at `word` (physical screen pixels),
/// at its remembered `size` or else 420x300, both in logical pixels at the
/// scale of the word's monitor (see [`word_screen`]). A size larger than
/// the work area is clamped to it. With no monitors at all, it goes just
/// below the word.
pub fn placement(word: WordRect, size: Option<Size>, screens: &[Screen]) -> Rect {
    let (width, height) = size.map_or((WIDTH, HEIGHT), |size| (f64::from(size.width), f64::from(size.height)));
    let size_at = |scale: f64| PhysicalSize::new((width * scale).round() as u32, (height * scale).round() as u32);
    let (top, bottom) = (i64::from(word.top), i64::from(word.top) + i64::from(word.height));
    let Some(screen) = word_screen(word, screens) else {
        return Rect { position: PhysicalPosition::new(word.left, bottom as i32), size: size_at(1.0) };
    };
    let area = &screen.work_area;
    let size = clamped(size_at(screen.scale), area);
    let (area_left, area_top) = (i64::from(area.position.x), i64::from(area.position.y));
    let (area_right, area_bottom) = (area_left + i64::from(area.size.width), area_top + i64::from(area.size.height));
    let (width, height) = (i64::from(size.width), i64::from(size.height));
    let y = if bottom + height <= area_bottom {
        bottom
    } else if top - height >= area_top {
        top - height
    } else if area_bottom - bottom >= top - area_top {
        bottom
    } else {
        top - height
    };
    // The size fits the area, so these ranges aren't empty.
    let x = i64::from(word.left).clamp(area_left, area_right - width);
    let y = y.clamp(area_top, area_bottom - height);
    Rect { position: PhysicalPosition::new(x as i32, y as i32), size }
}

/// The monitor of the word at `word` (physical screen pixels): the one
/// under its centre, or the nearest.
pub fn word_screen(word: WordRect, screens: &[Screen]) -> Option<&Screen> {
    let centre = PhysicalPosition::new(
        f64::from(word.left) + f64::from(word.width) / 2.0,
        f64::from(word.top) + f64::from(word.height) / 2.0,
    );
    screen_near(screens, centre)
}

#[cfg(test)]
mod tests {
    use tauri::PhysicalRect;

    use super::*;

    fn screen(x: i32, y: i32, width: u32, height: u32, scale: f64) -> Screen {
        Screen {
            work_area: PhysicalRect { position: PhysicalPosition::new(x, y), size: PhysicalSize::new(width, height) },
            scale,
        }
    }

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { position: PhysicalPosition::new(x, y), size: PhysicalSize::new(width, height) }
    }

    fn word(left: i32, top: i32, width: i32, height: i32) -> WordRect {
        WordRect { left, top, width, height }
    }

    /// A 1920x1040 monitor on the left at 150 %, and a 1920x1000 one at
    /// 100 % on the right with its taskbar on top.
    fn two_monitors() -> Vec<Screen> {
        vec![screen(-1920, 0, 1920, 1040, 1.5), screen(0, 40, 1920, 1000, 1.0)]
    }

    #[test]
    fn it_opens_below_the_word_at_its_left_edge() {
        assert_eq!(placement(word(100, 200, 60, 20), None, &two_monitors()), rect(100, 220, 420, 300));
    }

    #[test]
    fn it_flips_above_the_word_without_room_below() {
        // 920 + 300 would pass the bottom at 1040.
        assert_eq!(placement(word(100, 900, 60, 20), None, &two_monitors()), rect(100, 600, 420, 300));
        // Exactly fitting below stays below.
        assert_eq!(placement(word(100, 720, 60, 20), None, &two_monitors()), rect(100, 740, 420, 300));
    }

    #[test]
    fn it_is_clamped_at_the_left_and_right_edges() {
        assert_eq!(placement(word(1800, 200, 60, 20), None, &two_monitors()), rect(1500, 220, 420, 300));
        // A word partly off the left monitor's left edge: 630x450 at 150 %.
        assert_eq!(placement(word(-1930, 200, 60, 20), None, &two_monitors()), rect(-1920, 220, 630, 450));
    }

    #[test]
    fn it_is_clamped_at_the_top_and_bottom_edges() {
        // A short work area, 40..440: room on neither side, so it takes the
        // roomier one and is pushed inside.
        let short = [screen(0, 40, 1920, 400, 1.0)];
        assert_eq!(placement(word(100, 300, 60, 20), None, &short), rect(100, 40, 420, 300), "above, at the top");
        assert_eq!(placement(word(100, 150, 60, 20), None, &short), rect(100, 140, 420, 300), "below, at the bottom");
    }

    #[test]
    fn it_takes_the_scale_of_the_words_monitor() {
        assert_eq!(placement(word(-1000, 100, 90, 30), None, &two_monitors()), rect(-1000, 130, 630, 450));
        // A word straddling both monitors goes by its centre.
        assert_eq!(placement(word(-20, 100, 60, 20), None, &two_monitors()), rect(0, 120, 420, 300));
        assert_eq!(placement(word(-60, 100, 50, 20), None, &two_monitors()), rect(-630, 120, 630, 450));
    }

    #[test]
    fn a_remembered_size_is_used_and_clamped_to_the_work_area() {
        let size = Some(Size { width: 500, height: 350 });
        assert_eq!(placement(word(100, 200, 60, 20), size, &two_monitors()), rect(100, 220, 500, 350));
        // In logical pixels: the same size looks the same at 150 %.
        assert_eq!(placement(word(-1000, 200, 60, 20), size, &two_monitors()), rect(-1000, 220, 750, 525));
        let huge = Some(Size { width: 3000, height: 2000 });
        assert_eq!(placement(word(100, 200, 60, 20), huge, &two_monitors()), rect(0, 40, 1920, 1000));
    }

    #[test]
    fn a_word_off_every_monitor_goes_to_the_nearest() {
        assert_eq!(placement(word(2500, 200, 60, 20), None, &two_monitors()), rect(1500, 220, 420, 300));
    }

    #[test]
    fn without_monitors_it_goes_below_the_word() {
        assert_eq!(placement(word(100, 200, 60, 20), None, &[]), rect(100, 220, 420, 300));
    }
}
