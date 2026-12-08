// The library version every place that shows articles refetches on: the
// main window, the lookup window and the hover popup. It is bumped whenever
// the indexer finishes a dictionary (an `indexing` event with `finished`),
// which may have made words searchable or changed their articles, and by
// `changed` for the main window's own library changes.

import { useCallback, useEffect, useRef, useState } from "react";
import * as api from "./api";

/**
 * The library version, starting at 0, and the function that bumps it.
 * `onIndexing`, if given, sees every indexing event (the main window's
 * status line shows the progress); the latest one given is called.
 */
export function useLibraryVersion(onIndexing?: (event: api.IndexingEvent) => void): {
  libraryVersion: number;
  libraryChanged: () => void;
} {
  const [libraryVersion, setLibraryVersion] = useState(0);
  const libraryChanged = useCallback(() => setLibraryVersion((v) => v + 1), []);
  const latestOnIndexing = useRef(onIndexing);
  latestOnIndexing.current = onIndexing;

  useEffect(() => {
    const unlisten = api.onIndexing((event) => {
      latestOnIndexing.current?.(event);
      if (event.finished) libraryChanged();
    });
    return () => void unlisten.then((stop) => stop()).catch(() => {});
  }, [libraryChanged]);

  return { libraryVersion, libraryChanged };
}
