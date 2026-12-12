# ultra-dict v2 spec

v2 builds on the app [v1](spec-v1.md) delivered. That spec is closed: it stays the record of v1's decisions, and everything in it holds unless this spec changes it. This one records only what v2 adds or changes, each section naming the v1 section it builds on. Where the two disagree, this one wins.

## Scope

**In v2:** hover lookup (below), with its OCR fallback; Kindle (MOBI) dictionaries (below); StarDict dictionaries (below); window and layout memory (below). v2 is open: new features join this list once their design is agreed.

**Candidates, not yet planned** (design must not preclude them): mobile; starting with Windows (autostart); the clipboard hotkey and hover lookup on macOS (an event tap, needing the Accessibility permission) and Linux (X11; Wayland can't); dictionary groups (e.g. per language pair); favourites; registration-key encrypted dictionaries; dark mode and stylesheet picker for articles; contains/fuzzy search beyond "did you mean"; localisation (all UI strings live in one module so it can be added); pinning the hover popup.

## Hover lookup

Holding a modifier chord (Ctrl+Alt by default) with the mouse pointer on a word in any app shows a small popup with that word's article from the first dictionary that has it. Builds on v1's "Clipboard hotkey, lookup window and tray": the same settings file, keyboard hook, Hotkeys page and tray menu. Windows only; elsewhere the setting reports `unsupported` and the page says "Not supported on this platform yet".

### Trigger

- **The chord** is modifiers only: Ctrl+Alt (default), Ctrl+Shift, Alt+Shift or Ctrl+Win. It counts only while exactly its modifiers are down; any other key cancels it until it is released, so Ctrl+Alt+Del, Ctrl+Alt+D (even as the clipboard hotkey) and other shortcuts never trigger a lookup.
- **Left Alt only.** AltGr reaches Windows as Left Ctrl + Right Alt, so with Alt counted from either side, typing ł, є, € or @ on Ukrainian, Polish, German and many other layouts would fire it. The synthetic Left Ctrl AltGr sends just before the Right Alt (`KBDLLHOOKSTRUCT.scanCode` is `0x21D` itself, without the extended flag) is ignored, and Alt means left Alt with right Alt up.
- **Pressing** the chord looks up the word under the pointer at once. **While it is held**, the pointer resting (within 3 px for 300 ms) on a different word looks that one up. Releasing it stops looking; the popup stays.
- It works in every app, Ultra Dict's own windows included (the popup too: see Popup).

### The word and its article

- **The word:** one word, never a phrase. Unicode word boundaries (`unicode-segmentation`), keeping an apostrophe or hyphen inside a word (`don't`, `well-known`), then the clipboard query's trimming of punctuation and quotes. One Rust function applies these rules to text from every source; UI Automation's own word range is only a hint (a slightly wider range around the point is segmented by our rules), so "word" means the same in every app.
- **Matching:** an exact match on the folded key (case- and diacritic-insensitive, `@@@LINK=` redirects followed), not the main search's prefix match, so "runn" never shows "running board". An inflected form finds nothing unless a dictionary lists it; morphology is not planned.
- **Which article:** only the first enabled, `ready` dictionary in list order that has the word, sound archives skipped. "Open in main window" shows every dictionary's.
- **Nothing found** (no text under the pointer, or no exact match): nothing is shown, and an open popup stays as it is. A "not found" note would flash over every word that isn't a headword.
- **History:** hover lookups are not recorded. "Open in main window" records its word as a lookup.
- **Privacy:** text is never read from a UI Automation element marked `IsPassword` (Chromium, WebView2 included, marks `<input type=password>` so). Found words are logged at `debug`/`trace` only.

### Reading the word under the pointer

- **Every window, ours included: UI Automation.** `ElementFromPoint`, then the element or nearest ancestor with `TextPattern` (raw view walker), `RangeFromPoint`, and our word rules. `RangeFromPoint` returns a degenerate range at the point, so two clones with an endpoint moved 30 characters back and forward give the text around the point and the caret offset in it, each kept within the line at the point (`TextUnit_Line`), since Firefox joins blocks with nothing between them: over claude.ai's model menu, "Sonnet" read as "tasksSonnet" from the line above. That range is the range *nearest* the point, so a word counts only if one of the bounding rectangles (`GetBoundingRectangles`) of UI Automation's word range there contains the point, and so does one of the characters either side of the range at the point (when the app gives their rectangles); otherwise whitespace, margins and line ends would show articles, and so would a Chromium warm-up that answers with a range at the start of the text whose word range spans the whole element, point included. A word range holding only embedded objects never counts: Firefox stands for a child element in its parent's text with U+FFFC, whose rectangle is the whole child's, so over claude.ai's model menu the word range was that one character with the whole page's rectangle, and every item read as "Medium" from the button above, with no OCR fallback. Our own windows need no special path: UI Automation reaches the main window, its results list and inputs, and article frames with scripts on and off, also from the hover worker inside our process. Text in `<input>` fields counts, as in other apps.
- **Text without the text pattern.** Qt WebEngine (Anki's cards) exposes web text only as text elements carrying their whole text as the name, with no `TextPattern` anywhere, so nothing tells which character is under the point. When no element above the point has the pattern and the one at the point is a text element, it counts only if its rectangle contains the point and its name holds exactly one word by our rules (a headword, or a word set apart by formatting); anything longer is left to the OCR fallback, since a guess would show the wrong article.
- **Chromium's first answers** are empty or wrong while it builds its accessibility tree for a newly detected UI Automation client: on a small page the first query finds no `TextPattern` and the second returns a word elsewhere on the page (the rectangle test rejects it), however close together they are; on a large page (300 KB) answers stay empty for about 2 s. So a query that finds nothing while the chord is still held and the pointer hasn't moved is retried at once, then every 100 ms for up to 3 s, silently. A query costs about 5 ms in Notepad and 10 ms in Chromium.

### Popup

- **Window:** its own window (`popup`, with its own capability file), not the lookup window: no frame, no taskbar entry, always on top, and it never takes focus, so the app being read keeps its caret and keyboard even while the popup is clicked. That takes three things: `WS_EX_NOACTIVATE` on the window (Chromium's child window answers `WM_MOUSEACTIVATE` with `MA_NOACTIVATE` only when its root window has that style; returning `MA_NOACTIVATE` from our own window does nothing, since the click never reaches it), the webview created unfocused (`focused(false)`; by default it focuses itself at creation and activates the window while still hidden), and every show with `SW_SHOWNOACTIVATE`. Links, sounds, text selection (drag and double-click, inside the frame too), scrolling and the mouse wheel all work without focus. Copying a selection works through the webview's context menu; Ctrl+C goes to the other app. Created on first use, then hidden and reused until the app quits; it closes with the app (tray Exit, File > Exit, the main window quitting).
- **Placement:** 420×300 logical px the first time, then its remembered size (resizable by a corner grip, `hoverPopup.size`). Just below the word's rectangle, its left edge at the word's; above the word if there is no room below; always clamped to the work area of the word's monitor. The position always follows the word and is never saved. A pure, unit-tested function, like the lookup window's.
- **Content:** a compact header (back, forward, the headword, the dictionary's icon and name, "Open in main window", ×) over one frame with that dictionary's section, rendered as `ArticleView` renders a section, its "Allow scripts" honoured. Entry links open in the popup, as the hover lookup finds a word (the first dictionary having it), except that a clicked link that finds nothing shows "No article for …", since the click is the user's action; sounds play. No see-also, other dictionaries or collapse controls.
- **Its own history:** an entry link, or the chord held over a word in the popup, replaces its article in place and adds a back step, dropping any forward ones (session only, not recorded, like the lookup window's). Back and forward step through it. Each step keeps the article it showed, since the hover lookup's choice of dictionary isn't a pure function of the word, and fetches it again, from the same dictionary, when a dictionary has finished indexing since; if that dictionary no longer gives the word (removed, disabled, reindexing or without it now), the refetch is a hover lookup of the word like any other. The article on screen reloads only if what was fetched differs, so it keeps its scroll position when another dictionary finishes indexing.
- **"Open in main window":** shows, unminimises and focuses the main window and opens the word in the active tab as a new history entry, recorded; hides the popup.
- **Dismissal:** it hides on any key press other than the chord's modifiers (seen by the hook; the key still reaches the app, so the hook stays passive), a mouse click outside it, the pointer staying away from both the word and the popup for 1.5 s after the chord is released (entering the popup cancels that), or its ×. Since it never has focus, Esc is just such a key press. Like the lookup window, it blanks itself before hiding, so the next word never shows on the last one's article.

### Settings and tray

- **Hotkeys page**, a second section "Look up word under pointer": a checkbox (off by default: reading other apps' accessibility trees isn't switched on silently), a "Chord" dropdown of the four chords (a modifier-only chord can't be recorded the usual way), a status line like the clipboard hotkey's and its own "Reset to default" (Ctrl+Alt). Its keywords join the page's for the settings search.
- **Settings file:** `hoverLookup: { enabled, chord }` and `hoverPopup: { size }`, each field defaulting on its own as in v1. Changes apply at once.
- **Status:** `off`, `active`, `failed` with a readable reason (e.g. UI Automation can't be created), or `unsupported` off Windows; `settings` and `update_settings` report it beside `hotkeyStatus`.
- **Tray menu:** a "Look up word under pointer" checkbox below "Look up clipboard text", kept in step with the setting.

### How it's built

- **One keyboard hook.** The existing passive `WH_KEYBOARD_LL` hook feeds both the clipboard `Detector` and a new pure `ChordDetector` (the chord rules above, AltGr's scan code included), unit-tested on every platform. The hook runs while either feature is on. The app registers no raw input (Tauri's `device_event_filter(Always)`): with tao's default raw keyboard registration, the hook got no injected key events while one of our windows was in front, so the chord never fired over our own windows (#82; a hook in another process got them, and physical keys weren't tried).
- **A hover worker thread**, initialised `COINIT_MULTITHREADED` and owning no windows (Microsoft's rule for a UI Automation client that may query its own process's windows; otherwise calls can hang). It makes every UI Automation call, through the `windows` crate (`Win32_UI_Accessibility`, `Win32_System_Com`, `Win32_System_Ole` for the rectangles' `SAFEARRAY`). The process is per-monitor DPI aware, so the pointer and UI Automation's rectangles are both physical screen pixels. Our UI thread still answers for our top-level windows (the webview content is answered by the WebView2 process), so it must never wait on the worker.
- **Pointer tracking:** the worker polls `GetCursorPos` (and, while the popup is visible, the mouse buttons for a click outside) every 50 ms, only while the chord is held or the popup is visible. No mouse hook.
- **Queries:** at most one at a time; a result is dropped if the pointer has moved more than a few px since it started. `IUIAutomation2`'s connection and transaction timeouts are set to 500 ms (defaults 2 s and 20 s), so a hung app costs half a second and then nothing.
- **Entry point:** `hover::look_up_word(app, word, rect)` matches the word and shows the popup, as `lookup::look_up_text` does for the clipboard; tests drive it directly, never needing UI Automation or the hook.

### Spike findings

The spike (#78) settled the two risky assumptions; the sections above already reflect it.

- **UI Automation works** in Notepad, Edge and every part of our WebView2 windows, sandboxed article frames with scripts on and off included, from an outside process and from a worker inside ours. The `hover-probe` path the design had for our own windows is dropped. Word, Windows Terminal and Electron apps weren't tried: they stay on the manual checklist.
- **The rectangle test is essential:** every Chromium warm-up, and the end of a Notepad line, returned a word that wasn't under the pointer. UI Automation's word unit differs by app (Edge splits `Well-known`), so our word rules decide.
- **The popup never takes focus** with `WS_EX_NOACTIVATE`, an unfocused webview and `SW_SHOWNOACTIVATE`; `MA_NOACTIVATE` alone doesn't help.
- **AltGr:** with a layout that has AltGr (Ukrainian), the hook sees Left Ctrl with scan code `0x21D`, then Right Alt. Checked with injected input only, so the check mustn't depend on the injected flag.

### OCR fallback

Where UI Automation finds no word, hover lookup reads the screen instead, with Windows' own text recognition (`Windows.Media.Ocr`). It covers Anki's longer text, the Reddit feed in Firefox, text in images, and apps that draw their own text.

- **When:** whenever UI Automation's first reading at a resting position (or the press) finds no word, whatever the reason (no text pattern, text that fails the rectangle tests, or an image, which UI Automation answers with the object replacement character U+FFFC and the image's rectangle; our word rules find no word in it), at most once per resting position; moving to rest elsewhere or a new press allows it again. It runs synchronously on the hover worker right after that first empty reading (a pass takes 15 to 80 ms), and UI Automation's retries resume after it. Over whitespace it finds nothing and shows nothing. Never over a password field: the privacy rule (see "The word and its article") covers OCR too, so a reading that finds a password field never calls for it.
- **What is captured:** a band of 400×80 logical px centred on the pointer, clipped only to its monitor, read with GDI (`BitBlt` from the screen, which leaves out the mouse cursor) from the screen as it is, at its own size (upscaling doesn't help). Not clipped to the element under the pointer: on the Reddit feed that element is 2×2 px and away from the text. The popup is excluded from screen captures (`WDA_EXCLUDEFROMCAPTURE`), so it never reads itself. The capture stays in memory, is never saved or sent anywhere, and is taken only while the chord is held.
- **Languages:** Windows OCR reads one language per engine, so the capture goes through an engine for each installed OCR language among the user's Windows languages. Every engine answers in its own script whatever the text: the English one reads Russian as Latin lookalikes (`лес` as `nec`), the Russian one reads English but turns short words into Cyrillic lookalikes (`game` as `дате`, `you` as `уои`), so a dictionary match alone can't pick the right reading. The line under the pointer decides: an engine for a non-Latin script (Russian) claims it when more than half the letters of its reading of that line are in its script, and then only its word is used; otherwise the Latin-script engines' words are tried, in the order of the language list. The word under the pointer (the one whose box contains it), by our word rules, is matched against the dictionaries (as in "The word and its article"); the first that matches wins.
- **Checked against Qt's text:** where UI Automation gave a text element's whole text (Qt WebEngine, Anki), an OCR word counts only if it is one of that text's words, which catches misreadings. Elsewhere the OCR word is taken as read.
- **The rectangle** for the popup's placement is the OCR word's box, in screen pixels. A result is dropped if the pointer moved more than 3 px while OCR ran.
- **Setting:** in the Hotkeys page's "Look up word under pointer" section, "Recognise text in apps that don't expose it (OCR)", on by default (`hoverLookup.ocr`), with a line listing the installed OCR languages ("Text recognition: English, Russian") and how to add one: Windows Settings > Time & Language > Language > the language's options > Optical character recognition. Ultra Dict never installs them (that needs administrator rights).
- **Where it runs:** on the hover worker thread, through the `windows` crate's WinRT bindings, confined to the hover module like the rest of its `windows` use.
- **Limitations:** languages without an installed OCR pack aren't read, and Windows has none for Ukrainian (the Russian engine misreads і, ї, є and ґ, so it can't stand in); text under about 10 physical px isn't read, and stylised text may be misread; in a line mixing scripts, the words in the minority script go to the wrong engine; each pass costs 5 to 25 ms per language plus 5 to 35 ms for the capture, on top of UI Automation's time.

### OCR spike findings

The spike (#86) measured the fallback on a 4K screen at 175%; the section above already reflects it. Raw numbers are kept outside the repo, in the spike's notes.

- **Speed:** an engine is created in under 1.5 ms. A pass over an 800×160 logical px band takes 8 to 25 ms per language, depending on how much text it holds, and 4 to 10 ms over 400×80, with the same accuracy as long as the band is about a third taller than the text line; a band no taller than the text reads nothing. The GDI capture takes 5 to 35 ms whatever the size. A 2× upscale costs two to three times as much and read no better: 12 px text was read right at its own size, 10 px only sometimes, 8 px not at all.
- **Accuracy:** with the right engine nearly every word was read right: Anki's deck list (an OCR word was one of the Qt element's words 29 times out of 30, the miss being the test's own tokenizer), the Reddit feed's titles (22 of 22), English and Russian text in images (all of them), and Russian web text (26 of 28 with the Russian engine). The wrong engine reads garbage that can still be a word, hence the line rule in "Languages".
- **Why UI Automation fails on the Reddit feed:** the text pattern is there, but the element under the pointer is the post's full-card link, a 2×2 px box at the card's corner, and `RangeFromPoint` returns the title's last word wherever the point is, with a rectangle above where it's drawn, so the rectangle tests reject it. A separate post page works through UI Automation, apart from its images.
- **Images** answer UI Automation with U+FFFC and a rectangle that passes the tests, so the word rules must reject it for OCR to run.
- **Ukrainian:** Microsoft's Features on Demand mapping table (linked from "Language and region Features on Demand") lists 35 OCR packs and none for Ukrainian, and `OcrEngine::IsLanguageSupported("uk")` is false here.
- **Capture exclusion:** `WDA_EXCLUDEFROMCAPTURE` keeps a window out of a GDI capture from the moment it's set. Checked on a plain window, not on a WebView2 one.
- Anki's card text wasn't tried (no card was open), so Russian Qt text wasn't checked against the element's own text.

### Known limitations

- Elevated (admin) windows can't be read, and the hook can't see keys typed into them.
- Firefox mostly works through UI Automation (separate Reddit posts do, the Reddit feed's titles don't: see "OCR spike findings"); where it doesn't, and over images in any browser, the OCR fallback reads it.
- Apps that draw their own text (some PDF readers, games, custom controls) won't work through UI Automation; in Qt WebEngine apps such as Anki, only text elements holding a single word do (see "Text without the text pattern"). The OCR fallback reads the rest.
- The first lookup in a Chromium app (Chrome, Edge, Electron, our own windows) takes a few retries, and up to about 2 s on a large page.

### Testing

- **Automated:** `ChordDetector`, popup placement and the word rules, U+FFFC finding no word (unit tests); for the OCR fallback, picking the word under the pointer from recorded OCR lines and boxes and the line's script choosing the engines (unit tests over recorded readings, such as a Russian line read by both engines); in `tests/commands.rs`, the popup's commands, the settings validation, the popup capability file and `look_up_word`.
- **Manual checklist:** Edge or Chrome, an Electron app, Notepad, Word, Windows Terminal, our main window (a scripts-on and a scripts-off dictionary), the lookup window, the popup itself, and typing with AltGr on a Ukrainian or Polish layout (no popup).

## Kindle dictionaries

Kindle (MOBI 6) dictionaries as a fourth format (#102): Collins, Merriam-Webster and community-built ones such as Dsl2Mobi's. Builds on v1's "Formats" (and its "Library", "Icons", "Articles"); everything there holds for this format unless changed here. The container is described in `docs/research/mobi-format.md`. Our own reader, a crate under `crates/` like the DSL and sound-archive readers, knows nothing of Tauri, the library or logging; the format's adapter in `src-tauri/src/format/` is the only code that uses it, and the app logs the errors it returns.

### Files

- **Suffixes:** `.mobi`, `.azw` and `.prc`, added like any dictionary ("Add file" or a folder scan). Not `.azw3`.
- **Folder scans** add a file with one of these suffixes only if it is a dictionary: a cheap peek at the PDB header and record 0 must find a MOBI header that declares an orthographic index, or a KF8 header (file version 8: whether a KF8 dictionary declares one there is unknown, so a KF8-only file is always added, to show its KF8 error). Ordinary Kindle e-books, PalmDOC files without a MOBI header, and files that aren't a Kindle file at all (no Palm database header signed BOOKMOBI) are skipped. A Kindle file whose record list or record 0 the peek can't read (cut short, records out of place, no record 0, a MOBI header cut before its orth index field) is added, to show why; so is one the system won't let it read.
- **"Add file"** on a file that isn't a dictionary gives an `error` row: "Not a dictionary (no headword index)".
- **DRM:** a non-zero encryption field gives `error` "This dictionary is DRM-protected and can't be read". DRM is never removed or bypassed.
- **KF8:** a KF8-only file (record 0's file version 8) gives `error` "KF8-only Kindle dictionaries aren't supported yet". A combined MOBI 6 + KF8 file is read through its MOBI 6 part, which is complete by itself; the KF8 part is ignored.
- **Unreadable** record 0 or indexes: `error` with the reader's reason.
- **Encodings:** the text encoding is Windows-1252 or UTF-8 (record 0 says which); index keys are that, or code 65002 through the index's ORDT table. A key's ligatures, spelt as a control character and a letter (U+0003 `E` for Æ; see the research notes), are decoded, so "Ælfric" is a headword as it is spelt.
- No companion files.

### Headwords

- **Entries:** each orth entry with an article (a start and a length) is its own headword. Homographs are several entries with the same key, so several headword rows with the same text; they all show in the dictionary's section, in text order (the library orders a word's entries by locator, whose high bits are the article's record and offset). kindlegen writes homographs' articles in index order, so in its output the two agree; an index that lists homographs out of text order still shows them in text order.
- **Index redirects** (an orth entry pointing at another, such as `24/7` → `twenty-four-seven`, `A` → `a`) are headwords whose entries redirect to the target entry's headword, through the existing redirect mechanism, so they appear in the results list and the article reports them as `redirect` ("24/7 → twenty-four-seven"). A redirect to its own spelling (MW has 1,172) adds nothing and is dropped, as is one to an entry number outside the index.
- **Inflected forms**, from the inflection index's rules applied to each headword, are headwords redirecting to the headword they inflect, the same way: "ran" lists and opens "run". A form equal to its headword adds nothing; the same form of one headword (from several homographs or inflection groups) counts once. A rule that fails drops only that form. The rules work on the headword's bytes in the inflection index's encoding (UTF-8 for ORDT keys, otherwise the index's code page).
- **Own entries first:** when an inflected form is also a headword of the same dictionary ("left" the adjective, and "left" of "leave"), its section shows the dictionary's own entries first, then the entries it inflects. Hover lookup's "word's own spelling first" rule applies as it is.
- **Hover lookup and the clipboard hotkey:** an inflected form counts as a word the dictionary lists (see "The word and its article"), so hovering or copying "ran" shows "run".
- **Ignored:** homograph numbers, part-of-speech classes and semantic labels, the inflection names, the ligature table (decoded only if the reference set shows keys come out wrong without it), and the full-text and navigation indexes. An inflection index in the older scheme (tag 7 instead of 26), not seen in the reference set, is ignored: the dictionary has no inflected forms. An orth index without article lengths (tag 2), also not seen, is refused as damaged.

### Locator and reading

- HUFF/CDIC text records decompress to varying sizes (at most 4096 bytes), so a text position can't be mapped to a record by division. The indexer, which decompresses the whole text once anyway, computes each entry's record number and offset in that record, and the adapter packs them with the entry's number in the orth index into the 64-bit `EntryLocator` (16 + 16 + 32 bits; a PDB has at most 65,535 records, and a record at most 64 KiB, below). The entry gives the article's length, and tells which entry is shown, for its links.
- A redirect headword's locator (an index redirect or an inflected form) names record 0xFFFF, which no file has, and the target orth entry's number. The library lists a word's entries in locator order, as unsigned 64-bit numbers, so redirects come after the word's own articles. An article whose record can't be known (after a damaged HUFF/CDIC record, see "Limits and damaged input") names record 0.
- Opening a reader parses record 0 and the indexes (enough for redirects and link targets), never the whole text. Reading an entry decompresses only the records it covers, strips their trailing entries as the extra-data flags say, joins them and only then decodes the text (a UTF-8 character can span two records).
- The text is clamped to record 0's text length: a dictionary's records can run past it with a trailing script (MW).
- **Front matter**, the text before the first entry, is not exposed, nor is the cover.

### Rendering

In Rust, when an entry is fetched, with the adapter's own stylesheet put before every entry, as the DSL adapter does.

- **Mobipocket markup:** `<mbp:*>` elements, `<vr>`, `<tts>`, `<frontmatterhead>` and `<defanghtml>` are unwrapped, keeping their content; `<mbp:pagebreak>` is dropped. So are the `<html>` and `<body>` tags some articles repeat (MW), keeping their content, and a `<head>` with its content.
- **Always removed**, whatever "Allow scripts" says: `<script>`, forms and their inputs (`<form>`, `<input>`, `<button>`, `<select>`, `<textarea>`, with their content), every `on*` attribute, `javascript:` URLs, and the Mobipocket search guide (`<guide>`). A Kindle dictionary's scripts call a reader API that doesn't exist here. Elements that embed or redirect to another document (`<iframe>`, `<frame>`, `<frameset>`, `<object>`, `<embed>`, `<applet>`, `<meta>`, `<base>`) go too.
- **Kept:** presentational HTML (`<font>`, `<b>`, `<i>`, `<blockquote>`, `<table>`, …), as written. Formatting elements left open at the article's end (`<b>`, `<i>`, `<font>`, …, as in MW's) are closed there, so they don't run on into the next entry.
- **`width` and `height`** on block elements (`p`, `div`, `blockquote`, `center`, headings, lists and their items, `pre`, `address`) become CSS, in the order written: `height` is `margin-top` (the space above), a `width` of zero or more `margin-left` (the block's indent), a negative `width` a hanging indent (`margin-left` of its size and the negative `text-indent`). A number without a unit is in pixels; a value that isn't a plain length (a number with `px`, `pt`, `pc`, `em`, `ex`, `rem`, `%`, `in`, `cm` or `mm`), or a negative `height`, is dropped. Tables, cells, images and rules keep their `width` and `height` as the HTML attributes they are. Settled against the reference set: its only non-zero widths are Dsl2Mobi's indent levels (`<div width="9">`, `18`, `27`, `36` for DSL's `[m1]` to `[m4]`, whose whole block is indented, hence `margin-left` rather than Mobipocket's first-line indent); Collins's `<p height="15" width="0">` opens every entry with a gap and no indent, and its `<blockquote width="0">` is not indented.
- **The adapter's stylesheet**, before every entry, sets paragraphs without margins and block quotes with only a 1.5em left indent, as Kindle readers do, so spacing comes from the dictionary's own `height` and `width`.
- **Images:** an `<img>` with `recindex`, `hirecindex` or `lorecindex` points at the resource `img/<n>.<ext>`, using the highest resolution present (`hirecindex`, then `recindex`, then `lorecindex`). `<n>` is the 1-based record index from the first image record; the extension and the MIME type come from sniffing the image's bytes (GIF, JPEG as `jpg`, PNG, BMP). An index whose record isn't an image (a `RESC` record among them, or none at all) is passed over for the next lower one, and an `<img>` none of whose indexes names an image is dropped, rather than shown broken; the `src` it had is replaced. Only `img/<n>.<ext>` with the record's own extension is served; any other path, or a record that isn't an image, is a 404. They are the dictionary's own resources (`Dictionary::resource`), served by the `dict` scheme like any other.
- **Links:** `filepos=N` becomes `entry://<headword>` for the entry whose article contains position N (found through the parsed orth index), which opens the whole word, not one homograph. A target inside the same entry or a homograph of the word shown (either would only open that word again), or outside every entry (front matter, the guide), becomes plain text, as does a `filepos` that isn't a number. The headword is percent-encoded in the link.
- No sounds or other non-image resources.

### Metadata

- **Title:** EXTH 503, else record 0's full name, else the file name (the existing fallback).
- **Details:** the format "Kindle (MOBI)"; author and publisher (EXTH 100, 101); the input and output languages (EXTH 531, 532, else record 0's locale codes); the creator tool (EXTH 204–207 and 535); the description (EXTH 103) when present.
- **Icon:** only an icon file beside the dictionary (`x.bmp`, `x.ico`, `x.png` or `x.jpg`), as for other formats. The cover isn't used.

### Limits and damaged input

- **Limits:** a decompressed text record over 64 KiB, an article over 16 MiB, a HUFF code length outside 1 to 32, a CDIC phrase nested more than 20 levels deep, and any index offset outside its record are refused.
- **Damaged article:** one that fails to decompress or breaks a limit fails alone: its section shows the error, and the rest of the dictionary works. No article ever shows another's text. A PalmDOC text record that won't decompress is taken to be 4096 bytes (what every PalmDOC record but the last is), so the articles after it are located exactly; those covering it fail. A HUFF/CDIC record that won't decompress could have held any size up to 64 KiB, so where every later record starts is unknown: the articles before it that run into it fail when read, and every article starting in it or after it is still a headword, whose locator names record 0 (the headers, never text) with its entry number, and whose entry is the error "a damaged text record before this article hides where the article is". If the first text record is the damaged one, nothing can be located and the dictionary is `error`.
- **Damaged header or index:** the dictionary is `error` with the reader's reason.

### Library

A Kindle dictionary is enabled, disabled, reordered, renamed, reindexed, re-located and removed like any other, and the startup check handles it like any other. No schema change: locators, redirects and statuses use the existing columns.

### Testing

- **Reader crate**, over generated fixtures: open; orth entries with redirects and inflected forms; entry text by locator parts; images; the refusals (DRM, KF8-only, no orth index, damaged input, every limit); a damaged HUFF/CDIC record losing the articles from it on; PalmDOC and HUFF/CDIC (with the multibyte flag); 65002/ORDT2 and cp1252 keys; ligatures in keys; the text-length clamp.
- **Format layer:** opening through the registry; headwords and redirects; the rendered HTML (markup clean-up, image URLs, `filepos` → `entry://`, same-entry and front-matter links as plain text, scripts dropped); metadata and details; the folder-scan peek accepting a dictionary and a damaged Kindle file, and rejecting an e-book.
- **Library:** add, index and search; articles for homographs, an inflected form, a word that is both a headword and an inflected form (own entries first), an index redirect; `hover_article` on an inflected form; a folder scan skipping an e-book; the DRM, KF8-only and not-a-dictionary error rows.
- **Protocol:** an image served at `img/<n>.<ext>` with the right MIME type.
- **Fixtures:** the fixtures tool generates small dictionaries for every case above, with `kindling-mobi` (MIT) as a fixtures-only dependency if it can write them, hand-written writers otherwise; `--check` verifies them. Nothing of it ships.
- **Reference set and indexing benchmark:** extended to Kindle dictionaries, as a manual smoke test (a HUFF/CDIC dictionary, a Dsl2Mobi PalmDOC one, a cp1252 one with image glyphs).

### Out of scope

Removing or bypassing DRM; KF8-only dictionaries and `.azw3`; front matter, the cover and a "dictionary info" view of them; running a dictionary's scripts or forms; MOBI e-books as reading material; homograph numbers, part-of-speech classes, semantic labels, full-text and navigation indexes; jumping to one homograph from a `filepos` link; Kindle sounds and other non-image resources.

## StarDict dictionaries

StarDict dictionaries as a fifth format (#115): the classic Russian explanatory dictionaries (Ozhegov–Shvedova, Ushakov, Vasmer) and many converted bilingual ones are distributed only this way. Builds on v1's "Formats" (and its "Library", "Icons", "Articles", "Resources"); everything there holds for this format unless changed here. Our own reader, the `stardict` crate under `crates/`, knows nothing of Tauri, the library or logging, and reads dictzip through the `dictzip` crate, which the DSL reader shares; the format's adapter in `src-tauri/src/format/` is the only code that uses it, and the app logs the errors it returns. The file format follows stardict-3's `StarDictFileFormat`.

### Files

- **Suffix:** `.ifo`, added like any dictionary ("Add file" or a folder scan). The `.ifo` names the dictionary; its other files sit beside it under the same name.
- **Required:** `x.ifo`, `x.idx` or `x.idx.gz`, and `x.dict` or `x.dict.dz`. **Optional:** `x.syn`. A missing required file gives an `error` row naming it. `.idx.oft`, `.syn.oft`, collation (`.clt`) and other cache files are ignored.
- **`.ifo`:** an optional UTF-8 BOM, the magic line `StarDict's dict ifo file`, then `key=value` lines ended by LF, CRLF or CR (the last may be unended). Keys and values are trimmed of spaces and tabs and split at the first `=`; lines without one are skipped; the first of a repeated key counts.
- **Versions:** `2.4.2` and `3.0.0` are read; `3.0.0` with `idxoffsetbits=64` has 64-bit offsets in the `.idx`. Any other version is refused with a readable error, shown as it is.
- **Folder scans** skip a `.ifo` that reads fine but whose first line isn't the magic line (tree dictionaries, resource databases, unrelated files). An empty or unreadable `.ifo` is added, to show its error ("The .ifo file is empty"). "Add file" always adds. The `.idx`, `.idx.gz`, `.dict`, `.dict.dz` and `.syn` files are companions, never added on their own.
- **Compression:** a `.idx.gz` (plain gzip) is decompressed whole while indexing. A `.dict.dz` is read through the `dictzip` crate's random access (its `RA` chunk table, the last chunk cached), or by streaming from the start for plain gzip.
- **Encoding:** text is UTF-8, decoded lossily (invalid bytes become U+FFFD). Other encodings aren't detected.

### Headwords

- **Entries:** each `.idx` record (a NUL-terminated word, then its article's offset and size in the `.dict`, big-endian) is a headword, in file order. Several records with the same offset and size (real dictionaries have more words than articles) are several headwords with the same locator; the library shows a locator once per word.
- **Synonyms:** each `.syn` record (a word and the number of an `.idx` record, counted from 0 in file order) is a headword carrying that record's locator. It is found and shown like that record's word, with no `redirect` reported. A `.syn` record naming a number outside the `.idx` is dropped.

### Locator and reading

- The `EntryLocator` packs the article's offset in the `.dict` (40 bits, up to 1 TiB) and its size (24 bits, under 16 MiB), so opening a dictionary reads only its `.ifo`, never its `.idx`, and reading an article reads only its bytes.
- **Content types:** an article is one or more typed fields. With `sametypesequence` (e.g. `m`, `tm`) every article holds those fields in that order without their type characters, each but the last ended as its type's letter case says (a lower-case type by a NUL, an upper-case one preceded by its big-endian 32-bit length), the last taking the rest. Without it, each field starts with its type character and is ended the same way, the last too (a lower-case one missing its NUL takes the rest), and a NUL where a type character should be ends the article. Both are supported.

### Rendering

In Rust, inside the `stardict` crate, so the frontend has no StarDict code. The adapter puts the crate's `STYLESHEET` before every entry, as the DSL adapter does. By content type:

- **`m`, `l`, `t`, `y`** (plain text, locale text, phonetics, YinBiao/Kana): escaped text, its line breaks (LF, CRLF or CR) kept as `<br>`.
- **`h`** (HTML): passed through as MDict HTML is, with no markup rewriting. Scripts are governed by the dictionary's "Allow scripts" setting through the existing frames; resource references resolve through `dict://` and the frontend's resource rewriting.
- **`g`** (Pango markup): mapped to HTML; attribute values are validated before they become CSS, never copied unchecked.
- **`x`** (XDXF): see below.
- **`r`** (resource list, one `img:`, `snd:`, `vdo:` or `att:` path per line): images, sound play links (`sound://`) and video players, through `dict://`; an attachment, or a line without one of those prefixes, shows its path as text (a link couldn't open it usefully: the article frames' sandbox allows no downloads, and opening the file in the frame would replace the article).
- **`W`, `P`** (inline WAV or picture data): a sound link and an image. Inline data has no file name, so the crate gives each such field a made-up resource path, `stardict-inline/<offset>-<size>/<field number>.<extension>` (the article's place in the `.dict`, the field's number in it, `wav`, or the picture's type from its first bytes), which the adapter's resources answer by rereading that article. Such a path is answered only if its offset and size are an `.idx` record's article (the records' places are read once, the first time inline data is asked for), so a frame can't make the reader read, or reserve memory for, anything else; any other is not found.
- **`k`** (KingSoft), **`w`** (MediaWiki), **`n`** (WordNet) and unknown types: a short "unsupported content type" note naming the type, what it holds if known ("Unsupported content type: KingSoft PowerWord (k)", "Unsupported content type: WordNet (n)", "Unsupported content type (q)"), and a byte that isn't a visible ASCII character by its value ("(0x01)").

**XDXF.** An `x` field is an XDXF article body, usually in the old "visual" format and not always well-formed.

- `<k>` is a bold headword line at the top (kept, as GoldenDict does, so the dictionary's own spelling shows with its stress marks or homograph numbers).
- `<opt>`, `<tr>` (transcription, in brackets) and `<dtrn>`; `<abr>`, styled as an abbreviation (the newer `<abbr>` styled the same); `<ex>` and `<co>`.
- `<c c="…">`: without a colour, green. The `c` attribute becomes `style="color:…"` only if it is a CSS colour name (letters only) or `#rgb`, `#rrggbb` or `#rrggbbaa` (the rule Pango's colours follow too); anything else falls back to green, so a dictionary can't inject styles.
- `<kref>` is an `entry://` link that opens the word; `<rref>` a `dict://` resource (shown as a resource list's are); `<iref>` a plain link, only to an `http://`, `https://`, `ftp://` or `mailto:` address, otherwise its text without a link.
- `b`, `i`, `u`, `sub`, `sup`, `blockquote` and `br`.
- Tags of the newer XDXF (`<def>`, `<gr>`, `<deftext>`, `<sr>`, …) become spans with a class, lightly styled.
- An unknown tag is unwrapped, its text kept. Tags left open are closed. Misnesting is tolerated.

### Resources

An article's inline data by its made-up path; the `res` folder beside the `.ifo`, then loose files beside it (the existing order), then the existing Lingvo sound-archive fallback for a sound neither has. The StarDict resource database (`res.rifo`, `.ridx`, `.rdic`) isn't read.

### Metadata

- **Title:** `bookname`, else the file name (the existing fallback).
- **Details:** the format, "StarDict" or "StarDict (dictzip)"; `author`, `email`, `website`, `date`, `wordcount` and `synwordcount` when present; `description`, which renders in the scripts-off frame.
- **Companion files:** the `.idx`/`.idx.gz`, `.dict`/`.dict.dz` and `.syn` in use.
- **Icon:** the existing "icon beside" rule: `x.bmp`, `x.ico`, `x.png` or `x.jpg` beside `x.ifo`.

### Limits and damaged input

- **Damaged `.ifo`:** empty, without the magic line (when added by "Add file") or of an unknown version: `error` with a readable reason.
- **Truncated `.idx` or `.syn`:** the records read before the cut are kept, and the app logs a warning.
- **An article past the end of the `.dict`:** that entry alone is an error; the rest of the dictionary works.
- **An article of 16 MiB or more** (or starting past 1 TiB), which the locator can't hold, is skipped while indexing, and the app logs it.
- **`wordcount`** is only the progress estimate; the records actually read count.

### Library

A StarDict dictionary is enabled, disabled, reordered, renamed, reindexed, re-located (by its `.ifo`, keeping its settings) and removed like any other, takes part in hover lookup and the lookup window like any other, and the startup check handles it like any other. No change to search, the library schema, commands, the DTOs or the UI: the format layer is the only seam StarDict touches. The startup check looks only at the `.ifo`'s size and modification time, as it does at every format's main file: a rebuilt `.idx` or `.dict` under an unchanged `.ifo` isn't noticed until the dictionary is reindexed (the `.ifo`'s `wordcount` and `idxfilesize` usually change with them).

### Testing

- **Library** (the main seam), over generated fixtures: adding and indexing, and through a folder scan companions not added, a wrong-magic `.ifo` skipped and an empty one added with its error; search, `.syn` words included; the article HTML for each content type; the title, details and icon; each damaged-input case. **Protocol:** resources from `res`, then beside the `.ifo`, and the sound-archive fallback.
- **Reader crate:** `.ifo` parsing and versions; `.idx`, `.idx.gz` and 64-bit offsets; `.syn`; reading an entry; XDXF and Pango rendering, including colour validation and unclosed or unknown tags.
- **Fixtures**, written byte by byte by the fixtures tool and verified by its `--check`: 2.4.2 plain; 3.0.0 with 64-bit offsets; `.idx.gz` with `.dict.dz`; a `.syn`; every rendered content type and an unsupported one; a `res` folder and an icon; the damaged cases (an empty `.ifo`, a wrong magic, an unknown version, a missing `.idx` or `.dict`, a truncated `.idx`, an article out of range, invalid UTF-8).
- **Reference set** (manual): three real XDXF dictionaries in dictzip with `RA` tables, and a damaged conversion with a 0-byte `.ifo` and `.idx`, checked for a readable error. The indexing benchmark picks the largest StarDict dictionary.
- No new format-layer or command tests: folder-scan detection is reached through `Library`, and there are no new commands.

### Out of scope

Zipped dictionaries (`.zip`; the user unzips first); the StarDict resource database; rendering KingSoft and MediaWiki entries beyond the note; rewriting HTML entries' markup; rebuilding a missing or empty `.idx` from the `.syn` and `.dict`; collation files and `.oft` caches; detecting non-UTF-8 dictionaries; tree dictionaries.

## Window and layout memory

Builds on v1's "Articles", "Layout and navigation": the main window's layout is kept across restarts.

### Main window

- **What is kept:** the main window reopens with the size, position and maximized state it had when the user closed it. `settings.json`'s `mainWindow` holds `size` and `position` (physical pixels, the window's normal rectangle) and `maximized`, each defaulting on its own (a malformed field falls back alone), like `lookupWindow`.
- **Applied before it shows:** the window is created hidden, and `setup` moves, sizes and maybe maximizes it before showing it, so it never flashes at the default size. It does so also when starting to the tray, so showing it later looks right.
- **Placement:** the lookup window's rule (`window::placement`): the saved rectangle while at least 50 px of it each way is on a monitor, otherwise centred on the work area of the monitor under the pointer (or the nearest) at the saved size; a size larger than the work area is clamped to it. With nothing saved, it opens at 1000×700 logical, centred. A window saved maximized opens maximized on the monitor its normal rectangle lands on, so one whose monitor is gone is maximized where it is centred.
- **What counts:** only the user's moves and resizes, as for the lookup window (`PlacementMemory`, `Keep::MainWindow`). Maximizing and restoring save the flag without touching the normal rectangle, so un-maximizing returns to the last normal size and position. Minimized is never recorded: closing from minimized keeps the state it had before.
- **When it is saved:** 500 ms after the last change, and at once on focus loss, on ×, on hiding to the tray (`tray::close_main`) and on quitting (`tray::quit`).
- **Testing:** unit tests cover the placement cases (nothing saved, as saved, off-screen, oversized, a maximized window whose monitor is gone) and `PlacementMemory`'s maximize, restore and minimize sequences. Tauri's mock runtime ignores moving, sizing and maximizing and sends no window events, so the IPC tests only check that the saved placement survives restarts and closing; the rest is checked by hand (maximize, close, reopen, restore).

### Columns

- **Three columns, all resizable:** the results on the left, the article pane in the middle, the right sidebar (the open article's dictionaries) on the right. A divider sits between each pair: the shared column divider Settings > Dictionaries' list uses, dragged with the pointer, moved by ←/→ while focused, reset to its column's default by a double click.
- **Widths:** the article pane always takes the remaining space. The results default to 300 px and the right sidebar to 220 px; neither goes below its minimum (results 200 px, right sidebar 140 px), and a divider dragged outwards stops where the article pane would go below 320 px.
- **Kept across restarts:** each side column's width is saved in `localStorage` (`layout:results-width`, `layout:article-sidebar-width`) once a drag or key press ends, or on a reset, as the width the user set. A missing, malformed or non-finite value gives the default.
- **A narrow window:** when the window is too narrow for the saved widths, the right sidebar shows narrower first, then the results, down to their minimums (the pure `fitColumns`). This is for display only: the saved widths are not overwritten, so widening the window brings them back. Below all three minimums together, the side columns keep theirs and the article pane gets what is left.
- **An empty right sidebar** (no article shown) keeps its width, so the article pane doesn't move when the first article opens.
- **Testing:** vitest covers `fitColumns` (saved widths that fit, the right sidebar shrinking first, then the results, the minimums, a window narrower than all of them) and the width helpers; dragging is checked by hand.

## Build order

1. **Spike** (throwaway, done): UI Automation `RangeFromPoint` on Edge, WebView2 and Notepad, with first-call latency measured; the popup's focus behaviour. See "Spike findings".
2. **Chord and settings:** the settings fields, `ChordDetector` and the hook changes, the Hotkeys section, the tray item.
3. **Hover worker:** UI Automation, the word rules, retries and timeouts.
4. **Popup:** the window, placement, content, back history, dismissal, "Open in main window".
5. **Our own windows:** no separate path (UI Automation reaches them); check the main window (a scripts-on and a scripts-off dictionary), the lookup window and the chord over the popup's own text, which replaces its article with a back step.

### OCR fallback build order

1. **Spike** (throwaway, done; see "OCR spike findings"): the time per OCR pass and for all installed languages on the band; accuracy on Anki's longer text (English and Russian, against the element's text), the Reddit feed in Firefox (and why UI Automation fails there), text in an image on a web page, and small (about 12 px) text with and without a 2× upscale; the band size that reliably holds the line; whether Windows offers Ukrainian OCR (from Microsoft's docs); that `WDA_EXCLUDEFROMCAPTURE` keeps the popup out of a GDI capture. Its findings are written into this spec before step 2.
2. **OCR reading in the worker:** the capture band, one pass per language, the line's script choosing the engines, then the headword match, the check against Qt's text, once per resting position, the popup excluded from captures.
3. **Setting and languages line:** the checkbox, `hoverLookup.ocr`, and the installed-languages line with its hint.

### Kindle dictionaries build order

1. **Research doc and spec section** (done): `docs/research/mobi-format.md` and "Kindle dictionaries" above.
2. **Reader crate** with its generated fixtures: record 0 and EXTH, the DRM/KF8/not-a-dictionary refusals, PalmDOC and HUFF/CDIC with trailing entries, the orth and inflection indexes, entry text by locator parts, images, the limits.
3. **Adapter:** headwords, redirects, inflected forms, locators, the folder-scan peek, the DRM, KF8 and e-book errors, metadata; the reference set and indexing benchmark.
4. **Rendering:** the markup clean-up, images, `filepos` links.

### StarDict dictionaries build order

1. **dictzip crate** (done, #116): the dictzip reader moved out of the DSL crate, unchanged.
2. **Tracer** (#117, done): the `stardict` crate and the adapter for a 2.4.2 dictionary with an uncompressed `.idx` and `.dict` and plain-text `m` articles: the title, the locator, a fixture, this section.
3. **Compressed and large dictionaries** (#118, done): `.idx.gz`, `.dict.dz`, 3.0.0 with 64-bit offsets, the version refusal, the details' format line; the reference set and benchmark.
4. In any order (all done): **XDXF** (#119); **folder scans, details, icon and damaged files** (#120); **synonyms** (#121); **HTML, Pango and the other text types** (#122); **pictures and sounds** (#123).
