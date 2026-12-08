// The lookup window (src-tauri/src/lookup.rs): one reusable window that
// shows the word the clipboard hotkey sends, or the main window's word on
// Pop out, kept open while the main window looks up other words. It loads
// with its first word in the query string (main.tsx); later words arrive
// as events, each adding an entry to its own session history. Links
// followed here stay in it and aren't recorded as recent lookups.
//
// Esc, × and "Open in main window" hide it, and it blanks itself first, so
// the next word doesn't open on the last one's article. When nothing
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

interface Props {
  /** The word the window was opened on. */
  word: string;
}

export default function LookupApp({ word }: Props) {
  const history = useHistory();
  const { open, back, forward } = history;
  useEffect(() => open(word), [open, word]);
  const current = history.current ?? word;

  // Changes made in the main window don't reach this one, except that a
  // dictionary finishing indexing may change the article.
  const [libraryVersion, setLibraryVersion] = useState(0);
  useEffect(() => {
    const unlisten = api.onIndexing((event) => event.finished && setLibraryVersion((v) => v + 1));
    return () => void unlisten.then((stop) => stop());
  }, []);

  // The window is named after the word it shows.
  useEffect(() => {
    getCurrentWindow()
      .setTitle(current)
      .catch(() => {});
  }, [current]);

  useHistoryKeys(back, forward);

  // "Open in main window" that failed, until dismissed or tried again.
  const [openError, setOpenError] = useState<string | null>(null);

  // Hiding: blank the page, let that paint, then hide the window, so it
  // shows again blank rather than on this article. A word arriving in the
  // meantime cancels the hide.
  const [blank, setBlank] = useState(false);
  const hides = useRef(0);
  const hideWindow = useCallback(() => {
    const hide = ++hides.current;
    setBlank(true);
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        if (hide !== hides.current) return;
        getCurrentWindow()
          .hide()
          .catch(() => {});
      }),
    );
  }, []);
  const show = useCallback(
    (next: string) => {
      hides.current++;
      setBlank(false);
      open(next);
    },
    [open],
  );

  // The next words, and Esc or × to hide the window. Words sent while the
  // page was loading wait in Rust until it listens.
  useEffect(() => {
    let active = true;
    const unlisten = api.onLookup(show);
    void unlisten
      .then(() => (active ? api.lookupReady() : []))
      .then((waiting) => waiting.forEach(show))
      .catch(() => {});
    const unlistenHide = api.onLookupHide(hideWindow);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      hideWindow();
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
            onClick={() => {
              setOpenError(null);
              api
                .openInMainWindow(current)
                .then(hideWindow)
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
        {!blank && (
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
