//! Reading the word under the pointer through UI Automation (docs/spec-v2.md,
//! "Reading the word under the pointer"). With `win32.rs`, the only file
//! using the `windows` crate.
//!
//! A [`Reader`] belongs to the hover worker's thread: it joins the
//! multithreaded apartment there, and the thread owns no windows, as a UI
//! Automation client that may query its own process's windows must.

use std::ffi::c_void;

use windows::Win32::Foundation::POINT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTextRange, IUIAutomationTreeWalker, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit_Character, TextUnit_Line, TextUnit_Word, UIA_E_TIMEOUT, UIA_TextControlTypeId, UIA_TextPatternId,
};
use windows::core::{Error, HRESULT, Interface};

use super::{Point, Reading, Rect, named_reading, reading};

/// How long UI Automation waits for an app to answer, in milliseconds
/// (defaults 2 s to connect and 20 s per call), so a hung app costs half a
/// second and then nothing.
const TIMEOUT_MS: u32 = 500;

/// How many characters each way around the point our word rules see.
const CONTEXT_CHARS: i32 = 30;

/// How many ancestors are searched for one with the text pattern.
const MAX_ANCESTORS: usize = 25;

/// UI Automation, set up on the current thread.
pub struct Reader {
    uia: IUIAutomation,
    walker: IUIAutomationTreeWalker,
    /// Declared last, so the COM objects above are released before the
    /// thread leaves the apartment.
    _apartment: Apartment,
}

/// The current thread's membership of the multithreaded apartment.
struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: paired with the successful CoInitializeEx in `Reader::new`.
        unsafe { CoUninitialize() };
    }
}

impl Reader {
    /// Joins the multithreaded apartment and creates UI Automation, with
    /// its timeouts shortened. The error is readable, for the status line.
    pub fn new() -> Result<Self, String> {
        let failed = |e: Error| format!("UI Automation can't be started: {}", e.message());
        // SAFETY: plain COM setup on this thread; every object is released
        // before `Apartment` uninitialises it.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(failed)?;
            let apartment = Apartment;
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).map_err(failed)?;
            match uia.cast::<IUIAutomation2>() {
                Ok(uia2) => {
                    uia2.SetConnectionTimeout(TIMEOUT_MS).map_err(failed)?;
                    uia2.SetTransactionTimeout(TIMEOUT_MS).map_err(failed)?;
                }
                Err(e) => tracing::warn!("UI Automation timeouts can't be shortened: {e}"),
            }
            let walker = uia.RawViewWalker().map_err(failed)?;
            Ok(Self { uia, walker, _apartment: apartment })
        }
    }

    /// Reads the word at `at`, by our word rules, if UI Automation's own
    /// word there covers the point (`RangeFromPoint` answers with the
    /// nearest text, which may be far from it).
    pub fn read(&self, at: Point) -> Reading {
        match self.try_read(at) {
            Ok(reading) => reading,
            Err(e) if e.code() == HRESULT(UIA_E_TIMEOUT as i32) => {
                tracing::debug!("hover lookup: the app didn't answer in time");
                Reading::Refused
            }
            Err(e) => {
                tracing::trace!("hover lookup: nothing at the point: {e}");
                Reading::Nothing
            }
        }
    }

    fn try_read(&self, at: Point) -> windows::core::Result<Reading> {
        let point = POINT { x: at.x, y: at.y };
        // SAFETY: COM calls on objects owned by this thread's apartment.
        unsafe {
            let element = self.uia.ElementFromPoint(point)?;
            if let Some(unread) = Reading::password_check(is_password(&element)) {
                return Ok(unread);
            }
            let Some((holder, pattern)) = self.text_pattern(element.clone()) else {
                return named(&element, at);
            };
            if let Some(unread) = Reading::password_check(is_password(&holder)) {
                return Ok(unread);
            }
            // A range at the point, empty in every app tried.
            let range = pattern.RangeFromPoint(point)?;
            let word_range = range.Clone()?;
            word_range.ExpandToEnclosingUnit(TextUnit_Word)?;
            let word = bounding_rectangles(&word_range);
            let word_text = word_range.GetText(-1)?.to_string();
            if !word.iter().any(|r| r.contains(at)) {
                return Ok(Reading::Nothing);
            }
            // The characters either side of the range at the point.
            let caret = range.Clone()?;
            caret.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1)?;
            caret.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, 1)?;
            let caret = bounding_rectangles(&caret);
            let before = range.Clone()?;
            before.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -CONTEXT_CHARS)?;
            let after = range.Clone()?;
            after.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, CONTEXT_CHARS)?;
            // Kept within the line at the point: Firefox joins blocks with
            // nothing between them ("simpler tasks" above "Sonnet" reads
            // "tasksSonnet").
            let line = range.Clone()?;
            if line.ExpandToEnclosingUnit(TextUnit_Line).is_ok() {
                if before.CompareEndpoints(TextPatternRangeEndpoint_Start, &line, TextPatternRangeEndpoint_Start)? < 0 {
                    before.MoveEndpointByRange(TextPatternRangeEndpoint_Start, &line, TextPatternRangeEndpoint_Start)?;
                }
                if after.CompareEndpoints(TextPatternRangeEndpoint_End, &line, TextPatternRangeEndpoint_End)? > 0 {
                    after.MoveEndpointByRange(TextPatternRangeEndpoint_End, &line, TextPatternRangeEndpoint_End)?;
                }
            }
            let (before, after) = (before.GetText(-1)?.to_string(), after.GetText(-1)?.to_string());
            tracing::trace!("hover lookup: word {word:?}, caret {caret:?}, text {before:?}|{after:?}");
            Ok(reading(at, &word, &word_text, &caret, &before, &after))
        }
    }

    /// `element` or its nearest ancestor with the text pattern, and the
    /// pattern.
    unsafe fn text_pattern(
        &self,
        element: IUIAutomationElement,
    ) -> Option<(IUIAutomationElement, IUIAutomationTextPattern)> {
        let mut current = element;
        for _ in 0..MAX_ANCESTORS {
            // SAFETY: COM calls on objects owned by this thread's apartment.
            unsafe {
                if let Ok(pattern) = current.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
                    return Some((current, pattern));
                }
                // Fails at the root.
                current = self.walker.GetParentElement(&current).ok()?;
            }
        }
        None
    }
}

/// The word in a text element under the point that has no text pattern
/// anywhere above it, judged by its whole text (Qt WebEngine, as in Anki's
/// cards, exposes text only so).
unsafe fn named(element: &IUIAutomationElement, at: Point) -> windows::core::Result<Reading> {
    // SAFETY: COM calls on an object owned by this thread's apartment.
    unsafe {
        if element.CurrentControlType()? != UIA_TextControlTypeId {
            return Ok(Reading::Nothing);
        }
        let name = element.CurrentName()?.to_string();
        let r = element.CurrentBoundingRectangle()?;
        let rect = Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top };
        tracing::trace!("hover lookup: text element {rect:?}");
        Ok(named_reading(at, &name, rect))
    }
}

/// Whether `element` is a password field, whose text is never read; `None`
/// if UI Automation can't tell.
unsafe fn is_password(element: &IUIAutomationElement) -> Option<bool> {
    // SAFETY: a COM call on an object owned by this thread's apartment.
    unsafe { element.CurrentIsPassword() }.ok().map(|p| p.as_bool())
}

/// The screen rectangles `range` covers, in physical pixels.
unsafe fn bounding_rectangles(range: &IUIAutomationTextRange) -> Vec<Rect> {
    // SAFETY: the array is a one-dimensional SAFEARRAY of doubles (left,
    // top, width, height per rectangle), which we own and destroy.
    unsafe {
        let Ok(array) = range.GetBoundingRectangles() else {
            return Vec::new();
        };
        if array.is_null() {
            return Vec::new();
        }
        let mut rects = Vec::new();
        let lower = SafeArrayGetLBound(array, 1).unwrap_or(0);
        let upper = SafeArrayGetUBound(array, 1).unwrap_or(-1);
        let len = usize::try_from(upper - lower + 1).unwrap_or(0);
        let mut data: *mut c_void = std::ptr::null_mut();
        if len > 0 && SafeArrayAccessData(array, &mut data).is_ok() {
            let values = std::slice::from_raw_parts(data as *const f64, len);
            rects.extend(values.as_chunks::<4>().0.iter().map(|r| Rect {
                left: r[0].floor() as i32,
                top: r[1].floor() as i32,
                width: r[2].ceil() as i32,
                height: r[3].ceil() as i32,
            }));
            let _ = SafeArrayUnaccessData(array);
        }
        let _ = SafeArrayDestroy(array);
        rects
    }
}
