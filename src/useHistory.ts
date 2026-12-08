// The session history of a place that shows articles (docs/spec-v1.md,
// "History"): each tab of the main window (tabs.ts), the lookup window and
// the hover popup. It is generic over its entry: a headword for the main
// and lookup windows (the word as the user looked it up, not where a
// redirect took it), a word with its article for the popup, since what the
// hover lookup found isn't a pure function of the headword.
//
// The steps are plain functions over `HistoryState`, so that each tab holds
// its own in the tabs' reducer; `useHistory` is one history in a component's
// state (the lookup window's and the popup's).

import { useCallback, useState } from "react";

// Oldest entries beyond this are forgotten.
export const MAX_ENTRIES = 500;

export interface HistoryState<E> {
  entries: readonly E[];
  /** The current entry, or -1 before the first. */
  index: number;
}

export const EMPTY_HISTORY: HistoryState<never> = { entries: [], index: -1 };

/**
 * Opens `entry`: it becomes the current entry, and the entries after the
 * current one are dropped. With `replace` (an arrow-key step through the
 * results), it takes the current entry's place instead of following it.
 * Opening the current entry again (`===`) changes nothing.
 */
export function historyOpen<E>(state: HistoryState<E>, entry: E, replace = false): HistoryState<E> {
  if (state.index >= 0 && state.entries[state.index] === entry) return state;
  const kept = state.entries.slice(0, replace ? Math.max(state.index, 0) : state.index + 1);
  // Replacing with the entry before it just steps back onto that one.
  const next = (kept.length > 0 && kept[kept.length - 1] === entry ? kept : [...kept, entry]).slice(-MAX_ENTRIES);
  return { entries: next, index: next.length - 1 };
}

/** Steps to the previous entry, if any. */
export function historyBack<E>(state: HistoryState<E>): HistoryState<E> {
  return state.index > 0 ? { ...state, index: state.index - 1 } : state;
}

/** Steps to the next entry, if any. */
export function historyForward<E>(state: HistoryState<E>): HistoryState<E> {
  return state.index < state.entries.length - 1 ? { ...state, index: state.index + 1 } : state;
}

/** Changes the entries `update` returns another for, keeping the position. */
export function historyUpdate<E>(state: HistoryState<E>, update: (entry: E) => E): HistoryState<E> {
  const entries = state.entries.map(update);
  return entries.every((e, i) => e === state.entries[i]) ? state : { ...state, entries };
}

/** The entry to show, or null before the first. */
export const historyCurrent = <E>(state: HistoryState<E>): E | null =>
  state.index >= 0 ? state.entries[state.index] : null;
export const canGoBack = <E>(state: HistoryState<E>) => state.index > 0;
export const canGoForward = <E>(state: HistoryState<E>) => state.index < state.entries.length - 1;

export interface History<E> {
  /** The entry to show, or null before the first. */
  current: E | null;
  canGoBack: boolean;
  canGoForward: boolean;
  /** See `historyOpen`. */
  open: (entry: E, replace?: boolean) => void;
  /** Starts the history afresh with `entry` alone. */
  restart: (entry: E) => void;
  /** Steps to the previous entry, if any. */
  back: () => void;
  /** Steps to the next entry, if any. */
  forward: () => void;
  /** See `historyUpdate`. */
  update: (update: (entry: E) => E) => void;
}

/** A session history in this component's state, empty at first. */
export function useHistory<E>(): History<E> {
  const [state, setState] = useState<HistoryState<E>>(EMPTY_HISTORY);

  const open = useCallback((entry: E, replace = false) => setState((s) => historyOpen(s, entry, replace)), []);
  const restart = useCallback((entry: E) => setState(historyOpen(EMPTY_HISTORY, entry)), []);
  const back = useCallback(() => setState(historyBack), []);
  const forward = useCallback(() => setState(historyForward), []);
  const update = useCallback((f: (entry: E) => E) => setState((s) => historyUpdate(s, f)), []);

  return {
    current: historyCurrent(state),
    canGoBack: canGoBack(state),
    canGoForward: canGoForward(state),
    open,
    restart,
    back,
    forward,
    update,
  };
}
