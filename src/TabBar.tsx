// The tab bar over the middle pane: "+" for a new tab, then the tabs, each
// with its × (a middle click closes it too). Too many to fit shrink to a
// minimum width, then the bar scrolls sideways. ←/→ move between the tabs
// while one has focus.

import { KeyboardEvent, useEffect } from "react";
import { strings } from "./strings";

export interface TabInfo {
  id: number;
  label: string;
  /** The Settings tab: drawn with a gear. */
  settings?: boolean;
}

interface Props {
  tabs: TabInfo[];
  activeId: number;
  /** The id of the panel each tab controls. */
  panelId(id: number): string;
  onActivate(id: number): void;
  onClose(id: number): void;
  onNew(): void;
  /** Shortcut hints for the "+" button. */
  newShortcut: string;
}

export const tabElementId = (id: number) => `tab-${id}`;

export function TabBar({ tabs, activeId, panelId, onActivate, onClose, onNew, newShortcut }: Props) {
  // The active tab stays in view (a new one, or one reached by Ctrl+Tab).
  useEffect(() => {
    document.getElementById(tabElementId(activeId))?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [activeId, tabs.length]);

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight" && e.key !== "Home" && e.key !== "End") return;
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    const at = tabs.findIndex((t) => t.id === activeId);
    let next = at;
    if (e.key === "ArrowLeft") next = Math.max(at - 1, 0);
    else if (e.key === "ArrowRight") next = Math.min(at + 1, tabs.length - 1);
    else if (e.key === "Home") next = 0;
    else next = tabs.length - 1;
    onActivate(tabs[next].id);
    document.getElementById(tabElementId(tabs[next].id))?.focus();
  };

  return (
    <div className="tab-bar">
      <button className="tab-new" onClick={onNew} aria-label={strings.newTab} title={strings.newTabHint(newShortcut)}>
        <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
          <path d="M8 3v10M3 8h10" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
        </svg>
      </button>
      <div className="tab-list" role="tablist" aria-label={strings.tabsLabel} onKeyDown={onKeyDown}>
        {tabs.map((tab) => {
          const active = tab.id === activeId;
          return (
            <div
              key={tab.id}
              id={tabElementId(tab.id)}
              className={"tab" + (active ? " active" : "")}
              role="tab"
              aria-selected={active}
              aria-controls={panelId(tab.id)}
              tabIndex={active ? 0 : -1}
              title={tab.label}
              onMouseDown={(e) => {
                // A middle click closes; it mustn't start the webview's autoscroll.
                if (e.button === 1) e.preventDefault();
              }}
              onClick={() => onActivate(tab.id)}
              onAuxClick={(e) => {
                if (e.button === 1) onClose(tab.id);
              }}
            >
              {tab.settings && (
                <svg className="tab-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                  <circle cx="8" cy="8" r="2.2" fill="none" stroke="currentColor" strokeWidth="1.3" />
                  <path
                    d="M8 1.8v2M8 12.2v2M1.8 8h2M12.2 8h2M3.6 3.6l1.4 1.4M11 11l1.4 1.4M3.6 12.4 5 11M11 5l1.4-1.4"
                    fill="none"
                    stroke="currentColor"
                    strokeWidth="1.3"
                    strokeLinecap="round"
                  />
                </svg>
              )}
              <span className="tab-label">{tab.label}</span>
              <button
                className="tab-close"
                tabIndex={-1}
                aria-label={strings.closeTab(tab.label)}
                title={strings.close}
                onClick={(e) => {
                  e.stopPropagation();
                  onClose(tab.id);
                }}
              >
                ×
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
}
