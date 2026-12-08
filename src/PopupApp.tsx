// The hover popup (src-tauri/src/hover/popup.rs, docs/spec-v2.md, "Hover
// lookup", "Popup"): the word the hover lookup found, one dictionary's
// section, under a compact header (back, the headword, the dictionary's
// icon and name, "Open in main window", ×). It never has focus, so the app
// being read keeps the keyboard; clicks, links, sounds, selection and the
// wheel work without it.
//
// Words arrive as events. Each one renders first and only then asks Rust
// to show the popup (`popupPresent`), so it never opens on the last word's
// article; hiding blanks the page first, then asks Rust to hide it
// (`popupHide`). A word read inside the popup, or an entry link, replaces
// the article with a back step; history is session-only and unrecorded.
// Its capability (src-tauri/capabilities/popup.json) allows only what this
// page calls.

import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import * as api from "./api";
import { EntryFrame, SoundNotice, useFrameLinks } from "./ArticleView";
import { DictionaryIcon } from "./DictionaryIcon";
import { strings } from "./strings";
import "./App.css";

/** One step of the popup's history: a word and what the hover lookup found. */
interface Entry {
  /** Unique in the session, so each step gets a frame of its own. */
  id: number;
  headword: string;
  /** null when an entry link found nothing. */
  article: api.PopupArticle | null;
}

export default function PopupApp() {
  const [entries, setEntries] = useState<Entry[]>([]);
  const [blank, setBlank] = useState(true);
  const [failure, setFailure] = useState<string | null>(null);
  // The latest word Rust sent, which `popupPresent` and `popupHide` name.
  const seq = useRef(0);
  // Bumped by each word and each hide, so a hide in progress is dropped.
  const hides = useRef(0);
  // Bumped by each word and each entry link, so a late answer is dropped.
  const lookups = useRef(0);
  const [toPresent, setToPresent] = useState<{ seq: number } | null>(null);
  const nextId = useRef(0);

  const hide = useCallback((hideSeq: number) => {
    const id = ++hides.current;
    setBlank(true);
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        if (id === hides.current) api.popupHide(hideSeq).catch(() => {});
      }),
    );
  }, []);

  const show = useCallback((word: api.PopupWord) => {
    hides.current++;
    lookups.current++;
    seq.current = word.seq;
    const entry = { id: nextId.current++, headword: word.article.headword, article: word.article };
    setEntries((list) => (word.fresh ? [entry] : [...list, entry]));
    setFailure(null);
    setBlank(false);
    setToPresent({ seq: word.seq });
  }, []);

  // Shown once rendered: after the frame for this word has been laid out.
  useEffect(() => {
    if (toPresent === null) return;
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => void api.popupPresent(toPresent.seq).catch(() => {}));
    });
    return () => cancelAnimationFrame(frame);
  }, [toPresent]);

  // The next words, and dismissals. A word sent while the page was loading
  // waits in Rust until it listens.
  useEffect(() => {
    let active = true;
    const unlisten = api.onPopupWord(show);
    void unlisten
      .then(() => (active ? api.popupReady() : null))
      .then((waiting) => waiting && show(waiting))
      .catch(() => {});
    const unlistenHide = api.onPopupHide(hide);
    return () => {
      active = false;
      void unlisten.then((stop) => stop());
      void unlistenHide.then((stop) => stop());
    };
  }, [show, hide]);

  const openEntry = useCallback((word: string) => {
    const id = ++lookups.current;
    api
      .hoverArticle(word)
      .then((article) => {
        if (id === lookups.current) setEntries((list) => [...list, { id: nextId.current++, headword: word, article }]);
      })
      .catch((e) => id === lookups.current && setFailure(String(e)));
  }, []);
  const { onLink, soundError, setSoundError } = useFrameLinks(openEntry);

  const current = entries[entries.length - 1];
  if (blank || current === undefined) return <div className="popup" />;
  const article = current.article;
  const section = article?.section;
  const headword =
    section?.redirect != null ? strings.redirect(current.headword, section.redirect) : current.headword;

  return (
    <div className="popup">
      <header className="popup-header">
        <button
          className="popup-button"
          onClick={() => setEntries((list) => list.slice(0, -1))}
          disabled={entries.length < 2}
          aria-label={strings.back}
          title={strings.back}
        >
          ←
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
            api
              .openInMainWindow(current.headword)
              .then(() => hide(seq.current))
              .catch((e) => setFailure(strings.openInMainFailed(String(e))));
          }}
        >
          {strings.openInMain}
        </button>
        <button
          className="popup-button popup-close"
          onClick={() => hide(seq.current)}
          aria-label={strings.close}
          title={strings.close}
        >
          ×
        </button>
      </header>
      <div className="popup-body">
        {failure !== null && <p className="article-error">{failure}</p>}
        {section === undefined ? (
          <p className="placeholder">{strings.noArticleFor(current.headword)}</p>
        ) : section.error !== null ? (
          <p className="article-error">{strings.sectionFailed(section.error)}</p>
        ) : (
          <EntryFrame
            // A new frame for each step, so it never shows the last one's article.
            key={current.id}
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
