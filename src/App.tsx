// The single main window: the menu bar and toolbar across the top, then the
// search box and results on the left, the tabs in the middle (tabs.ts: each
// article tab shows a word's article or the recent lookups), and the active
// tab's dictionaries on the right. Settings and About open as modal
// dialogs; Settings may instead be docked as the last tab.

import { KeyboardEvent, useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import * as api from "./api";
import { AboutDialog } from "./AboutDialog";
import { ArticleView } from "./ArticleView";
import { ColumnDivider } from "./ColumnDivider";
import { inDialog } from "./Dialog";
import { useHistoryKeys } from "./HistoryNav";
import { Menu, MenuBar, SEPARATOR } from "./MenuBar";
import { RecentView } from "./RecentView";
import { ResultsList } from "./ResultsList";
import { SettingsDialog, SettingsPageId, SettingsRequest, SettingsTabView } from "./SettingsDialog";
import { strings } from "./strings";
import { TabBar, tabElementId } from "./TabBar";
import { ArticleTab, activeTab, initialTabs, TabsAction, tabsReducer } from "./tabs";
import { Toolbar } from "./Toolbar";
import { canGoBack, canGoForward, historyCurrent } from "./useHistory";
import { useColumns } from "./useColumns";
import { useLibraryVersion } from "./useLibraryVersion";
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
const NEW_TAB_SHORTCUT = IS_MAC ? "⌘T" : "Ctrl+T";

const panelId = (tabId: number) => `tab-panel-${tabId}`;

/** How Settings opens: docked as a tab, or as a dialog, maximized or not. */
interface SettingsMode {
  docked: boolean;
  maximized: boolean;
}

const SETTINGS_MODE_KEY = "settings-mode";

function loadSettingsMode(): SettingsMode {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(SETTINGS_MODE_KEY) ?? "null");
    const mode = (typeof value === "object" && value !== null ? value : {}) as Record<string, unknown>;
    return { docked: mode.docked === true, maximized: mode.maximized === true };
  } catch {
    return { docked: false, maximized: false };
  }
}

function saveSettingsMode(mode: SettingsMode) {
  try {
    localStorage.setItem(SETTINGS_MODE_KEY, JSON.stringify(mode));
  } catch {
    // Not kept, then.
  }
}

export default function App() {
  const [query, setQuery] = useState("");
  // The run the indexer is on, for the status line. A dictionary it is done
  // with may have become searchable, so the library version moves on.
  const [indexing, setIndexing] = useState<api.IndexingEvent | null>(null);
  // Bumped after each library change too, so results, the open article and
  // the dictionary list are fetched again.
  const { libraryVersion, libraryChanged } = useLibraryVersion((event) => {
    if (!event.finished) setIndexing(event);
    else setIndexing((prev) => (prev?.dictionaryId === event.dictionaryId ? null : prev));
  });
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
  // The three columns: results, the tabs, the right sidebar.
  const bodyRef = useRef<HTMLDivElement>(null);
  const columns = useColumns(bodyRef);
  const dictionaryList = useMemo(
    () => (articleSidebar === null ? undefined : { target: articleSidebar, icons }),
    [articleSidebar, icons],
  );
  const results = useSearch(query, libraryVersion);
  const resultKey = `${libraryVersion}:${query}`;
  const searchRef = useRef<HTMLInputElement>(null);

  // The tabs. The headword an article tab shows is the current entry of its
  // session history. It outlives the results: typing a new query keeps it
  // shown.
  const [tabs, dispatchTabs] = useReducer(tabsReducer, undefined, initialTabs);
  const active = activeTab(tabs);
  const activeArticle = active.kind === "article" ? active : null;
  const current = activeArticle && historyCurrent(activeArticle.history);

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

  // The modal dialog open over the window (About). Closing it gives focus
  // back to the search box, once the window behind is no longer inert.
  const [dialog, setDialog] = useState<"about" | null>(null);
  const closeDialog = useCallback(() => setDialog(null), []);
  // Settings: whether its dialog is open, and the latest request to show it
  // (a new one shows the page it names). It opens on the page last chosen in
  // this session, and the way it was last left (`settingsMode`): docked as a
  // tab, or as a dialog, maximized or not.
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsRequest, setSettingsRequest] = useState<SettingsRequest>({});
  const [settingsPage, setSettingsPage] = useState<SettingsPageId>("dictionaries");
  const [settingsMode, setSettingsMode] = useState(loadSettingsMode);
  useEffect(() => saveSettingsMode(settingsMode), [settingsMode]);
  const settingsTab = tabs.tabs.find((t) => t.kind === "settings");
  const settingsDocked = settingsTab !== undefined || settingsMode.docked;
  const openSettings = useCallback(
    (page?: SettingsPageId) => {
      if (page !== undefined) setSettingsPage(page);
      setSettingsRequest({ page });
      if (settingsDocked) {
        setSelectedIndex(null);
        setOpening(null);
        dispatchTabs({ type: "showSettings" });
      } else setSettingsOpen(true);
    },
    [settingsDocked],
  );
  const closeSettings = useCallback(() => setSettingsOpen(false), []);
  const dockSettings = () => {
    setSettingsMode((mode) => ({ ...mode, docked: true }));
    setSettingsOpen(false);
    dispatchTabs({ type: "showSettings" });
  };
  const undockSettings = () => {
    setSettingsMode((mode) => ({ ...mode, docked: false }));
    if (settingsTab) dispatchTabs({ type: "close", id: settingsTab.id });
    setSettingsOpen(true);
  };
  const toggleSettingsMaximized = () => setSettingsMode((mode) => ({ ...mode, maximized: !mode.maximized }));
  const hadDialog = useRef(false);
  useEffect(() => {
    const any = dialog !== null || settingsOpen;
    if (!any && hadDialog.current) searchRef.current?.focus();
    hadDialog.current = any;
  }, [dialog, settingsOpen]);
  // The Settings shortcuts, anywhere in the window (the search box and
  // Settings itself too), unless About is open.
  const modalOpen = dialog !== null || settingsOpen;
  const aboutOpen = dialog !== null;
  useEffect(() => {
    if (aboutOpen) return;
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
  }, [aboutOpen, openSettings]);
  // The tray menu's "Settings…" (Rust has already shown the window).
  const openSettingsRef = useRef(openSettings);
  openSettingsRef.current = openSettings;
  useEffect(() => {
    const unlisten = api.onOpenSettings(() => openSettingsRef.current());
    return () => void unlisten.then((f) => f());
  }, []);

  // Opens row `index`. Each opened row is a new history entry, except that
  // stepping through the rows with the arrow keys (`replace`) updates the
  // entry of the row stepped from rather than adding one per row.
  const select = (index: number, replace = false) => {
    setSelectedIndex(index);
    // A row still waiting to open was never added: the row replacing it
    // takes its place as a new entry.
    const stepping = selectedIndex !== null && (opening === null || opening.replace);
    setOpening({ index, replace: replace && stepping, settle: replace });
  };

  // The row's headword may still be loading (arrow keys across a page edge).
  const { item } = results;
  useEffect(() => {
    if (opening === null) return;
    const headword = item(opening.index);
    if (headword === undefined) return;
    setOpening(null);
    dispatchTabs({ type: "open", word: headword, replace: opening.replace });
    record(headword, opening.settle);
  }, [item, opening, record]);

  // Showing a word that isn't the highlighted row's (an entry link, or a
  // step through the history), or another tab.
  const leaveResults = () => {
    setSelectedIndex(null);
    setOpening(null);
  };
  const showEntry = (word: string) => {
    leaveResults();
    dispatchTabs({ type: "open", word, replace: false });
  };
  const openEntry = (word: string) => {
    showEntry(word);
    record(word);
  };
  // "Open in main window" from the lookup window or the hover popup (Rust
  // has already shown this window, and recorded the word if it has an
  // article): the word opens in the active tab as a new history entry, and
  // the recent lookups refetch.
  const showEntryRef = useRef(showEntry);
  showEntryRef.current = showEntry;
  useEffect(() => {
    const unlisten = api.onOpenInMain((word) => {
      showEntryRef.current(word);
      setRecentVersion((v) => v + 1);
    });
    return () => void unlisten.then((f) => f());
  }, []);
  const tabAction = (action: TabsAction) => {
    leaveResults();
    dispatchTabs(action);
  };
  const newTab = () => {
    tabAction({ type: "new" });
    searchRef.current?.focus();
  };
  // Ctrl+T, Ctrl+W and Ctrl+(Shift+)Tab, anywhere but in a dialog.
  const latestTabKeys = useRef({ newTab, tabAction, activeId: tabs.activeId });
  useEffect(() => {
    latestTabKeys.current = { newTab, tabAction, activeId: tabs.activeId };
  });
  useEffect(() => {
    if (modalOpen) return;
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if (inDialog(e.target)) return;
      const keys = latestTabKeys.current;
      // Ctrl+Tab is Ctrl on macOS too, as in browsers.
      if (e.key === "Tab" && e.ctrlKey && !e.altKey && !e.metaKey) {
        e.preventDefault();
        keys.tabAction({ type: "cycle", step: e.shiftKey ? -1 : 1 });
        return;
      }
      const modified = (IS_MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey) && !e.altKey && !e.shiftKey;
      if (!modified) return;
      const key = e.key.toLowerCase();
      if (key === "t") {
        e.preventDefault();
        keys.newTab();
      } else if (key === "w") {
        e.preventDefault();
        keys.tabAction({ type: "close", id: keys.activeId });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [modalOpen]);
  // A "did you mean" suggestion: search for it, and show it.
  const openSuggestion = (word: string) => {
    setQuery(word);
    openEntry(word);
  };
  const goBack = () => {
    if (activeArticle === null || !canGoBack(activeArticle.history)) return;
    leaveResults();
    dispatchTabs({ type: "back" });
  };
  const goForward = () => {
    if (activeArticle === null || !canGoForward(activeArticle.history)) return;
    leaveResults();
    dispatchTabs({ type: "forward" });
  };

  useHistoryKeys(goBack, goForward);

  // The article shown, in a window of its own.
  const [popOutError, setPopOutError] = useState<string | null>(null);
  const popOut = () => {
    if (current === null) return;
    setPopOutError(null);
    api.popOut(current).catch((e) => setPopOutError(strings.popOutFailed(String(e))));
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
        // Quits, closing the lookup window, even with close to tray on.
        { label: strings.menuExit, onSelect: () => void api.exit() },
      ],
    },
    { label: strings.menuHelp, items: [{ label: strings.menuAbout, onSelect: () => setDialog("about") }] },
  ];

  const articleOpen = current !== null;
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

  // What an article tab shows: its word's article, the recent lookups, or,
  // before its first lookup in an empty library, the way to add some.
  const articleContent = (tab: ArticleTab) => {
    const word = historyCurrent(tab.history);
    const isActive = tab.id === tabs.activeId;
    if (word === null && emptyLibrary) {
      return (
        <div className="empty-library">
          <h1 className="empty-library-title">{strings.emptyLibrary}</h1>
          <p className="placeholder">{strings.emptyLibraryHint}</p>
          <button className="button" onClick={() => openSettings("files")}>
            {strings.addDictionaries}
          </button>
        </div>
      );
    }
    if (word === null) {
      return <RecentView version={recentVersion} emptyText={strings.noSelection} onOpen={openEntry} />;
    }
    if (tab.recentOpen) {
      return <RecentView version={recentVersion} emptyText={strings.noRecentLookups} onOpen={openEntry} />;
    }
    return (
      <ArticleView
        headword={word}
        libraryVersion={libraryVersion}
        onOpenEntry={openEntry}
        // Only the active tab lists its dictionaries.
        dictionaryList={isActive ? dictionaryList : undefined}
      />
    );
  };

  const tabInfos = tabs.tabs.map((tab) =>
    tab.kind === "settings"
      ? { id: tab.id, label: strings.settings, settings: true }
      : { id: tab.id, label: historyCurrent(tab.history) ?? strings.untitled },
  );

  return (
    <div className="app">
      <MenuBar menus={menus} label={strings.menuBarLabel} inactive={modalOpen} />
      <Toolbar
        canGoBack={activeArticle !== null && canGoBack(activeArticle.history)}
        canGoForward={activeArticle !== null && canGoForward(activeArticle.history)}
        onBack={goBack}
        onForward={goForward}
        // With no article open, the recent lookups show in its place.
        recentShown={activeArticle !== null && (activeArticle.recentOpen || !articleOpen)}
        onRecent={() => tabAction({ type: "recent" })}
        canPopOut={articleOpen}
        onPopOut={popOut}
        onSettings={() => openSettings()}
        settingsShortcut={SETTINGS_SHORTCUT}
      />
      <div className="app-body" ref={bodyRef}>
        <aside className="sidebar" style={{ width: columns.widths.results }}>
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
        <ColumnDivider {...columns.resultsDivider} />
        <main className="tabs-area">
          <TabBar
            tabs={tabInfos}
            activeId={tabs.activeId}
            panelId={panelId}
            onActivate={(id) => tabAction({ type: "activate", id })}
            onClose={(id) => tabAction({ type: "close", id })}
            onNew={newTab}
            newShortcut={NEW_TAB_SHORTCUT}
          />
          {popOutError !== null && (
            <div className="notice tabs-notice" role="alert">
              <span>{popOutError}</span>
              <button className="notice-dismiss" onClick={() => setPopOutError(null)} aria-label={strings.dismiss}>
                ×
              </button>
            </div>
          )}
          {/* Every tab stays laid out, so it keeps its scroll position and
              frames; only the active one is visible and reachable. */}
          <div className="tab-panels">
            {tabs.tabs.map((tab) => {
              const isActive = tab.id === tabs.activeId;
              return (
                <div
                  key={tab.id}
                  id={panelId(tab.id)}
                  className={
                    (tab.kind === "article" ? "article-pane" : "settings-pane") +
                    " tab-panel" +
                    (isActive ? " active" : "")
                  }
                  role="tabpanel"
                  aria-labelledby={tabElementId(tab.id)}
                  inert={!isActive}
                >
                  {tab.kind === "article" ? (
                    articleContent(tab)
                  ) : (
                    <SettingsTabView
                      libraryVersion={libraryVersion}
                      onChanged={libraryChanged}
                      page={settingsPage}
                      onPageChange={setSettingsPage}
                      request={settingsRequest}
                      onUndock={undockSettings}
                    />
                  )}
                </div>
              );
            })}
          </div>
        </main>
        <ColumnDivider {...columns.sidebarDivider} />
        {/* Filled by the open article (ArticleView); empty otherwise, at the
            same width, so the article doesn't move when one opens. */}
        <aside className="article-sidebar" ref={setArticleSidebar} style={{ width: columns.widths.sidebar }} />
      </div>
      {settingsOpen && (
        <SettingsDialog
          libraryVersion={libraryVersion}
          onChanged={libraryChanged}
          onClose={closeSettings}
          maximized={settingsMode.maximized}
          onToggleMaximize={toggleSettingsMaximized}
          onDock={dockSettings}
          page={settingsPage}
          onPageChange={setSettingsPage}
          request={settingsRequest}
        />
      )}
      {dialog === "about" && <AboutDialog onClose={closeDialog} />}
    </div>
  );
}
