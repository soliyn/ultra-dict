// The main window's tabs: article tabs, each with its own lookup history,
// and the Settings tab while Settings is docked in the window. Settings is
// always the last tab; a new article tab goes before it.
//
// A word chosen outside the article (a result, a suggestion, a recent word)
// opens in the active tab, or, while Settings is active, in the article tab
// used last (a new one if none is left). Closing a tab activates the one to
// its right, else its left; closing the last one leaves an empty article
// tab. Tabs aren't kept across restarts.

import { EMPTY_HISTORY, HistoryState, historyBack, historyForward, historyOpen } from "./useHistory";

export interface ArticleTab {
  kind: "article";
  id: number;
  history: HistoryState<string>;
  /** The recent lookups replace the article (a tab with a word). */
  recentOpen: boolean;
}

export interface SettingsTab {
  kind: "settings";
  id: number;
}

export type Tab = ArticleTab | SettingsTab;

export interface TabsState {
  tabs: Tab[];
  activeId: number;
  /** The article tab active last: where a word opens while Settings is active. */
  lastArticleId: number | null;
  nextId: number;
}

export type TabsAction =
  | { type: "new" }
  | { type: "close"; id: number }
  | { type: "activate"; id: number }
  | { type: "cycle"; step: 1 | -1 }
  | { type: "open"; word: string; replace: boolean }
  | { type: "back" }
  | { type: "forward" }
  /** Toggles the recent lookups; while Settings is active, shows them in an article tab. */
  | { type: "recent" }
  | { type: "showSettings" };

export function initialTabs(): TabsState {
  return { tabs: [newArticle(1)], activeId: 1, lastArticleId: 1, nextId: 2 };
}

const newArticle = (id: number): ArticleTab => ({ kind: "article", id, history: EMPTY_HISTORY, recentOpen: false });

export function activeTab(state: TabsState): Tab {
  return state.tabs.find((t) => t.id === state.activeId) ?? state.tabs[0];
}

/** `tab` added after the last article tab (before Settings) and made active. */
function addArticle(state: TabsState): [TabsState, ArticleTab] {
  const tab = newArticle(state.nextId);
  const at = state.tabs.findIndex((t) => t.kind === "settings");
  const tabs = at < 0 ? [...state.tabs, tab] : [...state.tabs.slice(0, at), tab, ...state.tabs.slice(at)];
  return [{ tabs, activeId: tab.id, lastArticleId: tab.id, nextId: state.nextId + 1 }, tab];
}

/** The article tab a word opens in, made active (a new one if none is left). */
function targetArticle(state: TabsState): [TabsState, ArticleTab] {
  const active = activeTab(state);
  if (active.kind === "article") return [state, active];
  const last = state.tabs.find((t): t is ArticleTab => t.kind === "article" && t.id === state.lastArticleId);
  if (last) return [{ ...state, activeId: last.id }, last];
  return addArticle(state);
}

function updateArticle(state: TabsState, id: number, update: (tab: ArticleTab) => ArticleTab): TabsState {
  return { ...state, tabs: state.tabs.map((t) => (t.id === id && t.kind === "article" ? update(t) : t)) };
}

function activate(state: TabsState, id: number): TabsState {
  const tab = state.tabs.find((t) => t.id === id);
  if (!tab) return state;
  return { ...state, activeId: id, lastArticleId: tab.kind === "article" ? id : state.lastArticleId };
}

export function tabsReducer(state: TabsState, action: TabsAction): TabsState {
  switch (action.type) {
    case "new":
      return addArticle(state)[0];
    case "activate":
      return activate(state, action.id);
    case "cycle": {
      const at = state.tabs.findIndex((t) => t.id === state.activeId);
      const next = state.tabs[(at + action.step + state.tabs.length) % state.tabs.length];
      return activate(state, next.id);
    }
    case "close": {
      const at = state.tabs.findIndex((t) => t.id === action.id);
      if (at < 0) return state;
      const tabs = state.tabs.filter((t) => t.id !== action.id);
      if (tabs.length === 0) {
        const tab = newArticle(state.nextId);
        return { tabs: [tab], activeId: tab.id, lastArticleId: tab.id, nextId: state.nextId + 1 };
      }
      let next: TabsState = { ...state, tabs };
      if (state.activeId === action.id) next = activate(next, (tabs[at] ?? tabs[at - 1]).id);
      if (next.lastArticleId === action.id) {
        const articles = tabs.filter((t) => t.kind === "article");
        next = { ...next, lastArticleId: articles.length ? articles[articles.length - 1].id : null };
      }
      return next;
    }
    case "open": {
      const [next, tab] = targetArticle(state);
      return updateArticle(next, tab.id, (t) => ({
        ...t,
        history: historyOpen(t.history, action.word, action.replace),
        recentOpen: false,
      }));
    }
    case "back":
    case "forward": {
      const tab = activeTab(state);
      if (tab.kind !== "article") return state;
      const step = action.type === "back" ? historyBack : historyForward;
      return updateArticle(state, tab.id, (t) => ({ ...t, history: step(t.history), recentOpen: false }));
    }
    case "recent": {
      const active = activeTab(state);
      if (active.kind === "settings") {
        const [next, tab] = targetArticle(state);
        return updateArticle(next, tab.id, (t) => ({ ...t, recentOpen: true }));
      }
      // With no word, the recent lookups show anyway.
      if (active.history.index < 0) return state;
      return updateArticle(state, active.id, (t) => ({ ...t, recentOpen: !t.recentOpen }));
    }
    case "showSettings": {
      const tab = state.tabs.find((t) => t.kind === "settings");
      if (tab) return activate(state, tab.id);
      const settings: SettingsTab = { kind: "settings", id: state.nextId };
      return { ...state, tabs: [...state.tabs, settings], activeId: settings.id, nextId: state.nextId + 1 };
    }
  }
}
