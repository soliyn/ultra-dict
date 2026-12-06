// Back/forward through the headwords looked up this session
// (docs/spec-v1.md, "History"). It records the word as the user looked it
// up, not where a redirect took it.
//
// The steps are plain functions over `HistoryState`, so that each tab of
// the main window (tabs.ts) holds its own; `useHistory` is one history in a
// component's state (the lookup window's).

import { useCallback, useState } from "react";

// Oldest lookups beyond this are forgotten.
const MAX_ENTRIES = 500;

export interface HistoryState {
  entries: string[];
  /** The current entry, or -1 before the first lookup. */
  index: number;
}

export const EMPTY_HISTORY: HistoryState = { entries: [], index: -1 };

/**
 * Looks `word` up: it becomes the current entry, and the entries after the
 * current one are dropped. With `replace`, it takes the current entry's
 * place instead of following it. Looking up the current word again changes
 * nothing.
 */
export function historyOpen(state: HistoryState, word: string, replace = false): HistoryState {
  if (state.entries[state.index] === word) return state;
  const kept = state.entries.slice(0, replace ? Math.max(state.index, 0) : state.index + 1);
  // Replacing with the word before it just steps back onto that one.
  const next = (kept[kept.length - 1] === word ? kept : [...kept, word]).slice(-MAX_ENTRIES);
  return { entries: next, index: next.length - 1 };
}

/** Steps to the previous entry, if any. */
export function historyBack(state: HistoryState): HistoryState {
  return state.index > 0 ? { ...state, index: state.index - 1 } : state;
}

/** Steps to the next entry, if any. */
export function historyForward(state: HistoryState): HistoryState {
  return state.index < state.entries.length - 1 ? { ...state, index: state.index + 1 } : state;
}

/** The headword to show, or null before the first lookup. */
export const historyCurrent = (state: HistoryState): string | null => state.entries[state.index] ?? null;
export const canGoBack = (state: HistoryState) => state.index > 0;
export const canGoForward = (state: HistoryState) => state.index < state.entries.length - 1;

export interface History {
  /** The headword to show, or null before the first lookup. */
  current: string | null;
  canGoBack: boolean;
  canGoForward: boolean;
  /** See `historyOpen`. */
  open: (word: string, replace?: boolean) => void;
  /** Steps to the previous entry, if any. */
  back: () => void;
  /** Steps to the next entry, if any. */
  forward: () => void;
}

/** A lookup history in this component's state, empty at first. */
export function useHistory(): History {
  const [state, setState] = useState<HistoryState>(EMPTY_HISTORY);

  const open = useCallback((word: string, replace = false) => {
    setState((s) => historyOpen(s, word, replace));
  }, []);
  const back = useCallback(() => setState(historyBack), []);
  const forward = useCallback(() => setState(historyForward), []);

  return {
    current: historyCurrent(state),
    canGoBack: canGoBack(state),
    canGoForward: canGoForward(state),
    open,
    back,
    forward,
  };
}
