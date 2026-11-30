// The pages of the Dictionaries dialog (DictionariesDialog.tsx), over one
// shared state (`useLibrary`):
//
// - Files: add files and folders, and rescan or forget the folders.
// - Dictionaries: enable/disable, allow scripts, reorder, rename, remove,
//   reindex, stop and re-locate the dictionaries, with indexing progress.

import { FormEvent, KeyboardEvent, useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import * as api from "./api";
import { strings } from "./strings";

interface Notice {
  message: string;
  /** Shown as an alert; otherwise as plain information. */
  error: boolean;
}

/**
 * The library as the dialog's pages show and change it. Changes run one at
 * a time, so rapid clicks can't interleave.
 */
export function useLibrary(libraryVersion: number, onChanged: () => void) {
  const [dictionaries, setDictionaries] = useState<api.DictionaryInfo[] | null>(null);
  const [folders, setFolders] = useState<api.FolderInfo[]>([]);
  // The outcome of each page's last action (a failure, or what a folder
  // scan found), shown until dismissed or the page's next action.
  const [filesNotice, setFilesNotice] = useState<Notice | null>(null);
  const [listNotice, setListNotice] = useState<Notice | null>(null);
  // The add or scan under way: "file", "folder", or the rescanned folder's id.
  const [adding, setAdding] = useState<"file" | "folder" | number | null>(null);
  const [busy, setBusy] = useState(false);
  // How far the indexer has got, by dictionary id, for those it is on.
  const [progress, setProgress] = useState<ReadonlyMap<number, api.IndexingEvent>>(new Map());

  useEffect(() => {
    const unlisten = api.onIndexing((event) =>
      setProgress((prev) => {
        const next = new Map(prev);
        if (event.finished) next.delete(event.dictionaryId);
        else next.set(event.dictionaryId, event);
        return next;
      }),
    );
    return () => void unlisten.then((stop) => stop());
  }, []);

  useEffect(() => {
    let current = true;
    Promise.all([api.dictionaries(), api.folders()])
      .then(([list, folderList]) => {
        if (!current) return;
        setDictionaries(list);
        setFolders(folderList);
      })
      .catch((e) => {
        if (!current) return;
        const notice = { message: strings.loadDictionariesFailed(String(e)), error: true };
        setFilesNotice(notice);
        setListNotice(notice);
      });
    return () => {
      current = false;
    };
  }, [libraryVersion]);

  const listFailed = (message: string) => setListNotice({ message, error: true });

  /** Runs one change to a dictionary; its result replaces the listing. False if it failed. */
  const change = async (call: () => Promise<api.DictionaryInfo | api.DictionaryInfo[]>) => {
    setBusy(true);
    setListNotice(null);
    try {
      const result = await call();
      setDictionaries((prev) =>
        Array.isArray(result) ? result : (prev ?? []).map((d) => (d.id === result.id ? result : d)),
      );
      onChanged();
      return true;
    } catch (e) {
      listFailed(strings.libraryChangeFailed(String(e)));
      return false;
    } finally {
      setBusy(false);
    }
  };

  /**
   * Runs one add or scan. `run` resolves to the notice to show (null for
   * none), or to `undefined` if the user cancelled the picker.
   */
  const add = async (what: "file" | "folder" | number, run: () => Promise<Notice | null | undefined>) => {
    setAdding(what);
    setFilesNotice(null);
    let changed = false;
    try {
      const outcome = await run();
      if (outcome === undefined) return;
      changed = true;
      setFilesNotice(outcome);
    } catch (e) {
      // A scan may have added some dictionaries before it failed.
      changed = true;
      setFilesNotice({ message: strings.addFailed(String(e)), error: true });
    } finally {
      setAdding(null);
      if (changed) onChanged();
    }
  };

  const pickFile = () =>
    open({
      multiple: false,
      directory: false,
      filters: [{ name: strings.dictionaryFilter, extensions: ["mdx"] }],
    });

  return {
    dictionaries,
    folders,
    filesNotice,
    dismissFilesNotice: () => setFilesNotice(null),
    listNotice,
    dismissListNotice: () => setListNotice(null),
    adding,
    progress,
    /** An add, scan or change is under way: the others wait. */
    locked: adding !== null || busy,
    change,

    addFile: () =>
      add("file", async () => {
        const path = await pickFile();
        if (path === null) return undefined;
        await api.addFile(path);
        return null;
      }),

    addFolder: () =>
      add("folder", async () => {
        const path = await open({ multiple: false, directory: true });
        if (path === null) return undefined;
        return scanNotice(await api.addFolder(path));
      }),

    rescan: (folder: api.FolderInfo) => add(folder.id, async () => scanNotice(await api.rescanFolder(folder.id))),

    // Forgetting a folder changes no dictionary, so nothing else refetches.
    forget: async (folder: api.FolderInfo) => {
      setBusy(true);
      setFilesNotice(null);
      try {
        setFolders(await api.removeFolder(folder.id));
      } catch (e) {
        setFilesNotice({ message: strings.libraryChangeFailed(String(e)), error: true });
      } finally {
        setBusy(false);
      }
    },

    relocate: async (d: api.DictionaryInfo) => {
      let path: string | null;
      try {
        path = await pickFile();
      } catch (e) {
        listFailed(strings.libraryChangeFailed(String(e)));
        return;
      }
      if (path !== null) await change(() => api.relocateDictionary(d.id, path));
    },
  };
}

export type Library = ReturnType<typeof useLibrary>;

/** What a folder add or rescan found, as a notice. */
function scanNotice({ folder, added }: api.FolderScan): Notice {
  if (added.length === 0) return { message: strings.scanFoundNothing(folder.path), error: false };
  return { message: strings.scanAdded(added.length), error: false };
}

function NoticeBox({ notice, onDismiss }: { notice: Notice | null; onDismiss(): void }) {
  if (notice === null) return null;
  return (
    <div className={"notice" + (notice.error ? "" : " info")} role={notice.error ? "alert" : "status"}>
      <span>{notice.message}</span>
      <button className="notice-dismiss" onClick={onDismiss} aria-label={strings.dismiss}>
        ×
      </button>
    </div>
  );
}

interface FilesProps {
  library: Library;
  /** The folders to list: all, or those the search matched. */
  folders: api.FolderInfo[];
}

/** Sources > Files: add files and folders, and the folders added. */
export function FilesPage({ library, folders }: FilesProps) {
  const { adding, locked } = library;
  return (
    <section className="library">
      <div className="library-header">
        <button className="button" onClick={library.addFile} disabled={locked}>
          {adding === "file" ? strings.adding : strings.addFile}
        </button>
        <button className="button" onClick={library.addFolder} disabled={locked}>
          {adding === "folder" ? strings.scanning : strings.addFolder}
        </button>
      </div>
      <NoticeBox notice={library.filesNotice} onDismiss={library.dismissFilesNotice} />
      <h3 className="library-subtitle">{strings.folders}</h3>
      {folders.length === 0 && <p className="placeholder">{strings.noFolders}</p>}
      <ul className="library-list">
        {folders.map((folder) => (
          <li key={folder.id} className="library-row">
            <span className="library-folder-path" title={folder.path}>
              {folder.path}
            </span>
            <div className="library-actions">
              <button
                className="button"
                onClick={() => library.rescan(folder)}
                disabled={locked}
                title={strings.rescanHint}
              >
                {adding === folder.id ? strings.scanning : strings.rescan}
              </button>
              <button
                className="button"
                onClick={() => library.forget(folder)}
                disabled={locked}
                title={strings.forgetFolderHint}
              >
                {strings.forgetFolder}
              </button>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}

interface DictionariesProps {
  library: Library;
  /** The dictionaries to list: all, or those the search matched. */
  dictionaries: api.DictionaryInfo[];
  /** Only some are listed: moving one up or down would be ambiguous. */
  filtered: boolean;
}

/** Dictionaries: the library's dictionaries in search order. */
export function DictionariesPage({ library, dictionaries, filtered }: DictionariesProps) {
  const { change, locked, progress } = library;
  const all = library.dictionaries;
  const count = all?.length ?? 0;
  return (
    <section className="library">
      <NoticeBox notice={library.listNotice} onDismiss={library.dismissListNotice} />
      {all !== null && count === 0 && <p className="placeholder">{strings.noDictionariesYet}</p>}
      <ol className="library-list">
        {dictionaries.map((d) => {
          const index = all?.indexOf(d) ?? -1;
          return (
            <DictionaryRow
              key={d.id}
              dictionary={d}
              canMoveUp={!filtered && index > 0}
              canMoveDown={!filtered && index >= 0 && index < count - 1}
              busy={locked}
              progress={progress.get(d.id)}
              onEnabled={(enabled) => change(() => api.setEnabled(d.id, enabled))}
              onAllowScripts={(allow) => change(() => api.setAllowScripts(d.id, allow))}
              onReindex={() => change(() => api.reindexDictionary(d.id))}
              onStopIndexing={() => change(() => api.cancelIndexing(d.id))}
              onRelocate={() => void library.relocate(d)}
              onMove={(step) => change(() => api.moveDictionary(d.id, index + step))}
              onRename={(name) => change(() => api.renameDictionary(d.id, name))}
              onRemove={() => change(() => api.removeDictionary(d.id))}
            />
          );
        })}
      </ol>
    </section>
  );
}

interface RowProps {
  dictionary: api.DictionaryInfo;
  canMoveUp: boolean;
  canMoveDown: boolean;
  busy: boolean;
  /** The indexer's latest progress, while it is on this dictionary. */
  progress: api.IndexingEvent | undefined;
  onEnabled(enabled: boolean): void;
  onAllowScripts(allow: boolean): void;
  onReindex(): void;
  onStopIndexing(): void;
  onRelocate(): void;
  /** Moves the dictionary one place up (-1) or down (1). */
  onMove(step: -1 | 1): void;
  /** Resolves to whether the rename succeeded. */
  onRename(name: string): Promise<boolean>;
  onRemove(): void;
}

function DictionaryRow(props: RowProps) {
  const { dictionary: d, canMoveUp, canMoveDown, busy, progress, onEnabled, onReindex, onStopIndexing } = props;
  const { onAllowScripts, onRelocate, onMove, onRename, onRemove } = props;
  // The name being typed, while renaming.
  const [draft, setDraft] = useState<string | null>(null);
  const [confirmingRemove, setConfirmingRemove] = useState(false);

  const submitRename = (e: FormEvent) => {
    e.preventDefault();
    if (draft === null) return;
    void onRename(draft).then((ok) => ok && setDraft(null));
  };

  const status = statusText(d, progress);

  // Esc within the row cancels its rename or removal before it reaches the
  // dialog (which it would close).
  const cancelOnEscape = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || (draft === null && !confirmingRemove)) return;
    e.preventDefault();
    setDraft(null);
    setConfirmingRemove(false);
  };

  return (
    <li className={"library-row" + (d.enabled ? "" : " disabled")} onKeyDown={cancelOnEscape}>
      <input
        type="checkbox"
        className="library-enabled"
        checked={d.enabled}
        disabled={busy}
        onChange={(e) => onEnabled(e.target.checked)}
        aria-label={strings.enabledLabel(d.title)}
      />
      <div className="library-info">
        {draft === null ? (
          <div className="library-name" title={d.title !== d.fileTitle ? strings.originalTitle(d.fileTitle) : d.path}>
            {d.title}
          </div>
        ) : (
          <form className="library-rename" onSubmit={submitRename}>
            <input
              className="input"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              placeholder={d.fileTitle}
              aria-label={strings.renameLabel}
              title={strings.renameHint}
              autoFocus
              spellCheck={false}
            />
            <button className="button" type="submit" disabled={busy}>
              {strings.save}
            </button>
            <button className="button" type="button" onClick={() => setDraft(null)}>
              {strings.cancel}
            </button>
          </form>
        )}
        <div className={"library-status" + (d.status === "error" || d.status === "missing" ? " error" : "")}>
          {d.enabled ? status : strings.statusDisabled(status)}
        </div>
      </div>
      <label className="allow-scripts" title={strings.allowScriptsHint}>
        <input
          type="checkbox"
          checked={d.allowScripts}
          disabled={busy}
          onChange={(e) => onAllowScripts(e.target.checked)}
          aria-label={strings.allowScriptsLabel(d.title)}
        />
        {strings.allowScripts}
      </label>
      <div className="library-actions">
        {d.status === "indexing" && (
          <button className="button" onClick={onStopIndexing} disabled={busy} title={strings.stopIndexingHint}>
            {strings.stopIndexing}
          </button>
        )}
        {d.status === "missing" && (
          <button className="button" onClick={onRelocate} disabled={busy} title={strings.relocateHint}>
            {strings.relocate}
          </button>
        )}
        {(d.status === "needs_reindex" || d.status === "error") && (
          <button className="button" onClick={onReindex} disabled={busy} title={strings.reindexHint}>
            {strings.reindex}
          </button>
        )}
        <button
          className="button icon"
          onClick={() => onMove(-1)}
          disabled={busy || !canMoveUp}
          aria-label={strings.moveUp}
          title={strings.moveUp}
        >
          ↑
        </button>
        <button
          className="button icon"
          onClick={() => onMove(1)}
          disabled={busy || !canMoveDown}
          aria-label={strings.moveDown}
          title={strings.moveDown}
        >
          ↓
        </button>
        <button
          className="button"
          onClick={() => setDraft(d.title === d.fileTitle ? "" : d.title)}
          disabled={draft !== null}
        >
          {strings.rename}
        </button>
        {confirmingRemove ? (
          <>
            <button className="button danger" onClick={onRemove} disabled={busy} title={strings.removeHint} autoFocus>
              {strings.confirmRemove}
            </button>
            <button className="button" onClick={() => setConfirmingRemove(false)}>
              {strings.cancel}
            </button>
          </>
        ) : (
          <button className="button" onClick={() => setConfirmingRemove(true)}>
            {strings.remove}
          </button>
        )}
      </div>
    </li>
  );
}

function statusText(d: api.DictionaryInfo, progress: api.IndexingEvent | undefined): string {
  switch (d.status) {
    case "indexing":
      return progress ? strings.statusIndexing(progress.done, progress.total) : strings.statusWaiting;
    case "ready":
      return strings.statusReady(d.headwordCount);
    case "needs_reindex":
      return strings.statusNeedsReindex;
    case "missing":
      return strings.statusMissing(d.path);
    case "error":
      return strings.statusError(d.error ?? "");
  }
}
