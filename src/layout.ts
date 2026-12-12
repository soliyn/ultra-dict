// Layout widths (column and list widths, in px) kept across restarts in
// `localStorage`, one key each.

/** The part of `localStorage` the widths use. */
export type WidthStorage = Pick<Storage, "getItem" | "setItem">;

/**
 * The width saved under `key`, or `fallback` if there is none, it isn't a
 * finite number, or storage can't be read. The caller still clamps it to the
 * room available.
 */
export function loadWidth(storage: WidthStorage, key: string, fallback: number): number {
  try {
    const value: unknown = JSON.parse(storage.getItem(key) ?? "null");
    return typeof value === "number" && Number.isFinite(value) ? value : fallback;
  } catch {
    return fallback;
  }
}

/** Saves `width` under `key`; one storage refuses is simply not kept. */
export function saveWidth(storage: WidthStorage, key: string, width: number) {
  try {
    storage.setItem(key, JSON.stringify(width));
  } catch {
    // Not kept, then.
  }
}
