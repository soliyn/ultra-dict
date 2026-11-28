// A pop-out window (docs/spec-v1.md, "Layout and navigation"): one article,
// kept open while the main window looks up other words. Opened by the
// `pop_out` command with the word in the page's query string (main.tsx).
//
// Its capability (src-tauri/capabilities/popout.json) allows reading
// articles, the scripts toggle, the indexing event and its own title; so
// links followed here move through this window's own session history, and
// aren't recorded as recent lookups.

import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import * as api from "./api";
import { ArticleView } from "./ArticleView";
import { BackForward, useHistoryKeys } from "./HistoryNav";
import { useHistory } from "./useHistory";
import "./App.css";

interface Props {
  /** The word the window was opened on. */
  word: string;
}

export default function PopoutApp({ word }: Props) {
  const history = useHistory();
  const { open, back, forward } = history;
  useEffect(() => open(word), [open, word]);
  const current = history.current ?? word;

  // Changes made in the main window don't reach this one, except that a
  // dictionary finishing indexing may change the article.
  const [libraryVersion, setLibraryVersion] = useState(0);
  useEffect(() => {
    const unlisten = api.onIndexing((event) => event.finished && setLibraryVersion((v) => v + 1));
    return () => void unlisten.then((stop) => stop());
  }, []);

  // The window is named after the word it shows.
  useEffect(() => {
    getCurrentWindow()
      .setTitle(current)
      .catch(() => {});
  }, [current]);

  useHistoryKeys(back, forward);

  return (
    <div className="app">
      <main className="article-pane">
        <nav className="article-nav">
          <BackForward
            canGoBack={history.canGoBack}
            canGoForward={history.canGoForward}
            onBack={back}
            onForward={forward}
          />
        </nav>
        <ArticleView headword={current} libraryVersion={libraryVersion} onOpenEntry={open} />
      </main>
    </div>
  );
}
