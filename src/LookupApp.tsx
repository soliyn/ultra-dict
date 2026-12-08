// The lookup window (src-tauri/src/lookup.rs): one reusable window that
// shows the word the clipboard hotkey sends, or the main window's word on
// Pop out, kept open while the main window looks up other words. Words
// arrive as events (the one sent while the page loaded from `lookupReady`),
// each adding an entry to its own session history. Links followed here stay
// in it and aren't recorded as recent lookups.
//
// Showing and hiding go through `usePageHandshake` (src/pageHandshake.ts):
// each word renders before the window shows, and Esc, × and "Open in main
// window" blank the page before it hides, so the next word doesn't open on
// the last one's article. When nothing matches it offers the "did you mean"
// suggestions, a chosen one being recorded as a lookup. Its capability
// (src-tauri/capabilities/lookup.json) allows only what this view needs.

import { useCallback, useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import * as api from "./api";
import { ArticleView } from "./ArticleView";
import { BackForward, useHistoryKeys } from "./HistoryNav";
import { NoticeBox } from "./LibraryPages";
import { afterPaint, type HandshakePort, usePageHandshake } from "./pageHandshake";
import { Suggestions } from "./ResultsList";
import { strings } from "./strings";
import { useHistory } from "./useHistory";
import { useLibraryVersion } from "./useLibraryVersion";
import "./App.css";

const handshakePort: HandshakePort<api.LookupWord> = {
  onWord: api.onLookup,
  onHide: api.onLookupHide,
  ready: api.lookupReady,
  present: api.lookupPresent,
  hide: api.lookupHide,
  afterPaint,
};

export default function LookupApp() {
  const history = useHistory<string>();
  const { open, back, forward } = history;
  const current = history.current;

  // Changes made in the main window don't reach this one, except that a
  // dictionary finishing indexing may change the article.
  const { libraryVersion } = useLibraryVersion();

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

  // Each word Rust sends opens as a new history entry.
  const { blank, shown, hide } = usePageHandshake(handshakePort, (next) => open(next.word));

  // Esc hides the window.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      hide(shown());
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [hide, shown]);

  // `query` is the word that found nothing: Rust records `suggestion` only
  // if it is one of that word's suggestions.
  const chooseSuggestion = useCallback(
    (query: string, suggestion: string) => {
      open(suggestion);
      api.chooseSuggestion(query, suggestion).catch(() => {});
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
              const shownSeq = shown();
              api
                .openInMainWindow(current)
                .then(() => hide(shownSeq))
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
  onChoose: (query: string, word: string) => void;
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
      <Suggestions words={words} onChoose={(word) => onChoose(headword, word)} />
    </div>
  );
}
