// The main window's toolbar, across the top under the menu bar: history
// steps, the recent lookups, pop out, and Settings.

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
  onSettings(): void;
  /** The Settings shortcut, as shown in hints. */
  settingsShortcut: string;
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
      <button className="button" onClick={props.onSettings} title={strings.settingsHint(props.settingsShortcut)}>
        <Icon>
          <circle cx="8" cy="8" r="2" />
          <path d="M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4" />
          <circle cx="8" cy="8" r="4.5" />
        </Icon>
        {strings.settings}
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
