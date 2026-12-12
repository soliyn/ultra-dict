import { describe, expect, test } from "vitest";
import { loadWidth, saveWidth } from "./layout";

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
