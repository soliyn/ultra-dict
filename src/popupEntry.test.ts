import { describe, expect, test } from "vitest";
import type { PopupArticle } from "./api";
import { type PopupEntry, refetched } from "./popupEntry";

const article = (entries: string[], dictionaryId = 1): PopupArticle => ({
  headword: "bank",
  hasIcon: false,
  section: { dictionaryId, dictionaryTitle: "Basic", allowScripts: false, redirect: null, entries, error: null },
});

const shown: PopupEntry = { id: 7, headword: "bank", article: article(["<b>bank</b>"]), version: 3, revision: 0 };

describe("a popup step refetched", () => {
  test("keeps its article and frame when the library changed elsewhere", () => {
    const after = refetched(shown, article(["<b>bank</b>"]), 4);
    expect(after.version).toBe(4);
    expect(after.article).toBe(shown.article);
    expect(after.revision).toBe(shown.revision);
  });

  test("takes a changed article in a new frame", () => {
    const changed = article(["<b>bank</b> reindexed"]);
    const after = refetched(shown, changed, 4);
    expect(after.article).toBe(changed);
    expect(after.version).toBe(4);
    expect(after.revision).not.toBe(shown.revision);
  });

  test("takes an article from another dictionary, or none, as a change", () => {
    expect(refetched(shown, article(["<b>bank</b>"], 2), 4).revision).not.toBe(shown.revision);
    expect(refetched(shown, null, 4).article).toBeNull();
  });

  test("fills in a step that had no article yet", () => {
    const link: PopupEntry = { id: 8, headword: "bank", article: undefined, version: 3, revision: 0 };
    const found = article(["<b>bank</b>"]);
    expect(refetched(link, found, 3).article).toBe(found);
  });
});
