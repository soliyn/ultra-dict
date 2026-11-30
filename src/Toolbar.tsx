// The main window's toolbar, across the top under the menu bar: history
// steps, the recent lookups, pop out, and the Dictionaries dialog.

import { ReactNode } from "react";
import { BackForward } from "./HistoryNav";
import { strings } from "./strings";

interface Props {
  canGoBack: boolean;
  canGoForward: boolean;
  onBack(): void;
  onForward(): void;
  /** The recent lookups are showing. */
  recentShown: boolean;
  onRecent(): void;
  /** An article is open to pop out. */
  canPopOut: boolean;
  onPopOut(): void;
  onDictionaries(): void;
  /** The Dictionaries shortcut, as shown in hints. */
  dictionariesShortcut: string;
}

export function Toolbar(props: Props) {
  return (
    <div className="toolbar" role="toolbar" aria-label={strings.toolbarLabel}>
      <BackForward
        canGoBack={props.canGoBack}
        canGoForward={props.canGoForward}
        onBack={props.onBack}
        onForward={props.onForward}
      />
      <span className="toolbar-separator" />
      <button
        className={"button" + (props.recentShown ? " pressed" : "")}
        onClick={props.onRecent}
        aria-pressed={props.recentShown}
        title={strings.recentHint}
      >
        <Icon>
          <circle cx="8" cy="8" r="6.25" />
          <path d="M8 4.5V8l2.5 1.5" />
        </Icon>
        {strings.recent}
      </button>
      <button className="button" onClick={props.onPopOut} disabled={!props.canPopOut} title={strings.popOutHint}>
        <Icon>
          <path d="M9.5 2.5h4v4M13.5 2.5 8 8M11.5 9.5v3a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1h3" />
        </Icon>
        {strings.popOut}
      </button>
      <span className="toolbar-spacer" />
      <button
        className="button"
        onClick={props.onDictionaries}
        title={strings.dictionariesHint(props.dictionariesShortcut)}
      >
        <Icon>
          <path d="M8 4c-1.5-1-3.5-1.5-5.5-1.5v10c2 0 4 .5 5.5 1.5 1.5-1 3.5-1.5 5.5-1.5v-10C11.5 2.5 9.5 3 8 4Z" />
          <path d="M8 4v10" />
        </Icon>
        {strings.dictionaries}
      </button>
    </div>
  );
}

/** A 16px line icon in the text colour, beside a button's label. */
function Icon({ children }: { children: ReactNode }) {
  return (
    <svg
      className="toolbar-icon"
      viewBox="0 0 16 16"
      width="16"
      height="16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.3"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}
