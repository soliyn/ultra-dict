// A pop-out window (docs/spec-v1.md, "Layout and navigation"): one article,
// kept open while the main window looks up other words. Opened by the
// `pop_out` command with the word in the page's query string (main.tsx).
//
// Its capability (src-tauri/capabilities/popout.json) allows reading
// articles, the scripts toggle, the indexing event and its own title; so
// links followed here move through this window's own session history, and
// aren't recorded as recent lookups.
//
// The clipboard lookup window (`lookup`, src-tauri/src/lookup.rs) is the
// same view: each word the hotkey sends adds a history entry, Esc hides the
// window, "Open in main window" shows the word there, and when nothing
// matches it offers the "did you mean" suggestions, a chosen one being
// recorded as a lookup (capabilities/lookup.json adds search,
// record_lookup, hide, lookup_ready and open_in_main_window).

import { useCallback, useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import * as api from "./api";
import { ArticleView } from "./ArticleView";
import { BackForward, useHistoryKeys } from "./HistoryNav";
import { strings } from "./strings";
import { useHistory } from "./useHistory";
import "./App.css";

interface Props {
  /** The word the window was opened on. */
  word: string;
  /** Whether this is the clipboard lookup window. */
  lookup?: boolean;
}

export default function PopoutApp({ word, lookup = false }: Props) {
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

  // The lookup window: the hotkey's next words, and Esc to hide it. Words
  // sent while the page was loading wait in Rust until it listens.
  useEffect(() => {
    if (!lookup) return;
    let active = true;
    const unlisten = api.onLookup((next) => open(next));
    void unlisten
      .then(() => (active ? api.lookupReady() : []))
      .then((waiting) => waiting.forEach((next) => open(next)))
      .catch(() => {});
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      getCurrentWindow()
        .hide()
        .catch(() => {});
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      active = false;
      window.removeEventListener("keydown", onKeyDown);
      void unlisten.then((stop) => stop());
    };
  }, [lookup, open]);

  const chooseSuggestion = useCallback(
    (suggestion: string) => {
      open(suggestion);
      api.recordLookup(suggestion).catch(() => {});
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
          {lookup && (
            <>
              <span className="article-nav-spacer" />
              <button
                className="button"
                title={strings.openInMainHint}
                onClick={() => {
                  setOpenError(null);
                  api.openInMainWindow(current).catch((e) => setOpenError(strings.openInMainFailed(String(e))));
                }}
              >
                {strings.openInMain}
              </button>
            </>
          )}
        </nav>
        {openError !== null && (
          <div className="notice" role="alert">
            <span>{openError}</span>
            <button className="notice-dismiss" onClick={() => setOpenError(null)} aria-label={strings.dismiss}>
              ×
            </button>
          </div>
        )}
        <ArticleView
          headword={current}
          libraryVersion={libraryVersion}
          onOpenEntry={open}
          noArticle={lookup ? noArticle : undefined}
        />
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
    <div className="suggestions">
      <p className="placeholder">{strings.noArticleFor(headword)}</p>
      {words.length > 0 && (
        <>
          <p className="placeholder">{strings.didYouMean}</p>
          <ul className="word-links">
            {words.map((word) => (
              <li key={word}>
                <button className="word-link" onClick={() => onChoose(word)}>
                  {word}
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}
