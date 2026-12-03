// The Settings dialog (File > Settings…, the toolbar, Ctrl+, and, on the
// Dictionaries page, Ctrl+Shift+D): a modeless dialog with a searchable tree
// of pages on the left and the selected page on the right.
//
//   Sources
//     Files          add files and folders; rescan or forget folders
//   Dictionaries     the dictionaries and their settings
//
// The search keeps the pages whose title or controls (`strings.*Keywords`)
// match, with their parents. It matches what the settings are called, never
// their values: folder paths and dictionary names don't count.

import { KeyboardEvent, useEffect, useRef, useState } from "react";
import { Dialog } from "./Dialog";
import { DictionariesPage } from "./DictionariesPage";
import { FilesPage, useLibrary } from "./LibraryPages";
import { strings } from "./strings";
import { TreeNode, TreeView, focusTree } from "./TreeView";

export type SettingsPageId = "files" | "dictionaries";

/** A request to show the dialog, on a page or the one it is on. */
export interface SettingsRequest {
  page?: SettingsPageId;
}

interface Props {
  /** Bumped when the library changes, so the lists refetch. */
  libraryVersion: number;
  /** The library changed here: search results and articles are stale. */
  onChanged(): void;
  onClose(): void;
  /** The page to open on. */
  page: SettingsPageId;
  /** The user chose a page (to open on it next time). */
  onPageChange(page: SettingsPageId): void;
  /**
   * The latest request to show the dialog: a new one while it is open
   * focuses it, on its page if it names one.
   */
  request: SettingsRequest;
}

/** The page a tree node shows: a group shows its first page. */
const PAGE_OF: Record<string, SettingsPageId> = {
  sources: "files",
  files: "files",
  dictionaries: "dictionaries",
};

const PAGE_TITLE: Record<SettingsPageId, string> = {
  files: strings.filesNode,
  dictionaries: strings.dictionariesNode,
};

const GROUPS = ["sources"];

const RESIZABLE = { minWidth: 760, minHeight: 400 };

export function SettingsDialog({ libraryVersion, onChanged, onClose, page, onPageChange, request }: Props) {
  const library = useLibrary(libraryVersion, onChanged);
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
  const filesMatch =
    q === "" || has(strings.sourcesNode) || has(strings.filesNode) || strings.filesKeywords.some(has);
  const dictionariesMatch = q === "" || has(strings.dictionariesNode) || strings.dictionariesKeywords.some(has);

  const nodes: TreeNode[] = [];
  if (filesMatch) {
    nodes.push({ id: "sources", label: strings.sourcesNode, children: [{ id: "files", label: strings.filesNode }] });
  }
  if (dictionariesMatch) nodes.push({ id: "dictionaries", label: strings.dictionariesNode });

  // While searching, every match is shown.
  const shownExpanded = q ? new Set([...expanded, ...GROUPS]) : expanded;
  const visibleIds = nodes.flatMap((n) => [n.id, ...(shownExpanded.has(n.id) ? (n.children ?? []).map((c) => c.id) : [])]);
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

  return (
    <Dialog
      title={strings.settings}
      className="settings-dialog"
      // Room for the tree, the dictionary list and the selected one's panel.
      resizable={RESIZABLE}
      modeless
      focusKey={request}
      onClose={onClose}
    >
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
            data-autofocus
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
    </Dialog>
  );
}
