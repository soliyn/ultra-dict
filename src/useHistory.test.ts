import { describe, expect, test } from "vitest";
import {
  canGoBack,
  canGoForward,
  EMPTY_HISTORY,
  type HistoryState,
  historyBack,
  historyCurrent,
  historyForward,
  historyOpen,
  historyUpdate,
  MAX_ENTRIES,
} from "./useHistory";

/** The history after opening `words` in turn, each as a new entry. */
const opened = (...words: string[]) => words.reduce<HistoryState<string>>((h, w) => historyOpen(h, w), EMPTY_HISTORY);

describe("session history", () => {
  test("is empty before the first lookup", () => {
    expect(historyCurrent(EMPTY_HISTORY)).toBeNull();
    expect(canGoBack(EMPTY_HISTORY)).toBe(false);
    expect(canGoForward(EMPTY_HISTORY)).toBe(false);
  });

  test("a lookup becomes the current entry, after the one before", () => {
    const h = opened("cat", "dog");
    expect(historyCurrent(h)).toBe("dog");
    expect(canGoBack(h)).toBe(true);
    expect(canGoForward(h)).toBe(false);
  });

  test("looking up the current word again adds nothing", () => {
    const h = historyOpen(opened("cat", "dog"), "dog");
    expect(historyCurrent(historyBack(h))).toBe("cat");
    expect(canGoBack(historyBack(h))).toBe(false);
  });

  test("back and forward step through the entries, stopping at either end", () => {
    let h = opened("cat", "dog", "fox");
    h = historyBack(historyBack(h));
    expect(historyCurrent(h)).toBe("cat");
    expect(historyBack(h)).toBe(h);
    expect(canGoForward(h)).toBe(true);
    h = historyForward(h);
    expect(historyCurrent(h)).toBe("dog");
    h = historyForward(h);
    expect(historyCurrent(h)).toBe("fox");
    expect(historyForward(h)).toBe(h);
  });

  test("a new entry after stepping back drops the forward ones", () => {
    const h = historyOpen(historyBack(historyBack(opened("cat", "dog", "fox"))), "owl");
    expect(historyCurrent(h)).toBe("owl");
    expect(canGoForward(h)).toBe(false);
    expect(historyCurrent(historyBack(h))).toBe("cat");
  });

  test("replacing takes the current entry's place (arrow-key steps through the results)", () => {
    const h = historyOpen(historyOpen(opened("cat", "dog"), "dot", true), "dug", true);
    expect(historyCurrent(h)).toBe("dug");
    expect(historyCurrent(historyBack(h))).toBe("cat");
    expect(canGoBack(historyBack(h))).toBe(false);
  });

  test("replacing with the entry before the current one steps back onto it", () => {
    const h = historyOpen(opened("cat", "dog"), "cat", true);
    expect(historyCurrent(h)).toBe("cat");
    expect(canGoBack(h)).toBe(false);
    expect(canGoForward(h)).toBe(false);
  });

  test("replacing in an empty history adds the first entry", () => {
    const h = historyOpen(EMPTY_HISTORY, "cat", true);
    expect(historyCurrent(h)).toBe("cat");
  });

  test("keeps the newest entries up to the cap", () => {
    const words = Array.from({ length: MAX_ENTRIES + 2 }, (_, i) => `w${i}`);
    let h = opened(...words);
    expect(h.entries).toHaveLength(MAX_ENTRIES);
    expect(historyCurrent(h)).toBe(`w${MAX_ENTRIES + 1}`);
    for (let i = 0; i < MAX_ENTRIES; i++) h = historyBack(h);
    expect(historyCurrent(h)).toBe("w2");
  });
});

describe("session history of articles (the popup's)", () => {
  interface Entry {
    word: string;
    article: string;
  }
  const cat: Entry = { word: "cat", article: "a cat" };
  const dog: Entry = { word: "dog", article: "a dog" };

  test("two entries for the same word are two steps", () => {
    const again = { ...cat };
    const h = historyOpen(historyOpen(historyOpen(EMPTY_HISTORY, cat), dog), again);
    expect(historyCurrent(h)).toBe(again);
    expect(historyCurrent(historyBack(h))).toBe(dog);
  });

  test("updating an entry (a refetched article) keeps the position and the forward steps", () => {
    const h = historyBack(historyOpen(historyOpen(EMPTY_HISTORY, cat), dog));
    const updated = historyUpdate(h, (e) => (e.word === "cat" ? { ...e, article: "a reindexed cat" } : e));
    expect(historyCurrent(updated)).toEqual({ word: "cat", article: "a reindexed cat" });
    expect(historyCurrent(historyForward(updated))).toBe(dog);
  });

  test("an update that changes nothing keeps the same state", () => {
    const h = historyOpen(EMPTY_HISTORY, cat);
    expect(historyUpdate(h, (e) => e)).toBe(h);
  });
});
