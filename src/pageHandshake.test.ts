import { describe, expect, test } from "vitest";
import { PageHandshake, type HandshakePort } from "./pageHandshake";

interface Word {
  seq: number;
  word: string;
}

/**
 * Fake events and commands: listening and `ready` answer only when the test
 * says so, paints run when the test says so, and every call is logged.
 */
function fakePage() {
  const log: string[] = [];
  let wordHandler: ((word: Word) => void) | null = null;
  let hideHandler: ((seq: number) => void) | null = null;
  const pending: { name: string; resolve(value?: unknown): void }[] = [];
  const paints: (() => void)[] = [];
  const wait = <T,>(name: string) => new Promise<T>((resolve) => pending.push({ name, resolve: resolve as never }));
  const port: HandshakePort<Word> = {
    onWord(handler) {
      log.push("listen word");
      wordHandler = handler;
      return wait<void>("listen word").then(() => () => void log.push("unlisten word"));
    },
    onHide(handler) {
      log.push("listen hide");
      hideHandler = handler;
      return wait<void>("listen hide").then(() => () => void log.push("unlisten hide"));
    },
    ready() {
      log.push("ready");
      return wait<Word | null>("ready");
    },
    present(seq) {
      log.push(`present ${seq}`);
      return Promise.resolve();
    },
    hide(seq) {
      log.push(`hide ${seq}`);
      return Promise.resolve();
    },
    openInMain(headword) {
      log.push(`open in main ${headword}`);
      return wait<void>("open in main");
    },
    afterPaint(callback) {
      paints.push(callback);
      return () => {
        const i = paints.indexOf(callback);
        if (i >= 0) paints.splice(i, 1);
      };
    },
  };
  const view = {
    show: (word: Word) => void log.push(`show ${word.word}`),
    blank: (blank: boolean) => void log.push(blank ? "blank" : "unblank"),
  };
  const handshake = new PageHandshake(port, view);
  /** Answers the open call named `name` with `value`, and lets the handshake react. */
  async function answer(name: string, value?: unknown) {
    const i = pending.findIndex((p) => p.name === name);
    if (i < 0) throw new Error(`no ${name} open`);
    pending.splice(i, 1)[0].resolve(value);
    await settle();
  }
  /** Lets the page paint once: runs the callbacks waiting for it. */
  function paint() {
    for (const callback of paints.splice(0)) callback();
  }
  return {
    handshake,
    port,
    log,
    answer,
    paint,
    sendWord: (word: Word) => wordHandler?.(word),
    sendHide: (seq: number) => hideHandler?.(seq),
    isOpen: (name: string) => pending.some((p) => p.name === name),
  };
}

/** Lets resolved promises run their callbacks. */
const settle = () => new Promise((resolve) => setTimeout(resolve));

describe("PageHandshake", () => {
  test("says the page is ready only once it listens for words", async () => {
    const page = fakePage();
    page.handshake.start();
    expect(page.log).toEqual(["listen word", "listen hide"]);
    expect(page.isOpen("ready")).toBe(false);

    await page.answer("listen word");
    expect(page.log).toContain("ready");
  });

  test("shows the word that waited while the page loaded", async () => {
    const page = fakePage();
    page.handshake.start();
    await page.answer("listen word");
    await page.answer("ready", { seq: 1, word: "cat" });
    expect(page.log.slice(-2)).toEqual(["unblank", "show cat"]);
  });

  test("ignores a word older than the one shown", async () => {
    const page = fakePage();
    page.handshake.start();
    await page.answer("listen word");
    page.sendWord({ seq: 2, word: "dog" });
    await page.answer("ready", { seq: 1, word: "cat" });
    page.sendWord({ seq: 1, word: "cat" });
    expect(page.log.filter((line) => line.startsWith("show"))).toEqual(["show dog"]);
  });

  test("ignores a hide for an older word", async () => {
    const page = fakePage();
    page.handshake.start();
    await page.answer("listen word");
    await page.answer("listen hide");
    page.sendWord({ seq: 1, word: "cat" });
    page.sendWord({ seq: 2, word: "dog" });
    page.sendHide(1);
    page.paint();
    page.paint();
    expect(page.log).not.toContain("blank");
    expect(page.log).not.toContain("hide 1");
  });

  test("blanks the page and lets it paint before asking Rust to hide", async () => {
    const page = fakePage();
    page.handshake.start();
    await page.answer("listen word");
    await page.answer("listen hide");
    page.sendWord({ seq: 1, word: "cat" });
    page.sendHide(1);
    expect(page.log[page.log.length - 1]).toBe("blank");
    expect(page.log).not.toContain("hide 1");

    page.paint();
    expect(page.log[page.log.length - 1]).toBe("hide 1");
  });

  test("the page's own hide names the word shown", async () => {
    const page = fakePage();
    page.handshake.start();
    await page.answer("listen word");
    page.sendWord({ seq: 3, word: "cat" });
    page.handshake.hide(page.handshake.shown);
    page.paint();
    expect(page.log.slice(-2)).toEqual(["blank", "hide 3"]);
  });

  test("a word arriving while the page blanks cancels the hide", async () => {
    const page = fakePage();
    page.handshake.start();
    await page.answer("listen word");
    await page.answer("listen hide");
    page.sendWord({ seq: 1, word: "cat" });
    page.sendHide(1);
    page.sendWord({ seq: 2, word: "dog" });
    page.paint();
    expect(page.log.filter((line) => line.startsWith("hide"))).toEqual([]);
    expect(page.log.slice(-2)).toEqual(["unblank", "show dog"]);
  });

  test("asks Rust to show the window once the word has rendered and painted", async () => {
    const page = fakePage();
    page.handshake.start();
    await page.answer("listen word");
    page.sendWord({ seq: 1, word: "cat" });
    page.paint();
    expect(page.log).not.toContain("present 1");

    page.handshake.rendered(1);
    expect(page.log).not.toContain("present 1");
    page.paint();
    expect(page.log[page.log.length - 1]).toBe("present 1");
  });

  test("doesn't present a word overtaken by a newer one or a hide", async () => {
    const page = fakePage();
    page.handshake.start();
    await page.answer("listen word");
    page.sendWord({ seq: 1, word: "cat" });
    page.handshake.rendered(1);
    page.sendWord({ seq: 2, word: "dog" });
    page.paint();
    page.handshake.rendered(2);
    page.handshake.hide(2);
    page.paint();
    expect(page.log.filter((line) => line.startsWith("present"))).toEqual([]);
    expect(page.log[page.log.length - 1]).toBe("hide 2");
  });

  test("opens the word in the main window, then hides the word shown when it asked", async () => {
    const page = fakePage();
    page.handshake.start();
    await page.answer("listen word");
    page.sendWord({ seq: 1, word: "cat" });
    const opened = page.handshake.openInMain("cat");
    expect(page.log[page.log.length - 1]).toBe("open in main cat");
    expect(page.log).not.toContain("blank");

    await page.answer("open in main");
    await opened;
    page.paint();
    expect(page.log.slice(-2)).toEqual(["blank", "hide 1"]);
  });

  test("a word arriving while the main window opens stays", async () => {
    const page = fakePage();
    page.handshake.start();
    await page.answer("listen word");
    page.sendWord({ seq: 1, word: "cat" });
    const opened = page.handshake.openInMain("cat");
    page.sendWord({ seq: 2, word: "dog" });
    await page.answer("open in main");
    await opened;
    page.paint();
    expect(page.log).not.toContain("blank");
    expect(page.log.filter((line) => line.startsWith("hide"))).toEqual([]);
  });

  test("a failed open in the main window rejects and leaves the word shown", async () => {
    const page = fakePage();
    page.port.openInMain = () => Promise.reject(new Error("no main window"));
    page.handshake.start();
    await page.answer("listen word");
    page.sendWord({ seq: 1, word: "cat" });
    await expect(page.handshake.openInMain("cat")).rejects.toThrow("no main window");
    page.paint();
    expect(page.log).not.toContain("blank");
  });

  test("never says ready once stopped before it listened", async () => {
    const page = fakePage();
    const stop = page.handshake.start();
    stop();
    await page.answer("listen word");
    await page.answer("listen hide");
    expect(page.log).not.toContain("ready");
    expect(page.log).toContain("unlisten word");
    expect(page.log).toContain("unlisten hide");
  });
});
