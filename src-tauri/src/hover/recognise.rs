//! Reading the screen around the pointer with Windows' text recognition
//! (docs/spec-v2.md, "OCR fallback"): the band from [`band`] captured with
//! GDI, then one pass of `Windows.Media.Ocr` per installed OCR language
//! among the user's Windows languages. Which word counts is decided in
//! `ocr.rs`. With `uia.rs` and `win32.rs`, the only files using the
//! `windows` crate.
//!
//! A [`Recogniser`] belongs to the hover worker's thread, in the
//! multithreaded apartment, where waiting on an engine's answer is allowed.
//! The capture stays in memory and is never kept.

use std::ffi::c_void;
use std::time::Instant;

use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine, OcrResult};
use windows::Storage::Streams::DataWriter;
use windows::System::UserProfile::GlobalizationPreferences;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::Error;

use super::ocr::{EngineReading, OcrLine, OcrWord, band};
use super::{Point, Rect};

/// One OCR engine, for one language.
struct Engine {
    engine: OcrEngine,
    /// The language's script (ISO 15924), for [`EngineReading::script`].
    script: String,
}

/// Windows' OCR engines for the user's languages, in their order.
pub struct Recogniser {
    engines: Vec<Engine>,
}

impl Recogniser {
    /// An engine for each of the user's Windows languages that has an OCR
    /// pack installed, in the user's order. The error is readable.
    pub fn new() -> Result<Self, String> {
        let engines = engines()
            .map_err(|e| format!("text recognition can't be started: {}", e.message()))?
            .into_iter()
            .map(|(engine, language)| {
                let script = language.Script().map(|s| s.to_string()).unwrap_or_default();
                tracing::debug!("text recognition in {} ({script})", tag_of(&engine, &language));
                Engine { engine, script }
            })
            .collect();
        Ok(Self { engines })
    }

    /// What each engine reads in the band around `at`, in physical screen
    /// pixels; empty if no OCR language is installed or the capture fails.
    pub fn read(&self, at: Point) -> Vec<EngineReading> {
        if self.engines.is_empty() {
            return Vec::new();
        }
        let Some((monitor, scale)) = monitor_at(at) else {
            return Vec::new();
        };
        let Some(band) = band(at, monitor, scale) else {
            return Vec::new();
        };
        let started = Instant::now();
        let bitmap = match capture(band).and_then(|pixels| to_bitmap(&pixels, band)) {
            Ok(bitmap) => bitmap,
            Err(e) => {
                tracing::debug!("hover lookup: the screen can't be captured: {e}");
                return Vec::new();
            }
        };
        tracing::trace!("hover lookup: captured {band:?} in {:?}", started.elapsed());
        self.engines
            .iter()
            .filter_map(|engine| {
                let started = Instant::now();
                let result = engine.engine.RecognizeAsync(&bitmap).and_then(|op| op.join());
                match result.and_then(|result| lines(&result, band)) {
                    Ok(lines) => {
                        tracing::trace!("hover lookup: OCR ({}) in {:?}", engine.script, started.elapsed());
                        Some(EngineReading { script: engine.script.clone(), lines })
                    }
                    Err(e) => {
                        tracing::debug!("hover lookup: text recognition failed: {e}");
                        None
                    }
                }
            })
            .collect()
    }
}

/// The display names (in Windows' display language) of the languages a
/// [`Recogniser`] would read, in the user's order; empty if none can be
/// listed. A language is named without its region ("English", not "English
/// (United States)") unless two engines would then share a name.
pub fn languages() -> Vec<String> {
    let engines = engines().inspect_err(|e| tracing::warn!("the OCR languages can't be listed: {e}"));
    let names: Vec<(String, String)> = engines
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(engine, language)| {
            let full = engine.RecognizerLanguage().unwrap_or(language);
            let name = full.DisplayName().ok()?.to_string();
            let tag = full.LanguageTag().map(|t| t.to_string()).unwrap_or_default();
            let primary = tag.split('-').next().unwrap_or_default();
            let short = Language::CreateLanguage(&primary.into())
                .and_then(|l| l.DisplayName())
                .map_or_else(|_| name.clone(), |n| n.to_string());
            (!name.trim().is_empty()).then_some((short, name))
        })
        .collect();
    names
        .iter()
        .map(|(short, full)| {
            let shared = names.iter().filter(|(other, _)| other == short).count() > 1;
            if shared || short.trim().is_empty() { full.clone() } else { short.clone() }
        })
        .collect()
}

/// An OCR engine, with the user's language it was made for, for each of the
/// user's Windows languages that has an OCR pack installed, in the user's
/// order, one per engine language.
fn engines() -> windows::core::Result<Vec<(OcrEngine, Language)>> {
    let mut engines = Vec::new();
    let mut tags: Vec<String> = Vec::new();
    for tag in GlobalizationPreferences::Languages()? {
        let Ok(language) = Language::CreateLanguage(&tag) else {
            continue;
        };
        if !OcrEngine::IsLanguageSupported(&language).unwrap_or(false) {
            continue;
        }
        let Ok(engine) = OcrEngine::TryCreateFromLanguage(&language) else {
            continue;
        };
        // Two of the user's languages may come down to one engine.
        let engine_tag = tag_of(&engine, &language);
        if tags.contains(&engine_tag) {
            continue;
        }
        tags.push(engine_tag);
        engines.push((engine, language));
    }
    Ok(engines)
}

/// The language tag of `engine`'s language, else of `language`, made for it.
fn tag_of(engine: &OcrEngine, language: &Language) -> String {
    engine
        .RecognizerLanguage()
        .and_then(|l| l.LanguageTag())
        .or_else(|_| language.LanguageTag())
        .map(|t| t.to_string())
        .unwrap_or_default()
}

/// The lines and words of `result`, their boxes moved from the band's
/// pixels to the screen's.
fn lines(result: &OcrResult, band: Rect) -> windows::core::Result<Vec<OcrLine>> {
    let mut lines = Vec::new();
    for line in result.Lines()? {
        let mut words = Vec::new();
        for word in line.Words()? {
            let r = word.BoundingRect()?;
            let (left, top) = (r.X.floor() as i32, r.Y.floor() as i32);
            let (right, bottom) = ((r.X + r.Width).ceil() as i32, (r.Y + r.Height).ceil() as i32);
            words.push(OcrWord {
                text: word.Text()?.to_string(),
                rect: Rect { left: band.left + left, top: band.top + top, width: right - left, height: bottom - top },
            });
        }
        lines.push(OcrLine { text: line.Text()?.to_string(), words });
    }
    Ok(lines)
}

/// The monitor under `at` (or the nearest), in physical pixels, and its
/// scale.
fn monitor_at(at: Point) -> Option<(Rect, f64)> {
    // SAFETY: plain calls with valid out-structures.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: at.x, y: at.y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let (mut dpi_x, mut dpi_y) = (96, 96);
        let scale = match GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) {
            Ok(()) => f64::from(dpi_x) / 96.0,
            Err(_) => 1.0,
        };
        let RECT { left, top, right, bottom } = info.rcMonitor;
        Some((Rect { left, top, width: right - left, height: bottom - top }, scale))
    }
}

/// The screen's pixels in `rect` (physical pixels), top-down BGRA, opaque.
/// `BitBlt` leaves out the mouse cursor and windows excluded from capture
/// (the popup).
fn capture(rect: Rect) -> windows::core::Result<Vec<u8>> {
    let Rect { left, top, width, height } = rect;
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: GDI calls on device contexts and a bitmap created and released
    // here; `pixels` holds exactly the `width` x `height` 32-bit rows asked
    // for.
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap.into());
        let copied = BitBlt(memory, 0, 0, width, height, Some(screen), left, top, SRCCOPY);
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height; // top-down
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB.0;
        let rows = if copied.is_ok() {
            GetDIBits(
                memory,
                bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast::<c_void>()),
                &mut info,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        SelectObject(memory, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        copied?;
        if rows == 0 {
            return Err(Error::from_thread());
        }
    }
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    Ok(pixels)
}

fn to_bitmap(pixels: &[u8], rect: Rect) -> windows::core::Result<SoftwareBitmap> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(pixels)?;
    SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, rect.width, rect.height)
}
