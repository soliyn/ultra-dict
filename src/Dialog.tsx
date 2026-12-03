// A modal dialog over the main window: Settings, About, and the small ones
// stacked on them. Rendered only while open; the rest of the window is inert
// behind it.
//
// It opens with focus on the element marked `data-autofocus`, if any (React's
// `autoFocus` runs before the dialog is shown, which moves focus again), and
// gives focus back to where it was when it closes. Dialogs may stack: one
// opened from inside another is rendered inside it.
//
// Esc and the × button close it, and so does a click on the backdrop unless
// `backdropCloses` is false. A control inside that handles Esc itself
// (cancelling a rename, say) calls `preventDefault` on the key event, and the
// dialog stays open. `actions` go in the title bar, before ×.
//
// A `resizable` dialog has a grip in its bottom-right corner. Without
// `movable`, it stays centred, so it grows by twice the drag, keeping the
// corner under the pointer; its size is kept for the rest of the session.
//
// A `movable` one (Settings) is moved by its title bar and grows from its
// top-left corner. Its position and size are kept across restarts in
// `localStorage`, under its class, and fitted back inside a window that
// shrank. While `maximized`, it fills the window and can't be moved or
// resized; a double click on the title bar asks to toggle that
// (`onToggleMaximize`).

import { PointerEvent, ReactNode, useEffect, useId, useLayoutEffect, useRef } from "react";
import { strings } from "./strings";

interface Props {
  title: string;
  /** Extra class for the dialog's size; also the key its size is kept under. */
  className?: string;
  /** Resizable by the user, down to this size (px). */
  resizable?: { minWidth: number; minHeight: number };
  /** Moved by its title bar, with its position and size kept across restarts. */
  movable?: boolean;
  /** Filling the window (a movable dialog). */
  maximized?: boolean;
  onToggleMaximize?(): void;
  /** Whether a click on the backdrop closes it (default true). */
  backdropCloses?: boolean;
  /** Buttons in the title bar, before ×. */
  actions?: ReactNode;
  onClose(): void;
  children: ReactNode;
}

interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

// Sizes the user gave resizable dialogs that aren't movable, by class, for
// this session.
const savedSizes = new Map<string, { width: number; height: number }>();

// Room kept between a dialog and the window's edges (px).
const EDGE = 16;

const storageKey = (className: string) => `dialog-box:${className}`;

function loadBox(className: string): Box | null {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(storageKey(className)) ?? "null");
    if (typeof value !== "object" || value === null) return null;
    const box = value as Record<string, unknown>;
    const ok = ["left", "top", "width", "height"].every((k) => typeof box[k] === "number" && Number.isFinite(box[k]));
    return ok ? (value as Box) : null;
  } catch {
    return null;
  }
}

function saveBox(className: string, box: Box) {
  try {
    localStorage.setItem(storageKey(className), JSON.stringify(box));
  } catch {
    // Not kept, then.
  }
}

/** `box` moved and shrunk as needed to fit inside the window. */
function fitBox(box: Box, min: { minWidth: number; minHeight: number } | undefined): Box {
  const roomWidth = window.innerWidth - 2 * EDGE;
  const roomHeight = window.innerHeight - 2 * EDGE;
  const width = Math.round(Math.max(Math.min(box.width, roomWidth), Math.min(min?.minWidth ?? 0, roomWidth)));
  const height = Math.round(Math.max(Math.min(box.height, roomHeight), Math.min(min?.minHeight ?? 0, roomHeight)));
  const left = Math.round(Math.max(EDGE, Math.min(box.left, window.innerWidth - EDGE - width)));
  const top = Math.round(Math.max(EDGE, Math.min(box.top, window.innerHeight - EDGE - height)));
  return { left, top, width, height };
}

/** The whole window, less the margin. */
const fullBox = (): Box => ({
  left: EDGE,
  top: EDGE,
  width: window.innerWidth - 2 * EDGE,
  height: window.innerHeight - 2 * EDGE,
});

function applyBox(dialog: HTMLElement, box: Box) {
  dialog.style.left = `${box.left}px`;
  dialog.style.top = `${box.top}px`;
  dialog.style.width = `${box.width}px`;
  dialog.style.height = `${box.height}px`;
}

function currentBox(dialog: HTMLElement): Box {
  const rect = dialog.getBoundingClientRect();
  return { left: rect.left, top: rect.top, width: rect.width, height: rect.height };
}

/** The dialog at its default size (from CSS), centred. */
function centredBox(dialog: HTMLElement): Box {
  dialog.style.width = dialog.style.height = "";
  const { width, height } = dialog.getBoundingClientRect();
  return { left: (window.innerWidth - width) / 2, top: (window.innerHeight - height) / 2, width, height };
}

/** Whether `target` is inside a dialog: the main window's shortcuts leave it alone. */
export function inDialog(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest("dialog") !== null;
}

export function Dialog({
  title,
  className,
  resizable,
  movable,
  maximized = false,
  onToggleMaximize,
  backdropCloses = true,
  actions,
  onClose,
  children,
}: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const key = className ?? "";
  // A click closes the dialog only if it also started on the backdrop, so a
  // drag out of a text field doesn't.
  const pressedBackdrop = useRef(false);

  // Where focus was before the dialog opened.
  const before = useRef<Element | null>(null);

  useEffect(() => {
    const dialog = ref.current;
    if (dialog === null) return;
    // (React's development double-run finds it open already.)
    if (!dialog.open) {
      before.current = document.activeElement;
      const saved = !movable && resizable && savedSizes.get(key);
      if (saved) {
        dialog.style.width = `${saved.width}px`;
        dialog.style.height = `${saved.height}px`;
      }
      dialog.showModal();
      dialog.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    }
    return () => {
      // Once the dialog has gone; while it is open, the rest is inert.
      const target = before.current;
      if (target instanceof HTMLElement && target.isConnected) target.focus();
      // What had focus went with this dialog (a removed item's button, say):
      // the dialog under this one takes it, so Esc still reaches it.
      else Array.from(document.querySelectorAll<HTMLDialogElement>("dialog[open]")).pop()?.focus();
    };
    // Shown once, at the size it opened with (later resizes set it directly).
  }, []);

  // A movable dialog's box: the window while maximized, else the one kept
  // (the default the first time), fitted inside the window, also as the
  // window shrinks. The kept box stays what the user chose.
  useLayoutEffect(() => {
    const dialog = ref.current;
    if (!movable || dialog === null) return;
    const place = () => applyBox(dialog, maximized ? fullBox() : fitBox(loadBox(key) ?? centredBox(dialog), resizable));
    place();
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  }, [movable, maximized, key, resizable]);

  // The box and pointer position a move or resize started from.
  const drag = useRef<{ x: number; y: number; box: Box; mode: "move" | "resize" } | null>(null);
  const startDrag = (e: PointerEvent<HTMLElement>, mode: "move" | "resize") => {
    const dialog = ref.current;
    if (dialog === null || e.button !== 0 || maximized) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { x: e.clientX, y: e.clientY, box: currentBox(dialog), mode };
  };
  const moveDrag = (e: PointerEvent<HTMLElement>) => {
    const dialog = ref.current;
    const start = drag.current;
    if (dialog === null || start === null) return;
    const dx = e.clientX - start.x;
    const dy = e.clientY - start.y;
    if (start.mode === "move") {
      applyBox(dialog, fitBox({ ...start.box, left: start.box.left + dx, top: start.box.top + dy }, resizable));
      return;
    }
    if (!resizable) return;
    if (movable) {
      // Grows from the top-left corner, up to the window's edge.
      const room = (size: number, from: number, window: number) => Math.min(size, window - EDGE - from);
      const width = Math.max(resizable.minWidth, room(start.box.width + dx, start.box.left, window.innerWidth));
      const height = Math.max(resizable.minHeight, room(start.box.height + dy, start.box.top, window.innerHeight));
      applyBox(dialog, { ...start.box, width: Math.round(width), height: Math.round(height) });
      return;
    }
    const clamp = (size: number, min: number, room: number) =>
      Math.round(Math.max(min, Math.min(size, room - 2 * EDGE)));
    const width = clamp(start.box.width + 2 * dx, resizable.minWidth, window.innerWidth);
    const height = clamp(start.box.height + 2 * dy, resizable.minHeight, window.innerHeight);
    dialog.style.width = `${width}px`;
    dialog.style.height = `${height}px`;
    savedSizes.set(key, { width, height });
  };
  const endDrag = () => {
    const dialog = ref.current;
    if (drag.current !== null && dialog !== null && movable) saveBox(key, currentBox(dialog));
    drag.current = null;
  };

  // The title bar's buttons stay buttons: no drag, no double click.
  const onTitleBar = (e: { target: EventTarget }) => !(e.target instanceof Element && e.target.closest("button"));

  return (
    <dialog
      ref={ref}
      className={
        "dialog" + (movable ? " movable" : "") + (maximized ? " maximized" : "") + (className ? " " + className : "")
      }
      aria-labelledby={titleId}
      tabIndex={-1}
      // Esc is handled below, after the controls inside had their say.
      onCancel={(e) => e.preventDefault()}
      // Closed some other way (the webview's own close request).
      onClose={onClose}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.defaultPrevented) return;
        e.preventDefault();
        onClose();
      }}
      onMouseDown={(e) => (pressedBackdrop.current = backdropCloses && e.target === ref.current)}
      onClick={(e) => {
        if (pressedBackdrop.current && e.target === ref.current) onClose();
      }}
    >
      <div className="dialog-body">
        <header
          className="dialog-header"
          onPointerDown={movable ? (e) => onTitleBar(e) && startDrag(e, "move") : undefined}
          onPointerMove={movable ? moveDrag : undefined}
          onPointerUp={movable ? endDrag : undefined}
          onPointerCancel={movable ? endDrag : undefined}
          onDoubleClick={onToggleMaximize ? (e) => onTitleBar(e) && onToggleMaximize() : undefined}
        >
          <h1 id={titleId} className="dialog-title">
            {title}
          </h1>
          {actions}
          <button className="dialog-close" onClick={onClose} aria-label={strings.close} title={strings.close}>
            ×
          </button>
        </header>
        {children}
      </div>
      {resizable && !maximized && (
        <div
          className="dialog-grip"
          aria-hidden="true"
          onPointerDown={(e) => startDrag(e, "resize")}
          onPointerMove={moveDrag}
          onPointerUp={endDrag}
          onPointerCancel={endDrag}
        />
      )}
    </dialog>
  );
}
