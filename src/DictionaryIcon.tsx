// A dictionary's icon, as the dictionary list and the article's dictionary
// list show it.

import { useState } from "react";
import { iconUrl } from "./resources";

/** A dictionary's icon at 16 px, or a neutral book when it has none (or it
 * won't load), so that the names stay aligned. */
export function DictionaryIcon({ id, hasIcon }: { id: number; hasIcon: boolean }) {
  const [failed, setFailed] = useState(false);
  if (hasIcon && !failed) {
    return (
      <img
        className="dictionary-icon"
        src={iconUrl(id)}
        alt=""
        width={16}
        height={16}
        draggable={false}
        onError={() => setFailed(true)}
      />
    );
  }
  return (
    <svg className="dictionary-icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
      <path
        d="M3 2.5h7.5a1.5 1.5 0 0 1 1.5 1.5v9.5H4.5A1.5 1.5 0 0 1 3 12z M3 12a1.5 1.5 0 0 1 1.5-1.5H12"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.2"
        strokeLinejoin="round"
      />
    </svg>
  );
}
