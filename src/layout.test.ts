import { describe, expect, test } from "vitest";
import { fitColumns, fitWidth, loadWidth, saveWidth } from "./layout";

/** A `localStorage` stand-in holding `items`. */
function storage(items: Record<string, string> = {}) {
  return {
    items,
    getItem: (key: string) => items[key] ?? null,
    setItem: (key: string, value: string) => {
      items[key] = value;
    },
  };
}

describe("a stored layout width", () => {
  test("is read back as saved", () => {
    expect(loadWidth(storage({ "layout:list": "312" }), "layout:list", 260)).toBe(312);
  });

  test("is the default when none was saved", () => {
    expect(loadWidth(storage({ "layout:other": "312" }), "layout:list", 260)).toBe(260);
  });

  test.each(["", "wide", "312px", "{}", "[312]", "true", "null"])("is the default when malformed: %j", (saved) => {
    expect(loadWidth(storage({ "layout:list": saved }), "layout:list", 260)).toBe(260);
  });

  test.each(["NaN", "Infinity", "-Infinity", "1e999"])("is the default when not finite: %s", (saved) => {
    expect(loadWidth(storage({ "layout:list": saved }), "layout:list", 260)).toBe(260);
  });

  test("is the default when storage can't be read", () => {
    const broken = {
      getItem: () => {
        throw new Error("SecurityError");
      },
      setItem: () => {},
    };
    expect(loadWidth(broken, "layout:list", 260)).toBe(260);
  });
});

describe("saving a layout width", () => {
  test("keeps it for the next load", () => {
    const kept = storage();
    saveWidth(kept, "layout:list", 344);
    expect(loadWidth(kept, "layout:list", 260)).toBe(344);
  });

  test("replaces the width saved before", () => {
    const kept = storage({ "layout:list": "312" });
    saveWidth(kept, "layout:list", 200);
    expect(loadWidth(kept, "layout:list", 260)).toBe(200);
  });

  test("keeps nothing, without throwing, when storage refuses it", () => {
    const full = {
      getItem: () => null,
      setItem: () => {
        throw new Error("QuotaExceededError");
      },
    };
    expect(() => saveWidth(full, "layout:list", 344)).not.toThrow();
    expect(loadWidth(full, "layout:list", 260)).toBe(260);
  });
});

describe("the main window's columns", () => {
  const minimums = { results: 200, article: 320, sidebar: 140 };

  test("show as saved when the window has room", () => {
    expect(fitColumns({ results: 300, sidebar: 220 }, 1200, minimums)).toEqual({ results: 300, sidebar: 220 });
  });

  test("show as saved when the article keeps exactly its minimum", () => {
    expect(fitColumns({ results: 300, sidebar: 220 }, 840, minimums)).toEqual({ results: 300, sidebar: 220 });
  });

  test("shrink the right sidebar first", () => {
    expect(fitColumns({ results: 300, sidebar: 220 }, 800, minimums)).toEqual({ results: 300, sidebar: 180 });
  });

  test("shrink the results once the right sidebar is at its minimum", () => {
    expect(fitColumns({ results: 300, sidebar: 220 }, 700, minimums)).toEqual({ results: 240, sidebar: 140 });
  });

  test("never go below their minimums, even saved below them", () => {
    expect(fitColumns({ results: 50, sidebar: 10 }, 1200, minimums)).toEqual({ results: 200, sidebar: 140 });
  });

  test("keep their minimums in a window narrower than all the minimums", () => {
    expect(fitColumns({ results: 300, sidebar: 220 }, 400, minimums)).toEqual({ results: 200, sidebar: 140 });
  });
});

describe("a column beside a panel", () => {
  test("shows as saved while there is room", () => {
    expect(fitWidth(300, 520, 160)).toBe(300);
  });

  test("shows as saved before its room is known", () => {
    expect(fitWidth(300, Infinity, 160)).toBe(300);
  });

  test("shows narrower when the room is smaller", () => {
    expect(fitWidth(300, 240, 160)).toBe(240);
  });

  test("never goes below its minimum", () => {
    expect(fitWidth(300, 100, 160)).toBe(160);
    expect(fitWidth(40, 520, 160)).toBe(160);
  });

  test("is a whole number of pixels", () => {
    expect(fitWidth(300.4, Infinity, 160)).toBe(300);
    expect(fitWidth(300, 240.6, 160)).toBe(241);
  });
});
