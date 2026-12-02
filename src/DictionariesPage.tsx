// The Dictionaries dialog's Dictionaries page: the dictionaries in library
// order on the left, each with its icon (a filter box above; drag the grip
// to reorder, the checkbox to turn one on or off; the divider beside it sets
// its width), and the selected dictionary on the right: its status, "Allow
// scripts", Rename, Remove, and its information.

import { FormEvent, KeyboardEvent, PointerEvent, useEffect, useRef, useState } from "react";
import * as api from "./api";
import { DictionaryHtmlFrame } from "./ArticleView";
import { Dialog } from "./Dialog";
import { Library, NoticeBox } from "./LibraryPages";
import { iconUrl } from "./resources";
import { strings } from "./strings";

// The list's width as the user left it, for the rest of the session (px).
let savedListWidth = 260;
const MIN_LIST_WIDTH = 160;
// Room the panel keeps beside a widened list (px).
const MIN_PANEL_WIDTH = 280;
// One arrow-key step on the divider (px).
const WIDTH_STEP = 16;

export function DictionariesPage({ library }: { library: Library }) {
  const all = library.dictionaries ?? [];
  // The dictionaries whose name contains the filter text.
  const [filter, setFilter] = useState("");
  const needle = filter.trim().toLowerCase();
  const list = needle ? all.filter((d) => d.title.toLowerCase().includes(needle)) : all;
  // The selection, by id so that it survives refetches; the first one shown
  // until the user picks one, or if theirs is gone or filtered out.
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const selected = list.find((d) => d.id === selectedId) ?? list[0] ?? null;

  const splitRef = useRef<HTMLDivElement>(null);
  const [listWidth, setListWidth] = useState(savedListWidth);
  const resizeList = (width: number) => {
    const room = (splitRef.current?.clientWidth ?? Infinity) - MIN_PANEL_WIDTH;
    const clamped = Math.round(Math.max(MIN_LIST_WIDTH, Math.min(width, room)));
    savedListWidth = clamped;
    setListWidth(clamped);
  };

  if (library.dictionaries !== null && all.length === 0) {
    return (
      <section className="library">
        <NoticeBox notice={library.listNotice} onDismiss={library.dismissListNotice} />
        <p className="placeholder">{strings.noDictionariesYet}</p>
      </section>
    );
  }

  // After a removal, its neighbour below (or above, if it was last).
  const remove = (d: api.DictionaryInfo) => {
    const index = list.indexOf(d);
    const next = list[index + 1] ?? list[index - 1] ?? null;
    void library.change(() => api.removeDictionary(d.id)).then((ok) => ok && setSelectedId(next?.id ?? null));
  };

  return (
    <section className="library dictionaries-page">
      <NoticeBox notice={library.listNotice} onDismiss={library.dismissListNotice} />
      <div ref={splitRef} className="dictionaries-split">
        <div className="dictionary-column" style={{ width: listWidth }}>
          <input
            className="input dictionary-filter"
            type="search"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && filter !== "") {
                // Clears the filter; the next Esc closes the dialog.
                e.preventDefault();
                setFilter("");
              } else if (e.key === "ArrowDown" && selected !== null) {
                e.preventDefault();
                document.getElementById(rowId(selected.id))?.focus();
              }
            }}
            placeholder={strings.filterDictionaries}
            aria-label={strings.filterDictionaries}
            spellCheck={false}
            autoComplete="off"
          />
          {list.length === 0 ? (
            <p className="placeholder dictionary-no-match">{strings.noMatchingDictionaries}</p>
          ) : (
            <DictionaryList
              library={library}
              dictionaries={list}
              filtered={needle !== ""}
              selected={selected}
              onSelect={(d) => setSelectedId(d.id)}
            />
          )}
        </div>
        <Divider width={listWidth} onResize={resizeList} />
        {selected !== null && (
          <DictionaryPanel
            key={selected.id}
            library={library}
            dictionary={selected}
            onRemove={() => remove(selected)}
          />
        )}
      </div>
    </section>
  );
}

/**
 * The divider between the list and the panel: drag it, or focus it and use
 * left/right arrows, to set the list's width.
 */
function Divider({ width, onResize }: { width: number; onResize(width: number): void }) {
  const start = useRef<{ x: number; width: number } | null>(null);
  return (
    <div
      className="split-divider"
      role="separator"
      aria-orientation="vertical"
      aria-label={strings.resizeList}
      aria-valuenow={width}
      title={strings.resizeList}
      tabIndex={0}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        start.current = { x: e.clientX, width };
      }}
      onPointerMove={(e) => {
        if (start.current !== null) onResize(start.current.width + e.clientX - start.current.x);
      }}
      onPointerUp={() => (start.current = null)}
      onPointerCancel={() => (start.current = null)}
      onKeyDown={(e) => {
        if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
        e.preventDefault();
        e.stopPropagation();
        onResize(width + (e.key === "ArrowLeft" ? -WIDTH_STEP : WIDTH_STEP));
      }}
    />
  );
}

// ---------------------------------------------------------------------------
// The list

/** The id of dictionary `id`'s row, for focusing it from the filter box. */
function rowId(id: number): string {
  return `dictionary-row-${id}`;
}

interface ListProps {
  library: Library;
  /** The dictionaries shown: all, or those the filter matched. */
  dictionaries: api.DictionaryInfo[];
  /** Only some are shown: reordering is off, its target being unclear. */
  filtered: boolean;
  selected: api.DictionaryInfo | null;
  onSelect(d: api.DictionaryInfo): void;
}

/** A drag under way: the dictionary, and where it would land. */
interface Drag {
  id: number;
  /** Insertion point: before the row at this index (the length: at the end). */
  to: number;
}

// Pointer this close to the list's top or bottom edge scrolls it (px).
const SCROLL_ZONE = 28;
// Fastest scroll while dragging, per frame (px).
const SCROLL_STEP = 12;

/**
 * The dictionaries, in library order. ↑/↓ move the selection, Alt+↑/↓ move
 * the selected dictionary (unless filtered). Dragging uses pointer events rather than HTML
 * drag and drop, which Tauri's file-drop handling takes over on Windows.
 */
function DictionaryList({ library, dictionaries: list, filtered, selected, onSelect }: ListProps) {
  const { change, locked, progress } = library;
  const canReorder = !filtered && !locked;
  const listRef = useRef<HTMLOListElement>(null);
  const rowRefs = useRef(new Map<number, HTMLLIElement>());
  const [drag, setDrag] = useState<Drag | null>(null);
  // The pointer's latest height, for scrolling at the edges.
  const pointerY = useRef(0);

  const move = (d: api.DictionaryInfo, position: number) => {
    if (position < 0 || position >= list.length || position === list.indexOf(d)) return;
    void change(() => api.moveDictionary(d.id, position));
  };

  const focusRow = (d: api.DictionaryInfo) => rowRefs.current.get(d.id)?.focus();

  const onKeyDown = (e: KeyboardEvent, d: api.DictionaryInfo) => {
    if (e.target !== e.currentTarget) return; // the checkbox's own keys
    const index = list.indexOf(d);
    if (e.key === " " && !locked) {
      e.preventDefault();
      void change(() => api.setEnabled(d.id, !d.enabled));
      return;
    }
    let step = 0;
    if (e.key === "ArrowUp") step = -1;
    else if (e.key === "ArrowDown") step = 1;
    else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      const target = e.key === "Home" ? list[0] : list[list.length - 1];
      onSelect(target);
      focusRow(target);
      return;
    }
    if (step === 0 || e.ctrlKey || e.metaKey || e.shiftKey) return;
    e.preventDefault();
    // Alt+arrows move the dictionary; the history shortcut mustn't see them.
    e.stopPropagation();
    if (e.altKey) {
      if (canReorder) move(d, index + step);
      return;
    }
    const target = list[index + step];
    if (target) {
      onSelect(target);
      focusRow(target);
    }
  };

  /** The insertion point for a pointer at height `y`. */
  const dropIndex = (y: number) => {
    const index = list.findIndex((d) => {
      const rect = rowRefs.current.get(d.id)?.getBoundingClientRect();
      return rect !== undefined && y < rect.top + rect.height / 2;
    });
    return index < 0 ? list.length : index;
  };

  const startDrag = (e: PointerEvent, d: api.DictionaryInfo) => {
    if (e.button !== 0 || !canReorder) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    onSelect(d);
    pointerY.current = e.clientY;
    setDrag({ id: d.id, to: list.indexOf(d) });
  };
  const dragOver = (e: PointerEvent) => {
    if (drag === null) return;
    pointerY.current = e.clientY;
    const to = dropIndex(e.clientY);
    if (to !== drag.to) setDrag({ ...drag, to });
  };
  const endDrag = (drop: boolean) => {
    if (drag === null) return;
    setDrag(null);
    const d = list.find((x) => x.id === drag.id);
    if (!drop || d === undefined) return;
    // Taking the row out shifts the places after it up by one.
    const from = list.indexOf(d);
    move(d, drag.to > from ? drag.to - 1 : drag.to);
  };

  // A new selection with focus nowhere in particular (its predecessor was
  // removed): the selected row takes it.
  const selectedId = selected?.id;
  useEffect(() => {
    const active = document.activeElement;
    const lost = active === null || active === document.body || active instanceof HTMLDialogElement;
    if (selectedId !== undefined && lost) rowRefs.current.get(selectedId)?.focus();
  }, [selectedId]);

  // While dragging near the top or bottom edge, scroll that way.
  const dragging = drag !== null;
  useEffect(() => {
    if (!dragging) return;
    let frame = 0;
    const tick = () => {
      const el = listRef.current;
      if (el) {
        const { top, bottom } = el.getBoundingClientRect();
        const y = pointerY.current;
        const speed =
          y < top + SCROLL_ZONE
            ? -Math.min(1, (top + SCROLL_ZONE - y) / SCROLL_ZONE)
            : y > bottom - SCROLL_ZONE
              ? Math.min(1, (y - bottom + SCROLL_ZONE) / SCROLL_ZONE)
              : 0;
        if (speed !== 0) {
          el.scrollTop += speed * SCROLL_STEP;
          setDrag((prev) => (prev === null ? prev : { ...prev, to: dropIndex(y) }));
        }
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
    // Only `dragging` restarts it: `dropIndex` reads the rows as they are.
  }, [dragging]);

  return (
    <ol
      ref={listRef}
      className={"dictionary-list" + (dragging ? " dragging" : "")}
      role="listbox"
      aria-label={strings.dictionariesNode}
    >
      {list.map((d, index) => {
        const isSelected = d.id === selected?.id;
        const mark = statusMark(d, progress.get(d.id));
        // The line where the dragged row would land, unless that's where it is.
        const from = drag === null ? -1 : list.findIndex((x) => x.id === drag.id);
        const lands = drag !== null && drag.to !== from && drag.to !== from + 1;
        const dropLine = !lands
          ? ""
          : drag.to === index
            ? " drop-before"
            : drag.to === list.length && index === list.length - 1
              ? " drop-after"
              : "";
        return (
          <li
            key={d.id}
            id={rowId(d.id)}
            ref={(el) => {
              if (el) rowRefs.current.set(d.id, el);
              else rowRefs.current.delete(d.id);
            }}
            className={
              "dictionary-item" +
              (isSelected ? " selected" : "") +
              (d.enabled ? "" : " disabled") +
              (drag?.id === d.id ? " dragged" : "") +
              dropLine
            }
            role="option"
            aria-selected={isSelected}
            tabIndex={isSelected ? 0 : -1}
            onClick={() => onSelect(d)}
            onKeyDown={(e) => onKeyDown(e, d)}
          >
            <span
              className={"dictionary-grip" + (filtered ? " off" : "")}
              aria-hidden="true"
              title={filtered ? strings.reorderFilteredHint : strings.reorderHint}
              onPointerDown={(e) => startDrag(e, d)}
              onPointerMove={dragOver}
              onPointerUp={() => endDrag(true)}
              onPointerCancel={() => endDrag(false)}
            >
              <svg viewBox="0 0 10 16" width="10" height="16" fill="currentColor">
                {[3, 8, 13].flatMap((y) => [
                  <circle key={`a${y}`} cx="3" cy={y} r="1.3" />,
                  <circle key={`b${y}`} cx="7" cy={y} r="1.3" />,
                ])}
              </svg>
            </span>
            <input
              type="checkbox"
              checked={d.enabled}
              disabled={locked}
              onChange={(e) => void change(() => api.setEnabled(d.id, e.target.checked))}
              onClick={(e) => e.stopPropagation()}
              aria-label={strings.enabledLabel(d.title)}
              tabIndex={-1}
            />
            <DictionaryIcon dictionary={d} />
            <span className="dictionary-item-name">{d.title}</span>
            {mark !== null && (
              <span className={"dictionary-item-mark" + (mark.warning ? " warning" : "")} title={mark.title}>
                {mark.text}
              </span>
            )}
          </li>
        );
      })}
    </ol>
  );
}

/** The small status mark beside a name in the list, if any. */
/** A dictionary's icon at 16 px, or a neutral book when it has none (or it
 * won't load), so that the names stay aligned. */
function DictionaryIcon({ dictionary: d }: { dictionary: api.DictionaryInfo }) {
  const [failed, setFailed] = useState(false);
  if (d.hasIcon && !failed) {
    return (
      <img
        className="dictionary-icon"
        src={iconUrl(d.id)}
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

function statusMark(d: api.DictionaryInfo, progress: api.IndexingEvent | undefined) {
  const title = statusText(d, progress);
  switch (d.status) {
    case "ready":
      return null;
    case "indexing":
      return { text: progress ? `${percent(progress)}%` : "…", title, warning: false };
    default:
      return { text: "⚠", title, warning: true };
  }
}

function percent({ done, total }: api.IndexingEvent): number {
  return total > 0 ? Math.min(100, Math.floor((done / total) * 100)) : 0;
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

// ---------------------------------------------------------------------------
// The selected dictionary

interface PanelProps {
  library: Library;
  dictionary: api.DictionaryInfo;
  onRemove(): void;
}

function DictionaryPanel({ library, dictionary: d, onRemove }: PanelProps) {
  const { change, locked } = library;
  const [dialog, setDialog] = useState<"rename" | "remove" | null>(null);
  const status = statusText(d, library.progress.get(d.id));
  const broken = d.status === "error" || d.status === "missing";

  return (
    <div className="dictionary-panel">
      <h3 className="dictionary-panel-title">{d.title}</h3>
      <div className="dictionary-status-line">
        <span className={"library-status" + (broken ? " error" : "")}>
          {d.enabled ? status : strings.statusDisabled(status)}
        </span>
        {d.status === "indexing" && (
          <button
            className="button"
            onClick={() => void change(() => api.cancelIndexing(d.id))}
            disabled={locked}
            title={strings.stopIndexingHint}
          >
            {strings.stopIndexing}
          </button>
        )}
        {d.status === "missing" && (
          <button className="button" onClick={() => void library.relocate(d)} disabled={locked} title={strings.relocateHint}>
            {strings.relocate}
          </button>
        )}
        {(d.status === "needs_reindex" || d.status === "error") && (
          <button
            className="button"
            onClick={() => void change(() => api.reindexDictionary(d.id))}
            disabled={locked}
            title={strings.reindexHint}
          >
            {strings.reindex}
          </button>
        )}
      </div>
      <div className="dictionary-controls">
        <label className="checkbox-label" title={strings.allowScriptsHint}>
          <input
            type="checkbox"
            checked={d.allowScripts}
            disabled={locked}
            onChange={(e) => void change(() => api.setAllowScripts(d.id, e.target.checked))}
          />
          {strings.allowScripts}
        </label>
        <span className="toolbar-spacer" />
        <button className="button" onClick={() => setDialog("rename")} disabled={locked}>
          {strings.renameButton}
        </button>
        <button className="button" onClick={() => setDialog("remove")} disabled={locked}>
          {strings.removeButton}
        </button>
      </div>
      <DictionaryInformation dictionary={d} />
      {dialog === "rename" && (
        <RenameDialog
          dictionary={d}
          onRename={(name) => library.attempt(() => api.renameDictionary(d.id, name))}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === "remove" && (
        <RemoveDialog
          dictionary={d}
          onRemove={() => {
            setDialog(null);
            onRemove();
          }}
          onClose={() => setDialog(null)}
        />
      )}
    </div>
  );
}

/** What the library and the dictionary's own files tell about it. */
function DictionaryInformation({ dictionary: d }: { dictionary: api.DictionaryInfo }) {
  const [details, setDetails] = useState<api.DictionaryDetails | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Read again whenever the library's record of it changes (a reindex, say).
  useEffect(() => {
    let current = true;
    api
      .dictionaryDetails(d.id)
      .then((result) => {
        if (!current) return;
        setDetails(result);
        setError(null);
      })
      .catch((e) => current && setError(strings.detailsFailed(String(e))));
    return () => {
      current = false;
    };
  }, [d]);

  const rows: [string, string][] = [];
  const add = (label: string, value: string | null | undefined) => {
    if (value !== null && value !== undefined && value !== "") rows.push([label, value]);
  };
  add(strings.infoPath, d.path);
  if (details !== null) {
    add(strings.infoFileSize, details.fileSize === null ? null : formatSize(details.fileSize));
    add(strings.infoModified, details.fileModified === null ? null : new Date(details.fileModified).toLocaleString());
  }
  if (d.status === "ready") add(strings.infoHeadwords, d.headwordCount.toLocaleString("en"));
  if (d.title !== d.fileTitle) add(strings.infoFileTitle, d.fileTitle);
  const declared = details?.declared ?? null;
  if (declared !== null) {
    add(strings.infoFormat, declared.format);
    add(strings.infoRequiredVersion, declared.requiredVersion);
    add(strings.infoCreated, declared.created);
    add(strings.infoContentFormat, declared.contentFormat);
    add(strings.infoEncoding, declared.encoding);
    add(strings.infoCaseSensitive, declared.caseSensitiveKeys ? strings.yes : strings.no);
    add(strings.infoEncryption, strings.encryption[declared.encryption]);
    add(strings.infoStylesheet, declared.hasStylesheet ? strings.yes : strings.no);
  }

  return (
    <section className="dictionary-information">
      <h4 className="dictionary-information-title">{strings.dictionaryInformation}</h4>
      {error !== null && <p className="article-error">{error}</p>}
      {details?.unreadable && <p className="article-error">{strings.fileUnreadable(details.unreadable)}</p>}
      <dl className="info-list">
        {rows.map(([label, value]) => (
          <div key={label} className="info-row">
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
        {details !== null && details.companions.length > 0 && (
          <div className="info-row">
            <dt>{strings.infoResourceFiles}</dt>
            <dd>
              <ul className="info-files">
                {details.companions.map((file) => (
                  <li key={file.path}>
                    {fileName(file.path)}
                    {file.size !== null && <span className="info-muted"> · {formatSize(file.size)}</span>}
                  </li>
                ))}
              </ul>
            </dd>
          </div>
        )}
      </dl>
      {details?.description && (
        <>
          <h5 className="dictionary-information-subtitle">{strings.infoDescription}</h5>
          <DictionaryHtmlFrame title={strings.infoDescription} dictionaryId={d.id} html={details.description} />
        </>
      )}
      {declared !== null && declared.other.length > 0 && (
        <details className="info-other">
          <summary>{strings.infoOther}</summary>
          <dl className="info-list">
            {declared.other.map(([name, value]) => (
              <div key={name} className="info-row">
                <dt>{name}</dt>
                <dd>{value}</dd>
              </div>
            ))}
          </dl>
        </details>
      )}
    </section>
  );
}

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/** Bytes as people read them: "1.2 MB". */
function formatSize(bytes: number): string {
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toLocaleString("en", { maximumFractionDigits: digits })} ${units[unit]}`;
}

// ---------------------------------------------------------------------------
// Rename and Remove

interface RenameProps {
  dictionary: api.DictionaryInfo;
  /** Resolves to why the rename failed, or null. */
  onRename(name: string): Promise<string | null>;
  onClose(): void;
}

function RenameDialog({ dictionary: d, onRename, onClose }: RenameProps) {
  const [name, setName] = useState(d.title === d.fileTitle ? "" : d.title);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    void onRename(name).then((failure) => {
      setBusy(false);
      if (failure === null) onClose();
      else setError(strings.libraryChangeFailed(failure));
    });
  };

  return (
    <Dialog title={strings.renameTitle} className="small-dialog" onClose={onClose}>
      <form className="dialog-content" onSubmit={submit}>
        <input
          className="input"
          value={name}
          onChange={(e) => setName(e.target.value)}
          onFocus={(e) => e.target.select()}
          placeholder={d.fileTitle}
          aria-label={strings.renameLabel}
          spellCheck={false}
          data-autofocus
        />
        <p className="dialog-hint">{strings.renameHint}</p>
        {error !== null && (
          <p className="article-error" role="alert">
            {error}
          </p>
        )}
        <div className="dialog-actions">
          <button className="button" type="submit" disabled={busy}>
            {strings.rename}
          </button>
          <button className="button" type="button" onClick={onClose}>
            {strings.cancel}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

interface RemoveProps {
  dictionary: api.DictionaryInfo;
  onRemove(): void;
  onClose(): void;
}

function RemoveDialog({ dictionary: d, onRemove, onClose }: RemoveProps) {
  return (
    <Dialog title={strings.removeTitle} className="small-dialog" onClose={onClose}>
      <div className="dialog-content">
        <p className="dialog-message">{strings.removeQuestion(d.title)}</p>
        <p className="dialog-hint">{strings.removeHint}</p>
        <div className="dialog-actions">
          <button className="button danger" onClick={onRemove}>
            {strings.remove}
          </button>
          <button className="button" onClick={onClose} data-autofocus>
            {strings.cancel}
          </button>
        </div>
      </div>
    </Dialog>
  );
}
