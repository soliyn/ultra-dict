// The Settings dialog (File > Settings…, the toolbar, Ctrl+,). One tab for
// now, Dictionaries; later settings get tabs of their own.

import { Dialog } from "./Dialog";
import { LibraryView } from "./LibraryView";
import { strings } from "./strings";

interface Props {
  /** Bumped when the library changes, so the dictionary list refetches. */
  libraryVersion: number;
  /** The library changed here: search results and articles are stale. */
  onChanged(): void;
  onClose(): void;
}

const TABS = [{ id: "dictionaries", label: strings.dictionaries }] as const;

export function SettingsDialog({ libraryVersion, onChanged, onClose }: Props) {
  const tab = TABS[0];
  return (
    <Dialog title={strings.settings} className="settings-dialog" onClose={onClose}>
      <div className="tabs" role="tablist">
        {TABS.map((t) => (
          <button
            key={t.id}
            id={`settings-tab-${t.id}`}
            className={"tab" + (t.id === tab.id ? " selected" : "")}
            role="tab"
            aria-selected={t.id === tab.id}
            aria-controls={`settings-panel-${t.id}`}
            tabIndex={t.id === tab.id ? 0 : -1}
          >
            {t.label}
          </button>
        ))}
      </div>
      <div
        id={`settings-panel-${tab.id}`}
        className="tab-panel"
        role="tabpanel"
        aria-labelledby={`settings-tab-${tab.id}`}
      >
        <LibraryView libraryVersion={libraryVersion} onChanged={onChanged} />
      </div>
    </Dialog>
  );
}
