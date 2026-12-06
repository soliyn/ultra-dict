// Live search results for the virtualized list, fetched page by page.

import { useCallback, useRef, useState } from "react";
import * as api from "./api";
import { PageLoader } from "./pageLoader";

const PAGE_SIZE = 100;

interface State {
  query: string;
  /** The `libraryVersion` the pages were fetched for. */
  version: number;
  /** Unknown until the first page for `query` arrives. */
  totalCount: number | null;
  /** "Did you mean", when nothing matches `query`. */
  suggestions: string[];
  /** Loaded pages by page number. Any page can load first (scrollbar drags). */
  pages: ReadonlyMap<number, string[]>;
  error: string | null;
}

export interface SearchResults {
  totalCount: number | null;
  /** Close headwords when nothing matches (empty otherwise). */
  suggestions: string[];
  error: string | null;
  /** The headword at `index`, or `undefined` while its page is loading. */
  item(index: number): string | undefined;
  /** Makes sure rows `first..=last` are loaded or loading. */
  loadRange(first: number, last: number): void;
}

function fresh(query: string, version: number): State {
  return { query, version, totalCount: null, suggestions: [], pages: new Map(), error: null };
}

/**
 * Results for `query`. Bump `libraryVersion` whenever the library's contents
 * change (a dictionary was added) to fetch them again.
 */
export function useSearch(query: string, libraryVersion: number): SearchResults {
  const [state, setState] = useState(() => fresh(query, libraryVersion));
  // A new query or library discards the old results before anything renders them.
  if (state.query !== query || state.version !== libraryVersion) {
    setState(fresh(query, libraryVersion));
  }

  // The loader for the results shown, replaced (and the old one stopped)
  // when the query or library changes.
  const loader = useRef<{ query: string; version: number; pages: PageLoader<api.SearchPage> } | null>(null);

  const { query: q, version } = state;
  const loadRange = useCallback(
    (first: number, last: number) => {
      let current = loader.current;
      if (current === null || current.query !== q || current.version !== version) {
        current?.pages.dispose();
        const outdated = (s: State) => s.query !== q || s.version !== version;
        current = {
          query: q,
          version,
          pages: new PageLoader<api.SearchPage>(
            PAGE_SIZE,
            (page) => api.search(q, page * PAGE_SIZE, PAGE_SIZE),
            (page, result) =>
              // Responses for an older query or library are dropped.
              setState((s) =>
                outdated(s)
                  ? s
                  : {
                      ...s,
                      totalCount: result.totalCount,
                      suggestions: result.suggestions,
                      pages: new Map(s.pages).set(page, result.items),
                    },
              ),
            (e) => setState((s) => (outdated(s) ? s : { ...s, error: String(e) })),
          ),
        };
        loader.current = current;
      }
      current.pages.show(first, last);
    },
    [q, version],
  );

  const item = useCallback(
    (index: number) => state.pages.get(Math.floor(index / PAGE_SIZE))?.[index % PAGE_SIZE],
    [state],
  );

  return {
    totalCount: state.totalCount,
    suggestions: state.suggestions,
    error: state.error,
    item,
    loadRange,
  };
}
