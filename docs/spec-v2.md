# ultra-dict v2 spec

v2 builds on the app [v1](spec-v1.md) delivered. That spec is closed: it stays the record of v1's decisions, and everything in it holds unless this spec changes it. This one records only what v2 adds or changes, each section naming the v1 section it builds on. Where the two disagree, this one wins.

## Scope

**In v2:** hover lookup (below). v2 is open: new features join this list once their design is agreed.

**Candidates, not yet planned** (design must not preclude them): mobile; starting with Windows (autostart); the clipboard hotkey and hover lookup on macOS (an event tap, needing the Accessibility permission) and Linux (X11; Wayland can't); dictionary groups (e.g. per language pair); favourites; registration-key encrypted dictionaries; dark mode and stylesheet picker for articles; contains/fuzzy search beyond "did you mean"; localisation (all UI strings live in one module so it can be added); an OCR fallback for hover lookup (Windows' `Windows.Media.Ocr` on a capture around the pointer, for apps without UI Automation text); pinning the hover popup.

## Hover lookup

Holding a modifier chord (Ctrl+Alt by default) with the mouse pointer on a word in any app shows a small popup with that word's article from the first dictionary that has it. Builds on v1's "Clipboard hotkey, lookup window and tray": the same settings file, keyboard hook, Hotkeys page and tray menu. Windows only; elsewhere the setting reports `unsupported` and the page says "Not supported on this platform yet".

### Trigger

- **The chord** is modifiers only: Ctrl+Alt (default), Ctrl+Shift, Alt+Shift or Ctrl+Win. It counts only while exactly its modifiers are down; any other key cancels it until it is released, so Ctrl+Alt+Del, Ctrl+Alt+D (even as the clipboard hotkey) and other shortcuts never trigger a lookup.
- **Left Alt only.** AltGr reaches Windows as Left Ctrl + Right Alt, so with Alt counted from either side, typing ł, є, € or @ on Ukrainian, Polish, German and many other layouts would fire it. The synthetic Left Ctrl AltGr sends (scan code `0x21D`) is ignored, and Alt means left Alt with right Alt up.
- **Pressing** the chord looks up the word under the pointer at once. **While it is held**, the pointer resting (within 3 px for 300 ms) on a different word looks that one up. Releasing it stops looking; the popup stays.
- It works in every app, Ultra Dict's own windows included (the popup too: see Popup).

### The word and its article

- **The word:** one word, never a phrase. Unicode word boundaries (`unicode-segmentation`), keeping an apostrophe or hyphen inside a word (`don't`, `well-known`), then the clipboard query's trimming of punctuation and quotes. One Rust function applies these rules to text from every source; UI Automation's own word range is only a hint (a slightly wider range around the point is segmented by our rules), so "word" means the same in every app.
- **Matching:** an exact match on the folded key (case- and diacritic-insensitive, `@@@LINK=` redirects followed), not the main search's prefix match, so "runn" never shows "running board". An inflected form finds nothing unless a dictionary lists it; morphology is not planned.
- **Which article:** only the first enabled, `ready` dictionary in list order that has the word, sound archives skipped. "Open in main window" shows every dictionary's.
- **Nothing found** (no text under the pointer, or no exact match): nothing is shown, and an open popup stays as it is. A "not found" note would flash over every word that isn't a headword.
- **History:** hover lookups are not recorded. "Open in main window" records its word as a lookup.
- **Privacy:** text is never read from a UI Automation element marked `IsPassword` nor from an `<input type=password>` in our own windows. Found words are logged at `debug`/`trace` only.

### Reading the word under the pointer

- **Other apps: UI Automation.** `ElementFromPoint`, then the element or nearest ancestor with `TextPattern`, `RangeFromPoint`, a range around it, and our word rules. `RangeFromPoint` returns the range *nearest* the point, so a word counts only if one of its bounding rectangles (`GetBoundingRectangles`) contains the point; otherwise whitespace and margins would show articles.
- **Our own windows: the page answers.** UI Automation may not reach into our sandboxed article frames, so when the pointer is over one of our windows, Rust sends it a `hover-probe` event with the point. The page finds the element there (inside an article frame, asking the frame by the existing channels: directly for a scripts-off frame, by `postMessage` to the injected script otherwise), takes `caretPositionFromPoint`, and returns the text node's text, the caret offset and the rectangles; Rust applies the word rules. This works anywhere in our windows, the results list and Settings included; text inside `<input>` fields doesn't count.
- **Chromium's first answer** may be slow or empty while it builds its accessibility tree for a newly detected UI Automation client. If a query finds nothing while the chord is still held and the pointer hasn't moved, it is retried every 250 ms for up to 1 s, silently.

### Popup

- **Window:** its own window (`popup`, with its own capability file), not the lookup window: no frame, no taskbar entry, always on top, shown without taking focus so the app being read keeps its caret and keyboard. A click inside it may take focus (WebView2 activates on clicks; the spike decides whether returning `MA_NOACTIVATE` can stop that without breaking links, sounds, selection and scrolling). The mouse wheel scrolls it without focus. Created on first use, then hidden and reused until the app quits; it closes with the app (tray Exit, File > Exit, the main window quitting).
- **Placement:** 420×300 logical px the first time, then its remembered size (resizable by a corner grip, `hoverPopup.size`). Just below the word's rectangle, its left edge at the word's; above the word if there is no room below; always clamped to the work area of the word's monitor. The position always follows the word and is never saved. A pure, unit-tested function, like the lookup window's.
- **Content:** a compact header (back, the headword, the dictionary's icon and name, "Open in main window", ×) over one frame with that dictionary's section, rendered as `ArticleView` renders a section, its "Allow scripts" honoured. Entry links open in the popup; sounds play. No see-also, other dictionaries or collapse controls.
- **Its own history:** an entry link, or the chord held over a word in the popup, replaces its article in place and adds a back step (session only, not recorded, like the lookup window's).
- **"Open in main window":** shows, unminimises and focuses the main window and opens the word in the active tab as a new history entry, recorded; hides the popup.
- **Dismissal:** it hides on any key press other than the chord's modifiers (seen by the hook; the key still reaches the app, so the hook stays passive), a mouse click outside it, the pointer staying away from both the word and the popup for 1.5 s after the chord is released (entering the popup cancels that), or its ×. Once a click has given it focus, Esc and focus moving to another window hide it too. Like the lookup window, it blanks itself before hiding, so the next word never shows on the last one's article.

### Settings and tray

- **Hotkeys page**, a second section "Look up word under pointer": a checkbox (off by default: reading other apps' accessibility trees isn't switched on silently), a "Chord" dropdown of the four chords (a modifier-only chord can't be recorded the usual way), a status line like the clipboard hotkey's and its own "Reset to default" (Ctrl+Alt). Its keywords join the page's for the settings search.
- **Settings file:** `hoverLookup: { enabled, chord }` and `hoverPopup: { size }`, each field defaulting on its own as in v1. Changes apply at once.
- **Status:** `off`, `active`, `failed` with a readable reason (e.g. UI Automation can't be created), or `unsupported` off Windows; `settings` and `update_settings` report it beside `hotkeyStatus`.
- **Tray menu:** a "Look up word under pointer" checkbox below "Look up clipboard text", kept in step with the setting.

### How it's built

- **One keyboard hook.** The existing passive `WH_KEYBOARD_LL` hook feeds both the clipboard `Detector` and a new pure `ChordDetector` (the chord rules above, AltGr's scan code included), unit-tested on every platform. The hook runs while either feature is on.
- **A hover worker thread**, initialised `COINIT_MULTITHREADED` and owning no windows (Microsoft's rule for a UI Automation client that may query its own process's windows; otherwise calls can hang). It makes every UI Automation call, through the `windows` crate (`Win32_UI_Accessibility`, `Win32_System_Com`).
- **Pointer tracking:** the worker polls `GetCursorPos` (and, while the popup is visible, the mouse buttons for a click outside) every 50 ms, only while the chord is held or the popup is visible. No mouse hook.
- **Queries:** at most one at a time; a result is dropped if the pointer has moved more than a few px since it started. `IUIAutomation2`'s connection and transaction timeouts are set to 500 ms (defaults 2 s and 20 s), so a hung app costs half a second and then nothing.
- **Entry point:** `hover::look_up_word(app, word, rect)` matches the word and shows the popup, as `lookup::look_up_text` does for the clipboard; tests drive it directly, never needing UI Automation or the hook.

### Known limitations

- Elevated (admin) windows can't be read, and the hook can't see keys typed into them.
- Firefox (its UI Automation text support is still behind a pref) and Adobe Reader probably won't work until the OCR fallback.
- Apps that draw their own text (some PDF readers, games, custom controls) won't work.
- The first lookup in a Chromium app (Chrome, Edge, Electron) may take up to about 1 s.

### Testing

- **Automated:** `ChordDetector`, popup placement and the word rules (unit tests); in `tests/commands.rs`, the popup's commands, the settings validation, the popup capability file and `look_up_word`.
- **Manual checklist:** Edge or Chrome, an Electron app, Notepad, Word, Windows Terminal, our main window (a scripts-on and a scripts-off dictionary), the lookup window, the popup itself, and typing with AltGr on a Ukrainian or Polish layout (no popup).

## Build order

1. **Spike** (throwaway): UI Automation `RangeFromPoint` on Edge, WebView2 and Notepad, with first-call latency measured; the popup's focus behaviour with `MA_NOACTIVATE`. Its findings are written into this spec before step 2.
2. **Chord and settings:** the settings fields, `ChordDetector` and the hook changes, the Hotkeys section, the tray item.
3. **Hover worker:** UI Automation, the word rules, retries and timeouts.
4. **Popup:** the window, placement, content, back history, dismissal, "Open in main window".
5. **Our own windows:** `hover-probe`.
