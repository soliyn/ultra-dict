// The page's side of the handshake between Rust and a window that shows one
// word at a time: the lookup window (src-tauri/src/lookup.rs) and the hover
// popup (src-tauri/src/hover/popup.rs), whose Rust side is
// src-tauri/src/handshake.rs.
//
// Words come numbered, newest highest. The page listens before it says it
// is ready, and `ready` answers with the word that waited meanwhile. Each
// word renders first; once it has painted, the page asks Rust to show the
// window (`present`), so the window never opens on the last word's article.
// To hide, the page blanks itself, lets that paint, then asks Rust to hide
// the window (`hide`), so it shows again blank. Events and calls for an
// older word than the latest are ignored, as Rust ignores the page's.
//
// `PageHandshake` holds the sequencing over a `HandshakePort` (the window's
// events and commands), so it is unit-tested without Tauri or React;
// `usePageHandshake` wires it into a page.

import { useCallback, useEffect, useRef, useState } from "react";

type Unlisten = () => void;

/** One window's events and commands, as `api.ts` has them. */
export interface HandshakePort<W extends { seq: number }> {
  /** Listens for the words Rust sends; resolves once listening. */
  onWord(handler: (word: W) => void): Promise<Unlisten>;
  /** Listens for Rust asking the page to hide word `seq`. */
  onHide(handler: (seq: number) => void): Promise<Unlisten>;
  /** Says the page listens; resolves to the word that waited, if any. */
  ready(): Promise<W | null>;
  /** Has Rust show the window on word `seq`. */
  present(seq: number): Promise<void>;
  /** Has Rust hide the window, blank, unless a newer word than `seq` came. */
  hide(seq: number): Promise<void>;
  /** Opens `headword` in the main window ("Open in main window"). */
  openInMain(headword: string): Promise<void>;
  /** Runs `callback` once what the page rendered has painted; returns a cancel. */
  afterPaint(callback: () => void): Unlisten;
}

/** What the handshake asks of the page. */
export interface HandshakeView<W> {
  /** Shows a new word (the page is unblanked just before). */
  show(word: W): void;
  /** Blanks the page, or shows its content again. */
  blank(blank: boolean): void;
}

export class PageHandshake<W extends { seq: number }> {
  private latest = 0;
  /** Cancels the present or hide waiting for a paint, if any. */
  private cancelPending: Unlisten | null = null;

  constructor(
    private readonly port: HandshakePort<W>,
    private readonly view: HandshakeView<W>,
  ) {}

  /** The sequence number of the latest word (0 before any). */
  get shown(): number {
    return this.latest;
  }

  /** Listens, then says the page is ready. Returns the function that stops listening. */
  start(): Unlisten {
    let active = true;
    const words = this.port.onWord((word) => this.show(word));
    void words
      .then(() => (active ? this.port.ready() : null))
      .then((waiting) => waiting && this.show(waiting))
      .catch(() => {});
    const hides = this.port.onHide((seq) => this.hide(seq));
    return () => {
      active = false;
      this.cancel();
      void words.then((stop) => stop()).catch(() => {});
      void hides.then((stop) => stop()).catch(() => {});
    };
  }

  /** Word `seq` has rendered: show the window once it has painted. */
  rendered(seq: number) {
    if (seq !== this.latest) return;
    this.wait(() => this.port.present(seq));
  }

  /** Blanks the page, then has Rust hide the window, if `seq` is still the latest word. */
  hide(seq: number) {
    if (seq !== this.latest) return;
    this.view.blank(true);
    this.wait(() => this.port.hide(seq));
  }

  /**
   * "Open in main window": opens `headword` there, then hides the word shown
   * now (a newer one arriving meanwhile stays). Rejects, leaving the word
   * shown, if it can't be opened.
   */
  async openInMain(headword: string) {
    const seq = this.latest;
    await this.port.openInMain(headword);
    this.hide(seq);
  }

  private show(word: W) {
    if (word.seq <= this.latest) return;
    this.latest = word.seq;
    this.cancel();
    this.view.blank(false);
    this.view.show(word);
  }

  /** Calls `command` after the next paint, unless something supersedes it first. */
  private wait(command: () => Promise<void>) {
    this.cancel();
    this.cancelPending = this.port.afterPaint(() => {
      this.cancelPending = null;
      command().catch(() => {});
    });
  }

  private cancel() {
    this.cancelPending?.();
    this.cancelPending = null;
  }
}

/** Runs `callback` after two animation frames: once the page has painted. */
export function afterPaint(callback: () => void): Unlisten {
  let frame = requestAnimationFrame(() => {
    frame = requestAnimationFrame(callback);
  });
  return () => cancelAnimationFrame(frame);
}

/**
 * A page's side of the handshake over `port` (stable across renders):
 * `onWord` gets each new word, `blank` says whether to render nothing,
 * `hide(seq)` hides the window if `seq` is still the latest word, which
 * `shown()` returns, and `openInMain(headword)` is "Open in main window"
 * (see `PageHandshake.openInMain`).
 */
export function usePageHandshake<W extends { seq: number }>(
  port: HandshakePort<W>,
  onWord: (word: W) => void,
): {
  blank: boolean;
  shown: () => number;
  hide: (seq: number) => void;
  openInMain: (headword: string) => Promise<void>;
} {
  const [blank, setBlank] = useState(true);
  // The word to present once React has rendered it.
  const [toPresent, setToPresent] = useState<number | null>(null);
  // The latest `onWord`, read when a word comes.
  const latestOnWord = useRef(onWord);
  latestOnWord.current = onWord;
  const [handshake] = useState(
    () =>
      new PageHandshake(port, {
        show: (word) => {
          latestOnWord.current(word);
          setToPresent(word.seq);
        },
        blank: setBlank,
      }),
  );

  useEffect(() => handshake.start(), [handshake]);
  useEffect(() => {
    if (toPresent !== null) handshake.rendered(toPresent);
  }, [handshake, toPresent]);

  const shown = useCallback(() => handshake.shown, [handshake]);
  const hide = useCallback((seq: number) => handshake.hide(seq), [handshake]);
  const openInMain = useCallback((headword: string) => handshake.openInMain(headword), [handshake]);
  return { blank, shown, hide, openInMain };
}
