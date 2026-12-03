// Back/forward through the session history: the buttons, and the keyboard
// shortcuts and mouse buttons that do the same anywhere in the window.

import { useEffect, useRef } from "react";
import { inDialog } from "./Dialog";
import { strings } from "./strings";

// History shortcuts as each platform has them: Cmd+[ and Cmd+] on macOS
// (where Option+arrows move by word in text), Alt+arrows elsewhere. The
// keyboard's own Back and Forward keys work on all.
const IS_MAC = /Mac/i.test(navigator.platform);
const SHORTCUTS = IS_MAC ? { back: "⌘[", forward: "⌘]" } : { back: "Alt+←", forward: "Alt+→" };

/** The history step a key press asks for, if any. */
function historyKey(e: globalThis.KeyboardEvent): "back" | "forward" | null {
  if (e.key === "BrowserBack") return "back";
  if (e.key === "BrowserForward") return "forward";
  const modified = IS_MAC
    ? e.metaKey && !e.altKey && !e.ctrlKey && !e.shiftKey
    : e.altKey && !e.metaKey && !e.ctrlKey && !e.shiftKey;
  if (!modified) return null;
  if (e.key === (IS_MAC ? "[" : "ArrowLeft")) return "back";
  if (e.key === (IS_MAC ? "]" : "ArrowRight")) return "forward";
  return null;
}

/**
 * Calls `goBack`/`goForward` on the history shortcuts and the mouse's
 * back/forward buttons, anywhere in the window but a dialog (Settings, say,
 * where Alt+arrows belong to its controls). Handled here, the webview's
 * own history must not see them. (Article frames forward theirs to the
 * window; see ArticleView.)
 */
export function useHistoryKeys(goBack: () => void, goForward: () => void) {
  const latest = useRef({ goBack, goForward });
  useEffect(() => {
    latest.current = { goBack, goForward };
  });
  useEffect(() => {
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      const step = historyKey(e);
      if (step === null || inDialog(e.target)) return;
      e.preventDefault();
      latest.current[step === "back" ? "goBack" : "goForward"]();
    };
    const onMouse = (e: MouseEvent) => {
      if (e.button !== 3 && e.button !== 4) return;
      e.preventDefault();
      if (e.type === "mouseup") latest.current[e.button === 3 ? "goBack" : "goForward"]();
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("mousedown", onMouse);
    window.addEventListener("mouseup", onMouse);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("mousedown", onMouse);
      window.removeEventListener("mouseup", onMouse);
    };
  }, []);
}

interface Props {
  canGoBack: boolean;
  canGoForward: boolean;
  onBack: () => void;
  onForward: () => void;
}

/** The back and forward buttons. */
export function BackForward({ canGoBack, canGoForward, onBack, onForward }: Props) {
  return (
    <>
      <button
        className="button icon"
        onClick={onBack}
        disabled={!canGoBack}
        aria-label={strings.back}
        title={strings.backHint(SHORTCUTS.back)}
      >
        ←
      </button>
      <button
        className="button icon"
        onClick={onForward}
        disabled={!canGoForward}
        aria-label={strings.forward}
        title={strings.forwardHint(SHORTCUTS.forward)}
      >
        →
      </button>
    </>
  );
}
