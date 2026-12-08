// The hover popup (src-tauri/src/hover/popup.rs, docs/spec-v2.md, "Hover
// lookup", "Popup"): the word the hover lookup found, one dictionary's
// section, under a compact header (back, forward, the headword, the
// dictionary's icon and name, "Open in main window", ×). It never has
// focus, so the app being read keeps the keyboard; clicks, links, sounds,
// selection and the wheel work without it.
//
// Words arrive as events, through `usePageHandshake` (src/pageHandshake.ts):
// each one renders before the popup shows, so it never opens on the last
// word's article, and hiding blanks the page before the popup hides. A word
// read inside the popup, or an entry link, replaces the article with a back
// step. The history (src/useHistory.ts) is session-only and unrecorded; each
// step holds its article, since what the hover lookup finds isn't a pure
// function of the word, and refetches it when the library version
// (src/useLibraryVersion.ts) has moved on since, so a reindexed
// dictionary's article doesn't stay stale. Its capability
// (src-tauri/capabilities/popup.json) allows only what this page calls.

import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import * as api from "./api";
import { EntryFrame, SoundNotice, useFrameLinks } from "./ArticleView";
import { DictionaryIcon } from "./DictionaryIcon";
import { afterPaint, type HandshakePort, usePageHandshake } from "./pageHandshake";
import { strings } from "./strings";
import { useHistory } from "./useHistory";
import { useLibraryVersion } from "./useLibraryVersion";
import "./App.css";

/** One step of the popup's history: a word and what the hover lookup found. */
interface Entry {
  /** Unique in the session, so each step gets a frame of its own. */
  id: number;
  headword: string;
  /** What the hover lookup found (null: nothing), or undefined until fetched. */
  article: api.PopupArticle | null | undefined;
  /** The library version `article` was fetched at. */
  version: number;
}

const handshakePort: HandshakePort<api.PopupWord> = {
  onWord: api.onPopupWord,
  onHide: api.onPopupHide,
  ready: api.popupReady,
  present: api.popupPresent,
  hide: api.popupHide,
  afterPaint,
};

export default function PopupApp() {
  const history = useHistory<Entry>();
  const { open, restart, back, forward, update } = history;
  const current = history.current;
  const [failure, setFailure] = useState<string | null>(null);
  const nextId = useRef(0);
  const { libraryVersion } = useLibraryVersion();
  const latestVersion = useRef(libraryVersion);
  latestVersion.current = libraryVersion;

  // Each word Rust sends starts the history afresh or adds a back step.
  const { blank, shown, hide } = usePageHandshake(handshakePort, (word) => {
    const entry: Entry = {
      id: nextId.current++,
      headword: word.article.headword,
      article: word.article,
      version: latestVersion.current,
    };
    if (word.fresh) restart(entry);
    else open(entry);
    setFailure(null);
  });

  // An entry link adds a step, whose article is fetched below.
  const openEntry = useCallback(
    (word: string) => {
      open({ id: nextId.current++, headword: word, article: undefined, version: latestVersion.current });
      setFailure(null);
    },
    [open],
  );
  const { onLink, soundError, setSoundError } = useFrameLinks(openEntry);

  // Fetches the step shown if it has no article yet, or one from an older
  // library. As in the other windows, an answer that comes once another
  // step shows, or the library has moved on again, is dropped.
  useEffect(() => {
    if (blank || current === null) return;
    if (current.article !== undefined && current.version === libraryVersion) return;
    let live = true;
    const { id } = current;
    api
      .hoverArticle(current.headword)
      .then((article) => live && update((e) => (e.id === id ? { ...e, article, version: libraryVersion } : e)))
      .catch((e) => live && setFailure(String(e)));
    return () => {
      live = false;
    };
  }, [blank, current, libraryVersion, update]);

  if (blank || current === null) return <div className="popup" />;
  const article = current.article;
  const section = article?.section;
  const headword =
    section?.redirect != null ? strings.redirect(current.headword, section.redirect) : current.headword;

  return (
    <div className="popup">
      <header className="popup-header">
        <button
          className="popup-button"
          onClick={back}
          disabled={!history.canGoBack}
          aria-label={strings.back}
          title={strings.back}
        >
          ←
        </button>
        <button
          className="popup-button"
          onClick={forward}
          disabled={!history.canGoForward}
          aria-label={strings.forward}
          title={strings.forward}
        >
          →
        </button>
        <h1 className="popup-headword" title={headword}>
          {headword}
        </h1>
        {section !== undefined && (
          <span className="popup-dictionary" title={section.dictionaryTitle}>
            <DictionaryIcon id={section.dictionaryId} hasIcon={article?.hasIcon ?? false} />
            <span className="popup-dictionary-name">{section.dictionaryTitle}</span>
          </span>
        )}
        <span className="popup-spacer" />
        <button
          className="popup-button"
          title={strings.openInMainHint}
          onClick={() => {
            setFailure(null);
            // The word shown now: a newer one arriving meanwhile stays.
            const shownSeq = shown();
            api
              .openInMainWindow(current.headword)
              .then(() => hide(shownSeq))
              .catch((e) => setFailure(strings.openInMainFailed(String(e))));
          }}
        >
          {strings.openInMain}
        </button>
        <button
          className="popup-button popup-close"
          onClick={() => hide(shown())}
          aria-label={strings.close}
          title={strings.close}
        >
          ×
        </button>
      </header>
      <div className="popup-body">
        {failure !== null && <p className="article-error">{failure}</p>}
        {article === undefined ? null : section === undefined ? (
          <p className="placeholder">{strings.noArticleFor(current.headword)}</p>
        ) : section.error !== null ? (
          <p className="article-error">{strings.sectionFailed(section.error)}</p>
        ) : (
          <EntryFrame
            // A new frame for each step and each refetch, so it never shows
            // the last one's article.
            key={`${current.id}:${current.version}`}
            title={section.dictionaryTitle}
            dictionaryId={section.dictionaryId}
            entries={section.entries}
            allowScripts={section.allowScripts}
            onLink={onLink}
          />
        )}
        <SoundNotice error={soundError} onDismiss={() => setSoundError(null)} />
      </div>
      <div
        className="dialog-grip"
        aria-hidden="true"
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          e.preventDefault();
          getCurrentWindow()
            .startResizeDragging("SouthEast")
            .catch(() => {});
        }}
      />
    </div>
  );
}
