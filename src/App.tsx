// The single main window: the menu bar and toolbar across the top, then the
// search box and results on the left, the article area (or the recent
// lookups) in the middle, and the open article's dictionaries on the right. Settings floats over it as a modeless dialog; About
// opens as a modal one.

import { KeyboardEvent, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import * as api from "./api";
import { AboutDialog } from "./AboutDialog";
import { ArticleView } from "./ArticleView";
import { useHistoryKeys } from "./HistoryNav";
import { Menu, MenuBar, SEPARATOR } from "./MenuBar";
import { RecentView } from "./RecentView";
import { ResultsList } from "./ResultsList";
import { SettingsDialog, SettingsPageId, SettingsRequest } from "./SettingsDialog";
import { strings } from "./strings";
import { Toolbar } from "./Toolbar";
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

const IS_MAC = /Mac/i.test(navigator.platform);
const SETTINGS_SHORTCUT = IS_MAC ? "⌘," : "Ctrl+,";

export default function App() {
  const [query, setQuery] = useState("");
  // Bumped after each library change, so results, the open article and the
  // dictionary list are fetched again.
  const [libraryVersion, setLibraryVersion] = useState(0);
  const libraryChanged = useCallback(() => setLibraryVersion((v) => v + 1), []);
  // The run the indexer is on, for the status line. A dictionary it is done
  // with may have become searchable.
  const [indexing, setIndexing] = useState<api.IndexingEvent | null>(null);
  useEffect(() => {
    const unlisten = api.onIndexing((event) => {
      if (!event.finished) {
        setIndexing(event);
        return;
      }
      setIndexing((prev) => (prev?.dictionaryId === event.dictionaryId ? null : prev));
      libraryChanged();
    });
    return () => void unlisten.then((stop) => stop());
  }, [libraryChanged]);
  // The dictionaries, for their names in the status line and to tell an
  // empty library (null until known).
  const [dictionaries, setDictionaries] = useState<api.DictionaryInfo[] | null>(null);
  useEffect(() => {
    let current = true;
    api
      .dictionaries()
      .then((list) => current && setDictionaries(list))
      .catch(() => {}); // the search reports a broken library
    return () => {
      current = false;
    };
  }, [libraryVersion]);
  // The dictionaries with an icon, for the article's dictionary list.
  const icons = useMemo(() => new Set(dictionaries?.filter((d) => d.hasIcon).map((d) => d.id)), [dictionaries]);
  // The right sidebar, where the open article lists its dictionaries.
  const [articleSidebar, setArticleSidebar] = useState<HTMLElement | null>(null);
  const dictionaryList = useMemo(
    () => (articleSidebar === null ? undefined : { target: articleSidebar, icons }),
    [articleSidebar, icons],
  );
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

  // The recent lookups replace the article while open.
  const [recentOpen, setRecentOpen] = useState(false);

  // The modal dialog open over the window (About). Closing it gives focus
  // back to the search box, once the window behind is no longer inert.
  const [dialog, setDialog] = useState<"about" | null>(null);
  const closeDialog = useCallback(() => setDialog(null), []);
  // The modeless Settings dialog: open or not, and the latest request to
  // show it (a new one focuses it while open). It opens on the page last
  // chosen in this session.
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsRequest, setSettingsRequest] = useState<SettingsRequest>({});
  const [settingsPage, setSettingsPage] = useState<SettingsPageId>("dictionaries");
  const openSettings = useCallback((page?: SettingsPageId) => {
    if (page !== undefined) setSettingsPage(page);
    setSettingsRequest({ page });
    setSettingsOpen(true);
  }, []);
  const closeSettings = useCallback(() => setSettingsOpen(false), []);
  const hadDialog = useRef(false);
  useEffect(() => {
    const any = dialog !== null || settingsOpen;
    if (!any && hadDialog.current) searchRef.current?.focus();
    hadDialog.current = any;
  }, [dialog, settingsOpen]);
  // The Settings shortcuts, anywhere in the window (the search box and
  // Settings itself too), unless a modal dialog is open.
  const modalOpen = dialog !== null;
  useEffect(() => {
    if (modalOpen) return;
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      const modified = (IS_MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey) && !e.altKey;
      let page: SettingsPageId | undefined;
      if (modified && !e.shiftKey && e.key === ",") page = undefined;
      else if (modified && e.shiftKey && e.key.toLowerCase() === "d") page = "dictionaries";
      else return;
      e.preventDefault();
      openSettings(page);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [modalOpen, openSettings]);

  // Opens row `index`. Each opened row is a new history entry, except that
  // stepping through the rows with the arrow keys (`replace`) updates the
  // entry of the row stepped from rather than adding one per row.
  const select = (index: number, replace = false) => {
    setSelectedIndex(index);
    // A row still waiting to open was never added: the row replacing it
    // takes its place as a new entry.
    const stepping = selectedIndex !== null && (opening === null || opening.replace);
    setOpening({ index, replace: replace && stepping, settle: replace });
    setRecentOpen(false);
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
    setRecentOpen(false);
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

  useHistoryKeys(goBack, goForward);

  // The article shown, in a window of its own.
  const [popOutError, setPopOutError] = useState<string | null>(null);
  const popOut = () => {
    if (history.current === null) return;
    setPopOutError(null);
    api.popOut(history.current).catch((e) => setPopOutError(strings.popOutFailed(String(e))));
  };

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

  const menus: Menu[] = [
    {
      label: strings.menuFile,
      items: [
        { label: strings.menuSettings, shortcut: SETTINGS_SHORTCUT, onSelect: () => openSettings() },
        SEPARATOR,
        // Closing the main window closes the pop-outs too (lib.rs).
        { label: strings.menuExit, onSelect: () => void getCurrentWindow().close() },
      ],
    },
    { label: strings.menuHelp, items: [{ label: strings.menuAbout, onSelect: () => setDialog("about") }] },
  ];

  const articleOpen = history.current !== null;
  const emptyLibrary = dictionaries !== null && dictionaries.length === 0;

  // Indexing progress shows in the status line.
  const indexingTitle =
    indexing === null ? undefined : dictionaries?.find((d) => d.id === indexing.dictionaryId)?.title;
  const status =
    indexing !== null && indexingTitle !== undefined
      ? strings.indexingStatus(indexingTitle, indexing.done, indexing.total)
      : results.totalCount
        ? strings.matchCount(results.totalCount)
        : " ";

  const current = history.current;
  let content;
  if (current === null && emptyLibrary) {
    content = (
      <div className="empty-library">
        <h1 className="empty-library-title">{strings.emptyLibrary}</h1>
        <p className="placeholder">{strings.emptyLibraryHint}</p>
        <button className="button" onClick={() => openSettings("files")}>
          {strings.addDictionaries}
        </button>
      </div>
    );
  } else if (current === null) {
    content = <RecentView version={recentVersion} emptyText={strings.noSelection} onOpen={openEntry} />;
  } else if (recentOpen) {
    content = <RecentView version={recentVersion} emptyText={strings.noRecentLookups} onOpen={openEntry} />;
  } else {
    content = (
      <ArticleView
        headword={current}
        libraryVersion={libraryVersion}
        onOpenEntry={openEntry}
        dictionaryList={dictionaryList}
      />
    );
  }

  return (
    <div className="app">
      <MenuBar menus={menus} label={strings.menuBarLabel} inactive={modalOpen} />
      <Toolbar
        canGoBack={history.canGoBack}
        canGoForward={history.canGoForward}
        onBack={goBack}
        onForward={goForward}
        // With no article open, the recent lookups show in its place.
        recentShown={recentOpen || !articleOpen}
        onRecent={() => articleOpen && setRecentOpen((shown) => !shown)}
        canPopOut={articleOpen}
        onPopOut={popOut}
        onSettings={() => openSettings()}
        settingsShortcut={SETTINGS_SHORTCUT}
      />
      <div className="app-body">
        <aside className="sidebar">
          <div className="search-bar">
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
          <div className="status">{status}</div>
        </aside>
        <main className="article-pane">
          {popOutError !== null && (
            <div className="notice" role="alert">
              <span>{popOutError}</span>
              <button className="notice-dismiss" onClick={() => setPopOutError(null)} aria-label={strings.dismiss}>
                ×
              </button>
            </div>
          )}
          {content}
        </main>
        {/* Filled by the open article (ArticleView); empty otherwise. */}
        <aside className="article-sidebar" ref={setArticleSidebar} />
      </div>
      {settingsOpen && (
        <SettingsDialog
          libraryVersion={libraryVersion}
          onChanged={libraryChanged}
          onClose={closeSettings}
          page={settingsPage}
          onPageChange={setSettingsPage}
          request={settingsRequest}
        />
      )}
      {dialog === "about" && <AboutDialog onClose={closeDialog} />}
    </div>
  );
}
