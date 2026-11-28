// The persistent recent-lookups list (docs/spec-v1.md, "History"), most
// recent first, with "Clear history". Shown in the article area.

import { useEffect, useState } from "react";
import * as api from "./api";
import { strings } from "./strings";

interface Props {
  /** Bumped when a lookup is recorded, so the list is fetched again. */
  version: number;
  /** Shown instead of the list while there is nothing in it. */
  emptyText: string;
  onOpen(word: string): void;
}

export function RecentView({ version, emptyText, onOpen }: Props) {
  const [words, setWords] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirmingClear, setConfirmingClear] = useState(false);

  useEffect(() => {
    let current = true;
    api
      .recentLookups()
      .then((list) => current && setWords(list))
      .catch((e) => current && setError(strings.recentFailed(String(e))));
    return () => {
      current = false;
    };
  }, [version]);

  const clear = async () => {
    setConfirmingClear(false);
    try {
      await api.clearHistory();
      setWords([]);
    } catch (e) {
      setError(strings.recentFailed(String(e)));
    }
  };

  if (error === null && words === null) return null; // loading: no flash of the empty text
  if (error === null && words?.length === 0) return <p className="placeholder">{emptyText}</p>;
  return (
    <section className="recent">
      <header className="recent-header">
        <h1 className="recent-title">{strings.recentLookups}</h1>
        {words !== null && words.length > 0 &&
          (confirmingClear ? (
            <>
              <button className="button danger" onClick={clear} autoFocus>
                {strings.confirmClearHistory}
              </button>
              <button className="button" onClick={() => setConfirmingClear(false)}>
                {strings.cancel}
              </button>
            </>
          ) : (
            <button className="button" onClick={() => setConfirmingClear(true)}>
              {strings.clearHistory}
            </button>
          ))}
      </header>
      {error !== null && (
        <div className="notice" role="alert">
          <span>{error}</span>
          <button className="notice-dismiss" onClick={() => setError(null)} aria-label={strings.dismiss}>
            ×
          </button>
        </div>
      )}
      {words !== null && (
        <ul className="recent-list">
          {words.map((word) => (
            <li key={word}>
              <button className="word-link" onClick={() => onOpen(word)}>
                {word}
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
