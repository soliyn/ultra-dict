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

/** The widths of the main window's side columns (px); the article takes the rest. */
export interface ColumnWidths {
  /** The results column, on the left. */
  results: number;
  /** The right sidebar (the open article's dictionaries). */
  sidebar: number;
}

/** The narrowest each of the main window's columns may be (px). */
export interface ColumnMinimums extends ColumnWidths {
  article: number;
}

/**
 * The side columns' widths to show in a window `windowWidth` wide: the saved
 * ones while the article keeps its minimum, else the right sidebar shrinks
 * first, then the results, neither below its minimum. Only for display: the
 * saved widths stay as they are, so a wider window brings them back.
 */
export function fitColumns(saved: ColumnWidths, windowWidth: number, minimums: ColumnMinimums): ColumnWidths {
  let results = Math.max(minimums.results, saved.results);
  let sidebar = Math.max(minimums.sidebar, saved.sidebar);
  let excess = results + sidebar + minimums.article - windowWidth;
  if (excess > 0) {
    const fromSidebar = Math.min(excess, sidebar - minimums.sidebar);
    sidebar -= fromSidebar;
    excess -= fromSidebar;
    results -= Math.min(excess, results - minimums.results);
  }
  return { results, sidebar };
}

/**
 * The width to show a column wanted `width` wide with `room` px for it
 * (`Infinity` while unknown): no wider than the room, never below `minimum`,
 * in whole pixels. Only for display: the saved width stays as it is.
 */
export function fitWidth(width: number, room: number, minimum: number): number {
  return Math.round(Math.max(minimum, Math.min(width, room)));
}
