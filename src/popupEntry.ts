// One step of the hover popup's history (src/PopupApp.tsx): a word and the
// article the hover lookup found for it. A step keeps its article, since the
// hover lookup's choice of dictionary isn't a pure function of the word, and
// is refetched from the same dictionary when the library has moved on.

import type { PopupArticle } from "./api";

export interface PopupEntry {
  /** Unique in the session, so each step gets a frame of its own. */
  id: number;
  headword: string;
  /** What the hover lookup found (null: nothing), or undefined until fetched. */
  article: PopupArticle | null | undefined;
  /** The library version `article` was fetched at. */
  version: number;
  /** Bumped when `article` changes, so its frame reloads only then. */
  revision: number;
}

/** The dictionary the step's article came from, to refetch it from. */
export function dictionaryOf(entry: PopupEntry): number | undefined {
  return entry.article?.section.dictionaryId;
}

/**
 * `entry` with `article`, fetched again at library `version`. An article the
 * same as the one it had is kept as it was, so its frame isn't reloaded (and
 * keeps its scroll position) when some other dictionary finished indexing.
 */
export function refetched(entry: PopupEntry, article: PopupArticle | null, version: number): PopupEntry {
  if (entry.article !== undefined && sameArticle(entry.article, article)) return { ...entry, version };
  return { ...entry, article, version, revision: entry.revision + 1 };
}

function sameArticle(a: PopupArticle | null, b: PopupArticle | null): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
