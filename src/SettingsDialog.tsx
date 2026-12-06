// Settings (File > Settings…, the toolbar, Ctrl+, and, on the Dictionaries
// page, Ctrl+Shift+D): a searchable tree of pages on the left and the
// selected page on the right (`SettingsPanel`). It shows as a modal dialog
// (`SettingsDialog`: moved and resized, or maximized, from its title bar) or
// docked in the main window as its last tab (`SettingsTabView`).
//
//   Sources
//     Files          add files and folders; rescan or forget folders
//   Dictionaries     the dictionaries and their settings
//   Interface        the system tray icon
//   Hotkeys          the clipboard hotkey
//
// The search keeps the pages whose title or controls (`strings.*Keywords`)
// match, with their parents. It matches what the settings are called, never
// their values: folder paths and dictionary names don't count.

import { KeyboardEvent, ReactNode, useEffect, useRef, useState } from "react";
import { Dialog } from "./Dialog";
import { DictionariesPage } from "./DictionariesPage";
import { HotkeysPage } from "./HotkeysPage";
import { InterfacePage } from "./InterfacePage";
import { FilesPage, useLibrary } from "./LibraryPages";
import { strings } from "./strings";
import { TreeNode, TreeView, focusTree } from "./TreeView";
import { useAppSettings } from "./useAppSettings";

export type SettingsPageId = "files" | "dictionaries" | "interface" | "hotkeys";

/** A request to show the dialog, on a page or the one it is on. */
export interface SettingsRequest {
  page?: SettingsPageId;
}

interface PanelProps {
  /** Bumped when the library changes, so the lists refetch. */
  libraryVersion: number;
  /** The library changed here: search results and articles are stale. */
  onChanged(): void;
  /** The page to open on. */
  page: SettingsPageId;
  /** The user chose a page (to open on it next time). */
  onPageChange(page: SettingsPageId): void;
  /** The latest request to show Settings: a new one shows its page, if it names one. */
  request: SettingsRequest;
}

/** The page a tree node shows: a group shows its first page. */
const PAGE_OF: Record<string, SettingsPageId> = {
  sources: "files",
  files: "files",
  dictionaries: "dictionaries",
  interface: "interface",
  hotkeys: "hotkeys",
};

const PAGE_TITLE: Record<SettingsPageId, string> = {
  files: strings.filesNode,
  dictionaries: strings.dictionariesNode,
  interface: strings.interfaceNode,
  hotkeys: strings.hotkeysNode,
};

const GROUPS = ["sources"];

const RESIZABLE = { minWidth: 760, minHeight: 400 };

interface DialogProps extends PanelProps {
  maximized: boolean;
  onToggleMaximize(): void;
  /** "Open in main window": dock Settings as a tab. */
  onDock(): void;
  onClose(): void;
}

/** Settings as a modal dialog over the window. */
export function SettingsDialog({ maximized, onToggleMaximize, onDock, onClose, ...panel }: DialogProps) {
  return (
    <Dialog
      title={strings.settings}
      className="settings-dialog"
      // Room for the tree, the dictionary list and the selected one's panel.
      resizable={RESIZABLE}
      movable
      maximized={maximized}
      onToggleMaximize={onToggleMaximize}
      // A stray click mustn't close a large dialog.
      backdropCloses={false}
      actions={
        <>
          <TitleButton label={strings.openInMainWindow} onClick={onDock}>
            <rect x="2.5" y="3" width="11" height="10" rx="1" />
            <path d="M2.5 6h11M8 8.5v3M6.5 10l1.5 1.5L9.5 10" />
          </TitleButton>
          <TitleButton label={maximized ? strings.restore : strings.maximize} onClick={onToggleMaximize}>
            {maximized ? (
              <>
                <rect x="3" y="5.5" width="7.5" height="7.5" rx="0.5" />
                <path d="M5.5 5.5V3h7.5v7.5h-2.5" />
              </>
            ) : (
              <rect x="3" y="3" width="10" height="10" rx="0.5" />
            )}
          </TitleButton>
        </>
      }
      onClose={onClose}
    >
      <SettingsPanel {...panel} autoFocus />
    </Dialog>
  );
}

interface TabProps extends PanelProps {
  /** "Open as dialog": take Settings out of the tabs. */
  onUndock(): void;
}

/** Settings docked in the main window, as a tab's content. */
export function SettingsTabView({ onUndock, ...panel }: TabProps) {
  return (
    <div className="settings-tab">
      <header className="settings-tab-header">
        <h1 className="settings-tab-title">{strings.settings}</h1>
        <button className="button" onClick={onUndock}>
          {strings.openAsDialog}
        </button>
      </header>
      <SettingsPanel {...panel} />
    </div>
  );
}

/** A 16px line icon button in a dialog's title bar. */
function TitleButton({ label, onClick, children }: { label: string; onClick(): void; children: ReactNode }) {
  return (
    <button className="dialog-close dialog-action" onClick={onClick} aria-label={label} title={label}>
      <svg
        viewBox="0 0 16 16"
        width="16"
        height="16"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.2"
        strokeLinecap="round"
        strokeLinejoin="round"
        aria-hidden="true"
      >
        {children}
      </svg>
    </button>
  );
}

/** The tree of pages and the selected page. */
function SettingsPanel({
  libraryVersion,
  onChanged,
  page,
  onPageChange,
  request,
  autoFocus = false,
}: PanelProps & { autoFocus?: boolean }) {
  const library = useLibrary(libraryVersion, onChanged);
  const appSettings = useAppSettings();
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<string>(page);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set(GROUPS));
  const searchRef = useRef<HTMLInputElement>(null);
  const treeRef = useRef<HTMLDivElement>(null);

  // Asked for a page while open: show it, clearing a search that hides it.
  const firstRequest = useRef(request);
  useEffect(() => {
    if (request === firstRequest.current || request.page === undefined) return;
    setSelected(request.page);
    setQuery("");
  }, [request]);

  // --- search ---
  const q = query.trim().toLowerCase();
  const has = (text: string) => text.toLowerCase().includes(q);
  const filesMatch = q === "" || has(strings.sourcesNode) || has(strings.filesNode) || strings.filesKeywords.some(has);
  const dictionariesMatch = q === "" || has(strings.dictionariesNode) || strings.dictionariesKeywords.some(has);
  const interfaceMatch = q === "" || has(strings.interfaceNode) || strings.interfaceKeywords.some(has);
  const hotkeysMatch = q === "" || has(strings.hotkeysNode) || strings.hotkeysKeywords.some(has);

  const nodes: TreeNode[] = [];
  if (filesMatch) {
    nodes.push({ id: "sources", label: strings.sourcesNode, children: [{ id: "files", label: strings.filesNode }] });
  }
  if (dictionariesMatch) nodes.push({ id: "dictionaries", label: strings.dictionariesNode });
  if (interfaceMatch) nodes.push({ id: "interface", label: strings.interfaceNode });
  if (hotkeysMatch) nodes.push({ id: "hotkeys", label: strings.hotkeysNode });

  // While searching, every match is shown.
  const shownExpanded = q ? new Set([...expanded, ...GROUPS]) : expanded;
  const visibleIds = nodes.flatMap((n) => [
    n.id,
    ...(shownExpanded.has(n.id) ? (n.children ?? []).map((c) => c.id) : []),
  ]);
  // The selected node, or the first match if the search hid it.
  const current = visibleIds.includes(selected) ? selected : (visibleIds[0] ?? null);
  const currentPage = current === null ? null : PAGE_OF[current];

  const select = (id: string) => {
    setSelected(id);
    onPageChange(PAGE_OF[id]);
  };

  const toggle = (id: string) => {
    if (q) return; // all open while searching
    const next = new Set(expanded);
    if (next.has(id)) {
      next.delete(id);
      // The selection mustn't disappear into the collapsed node.
      const group = nodes.find((n) => n.id === id);
      if (group?.children?.some((c) => c.id === selected)) setSelected(id);
    } else next.add(id);
    setExpanded(next);
  };

  const onSearchKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      focusTree(treeRef.current);
    } else if (e.key === "Escape" && query !== "") {
      // Clears the search; the next Esc closes the dialog.
      e.preventDefault();
      setQuery("");
    }
  };

  let content = null;
  if (currentPage === "files") content = <FilesPage library={library} />;
  else if (currentPage === "dictionaries") content = <DictionariesPage library={library} />;
  else if (currentPage === "interface") content = <InterfacePage appSettings={appSettings} />;
  else if (currentPage === "hotkeys") content = <HotkeysPage appSettings={appSettings} />;

  return (
    <div className="settings-layout">
      <nav className="settings-nav">
        <input
          ref={searchRef}
          className="input settings-search"
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={onSearchKeyDown}
          placeholder={strings.searchSettings}
          aria-label={strings.searchSettings}
          spellCheck={false}
          autoComplete="off"
          data-autofocus={autoFocus || undefined}
        />
        <div ref={treeRef} className="settings-tree">
          {nodes.length === 0 ? (
            <p className="placeholder settings-no-match">{strings.noMatchingSettings}</p>
          ) : (
            <TreeView
              nodes={nodes}
              label={strings.settings}
              selected={current}
              onSelect={select}
              expanded={shownExpanded}
              onToggle={toggle}
              onExitTop={() => searchRef.current?.focus()}
            />
          )}
        </div>
      </nav>
      <section className="settings-page" aria-labelledby="settings-page-title">
        {currentPage !== null && (
          <>
            <h2 id="settings-page-title" className="settings-page-title">
              {PAGE_TITLE[currentPage]}
            </h2>
            {content}
          </>
        )}
      </section>
    </div>
  );
}
