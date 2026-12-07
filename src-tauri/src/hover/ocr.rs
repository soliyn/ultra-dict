//! The OCR fallback's decisions (docs/spec-v2.md, "OCR fallback"): which
//! part of the screen to read, and which word of the engines' readings is
//! the one under the pointer. Pure, so it is unit-tested on every platform
//! over recorded readings; `recognise.rs` captures the screen and runs
//! Windows' engines.

use super::word::{all_words, single_word};
use super::{Point, Rect};

/// The band read around the pointer, in logical pixels.
pub const BAND_WIDTH: f64 = 400.0;
pub const BAND_HEIGHT: f64 = 80.0;

/// A word an engine read, its box in physical screen pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrWord {
    pub text: String,
    pub rect: Rect,
}

/// A line an engine read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrLine {
    pub text: String,
    pub words: Vec<OcrWord>,
}

/// What one engine read in the band.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineReading {
    /// The script the engine reads, as its language names it (ISO 15924:
    /// `Latn`, `Cyrl`, ...).
    pub script: String,
    pub lines: Vec<OcrLine>,
}

/// The band to read around `at`: [`BAND_WIDTH`] by [`BAND_HEIGHT`] logical
/// pixels at the monitor's `scale`, centred on the pointer and clipped to
/// the `monitor` it is on (physical pixels). `None` if nothing is left.
pub fn band(at: Point, monitor: Rect, scale: f64) -> Option<Rect> {
    let width = (BAND_WIDTH * scale).round() as i32;
    let height = (BAND_HEIGHT * scale).round() as i32;
    let (left, top) = ((at.x - width / 2).max(monitor.left), (at.y - height / 2).max(monitor.top));
    let right = (at.x - width / 2 + width).min(monitor.left + monitor.width);
    let bottom = (at.y - height / 2 + height).min(monitor.top + monitor.height);
    (right > left && bottom > top).then(|| Rect { left, top, width: right - left, height: bottom - top })
}

/// The words to try, in order, as the word under `at`, from each engine's
/// `readings` in the order of the user's languages: the word whose box holds
/// the pointer, by our word rules.
///
/// Every engine answers in its own script whatever the text, so the line
/// under the pointer decides which reading counts: the first engine for a
/// non-Latin script whose reading of that line is more than half letters of
/// its script claims it, and then only its word is tried; otherwise the
/// Latin-script engines' words are, each once. With the whole text of the
/// text element there (`element_text`, from Qt WebEngine), only a word that
/// is one of its words counts, in any letter case, which catches misreadings.
pub fn candidates(readings: &[EngineReading], at: Point, element_text: Option<&str>) -> Vec<(String, Rect)> {
    let claimed = readings.iter().find(|reading| {
        reading.script != LATIN && line_at(reading, at).is_some_and(|line| mostly_in(&line.text, &reading.script))
    });
    let engines: Vec<&EngineReading> = match claimed {
        Some(reading) => vec![reading],
        None => readings.iter().filter(|reading| reading.script == LATIN).collect(),
    };
    let allowed: Option<Vec<String>> = element_text.map(|text| all_words(text).map(str::to_lowercase).collect());
    let mut found: Vec<(String, Rect)> = Vec::new();
    for reading in engines {
        let Some(word) = line_at(reading, at).and_then(|line| line.words.iter().find(|w| w.rect.contains(at))) else {
            continue;
        };
        let Some(text) = single_word(&word.text) else {
            continue;
        };
        if allowed.as_ref().is_some_and(|allowed| !allowed.contains(&text.to_lowercase())) {
            continue;
        }
        if !found.iter().any(|(seen, _)| *seen == text) {
            found.push((text, word.rect));
        }
    }
    found
}

/// The ISO 15924 code of the Latin script.
const LATIN: &str = "Latn";

/// The line of `reading` under `at`: of those whose words' boxes span the
/// point's height, the one nearest it across, so a pointer between two words
/// or just past a line's end still finds its line (the engines' boxes
/// differ a little).
fn line_at(reading: &EngineReading, at: Point) -> Option<&OcrLine> {
    reading
        .lines
        .iter()
        .filter_map(|line| {
            let mut words = line.words.iter().map(|w| w.rect);
            let span = words.next().map(|first| words.fold(first, union))?;
            (span.top..span.top + span.height).contains(&at.y).then_some((line, span))
        })
        .min_by_key(|(_, span)| (span.left - at.x).max(at.x - (span.left + span.width - 1)).max(0))
        .map(|(line, _)| line)
}

fn union(a: Rect, b: Rect) -> Rect {
    let (left, top) = (a.left.min(b.left), a.top.min(b.top));
    let right = (a.left + a.width).max(b.left + b.width);
    let bottom = (a.top + a.height).max(b.top + b.height);
    Rect { left, top, width: right - left, height: bottom - top }
}

/// Whether more than half the letters of `text` are in `script` (ISO
/// 15924). A script we don't know claims nothing.
fn mostly_in(text: &str, script: &str) -> bool {
    let (mut letters, mut in_script) = (0, 0);
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        letters += 1;
        if is_in(c, script) {
            in_script += 1;
        }
    }
    in_script * 2 > letters
}

/// Whether `c` is a letter of `script`, for the scripts Windows has OCR
/// engines for.
fn is_in(c: char, script: &str) -> bool {
    let u = u32::from(c);
    let han = matches!(u, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F);
    match script {
        "Cyrl" => matches!(u, 0x0400..=0x052F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F),
        "Grek" => matches!(u, 0x0370..=0x03FF | 0x1F00..=0x1FFF),
        "Arab" => matches!(u, 0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF),
        "Hans" | "Hant" | "Hani" => han,
        "Jpan" => han || matches!(u, 0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F),
        "Kore" => han || matches!(u, 0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn pt(x: i32, y: i32) -> Point {
        Point { x, y }
    }

    const fn rect(left: i32, top: i32, width: i32, height: i32) -> Rect {
        Rect { left, top, width, height }
    }

    /// A 3840x2160 monitor at 175 %.
    const MONITOR: Rect = rect(0, 0, 3840, 2160);

    #[test]
    fn the_band_is_400_by_80_logical_pixels_centred_on_the_pointer() {
        assert_eq!(band(pt(1000, 700), MONITOR, 1.75), Some(rect(650, 630, 700, 140)));
        assert_eq!(band(pt(1000, 700), MONITOR, 1.0), Some(rect(800, 660, 400, 80)));
    }

    #[test]
    fn the_band_is_clipped_to_its_monitor() {
        assert_eq!(band(pt(100, 20), MONITOR, 1.75), Some(rect(0, 0, 450, 90)));
        assert_eq!(band(pt(3830, 2155), MONITOR, 1.75), Some(rect(3480, 2085, 360, 75)));
        let right = rect(3840, 0, 1920, 1080);
        assert_eq!(band(pt(3850, 500), right, 1.0), Some(rect(3840, 460, 210, 80)));
        assert_eq!(band(pt(100, 100), rect(0, 0, 0, 0), 1.0), None);
    }

    fn word(text: &str, rect: Rect) -> OcrWord {
        OcrWord { text: text.into(), rect }
    }

    fn line(words: &[OcrWord]) -> OcrLine {
        let text = words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        OcrLine { text, words: words.to_vec() }
    }

    fn engine(script: &str, lines: &[OcrLine]) -> EngineReading {
        EngineReading { script: script.into(), lines: lines.to_vec() }
    }

    fn found(text: &str, rect: Rect) -> (String, Rect) {
        (text.into(), rect)
    }

    // The spike's English line on a web page (20 px CSS at 175 %), as the
    // English and the Russian engines read it.
    const FISH: Rect = rect(700, 625, 70, 36);
    const ABOUND: Rect = rect(785, 625, 120, 36);
    const LAKE: Rect = rect(1000, 625, 80, 36);
    const GAME: Rect = rect(1350, 625, 90, 36);

    fn english_line_en() -> OcrLine {
        line(&[word("Fish", FISH), word("abound", ABOUND), word("lake.", LAKE), word("game.", GAME)])
    }

    fn english_line_ru() -> OcrLine {
        line(&[word("Fish", FISH), word("abound", ABOUND), word("lake.", LAKE), word("дате.", GAME)])
    }

    // The spike's Russian line: "лес" read by the English engine as "nec".
    const LES: Rect = rect(1240, 680, 60, 36);
    const ETOM: Rect = rect(840, 680, 80, 36);

    fn russian_line_en() -> OcrLine {
        line(&[word("B", rect(800, 680, 20, 36)), word("3TOM", ETOM), word("nec", LES)])
    }

    fn russian_line_ru() -> OcrLine {
        line(&[word("В", rect(800, 680, 20, 36)), word("этом", ETOM), word("лес", LES)])
    }

    #[test]
    fn the_word_whose_box_holds_the_pointer() {
        let en = [engine("Latn", &[english_line_en()])];
        assert_eq!(candidates(&en, pt(800, 640), None), vec![found("abound", ABOUND)]);
        assert_eq!(candidates(&en, pt(1010, 640), None), vec![found("lake", LAKE)], "trimmed by our rules");
        assert_eq!(candidates(&en, pt(780, 640), None), vec![], "between words");
        assert_eq!(candidates(&en, pt(800, 700), None), vec![], "below the line");
    }

    #[test]
    fn a_box_that_is_no_word_by_our_rules_gives_none() {
        let en = [engine("Latn", &[line(&[word("—", ABOUND)]), line(&[word("fish,chips", LAKE)])])];
        assert_eq!(candidates(&en, pt(800, 640), None), vec![]);
        assert_eq!(candidates(&en, pt(1010, 640), None), vec![]);
    }

    #[test]
    fn a_line_mostly_in_a_non_latin_script_is_read_by_that_engine_alone() {
        let both = [engine("Latn", &[russian_line_en()]), engine("Cyrl", &[russian_line_ru()])];
        assert_eq!(candidates(&both, pt(1250, 690), None), vec![found("лес", LES)]);
        assert_eq!(candidates(&both, pt(850, 690), None), vec![found("этом", ETOM)]);
    }

    #[test]
    fn otherwise_the_latin_engines_read_it() {
        let both = [engine("Latn", &[english_line_en()]), engine("Cyrl", &[english_line_ru()])];
        assert_eq!(candidates(&both, pt(1360, 640), None), vec![found("game", GAME)]);
        let ru_first = [engine("Cyrl", &[english_line_ru()]), engine("Latn", &[english_line_en()])];
        assert_eq!(candidates(&ru_first, pt(1360, 640), None), vec![found("game", GAME)]);
    }

    #[test]
    fn latin_engines_are_tried_in_the_language_order() {
        let en = engine("Latn", &[line(&[word("Strasse", ABOUND)])]);
        let de = engine("Latn", &[line(&[word("Straße", ABOUND)])]);
        let fr = engine("Latn", &[line(&[word("Strasse", ABOUND)])]);
        assert_eq!(
            candidates(&[de, en, fr], pt(800, 640), None),
            vec![found("Straße", ABOUND), found("Strasse", ABOUND)],
            "each word once"
        );
    }

    #[test]
    fn a_claiming_engine_without_a_word_there_gives_none() {
        // The Russian engine's reading of the line is Cyrillic, but its
        // boxes miss the pointer.
        let ru = line(&[word("В", rect(800, 680, 20, 36)), word("лес", rect(1240, 680, 40, 36))]);
        let both = [engine("Latn", &[russian_line_en()]), engine("Cyrl", &[ru])];
        assert_eq!(candidates(&both, pt(1290, 690), None), vec![]);
    }

    #[test]
    fn other_scripts_claim_their_lines_too() {
        let forest = rect(800, 625, 100, 36);
        let en = engine("Latn", &[line(&[word("6aoos", forest)])]);
        let el = engine("Grek", &[line(&[word("δάσος", forest)])]);
        assert_eq!(candidates(&[en, el], pt(810, 640), None), vec![found("δάσος", forest)]);
    }

    #[test]
    fn with_a_text_element_s_text_the_word_must_be_one_of_its_words() {
        // Anki's deck list: the Russian engine misreads "Intermediate".
        let deck = rect(1800, 690, 160, 36);
        let text = Some("English Collocations in Use Intermediate");
        let en = engine("Latn", &[line(&[word("Intermediate", deck)])]);
        let misread = engine("Latn", &[line(&[word("lntermediate", deck)])]);
        assert_eq!(candidates(&[misread.clone(), en.clone()], pt(1843, 705), text), vec![found("Intermediate", deck)]);
        assert_eq!(candidates(&[misread], pt(1843, 705), text), vec![]);
        let shouted = engine("Latn", &[line(&[word("INTERMEDIATE,", deck)])]);
        assert_eq!(candidates(&[shouted], pt(1843, 705), text), vec![found("INTERMEDIATE", deck)], "in any case");
        assert_eq!(candidates(&[en], pt(1843, 705), None), vec![found("Intermediate", deck)]);
    }
}
