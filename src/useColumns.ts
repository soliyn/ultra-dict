// The main window's resizable side columns: the results on the left and the
// open article's dictionaries on the right, with the article between them
// taking the rest. Their widths are kept across restarts; a window too narrow
// for them shows them narrower (`fitColumns`) without changing what is saved.

import { RefObject, useLayoutEffect, useState } from "react";
import { ColumnDividerProps } from "./ColumnDivider";
import { ColumnMinimums, ColumnWidths, fitColumns, loadWidth, saveWidth } from "./layout";
import { strings } from "./strings";

const RESULTS_WIDTH_KEY = "layout:results-width";
const SIDEBAR_WIDTH_KEY = "layout:article-sidebar-width";
const DEFAULTS: ColumnWidths = { results: 300, sidebar: 220 };
const MINIMUMS: ColumnMinimums = { results: 200, article: 320, sidebar: 140 };

type DividerProps = Omit<ColumnDividerProps, "label" | "growsTo">;

/**
 * The widths to show the side columns at, and the props for the two dividers,
 * given the element holding the three columns.
 */
export function useColumns(body: RefObject<HTMLElement | null>): {
  widths: ColumnWidths;
  resultsDivider: ColumnDividerProps;
  sidebarDivider: ColumnDividerProps;
} {
  const [saved, setSaved] = useState<ColumnWidths>(() => ({
    results: loadWidth(localStorage, RESULTS_WIDTH_KEY, DEFAULTS.results),
    sidebar: loadWidth(localStorage, SIDEBAR_WIDTH_KEY, DEFAULTS.sidebar),
  }));
  const [room, setRoom] = useState(Infinity);
  useLayoutEffect(() => {
    const element = body.current;
    if (element === null) return;
    const measure = () => setRoom(element.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [body]);

  const widths = fitColumns(saved, room, MINIMUMS);
  // A column dragged wider stops where the article would go below its
  // minimum beside the other column as shown.
  const divider = (column: keyof ColumnWidths, key: string): DividerProps => {
    const other = column === "results" ? widths.sidebar : widths.results;
    return {
      value: widths[column],
      defaultValue: DEFAULTS[column],
      clamp: (width) =>
        Math.round(Math.max(MINIMUMS[column], Math.min(width, room - other - MINIMUMS.article))),
      onResize: (width) => setSaved((s) => ({ ...s, [column]: width })),
      onCommit: (width) => saveWidth(localStorage, key, width),
    };
  };
  return {
    widths,
    resultsDivider: { ...divider("results", RESULTS_WIDTH_KEY), label: strings.resizeResults },
    sidebarDivider: { ...divider("sidebar", SIDEBAR_WIDTH_KEY), label: strings.resizeArticleSidebar, growsTo: "left" },
  };
}
