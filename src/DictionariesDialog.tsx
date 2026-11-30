// The Dictionaries dialog (File > Dictionaries…, the toolbar, Ctrl+Shift+D):
// a searchable tree of pages on the left, the selected page on the right.
//
//   Sources
//     Files          add files and folders; rescan or forget folders
//   Dictionaries     the dictionaries and their settings
//
// The search keeps the pages whose title, controls (`strings.*Keywords`) or
// content (folder paths, dictionary names) match, with their parents. Where
// the content matched, the page lists only the matching rows.

import { KeyboardEvent, useRef, useState } from "react";
import { Dialog } from "./Dialog";
import { DictionariesPage, FilesPage, useLibrary } from "./LibraryPages";
import { strings } from "./strings";
import { TreeNode, TreeView, focusTree } from "./TreeView";

export type DictionariesPageId = "files" | "dictionaries";

interface Props {
  /** Bumped when the library changes, so the lists refetch. */
  libraryVersion: number;
  /** The library changed here: search results and articles are stale. */
  onChanged(): void;
  onClose(): void;
  /** The page to open on. */
  page: DictionariesPageId;
  /** The user chose a page (to open on it next time). */
  onPageChange(page: DictionariesPageId): void;
}

/** The page a tree node shows: a group shows its first page. */
const PAGE_OF: Record<string, DictionariesPageId> = {
  sources: "files",
  files: "files",
  dictionaries: "dictionaries",
};

const PAGE_TITLE: Record<DictionariesPageId, string> = {
  files: strings.filesNode,
  dictionaries: strings.dictionariesNode,
};

const GROUPS = ["sources"];

export function DictionariesDialog({ libraryVersion, onChanged, onClose, page, onPageChange }: Props) {
  const library = useLibrary(libraryVersion, onChanged);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<string>(page);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set(GROUPS));
  const searchRef = useRef<HTMLInputElement>(null);
  const treeRef = useRef<HTMLDivElement>(null);

  // --- search ---
  const q = query.trim().toLowerCase();
  const has = (text: string) => text.toLowerCase().includes(q);
  const allFolders = library.folders;
  const allDictionaries = library.dictionaries ?? [];
  const folderHits = q ? allFolders.filter((f) => has(f.path)) : [];
  const dictionaryHits = q ? allDictionaries.filter((d) => has(d.title) || has(d.fileTitle)) : [];
  const sourcesMatch = q === "" || has(strings.sourcesNode);
  const filesMatch =
    sourcesMatch || has(strings.filesNode) || strings.filesKeywords.some(has) || folderHits.length > 0;
  const dictionariesMatch =
    q === "" || has(strings.dictionariesNode) || strings.dictionariesKeywords.some(has) || dictionaryHits.length > 0;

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
  if (currentPage === "files") {
    content = <FilesPage library={library} folders={folderHits.length > 0 ? folderHits : allFolders} />;
  } else if (currentPage === "dictionaries") {
    const filtered = dictionaryHits.length > 0;
    content = (
      <DictionariesPage
        library={library}
        dictionaries={filtered ? dictionaryHits : allDictionaries}
        filtered={filtered}
      />
    );
  }

  return (
    <Dialog title={strings.dictionaries} className="dictionaries-dialog" onClose={onClose}>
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
                label={strings.dictionaries}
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
