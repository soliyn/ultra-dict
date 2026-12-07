//! The OCR fallback's decisions (docs/spec-v2.md, "OCR fallback"): which
//! part of the screen to read, and which word of the engines' readings is
//! the one under the pointer. Pure, so it is unit-tested on every platform
//! over recorded readings; `recognise.rs` captures the screen and runs
//! Windows' engines.

use unicode_script::{Script as UnicodeScriptName, UnicodeScript};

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
    /// The script the engine reads.
    pub script: Script,
    pub lines: Vec<OcrLine>,
}

/// The script an OCR engine reads, from its language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Script {
    /// Latin, or a script that can't be determined: such an engine reads a
    /// line only when no other engine claims it.
    Latin,
    /// Another script, as the Unicode scripts its letters are in (Japanese:
    /// Han, Hiragana and Katakana).
    Other(Vec<UnicodeScriptName>),
}

impl Script {
    /// The script of a language whose script is `code` (ISO 15924, as
    /// Windows' `Language::Script` gives it; `None` if it gives none). Any
    /// script Unicode has works, and so do the codes for Han-based writing
    /// (`Hans`, `Hant`, `Jpan`, `Kore`). One that can't be determined counts
    /// as Latin, which is logged at debug.
    pub fn from_code(code: Option<&str>) -> Self {
        use UnicodeScriptName as U;
        let mut scripts = match code {
            Some("Hans" | "Hant") => vec![U::Han],
            Some("Jpan") => vec![U::Han, U::Hiragana, U::Katakana],
            Some("Kore") => vec![U::Han, U::Hangul],
            Some(code) => U::from_short_name(code).into_iter().collect(),
            None => Vec::new(),
        };
        scripts.retain(|s| !matches!(s, U::Latin | U::Common | U::Inherited | U::Unknown));
        if scripts.is_empty() {
            if code != Some("Latn") {
                tracing::debug!("hover OCR: the script {code:?} is unknown, so its engine reads as a Latin one");
            }
            Self::Latin
        } else {
            Self::Other(scripts)
        }
    }

    /// Whether an engine of this script claims a line it read as `text`:
    /// more than half its letters are in the script. Latin claims nothing.
    pub fn claims(&self, text: &str) -> bool {
        let Self::Other(scripts) = self else {
            return false;
        };
        let (mut letters, mut in_script) = (0, 0);
        for c in text.chars().filter(|c| c.is_alphabetic()) {
            letters += 1;
            let of = c.script_extension();
            if !of.is_common() && !of.is_inherited() && scripts.iter().any(|&s| of.contains_script(s)) {
                in_script += 1;
            }
        }
        in_script * 2 > letters
    }
}

/// The band to read around `at`: [`BAND_WIDTH`] by [`BAND_HEIGHT`] logical
/// pixels at the monitor's `scale`, centred on the pointer and clipped to
/// the `monitor` it is on (physical pixels). `None` if nothing is left.
pub fn band(at: Point, monitor: Rect, scale: f64) -> Option<Rect> {
    let width = (BAND_WIDTH * scale).round() as i32;
    let height = (BAND_HEIGHT * scale).round() as i32;
    let (left, top) = ((at.x - width / 2).max(monitor.left), (at.y - height / 2).max(monitor.top));
    let right = (at.x - width / 2 + width).min(monitor.right());
    let bottom = (at.y - height / 2 + height).min(monitor.bottom());
    (right > left && bottom > top).then(|| Rect::from_edges(left, top, right, bottom))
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
    let claimed =
        readings.iter().find(|reading| line_at(reading, at).is_some_and(|line| reading.script.claims(&line.text)));
    let engines: Vec<&EngineReading> = match claimed {
        Some(reading) => vec![reading],
        None => readings.iter().filter(|reading| reading.script == Script::Latin).collect(),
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
            let span = words.next().map(|first| words.fold(first, Rect::union))?;
            (span.top..span.bottom()).contains(&at.y).then_some((line, span))
        })
        .min_by_key(|(_, span)| (span.left - at.x).max(at.x - (span.right() - 1)).max(0))
        .map(|(line, _)| line)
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
        EngineReading { script: Script::from_code(Some(script)), lines: lines.to_vec() }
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

    #[test]
    fn a_script_is_known_by_its_iso_15924_code() {
        assert_eq!(Script::from_code(Some("Latn")), Script::Latin);
        assert!(matches!(Script::from_code(Some("Cyrl")), Script::Other(_)));
        assert!(matches!(Script::from_code(Some("Jpan")), Script::Other(_)), "a Han-based code");
        assert!(matches!(Script::from_code(Some("Thai")), Script::Other(_)), "any script Unicode knows");
    }

    #[test]
    fn a_script_that_cant_be_determined_counts_as_latin() {
        assert_eq!(Script::from_code(None), Script::Latin);
        assert_eq!(Script::from_code(Some("")), Script::Latin);
        assert_eq!(Script::from_code(Some("Qaaa")), Script::Latin);
        assert_eq!(Script::from_code(Some("Zyyy")), Script::Latin, "Common is no script of its own");
    }

    #[test]
    fn an_engine_of_an_unknown_script_reads_only_unclaimed_lines() {
        let forest = rect(800, 625, 100, 36);
        let unknown = engine("Qaaa", &[line(&[word("forest", forest)])]);
        let ru = engine("Cyrl", &[line(&[word("лес", forest)])]);
        assert_eq!(candidates(&[unknown.clone(), ru], pt(810, 640), None), vec![found("лес", forest)]);
        let ru_on_latin = engine("Cyrl", &[line(&[word("fores", forest)])]);
        assert_eq!(candidates(&[ru_on_latin, unknown], pt(810, 640), None), vec![found("forest", forest)]);
    }

    #[test]
    fn a_line_is_claimed_by_more_than_half_its_letters() {
        let cyrillic = Script::from_code(Some("Cyrl"));
        let greek = Script::from_code(Some("Grek"));
        assert!(cyrillic.claims("В этом лесу"));
        assert!(cyrillic.claims("лесной (wood)"), "6 of 10 letters");
        assert!(!cyrillic.claims("лесной (forest)"), "half is not enough");
        assert!(!cyrillic.claims("δάσος"));
        assert!(greek.claims("δάσος, 1821"));
        assert!(!greek.claims("Fish abound in the lake."));
        assert!(!Script::Latin.claims("Fish abound in the lake."), "Latin never claims a line");
        assert!(!cyrillic.claims("1821 —"), "no letters");
    }
}
