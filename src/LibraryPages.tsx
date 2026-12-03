// The state the Settings dialog's library pages share (`useLibrary`), and its
// Files page: add files and folders, and rescan or forget the folders. The
// Dictionaries page is DictionariesPage.tsx.

import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import * as api from "./api";
import { strings } from "./strings";

export interface Notice {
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

  /**
   * Runs one change to a dictionary; its result replaces the listing.
   * Resolves to why it failed, or null.
   */
  const attempt = async (call: () => Promise<api.DictionaryInfo | api.DictionaryInfo[]>) => {
    setBusy(true);
    setListNotice(null);
    try {
      const result = await call();
      setDictionaries((prev) =>
        Array.isArray(result) ? result : (prev ?? []).map((d) => (d.id === result.id ? result : d)),
      );
      onChanged();
      return null;
    } catch (e) {
      return String(e);
    } finally {
      setBusy(false);
    }
  };

  /** Like `attempt`, but a failure shows on the page. Resolves to whether it worked. */
  const change = async (call: () => Promise<api.DictionaryInfo | api.DictionaryInfo[]>) => {
    const error = await attempt(call);
    if (error !== null) listFailed(strings.libraryChangeFailed(error));
    return error === null;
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
      filters: [{ name: strings.dictionaryFilter, extensions: ["mdx", "dsl", "dz", "lsa"] }],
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
    attempt,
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

export function NoticeBox({ notice, onDismiss }: { notice: Notice | null; onDismiss(): void }) {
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

/** Sources > Files: add files and folders, and the folders added. */
export function FilesPage({ library }: { library: Library }) {
  const { adding, folders, locked } = library;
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
