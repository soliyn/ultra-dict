// The single main window: search box and results on one side, the article
// area (or the dictionary list) on the other.

import { KeyboardEvent, useCallback, useEffect, useRef, useState } from "react";
import * as api from "./api";
import { ArticleView } from "./ArticleView";
import { LibraryView } from "./LibraryView";
import { RecentView } from "./RecentView";
import { ResultsList } from "./ResultsList";
import { strings } from "./strings";
import { useHistory } from "./useHistory";
import { useSearch } from "./useSearch";
import "./App.css";

const RESULTS_ID = "results";

/** A results row to open once its headword has loaded. */
interface Opening {
  index: number;
  /** Replace the current history entry rather than add one. */
  replace: boolean;
  /** Reached with the arrow keys: record the lookup only if the user stays. */
  settle: boolean;
}

// An arrow-key step is recorded as a lookup once its row has stayed open
// this long, so stepping through the results doesn't fill the history.
const SETTLE_MS = 1500;

// History shortcuts as each platform has them: Cmd+[ and Cmd+] on macOS
// (where Option+arrows move by word in text), Alt+arrows elsewhere. The
// keyboard's own Back and Forward keys work on all.
const IS_MAC = /Mac/i.test(navigator.platform);
const SHORTCUTS = IS_MAC ? { back: "⌘[", forward: "⌘]" } : { back: "Alt+←", forward: "Alt+→" };

/** The history step a key press asks for, if any. */
function historyKey(e: globalThis.KeyboardEvent): "back" | "forward" | null {
  if (e.key === "BrowserBack") return "back";
  if (e.key === "BrowserForward") return "forward";
  const modified = IS_MAC
    ? e.metaKey && !e.altKey && !e.ctrlKey && !e.shiftKey
    : e.altKey && !e.metaKey && !e.ctrlKey && !e.shiftKey;
  if (!modified) return null;
  if (e.key === (IS_MAC ? "[" : "ArrowLeft")) return "back";
  if (e.key === (IS_MAC ? "]" : "ArrowRight")) return "forward";
  return null;
}

export default function App() {
  const [query, setQuery] = useState("");
  // Bumped after each library change, so results, the open article and the
  // dictionary list are fetched again.
  const [libraryVersion, setLibraryVersion] = useState(0);
  const libraryChanged = useCallback(() => setLibraryVersion((v) => v + 1), []);
  // A dictionary the indexer is done with may have become searchable.
  useEffect(() => {
    const unlisten = api.onIndexing((event) => event.finished && libraryChanged());
    return () => void unlisten.then((stop) => stop());
  }, [libraryChanged]);
  const results = useSearch(query, libraryVersion);
  const resultKey = `${libraryVersion}:${query}`;
  const searchRef = useRef<HTMLInputElement>(null);

  // The headword shown is the current entry of the session history. It
  // outlives the results: typing a new query keeps it shown.
  const history = useHistory();

  // Lookups are recorded in the persistent history too (back/forward steps
  // aren't lookups). `recentVersion` is bumped after each, so the recent
  // list refetches.
  const [recentVersion, setRecentVersion] = useState(0);
  const settleTimer = useRef<number | undefined>(undefined);
  const record = useCallback((word: string, settle = false) => {
    window.clearTimeout(settleTimer.current);
    // A lookup that can't be recorded still shows its article.
    const save = () =>
      api
        .recordLookup(word)
        .then(() => setRecentVersion((v) => v + 1))
        .catch(() => {});
    if (settle) settleTimer.current = window.setTimeout(save, SETTLE_MS);
    else void save();
  }, []);
  useEffect(() => () => window.clearTimeout(settleTimer.current), []);

  // The highlighted row of the current results, while it holds the headword
  // shown, and a row waiting for its headword to load before it opens.
  const [selectedIndex, setSelectedIndex] = useState<number | null>(null);
  const [opening, setOpening] = useState<Opening | null>(null);
  const [selectionKey, setSelectionKey] = useState(resultKey);
  if (selectionKey !== resultKey) {
    setSelectionKey(resultKey);
    setSelectedIndex(null);
    setOpening(null);
  }

  // The dictionary list or the recent lookups replace the article while
  // open. The dictionary list opens by itself on an empty library, where
  // adding a dictionary is the only thing to do.
  const [panel, setPanel] = useState<"library" | "recent" | null>(null);
  const showLibrary = panel === "library";
  useEffect(() => {
    api
      .dictionaries()
      .then((list) => list.length === 0 && setPanel("library"))
      .catch(() => {}); // the search reports a broken library
  }, []);
  const closePanel = () => {
    setPanel(null);
    searchRef.current?.focus();
  };

  // Opens row `index`. Each opened row is a new history entry, except that
  // stepping through the rows with the arrow keys (`replace`) updates the
  // entry of the row stepped from rather than adding one per row.
  const select = (index: number, replace = false) => {
    setSelectedIndex(index);
    // A row still waiting to open was never added: the row replacing it
    // takes its place as a new entry.
    const stepping = selectedIndex !== null && (opening === null || opening.replace);
    setOpening({ index, replace: replace && stepping, settle: replace });
    setPanel(null);
  };

  // The row's headword may still be loading (arrow keys across a page edge).
  const { item } = results;
  const { open } = history;
  useEffect(() => {
    if (opening === null) return;
    const headword = item(opening.index);
    if (headword === undefined) return;
    setOpening(null);
    open(headword, opening.replace);
    record(headword, opening.settle);
  }, [item, opening, open, record]);

  // Showing a word that isn't the highlighted row's: an entry link, or a
  // step through the history.
  const leaveResults = () => {
    setSelectedIndex(null);
    setOpening(null);
    setPanel(null);
  };
  const openEntry = (word: string) => {
    leaveResults();
    open(word);
    record(word);
  };
  // A "did you mean" suggestion: search for it, and show it.
  const openSuggestion = (word: string) => {
    setQuery(word);
    openEntry(word);
  };
  const goBack = () => {
    if (!history.canGoBack) return;
    leaveResults();
    history.back();
  };
  const goForward = () => {
    if (!history.canGoForward) return;
    leaveResults();
    history.forward();
  };

  // Keyboard shortcuts and the mouse's back/forward buttons, anywhere in the
  // window. Handled here, the webview's own history must not see them.
  const latestGo = useRef({ goBack, goForward });
  useEffect(() => {
    latestGo.current = { goBack, goForward };
  });
  useEffect(() => {
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      const step = historyKey(e);
      if (step === null) return;
      e.preventDefault();
      latestGo.current[step === "back" ? "goBack" : "goForward"]();
    };
    const onMouse = (e: MouseEvent) => {
      if (e.button !== 3 && e.button !== 4) return;
      e.preventDefault();
      if (e.type === "mouseup") latestGo.current[e.button === 3 ? "goBack" : "goForward"]();
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("mousedown", onMouse);
    window.addEventListener("mouseup", onMouse);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("mousedown", onMouse);
      window.removeEventListener("mouseup", onMouse);
    };
  }, []);

  const onSearchKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") {
      // Open the best match (row 0: exact case first), unless a row is
      // already open. The row may still be loading; the effect above waits.
      e.preventDefault();
      if (results.totalCount !== 0) select(selectedIndex ?? 0);
      return;
    }
    const count = results.totalCount ?? 0;
    if (count === 0 || e.altKey || e.ctrlKey || e.metaKey) return;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      select(selectedIndex === null ? 0 : Math.min(selectedIndex + 1, count - 1), true);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      select(selectedIndex === null ? 0 : Math.max(selectedIndex - 1, 0), true);
    }
  };

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="toolbar">
          <input
            ref={searchRef}
            className="search"
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={onSearchKeyDown}
            placeholder={strings.searchPlaceholder}
            aria-label={strings.searchLabel}
            aria-controls={RESULTS_ID}
            autoFocus
            spellCheck={false}
            autoComplete="off"
          />
          <button
            className={"button" + (showLibrary ? " pressed" : "")}
            onClick={() => (showLibrary ? closePanel() : setPanel("library"))}
            aria-pressed={showLibrary}
          >
            {strings.dictionaries}
          </button>
        </div>
        <ResultsList
          id={RESULTS_ID}
          results={results}
          query={query}
          resultKey={resultKey}
          selectedIndex={selectedIndex}
          onSelect={select}
          onSuggestion={openSuggestion}
        />
        <div className="status">
          {results.totalCount ? strings.matchCount(results.totalCount) : " "}
        </div>
      </aside>
      <main className="article-pane">
        {showLibrary ? (
          <LibraryView libraryVersion={libraryVersion} onChanged={libraryChanged} onClose={closePanel} />
        ) : history.current === null ? (
          <RecentView version={recentVersion} emptyText={strings.noSelection} onOpen={openEntry} />
        ) : (
          <>
            <nav className="article-nav">
              <button
                className="button icon"
                onClick={goBack}
                disabled={!history.canGoBack}
                aria-label={strings.back}
                title={strings.backHint(SHORTCUTS.back)}
              >
                ←
              </button>
              <button
                className="button icon"
                onClick={goForward}
                disabled={!history.canGoForward}
                aria-label={strings.forward}
                title={strings.forwardHint(SHORTCUTS.forward)}
              >
                →
              </button>
              <span className="article-nav-spacer" />
              <button
                className={"button" + (panel === "recent" ? " pressed" : "")}
                onClick={() => (panel === "recent" ? closePanel() : setPanel("recent"))}
                aria-pressed={panel === "recent"}
                title={strings.recentHint}
              >
                {strings.recent}
              </button>
            </nav>
            {panel === "recent" ? (
              <RecentView version={recentVersion} emptyText={strings.noRecentLookups} onOpen={openEntry} />
            ) : (
              <ArticleView headword={history.current} libraryVersion={libraryVersion} onOpenEntry={openEntry} />
            )}
          </>
        )}
      </main>
    </div>
  );
}
