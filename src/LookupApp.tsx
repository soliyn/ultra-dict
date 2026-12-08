// The lookup window (src-tauri/src/lookup.rs): one reusable window that
// shows the word the clipboard hotkey sends, or the main window's word on
// Pop out, kept open while the main window looks up other words. Words
// arrive as events (the one sent while the page loaded from `lookupReady`),
// each adding an entry to its own session history. Links followed here stay
// in it and aren't recorded as recent lookups.
//
// Each word renders first and only then asks Rust to show the window
// (`lookupPresent`). Esc, × and "Open in main window" hide it, and it blanks
// itself first, then asks Rust to hide it (`lookupHide`), so the next word
// doesn't open on the last one's article. Both name the word by its
// sequence number, so Rust ignores them once a newer word has come. When nothing
// matches it offers the "did you mean" suggestions, a chosen one being
// recorded as a lookup. Its capability (src-tauri/capabilities/lookup.json)
// allows only what this view needs.

import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import * as api from "./api";
import { ArticleView } from "./ArticleView";
import { BackForward, useHistoryKeys } from "./HistoryNav";
import { NoticeBox } from "./LibraryPages";
import { Suggestions } from "./ResultsList";
import { strings } from "./strings";
import { useHistory } from "./useHistory";
import "./App.css";

export default function LookupApp() {
  const history = useHistory();
  const { open, back, forward } = history;
  const current = history.current;

  // Changes made in the main window don't reach this one, except that a
  // dictionary finishing indexing may change the article.
  const [libraryVersion, setLibraryVersion] = useState(0);
  useEffect(() => {
    const unlisten = api.onIndexing((event) => event.finished && setLibraryVersion((v) => v + 1));
    return () => void unlisten.then((stop) => stop());
  }, []);

  // The window is named after the word it shows.
  useEffect(() => {
    if (current === null) return;
    getCurrentWindow()
      .setTitle(current)
      .catch(() => {});
  }, [current]);

  useHistoryKeys(back, forward);

  // "Open in main window" that failed, until dismissed or tried again.
  const [openError, setOpenError] = useState<string | null>(null);

  // The latest word Rust sent, which `lookupPresent` and `lookupHide` name.
  const seq = useRef(0);

  // Hiding: blank the page, let that paint, then have Rust hide the window,
  // so it shows again blank rather than on this article. A word arriving in
  // the meantime cancels the hide (and Rust would ignore it anyway).
  const [blank, setBlank] = useState(false);
  const hides = useRef(0);
  const hideWindow = useCallback((hideSeq: number) => {
    if (hideSeq !== seq.current) return; // a newer word is showing
    const hide = ++hides.current;
    setBlank(true);
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        if (hide === hides.current) api.lookupHide(hideSeq).catch(() => {});
      }),
    );
  }, []);
  const [toPresent, setToPresent] = useState<{ seq: number } | null>(null);
  const show = useCallback(
    (next: api.LookupWord) => {
      hides.current++;
      seq.current = next.seq;
      setBlank(false);
      open(next.word);
      setToPresent({ seq: next.seq });
    },
    [open],
  );

  // Shown once rendered: after the article for this word has been laid out.
  useEffect(() => {
    if (toPresent === null) return;
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => void api.lookupPresent(toPresent.seq).catch(() => {}));
    });
    return () => cancelAnimationFrame(frame);
  }, [toPresent]);

  // The next words, and Esc or × to hide the window. The word sent while
  // the page was loading waits in Rust until it listens.
  useEffect(() => {
    let active = true;
    const unlisten = api.onLookup(show);
    void unlisten
      .then(() => (active ? api.lookupReady() : null))
      .then((waiting) => waiting && show(waiting))
      .catch(() => {});
    const unlistenHide = api.onLookupHide(hideWindow);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      hideWindow(seq.current);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      active = false;
      window.removeEventListener("keydown", onKeyDown);
      void unlisten.then((stop) => stop());
      void unlistenHide.then((stop) => stop());
    };
  }, [show, hideWindow]);

  const chooseSuggestion = useCallback(
    (suggestion: string) => {
      open(suggestion);
      api.chooseSuggestion(suggestion).catch(() => {});
    },
    [open],
  );
  const noArticle = useCallback(
    (headword: string) => (
      <NoArticle headword={headword} libraryVersion={libraryVersion} onChoose={chooseSuggestion} />
    ),
    [libraryVersion, chooseSuggestion],
  );

  return (
    <div className="app">
      <main className="article-pane">
        <nav className="article-nav">
          <BackForward
            canGoBack={history.canGoBack}
            canGoForward={history.canGoForward}
            onBack={back}
            onForward={forward}
          />
          <span className="article-nav-spacer" />
          <button
            className="button"
            title={strings.openInMainHint}
            disabled={current === null}
            onClick={() => {
              if (current === null) return;
              setOpenError(null);
              // The word shown now: a newer one arriving meanwhile stays.
              const shownSeq = seq.current;
              api
                .openInMainWindow(current)
                .then(() => hideWindow(shownSeq))
                .catch((e) => setOpenError(strings.openInMainFailed(String(e))));
            }}
          >
            {strings.openInMain}
          </button>
        </nav>
        <NoticeBox
          notice={openError === null ? null : { message: openError, error: true }}
          onDismiss={() => setOpenError(null)}
        />
        {!blank && current !== null && (
          <ArticleView headword={current} libraryVersion={libraryVersion} onOpenEntry={open} noArticle={noArticle} />
        )}
      </main>
    </div>
  );
}

/** The lookup window's "No article for …", with "did you mean" suggestions. */
function NoArticle({
  headword,
  libraryVersion,
  onChoose,
}: {
  headword: string;
  libraryVersion: number;
  onChoose: (word: string) => void;
}) {
  const [suggestions, setSuggestions] = useState<{ headword: string; words: string[] } | null>(null);
  useEffect(() => {
    let current = true;
    api
      .search(headword, 0, 1)
      .then((page) => current && setSuggestions({ headword, words: page.suggestions }))
      .catch(() => current && setSuggestions({ headword, words: [] }));
    return () => {
      current = false;
    };
  }, [headword, libraryVersion]);
  const words = suggestions?.headword === headword ? suggestions.words : [];

  return (
    <div>
      <p className="placeholder">{strings.noArticleFor(headword)}</p>
      <Suggestions words={words} onChoose={onChoose} />
    </div>
  );
}
