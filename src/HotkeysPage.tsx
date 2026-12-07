// Settings > Hotkeys: the clipboard hotkey (docs/spec-v1.md, "Clipboard
// hotkey, lookup window and tray"). "Look up clipboard text" turns it on and
// off (as the tray menu's checkbox does); the shortcut field records a chord
// when clicked (Esc cancels); "Press twice" chooses between a double press
// (Ctrl+C, Ctrl+C) and a single chord (Ctrl+Alt+D); Ctrl+C itself is refused
// once, as it would swallow copy everywhere. Below it, hover lookup
// (docs/spec-v2.md, "Hover lookup"), with its OCR fallback and the languages
// that reads ("OCR fallback"). Changes apply at once. A shortcut or
// chord the system refuses stays saved, with the reason shown inline.

import { KeyboardEvent, useEffect, useState } from "react";
import { HOVER_CHORDS, ocrLanguages } from "./api";
import type { HotkeySettings, HoverChord, HoverLookupSettings, Shortcut } from "./api";
import { NoticeBox } from "./LibraryPages";
import { strings } from "./strings";
import type { AppSettingsState } from "./useAppSettings";

const MODIFIER_KEYS = ["Control", "Alt", "Shift", "Meta", "OS", "AltGraph"];

export function HotkeysPage({ appSettings }: { appSettings: AppSettingsState }) {
  const { settings, notice, busy, update, dismissNotice } = appSettings;
  const [recording, setRecording] = useState(false);
  const [recordError, setRecordError] = useState<string | null>(null);

  if (settings === null) return <NoticeBox notice={notice} onDismiss={dismissNotice} />;
  const { hotkey, defaultHotkey } = settings;
  const status = settings.hotkeyStatus;
  const unsupported = status.state === "unsupported";
  const set = (change: Partial<HotkeySettings>) => void update({ hotkey: { ...hotkey, ...change } });

  const stopRecording = () => {
    setRecording(false);
    setRecordError(null);
  };

  const onRecorderKeyDown = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (!recording) return;
    // Every key belongs to the recorder: Esc mustn't close Settings, nor
    // Ctrl+W close a tab.
    e.preventDefault();
    e.stopPropagation();
    if (e.repeat || MODIFIER_KEYS.includes(e.key)) return;
    if (e.key === "Escape" && !e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey) {
      stopRecording();
      return;
    }
    const shortcut: Shortcut = {
      ctrl: e.ctrlKey,
      alt: e.altKey,
      shift: e.shiftKey,
      win: e.metaKey,
      key: keyOf(e),
    };
    if (!shortcut.ctrl && !shortcut.alt && !shortcut.win) {
      setRecordError(strings.shortcutNeedsModifier);
      return;
    }
    if (takesCopy({ ...hotkey, shortcut })) {
      setRecordError(strings.copyPressedOnce);
      return;
    }
    stopRecording();
    set({ shortcut });
  };

  const onRecorderKeyUp = (e: KeyboardEvent<HTMLButtonElement>) => {
    // Releasing Alt after Alt+D mustn't go on to open the menu bar.
    if (recording || e.key === "Alt") {
      e.preventDefault();
      e.stopPropagation();
    }
  };

  const isDefault =
    hotkey.enabled === defaultHotkey.enabled &&
    hotkey.pressTwice === defaultHotkey.pressTwice &&
    sameShortcut(hotkey.shortcut, defaultHotkey.shortcut);
  const off = unsupported || !hotkey.enabled;

  return (
    <section className="settings-form">
      <NoticeBox notice={notice} onDismiss={dismissNotice} />
      <fieldset className="settings-fieldset" disabled={unsupported}>
        <legend className="library-subtitle">{strings.clipboardSection}</legend>
        {unsupported && <p className="settings-unsupported">{strings.hotkeysUnsupported}</p>}
        <label className="checkbox-label" title={strings.lookUpClipboardHint}>
          <input
            type="checkbox"
            checked={hotkey.enabled}
            disabled={busy}
            onChange={(e) => set({ enabled: e.target.checked })}
          />
          {strings.lookUpClipboard}
        </label>
        <div className="settings-dependent shortcut-row">
          <span id="shortcut-label">{strings.shortcutLabel}</span>
          <button
            type="button"
            className={"input shortcut-recorder" + (recording ? " recording" : "")}
            aria-labelledby="shortcut-label"
            aria-describedby="shortcut-hint"
            aria-pressed={recording}
            disabled={busy || off}
            onClick={() => {
              setRecordError(null);
              setRecording(!recording);
            }}
            onBlur={stopRecording}
            onKeyDown={onRecorderKeyDown}
            onKeyUp={onRecorderKeyUp}
          >
            {recording ? strings.pressShortcut : describe(hotkey)}
          </button>
        </div>
        <p id="shortcut-hint" className={"settings-dependent settings-hint" + (recordError ? " error" : "")}>
          {recordError ?? strings.recordShortcutHint}
        </p>
        <label className="checkbox-label settings-dependent" title={strings.pressTwiceHint}>
          <input
            type="checkbox"
            checked={hotkey.pressTwice}
            disabled={busy || off}
            onChange={(e) => {
              const pressTwice = e.target.checked;
              const refused = takesCopy({ ...hotkey, pressTwice });
              setRecordError(refused ? strings.copyPressedOnce : null);
              if (!refused) set({ pressTwice });
            }}
          />
          {strings.pressTwice}
        </label>
        {status.state === "failed" && (
          <p className="notice settings-dependent" role="alert">
            {strings.hotkeyFailed(status.reason)}
          </p>
        )}
        <div>
          <button
            type="button"
            className="button"
            disabled={busy || isDefault}
            onClick={() => {
              setRecordError(null);
              void update({ hotkey: defaultHotkey });
            }}
          >
            {strings.resetHotkey}
          </button>
        </div>
      </fieldset>
      <HoverSection appSettings={appSettings} />
    </section>
  );
}

/**
 * "Look up word under pointer" (docs/spec-v2.md, "Hover lookup"): on or off
 * (as the tray menu's checkbox), and the modifier chord, chosen from a list
 * since a modifier-only chord can't be recorded like a shortcut; and the OCR
 * fallback, with the installed OCR languages it reads and how to add one.
 */
function HoverSection({ appSettings }: { appSettings: AppSettingsState }) {
  const { settings, busy, update } = appSettings;
  // Listed once per visit to the page: a language added meanwhile shows next time.
  const [languages, setLanguages] = useState<string[] | null>(null);
  useEffect(() => {
    let live = true;
    ocrLanguages().then(
      (names) => live && setLanguages(names),
      () => live && setLanguages([]),
    );
    return () => {
      live = false;
    };
  }, []);

  if (settings === null) return null;
  const { hoverLookup: hover, defaultHoverLookup, hoverStatus: status } = settings;
  const unsupported = status.state === "unsupported";
  const off = unsupported || !hover.enabled;
  const set = (change: Partial<HoverLookupSettings>) => void update({ hoverLookup: { ...hover, ...change } });
  const isDefault =
    hover.enabled === defaultHoverLookup.enabled &&
    hover.chord === defaultHoverLookup.chord &&
    hover.ocr === defaultHoverLookup.ocr;

  return (
    <fieldset className="settings-fieldset" disabled={unsupported}>
      <legend className="library-subtitle">{strings.hoverSection}</legend>
      {unsupported && <p className="settings-unsupported">{strings.hotkeysUnsupported}</p>}
      <label className="checkbox-label" title={strings.lookUpHoverHint}>
        <input
          type="checkbox"
          checked={hover.enabled}
          disabled={busy}
          onChange={(e) => set({ enabled: e.target.checked })}
        />
        {strings.lookUpHover}
      </label>
      <label className="settings-dependent shortcut-row">
        {strings.chordLabel}
        <select
          className="input chord-select"
          value={hover.chord}
          disabled={busy || off}
          onChange={(e) => set({ chord: e.target.value as HoverChord })}
        >
          {HOVER_CHORDS.map((chord) => (
            <option key={chord} value={chord}>
              {strings.chordNames[chord]}
            </option>
          ))}
        </select>
      </label>
      <label className="checkbox-label settings-dependent" title={strings.ocrHint}>
        <input
          type="checkbox"
          checked={hover.ocr}
          disabled={busy || off}
          onChange={(e) => set({ ocr: e.target.checked })}
        />
        {strings.ocr}
      </label>
      {!unsupported && languages !== null && (
        <>
          <p className="settings-dependent settings-hint">
            {languages.length > 0 ? strings.ocrLanguages(languages) : strings.ocrNoLanguages}
          </p>
          <p className="settings-dependent settings-hint">{strings.ocrAddLanguage}</p>
        </>
      )}
      {status.state === "failed" && (
        <p className="notice settings-dependent" role="alert">
          {strings.hoverFailed(status.reason)}
        </p>
      )}
      <div>
        <button
          type="button"
          className="button"
          disabled={busy || isDefault}
          onClick={() => void update({ hoverLookup: defaultHoverLookup })}
        >
          {strings.resetHover}
        </button>
      </div>
    </fieldset>
  );
}

/**
 * The key pressed, named as settings store it. Letters and digits are named
 * by the character typed, so the key labelled Z is "KeyZ" on any Latin
 * layout; other keys (and letters of other scripts, whose keys type Latin
 * letters in shortcuts) by their position.
 */
function keyOf(e: KeyboardEvent): string {
  if (/^[a-z]$/i.test(e.key)) return "Key" + e.key.toUpperCase();
  if (/^[0-9]$/.test(e.key) && e.code.startsWith("Digit")) return "Digit" + e.key;
  return e.code;
}

/**
 * Whether it is Ctrl+C pressed once, which would take copy away from every
 * app (the backend refuses it too: `HotkeySettings::takes_copy`).
 */
function takesCopy(hotkey: HotkeySettings): boolean {
  const { ctrl, alt, shift, win, key } = hotkey.shortcut;
  return !hotkey.pressTwice && ctrl && !alt && !shift && !win && key === "KeyC";
}

function sameShortcut(a: Shortcut, b: Shortcut): boolean {
  return a.ctrl === b.ctrl && a.alt === b.alt && a.shift === b.shift && a.win === b.win && a.key === b.key;
}

/** "Ctrl+C, Ctrl+C" or "Ctrl+Alt+D". */
function describe(hotkey: HotkeySettings): string {
  const { shortcut } = hotkey;
  const names = strings.modifierNames;
  const parts = [
    shortcut.ctrl && names.ctrl,
    shortcut.alt && names.alt,
    shortcut.shift && names.shift,
    shortcut.win && names.win,
    keyName(shortcut.key),
  ].filter(Boolean);
  const chord = parts.join("+");
  return hotkey.pressTwice ? strings.pressedTwice(chord) : chord;
}

function keyName(code: string): string {
  const named = strings.keyNames[code];
  if (named !== undefined) return named;
  const match = /^(?:Key|Digit)(.)$/.exec(code);
  if (match) return match[1];
  const numpad = /^Numpad(\d)$/.exec(code);
  if (numpad) return strings.numpadKey(numpad[1]);
  return code;
}
