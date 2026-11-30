// A modal dialog over the main window: Dictionaries, Settings and About.
// Rendered only while open; the rest of the window is inert behind it.
//
// It opens with focus on the element marked `data-autofocus`, if any (React's
// `autoFocus` runs before the dialog is shown, which moves focus again), and
// gives focus back to where it was when it closes. Dialogs may stack: one
// opened from inside another is rendered inside it.
//
// Esc, the × button and a click on the backdrop close it. A control inside
// that handles Esc itself (cancelling a rename, say) calls `preventDefault`
// on the key event, and the dialog stays open.
//
// A `resizable` dialog has a grip in its bottom-right corner. The dialog
// stays centred, so it grows by twice the drag, keeping the corner under the
// pointer. Its size is kept for the rest of the session.

import { PointerEvent, ReactNode, useEffect, useId, useRef } from "react";
import { strings } from "./strings";

interface Props {
  title: string;
  /** Extra class for the dialog's size. */
  className?: string;
  /** Resizable by the user, down to this size (px). */
  resizable?: { minWidth: number; minHeight: number };
  onClose(): void;
  children: ReactNode;
}

// Sizes the user gave resizable dialogs, by class, for this session.
const savedSizes = new Map<string, { width: number; height: number }>();

// Room kept between a resized dialog and the window's edges (px).
const EDGE = 16;

export function Dialog({ title, className, resizable, onClose, children }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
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
      const saved = resizable && savedSizes.get(className ?? "");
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

  // The size and pointer position a resize started from.
  const drag = useRef<{ x: number; y: number; width: number; height: number } | null>(null);
  const startResize = (e: PointerEvent<HTMLDivElement>) => {
    const dialog = ref.current;
    if (dialog === null || e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    const { width, height } = dialog.getBoundingClientRect();
    drag.current = { x: e.clientX, y: e.clientY, width, height };
  };
  const resize = (e: PointerEvent<HTMLDivElement>) => {
    const dialog = ref.current;
    const start = drag.current;
    if (dialog === null || start === null || !resizable) return;
    const clamp = (size: number, min: number, room: number) => Math.round(Math.max(min, Math.min(size, room - 2 * EDGE)));
    const width = clamp(start.width + 2 * (e.clientX - start.x), resizable.minWidth, window.innerWidth);
    const height = clamp(start.height + 2 * (e.clientY - start.y), resizable.minHeight, window.innerHeight);
    dialog.style.width = `${width}px`;
    dialog.style.height = `${height}px`;
    savedSizes.set(className ?? "", { width, height });
  };
  const endResize = () => {
    drag.current = null;
  };

  return (
    <dialog
      ref={ref}
      className={"dialog" + (className ? " " + className : "")}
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
      onMouseDown={(e) => (pressedBackdrop.current = e.target === ref.current)}
      onClick={(e) => {
        if (pressedBackdrop.current && e.target === ref.current) onClose();
      }}
    >
      <div className="dialog-body">
        <header className="dialog-header">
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
          onPointerDown={startResize}
          onPointerMove={resize}
          onPointerUp={endResize}
          onPointerCancel={endResize}
        />
      )}
    </dialog>
  );
}
