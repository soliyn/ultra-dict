// Typed wrappers for the Rust commands in src-tauri/src/commands.rs.
// The interfaces mirror the Rust DTOs there: change both together.

import { invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";

export interface DictionaryInfo {
  id: number;
  path: string;
  /** Display name: the user's rename, else `fileTitle`. */
  title: string;
  /** The title read from the file. */
  fileTitle: string;
  position: number;
  enabled: boolean;
  /**
   * `"indexing"`: waiting for or being indexed in the background, not
   * searchable yet (progress comes as `IndexingEvent`s). `"needs_reindex"`:
   * indexing was stopped or interrupted. `"missing"`: the file was gone at
   * startup (see `relocateDictionary`).
   */
  status: "indexing" | "ready" | "needs_reindex" | "missing" | "error";
  /** Why the dictionary can't be used, when `status` is `"error"`. */
  error: string | null;
  /** Whether the dictionary's own JavaScript may run in its articles. */
  allowScripts: boolean;
  headwordCount: number;
  /** Whether it has an icon, served at `iconUrl(id)` (src/resources.ts). */
  hasIcon: boolean;
}

/**
 * How far the background indexer has got with a dictionary, or (`finished`)
 * that it is done with it, whatever the outcome: refetch to see which.
 */
export interface IndexingEvent {
  dictionaryId: number;
  finished: boolean;
  /** Headwords written so far (0 when finished). */
  done: number;
  /** Headwords expected (0 when finished). */
  total: number;
}

/** Calls `handler` for each indexer event. Resolves to the unsubscribe function. */
export function onIndexing(handler: (event: IndexingEvent) => void): Promise<UnlistenFn> {
  return listen<IndexingEvent>("indexing", (e) => handler(e.payload));
}

/** A word for the lookup window (src-tauri/src/lookup.rs). */
export interface LookupWord {
  /** Numbers the words, newest highest; `lookupPresent` and `lookupHide` name one. */
  seq: number;
  word: string;
}

/**
 * Calls `handler` with each word the clipboard hotkey or Pop out sends the
 * lookup window. Resolves to the unsubscribe function.
 */
export function onLookup(handler: (word: LookupWord) => void): Promise<UnlistenFn> {
  return listen<LookupWord>("lookup", (e) => handler(e.payload));
}

/**
 * Calls `handler` when × asks the lookup window's page to hide word `seq`:
 * blank, then `lookupHide(seq)`. Resolves to the unsubscribe function.
 */
export function onLookupHide(handler: (seq: number) => void): Promise<UnlistenFn> {
  return listen<number>("lookup-hide", (e) => handler(e.payload));
}

/**
 * Tells Rust the lookup window listens for words (call once `onLookup`'s
 * listener is up). Resolves to the latest word sent while the page was
 * loading, if any.
 */
export function lookupReady(): Promise<LookupWord | null> {
  return invoke("lookup_ready");
}

/** Shows and focuses the lookup window once word `seq` is rendered (placed if it was hidden). */
export function lookupPresent(seq: number): Promise<void> {
  return invoke("lookup_present", { seq });
}

/** Hides the lookup window once it is blank, unless a word newer than `seq` came. */
export function lookupHide(seq: number): Promise<void> {
  return invoke("lookup_hide", { seq });
}

/** Shows the main window (from the tray too) and opens `headword` in its active tab. */
export function openInMainWindow(headword: string): Promise<void> {
  return invoke("open_in_main_window", { headword });
}

/**
 * Records `headword`, a "did you mean" suggestion for `query` chosen in the
 * lookup window, as a lookup (the lookup window may record nothing else).
 * Rejects unless `headword` is among `query`'s suggestions.
 */
export function chooseSuggestion(query: string, headword: string): Promise<void> {
  return invoke("choose_suggestion", { query, headword });
}

/**
 * Calls `handler` with each word "Open in main window" sends the main window.
 * Rust has already recorded it as a lookup if it has an article.
 */
export function onOpenInMain(handler: (word: string) => void): Promise<UnlistenFn> {
  return listen<{ headword: string }>("open-in-main", (e) => handler(e.payload.headword));
}

export interface FolderInfo {
  id: number;
  path: string;
}

export interface FolderScan {
  folder: FolderInfo;
  /** Only the dictionaries new to the library, unusable ones included. */
  added: DictionaryInfo[];
}

export interface SearchPage {
  items: string[];
  totalCount: number;
  /** "Did you mean": close headwords, closest first, when nothing matches. */
  suggestions: string[];
}

export interface ArticleSection {
  dictionaryId: number;
  dictionaryTitle: string;
  /** Whether the dictionary's JavaScript may run in its frame. */
  allowScripts: boolean;
  /**
   * The headword whose entries are shown, when the one looked up redirects
   * there (`went` → `go`); null when they are its own.
   */
  redirect: string | null;
  /** Raw entry HTML, in file order. Empty when `error` is set. */
  entries: string[];
  error: string | null;
}

export interface Article {
  sections: ArticleSection[];
  /** Other spellings of the headword differing only in case or diacritics. */
  seeAlso: string[];
}

/** What a hover lookup shows: one dictionary's section for the headword. */
export interface PopupArticle {
  /** The headword found, in the dictionary's spelling. */
  headword: string;
  hasIcon: boolean;
  section: ArticleSection;
}

/** A word for the hover popup (src-tauri/src/hover/popup.rs). */
export interface PopupWord {
  /** Numbers the words, newest highest; `popupPresent` and `popupHide` name one. */
  seq: number;
  /** Whether the popup opens afresh; otherwise the word is a back step. */
  fresh: boolean;
  article: PopupArticle;
}

/** Calls `handler` with each word sent to the hover popup. */
export function onPopupWord(handler: (word: PopupWord) => void): Promise<UnlistenFn> {
  return listen<PopupWord>("popup-show", (e) => handler(e.payload));
}

/** Calls `handler` when the popup is dismissed: blank, then `popupHide(seq)`. */
export function onPopupHide(handler: (seq: number) => void): Promise<UnlistenFn> {
  return listen<number>("popup-hide", (e) => handler(e.payload));
}

/**
 * Tells Rust the popup listens for words (call once `onPopupWord`'s
 * listener is up). Resolves to the word sent while the page was loading.
 */
export function popupReady(): Promise<PopupWord | null> {
  return invoke("popup_ready");
}

/** Shows the popup, without focus, once word `seq` is rendered. */
export function popupPresent(seq: number): Promise<void> {
  return invoke("popup_present", { seq });
}

/** Hides the popup once it is blank, unless a word newer than `seq` came. */
export function popupHide(seq: number): Promise<void> {
  return invoke("popup_hide", { seq });
}

/**
 * The hover lookup's article for `headword` (the first dictionary that has it
 * exactly), or null. With `dictionaryId`, that dictionary's first, if it
 * still has the word (a popup step refetched).
 */
export function hoverArticle(headword: string, dictionaryId?: number): Promise<PopupArticle | null> {
  return invoke("hover_article", { headword, dictionaryId: dictionaryId ?? null });
}

// Each call rejects with a readable message string when the library fails.

/** Resolves at once; the dictionary is indexed in the background. */
export function addFile(path: string): Promise<DictionaryInfo> {
  return invoke("add_file", { path });
}

/** Adds every dictionary in the folder (recursively) and remembers the folder. */
export function addFolder(path: string): Promise<FolderScan> {
  return invoke("add_folder", { path });
}

/** Adds the dictionaries placed in a remembered folder since. */
export function rescanFolder(folderId: number): Promise<FolderScan> {
  return invoke("rescan_folder", { folderId });
}

/** Every remembered folder, in the order added. */
export function folders(): Promise<FolderInfo[]> {
  return invoke("folders");
}

/** Resolves to the remaining folders. The folder's dictionaries stay. */
export function removeFolder(folderId: number): Promise<FolderInfo[]> {
  return invoke("remove_folder", { folderId });
}

export function search(query: string, offset: number, limit: number): Promise<SearchPage> {
  return invoke("search", { query, offset, limit });
}

export function article(headword: string): Promise<Article> {
  return invoke("article", { headword });
}

/** Records a lookup in the persistent history, as the most recent. */
export function recordLookup(headword: string): Promise<void> {
  return invoke("record_lookup", { headword });
}

/** The recent lookups (at most about 1,000), most recent first, each word once. */
export function recentLookups(): Promise<string[]> {
  return invoke("recent_lookups");
}

/** Forgets every recorded lookup. */
export function clearHistory(): Promise<void> {
  return invoke("clear_history");
}

export function setAllowScripts(dictionaryId: number, allow: boolean): Promise<DictionaryInfo> {
  return invoke("set_allow_scripts", { dictionaryId, allow });
}

/** Shows `headword`'s article in the lookup window (see LookupApp), unrecorded. */
export function popOut(headword: string): Promise<void> {
  return invoke("pop_out", { headword });
}

/** Every dictionary, in library order. */
export function dictionaries(): Promise<DictionaryInfo[]> {
  return invoke("dictionaries");
}

/** Everything known about one dictionary (`dictionary_details`). */
export interface DictionaryDetails {
  dictionary: DictionaryInfo;
  /** The main file's size in bytes now (null if it can't be read). */
  fileSize: number | null;
  /** Its modification time now, in ms since the Unix epoch. */
  fileModified: number | null;
  /** The description the file gives (may contain HTML). */
  description: string | null;
  /** What the file declares (null if it couldn't be opened). */
  declared: DeclaredDetails | null;
  /** The other files the dictionary reads (MDict `.mdd` volumes, DSL companion files), in order. */
  companions: { path: string; size: number | null }[];
  /** Why the file couldn't be opened, if it couldn't. */
  unreadable: string | null;
}

/** What a dictionary file declares about itself. */
export interface DeclaredDetails {
  /** Format and version, e.g. "MDict 2.0". */
  format: string;
  requiredVersion: string | null;
  /** As the file writes it. */
  created: string | null;
  encoding: string | null;
  contentFormat: string | null;
  caseSensitiveKeys: boolean;
  /** "index": only the headword index, which needs no key. */
  encryption: "none" | "index" | "needsKey";
  hasStylesheet: boolean;
  /** The file's other declared properties, [name, value], as written. */
  other: [string, string][];
}

/** Reads what dictionary `dictionaryId`'s file declares, with the library's record. */
export function dictionaryDetails(dictionaryId: number): Promise<DictionaryDetails> {
  return invoke("dictionary_details", { dictionaryId });
}

export function setEnabled(dictionaryId: number, enabled: boolean): Promise<DictionaryInfo> {
  return invoke("set_enabled", { dictionaryId, enabled });
}

/** An empty `name` restores the file's title. */
export function renameDictionary(dictionaryId: number, name: string): Promise<DictionaryInfo> {
  return invoke("rename_dictionary", { dictionaryId, name });
}

/** Resolves to the new listing. */
export function moveDictionary(dictionaryId: number, position: number): Promise<DictionaryInfo[]> {
  return invoke("move_dictionary", { dictionaryId, position });
}

/** Indexes the dictionary again from its file, in the background. */
export function reindexDictionary(dictionaryId: number): Promise<DictionaryInfo> {
  return invoke("reindex_dictionary", { dictionaryId });
}

/**
 * Points the dictionary at another file and indexes it from there in the
 * background, keeping its name, order and settings. Rejects if that file is
 * already in the library.
 */
export function relocateDictionary(dictionaryId: number, path: string): Promise<DictionaryInfo> {
  return invoke("relocate_dictionary", { dictionaryId, path });
}

/** Stops indexing the dictionary; it is left needing reindexing. */
export function cancelIndexing(dictionaryId: number): Promise<DictionaryInfo> {
  return invoke("cancel_indexing", { dictionaryId });
}

/** Resolves to the new listing. The file itself is left alone. */
export function removeDictionary(dictionaryId: number): Promise<DictionaryInfo[]> {
  return invoke("remove_dictionary", { dictionaryId });
}

// --- app settings (`settings.json`, src-tauri/src/settings.rs) ---

/** Settings > Interface, "System tray icon". */
export interface InterfaceSettings {
  trayIcon: boolean;
  /** Only while `trayIcon` is on. */
  startToTray: boolean;
  /** Only while `trayIcon` is on. */
  closeToTray: boolean;
}

/** A chord: modifiers and one key. */
export interface Shortcut {
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  /** The Windows key. */
  win: boolean;
  /**
   * A `KeyboardEvent.code`, such as "KeyC", standing for its US-layout
   * meaning: "KeyC" is the key that types C (see src-tauri/src/hotkey/keys.rs).
   */
  key: string;
}

/** Settings > Hotkeys: the clipboard lookup hotkey. */
export interface HotkeySettings {
  enabled: boolean;
  /** Needs Ctrl, Alt or Win; Ctrl+C alone only with `pressTwice`. */
  shortcut: Shortcut;
  pressTwice: boolean;
}

/** Whether the hotkey (or hover lookup) in the settings is being caught. */
export type HotkeyStatus =
  | { state: "off" }
  | { state: "active" }
  /** Saved, but the system refused it. */
  | { state: "failed"; reason: string }
  /** Not on this platform yet, on or off. */
  | { state: "unsupported" };

/** The modifier chord held over a word to look it up. Alt means left Alt. */
export type HoverChord = "ctrlAlt" | "ctrlShift" | "altShift" | "ctrlWin";

/** Every chord, in the order the Hotkeys page lists them. */
export const HOVER_CHORDS: HoverChord[] = ["ctrlAlt", "ctrlShift", "altShift", "ctrlWin"];

/** Settings > Hotkeys, "Look up word under pointer". */
export interface HoverLookupSettings {
  enabled: boolean;
  chord: HoverChord;
  /** "Recognise text in apps that don't expose it (OCR)": on by default. */
  ocr: boolean;
}

export interface AppSettings {
  interface: InterfaceSettings;
  hotkey: HotkeySettings;
  hotkeyStatus: HotkeyStatus;
  /** The hotkey "Reset to default" restores (Ctrl+C, Ctrl+C). */
  defaultHotkey: HotkeySettings;
  hoverLookup: HoverLookupSettings;
  hoverStatus: HotkeyStatus;
  /** What the hover section's "Reset to default" restores (off, Ctrl+Alt, OCR on). */
  defaultHoverLookup: HoverLookupSettings;
}

export function settings(): Promise<AppSettings> {
  return invoke("settings");
}

/**
 * Replaces the groups given, saves and applies them (the tray icon appears
 * or goes, the hotkey or hover chord is caught anew). Rejects an invalid
 * combination with a readable message; a hotkey or chord the system refuses
 * is saved, `hotkeyStatus` or `hoverStatus` saying why.
 */
export function updateSettings(change: {
  interface?: InterfaceSettings;
  hotkey?: HotkeySettings;
  hoverLookup?: HoverLookupSettings;
}): Promise<AppSettings> {
  return invoke("update_settings", change);
}

/**
 * The installed OCR languages among the user's, by their display names
 * ("English", "Russian"), in the user's order. Empty off Windows.
 */
export function ocrLanguages(): Promise<string[]> {
  return invoke("ocr_languages");
}

/** Calls `handler` when the settings were changed (from the tray or Settings). */
export function onSettingsChanged(handler: () => void): Promise<UnlistenFn> {
  return listen("settings-changed", () => handler());
}

/** Quits the app (File > Exit), closing the lookup window. */
export function exit(): Promise<void> {
  return invoke("exit");
}

/** Calls `handler` when the tray's "Settings…" asks the main window to open Settings. */
export function onOpenSettings(handler: () => void): Promise<UnlistenFn> {
  return listen("open-settings", () => handler());
}
