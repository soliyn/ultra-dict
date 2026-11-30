// A modal dialog over the main window: Dictionaries, Settings and About. Rendered only
// while open; the rest of the window is inert behind it.
//
// It opens with focus on the element marked `data-autofocus`, if any (React's
// `autoFocus` runs before the dialog is shown, which moves focus again).
//
// Esc, the × button and a click on the backdrop close it. A control inside
// that handles Esc itself (cancelling a rename, say) calls `preventDefault`
// on the key event, and the dialog stays open.

import { ReactNode, useEffect, useId, useRef } from "react";
import { strings } from "./strings";

interface Props {
  title: string;
  /** Extra class for the dialog's size. */
  className?: string;
  onClose(): void;
  children: ReactNode;
}

export function Dialog({ title, className, onClose, children }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  // A click closes the dialog only if it also started on the backdrop, so a
  // drag out of a text field doesn't.
  const pressedBackdrop = useRef(false);

  useEffect(() => {
    const dialog = ref.current;
    if (dialog === null || dialog.open) return;
    dialog.showModal();
    dialog.querySelector<HTMLElement>("[data-autofocus]")?.focus();
  }, []);

  return (
    <dialog
      ref={ref}
      className={"dialog" + (className ? " " + className : "")}
      aria-labelledby={titleId}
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
    </dialog>
  );
}
