// A dialog over the main window: Settings (modeless), About, and the small
// ones stacked on them. Rendered only while open.
//
// A modal dialog makes the rest of the window inert. It stays centred, and
// Esc, the × button and a click on the backdrop close it.
//
// A `modeless` one leaves the window usable: it floats at a position the
// user moves it to by its title bar, with no backdrop. Esc (while focus is in
// it) and × close it. Its position and size are kept across restarts in
// `localStorage`, under its class, and kept inside the window as it shrinks.
//
// It opens with focus on the element marked `data-autofocus`, if any (React's
// `autoFocus` runs before the dialog is shown, which moves focus again), and
// gives focus back to where it was when it closes. Changing `focusKey` while
// it is open focuses it again. Dialogs may stack: one opened from inside
// another is rendered inside it.
//
// A control inside that handles Esc itself (cancelling a rename, say) calls
// `preventDefault` on the key event, and the dialog stays open.
//
// A `resizable` dialog has a grip in its bottom-right corner. A modal one
// stays centred, so it grows by twice the drag, keeping the corner under the
// pointer; its size is kept for the rest of the session. A modeless one grows
// from its top-left corner.

import { PointerEvent, ReactNode, useEffect, useId, useLayoutEffect, useRef } from "react";
import { strings } from "./strings";

interface Props {
  title: string;
  /** Extra class for the dialog's size; also the key its size is kept under. */
  className?: string;
  /** Resizable by the user, down to this size (px). */
  resizable?: { minWidth: number; minHeight: number };
  /** Leave the window usable, and keep the position and size across restarts. */
  modeless?: boolean;
  /** Focus the dialog again when this changes. */
  focusKey?: unknown;
  onClose(): void;
  children: ReactNode;
}

interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

// Sizes the user gave resizable modal dialogs, by class, for this session.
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

function applyBox(dialog: HTMLElement, box: Box) {
  dialog.style.left = `${box.left}px`;
  dialog.style.top = `${box.top}px`;
  dialog.style.width = `${box.width}px`;
  dialog.style.height = `${box.height}px`;
}

/** Whether `target` is inside a dialog: the main window's shortcuts leave it alone. */
export function inDialog(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest("dialog") !== null;
}

export function Dialog({ title, className, resizable, modeless, focusKey, onClose, children }: Props) {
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
      if (modeless) {
        dialog.show();
        // At the default size (from CSS), centred, the first time.
        const rect = dialog.getBoundingClientRect();
        const centred = {
          left: (window.innerWidth - rect.width) / 2,
          top: (window.innerHeight - rect.height) / 2,
          width: rect.width,
          height: rect.height,
        };
        applyBox(dialog, fitBox(loadBox(key) ?? centred, resizable));
      } else {
        const saved = resizable && savedSizes.get(key);
        if (saved) {
          dialog.style.width = `${saved.width}px`;
          dialog.style.height = `${saved.height}px`;
        }
        dialog.showModal();
      }
      dialog.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    }
    return () => {
      // Once the dialog has gone; while a modal one is open, the rest is inert.
      const target = before.current;
      if (target instanceof HTMLElement && target.isConnected) target.focus();
      // What had focus went with this dialog (a removed item's button, say):
      // the dialog under this one takes it, so Esc still reaches it.
      else Array.from(document.querySelectorAll<HTMLDialogElement>("dialog[open]")).pop()?.focus();
    };
    // Shown once, at the size it opened with (later resizes set it directly).
  }, []);

  // Asked for again while open: bring focus back into it.
  const firstFocusKey = useRef(focusKey);
  useLayoutEffect(() => {
    if (focusKey === firstFocusKey.current) return;
    firstFocusKey.current = focusKey;
    const dialog = ref.current;
    if (dialog === null || dialog.contains(document.activeElement)) return;
    (dialog.querySelector<HTMLElement>("[data-autofocus]") ?? dialog).focus();
  }, [focusKey]);

  // A modeless dialog stays inside the window as it shrinks. Its saved box
  // stays what the user chose.
  useEffect(() => {
    if (!modeless) return;
    const onResize = () => {
      const dialog = ref.current;
      if (dialog === null) return;
      applyBox(dialog, fitBox(loadBox(key) ?? currentBox(dialog), resizable));
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [modeless, key, resizable]);

  // The box and pointer position a move or resize started from.
  const drag = useRef<{ x: number; y: number; box: Box; mode: "move" | "resize" } | null>(null);
  const startDrag = (e: PointerEvent<HTMLElement>, mode: "move" | "resize") => {
    const dialog = ref.current;
    if (dialog === null || e.button !== 0) return;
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
    if (modeless) {
      // Grows from the top-left corner, up to the window's edge.
      const width = Math.max(
        resizable.minWidth,
        Math.min(start.box.width + dx, window.innerWidth - EDGE - start.box.left),
      );
      const height = Math.max(
        resizable.minHeight,
        Math.min(start.box.height + dy, window.innerHeight - EDGE - start.box.top),
      );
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
    if (drag.current !== null && dialog !== null && modeless) saveBox(key, currentBox(dialog));
    drag.current = null;
  };

  return (
    <dialog
      ref={ref}
      className={"dialog" + (modeless ? " modeless" : "") + (className ? " " + className : "")}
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
      onMouseDown={(e) => (pressedBackdrop.current = !modeless && e.target === ref.current)}
      onClick={(e) => {
        if (pressedBackdrop.current && e.target === ref.current) onClose();
      }}
    >
      <div className="dialog-body">
        <header
          className="dialog-header"
          onPointerDown={
            modeless
              ? (e) => {
                  // The × button stays a button.
                  if (!(e.target instanceof Element && e.target.closest("button"))) startDrag(e, "move");
                }
              : undefined
          }
          onPointerMove={modeless ? moveDrag : undefined}
          onPointerUp={modeless ? endDrag : undefined}
          onPointerCancel={modeless ? endDrag : undefined}
        >
          <h1 id={titleId} className="dialog-title">
            {title}
          </h1>
          <button className="dialog-close" onClick={onClose} aria-label={strings.close} title={strings.close}>
            ×
          </button>
        </header>
        {children}
      </div>
      {resizable && (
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

function currentBox(dialog: HTMLElement): Box {
  const rect = dialog.getBoundingClientRect();
  return { left: rect.left, top: rect.top, width: rect.width, height: rect.height };
}
