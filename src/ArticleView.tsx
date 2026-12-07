// The article area: every dictionary's entries for one headword, each
// dictionary in its own sandboxed iframe (docs/spec-v1.md, "Rendering").
//
// Each dictionary's section collapses by its header, and "Expand all" and
// "Collapse all" sit by the headword, which stays at the top of the pane. A
// collapsed section keeps its frame loaded (and measured), only out of
// sight. Each word opens with every section expanded.
//
// In the main window, the article's dictionaries are also listed in a
// sidebar the caller provides (`dictionaryList`): choosing one expands its
// section and scrolls it to the top, and the one at the top is marked as
// the pane scrolls.

import { type ReactNode, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import * as api from "./api";
import { DictionaryIcon } from "./DictionaryIcon";
import { anchorTarget, entryLink } from "./links";
import { RESOURCE_BASE, resolveResources } from "./resources";
import { playSound, soundPath } from "./sound";
import { strings } from "./strings";

interface Props {
  headword: string;
  /** Bumped when the library changes, so the article is fetched again. */
  libraryVersion: number;
  /** An entry link (`entry://word`) in the article was followed. */
  onOpenEntry: (word: string) => void;
  /** Where to list the article's dictionaries, and which have icons. */
  dictionaryList?: { target: HTMLElement; icons: ReadonlySet<number> };
  /** What to show when no dictionary has the word (a plain notice by default). */
  noArticle?: (headword: string) => ReactNode;
}

type Loaded = { headword: string } & ({ article: api.Article } | { error: string });

export function ArticleView({ headword, libraryVersion, onOpenEntry, dictionaryList, noArticle }: Props) {
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [settingError, setSettingError] = useState<string | null>(null);
  const { onLink, soundError, setSoundError } = useFrameLinks(onOpenEntry);

  useEffect(() => {
    let current = true; // responses for an older headword are dropped
    api
      .article(headword)
      .then((article) => current && setLoaded({ headword, article }))
      .catch((e) => current && setLoaded({ headword, error: String(e) }));
    return () => {
      current = false;
    };
  }, [headword, libraryVersion]);

  useEffect(() => setSoundError(null), [headword]);

  // The dictionaries whose sections are collapsed, for the word they were
  // collapsed on: another word starts with all expanded.
  const [collapsed, setCollapsed] = useState<{ headword: string; ids: ReadonlySet<number> }>({
    headword,
    ids: new Set(),
  });
  const collapsedIds = collapsed.headword === headword ? collapsed.ids : NONE;
  const setCollapsedIds = (ids: ReadonlySet<number>) => setCollapsed({ headword, ids });
  const toggleSection = (id: number) => {
    const ids = new Set(collapsedIds);
    if (!ids.delete(id)) ids.add(id);
    setCollapsedIds(ids);
  };

  // The setting only changes how sections render, so update them in place
  // rather than refetching the article.
  const setAllowScripts = (dictionaryId: number, allow: boolean) => {
    setSettingError(null);
    api
      .setAllowScripts(dictionaryId, allow)
      .then((info) =>
        setLoaded((prev) => {
          if (prev === null || "error" in prev) return prev;
          const sections = prev.article.sections.map((s) =>
            s.dictionaryId === info.id ? { ...s, allowScripts: info.allowScripts } : s,
          );
          return { ...prev, article: { ...prev.article, sections } };
        }),
      )
      .catch((e) => setSettingError(strings.settingFailed(String(e))));
  };

  // Where redirects led: in the heading when every section went to the same
  // word, else in each redirected section's header.
  const sections = loaded !== null && "article" in loaded ? loaded.article.sections : [];
  const firstRedirect = sections[0]?.redirect ?? null;
  const commonRedirect = sections.every((s) => s.redirect === firstRedirect) ? firstRedirect : null;
  const shownHeadword = loaded?.headword ?? headword;
  const allCollapsed = sections.every((s) => collapsedIds.has(s.dictionaryId));
  const allExpanded = sections.every((s) => !collapsedIds.has(s.dictionaryId));

  // --- the dictionary list: jump to a section, and mark the one at the top ---
  const articleRef = useRef<HTMLElement>(null);
  const topRef = useRef<HTMLDivElement>(null);
  const sectionRefs = useRef(new Map<number, HTMLElement>());
  const [active, setActive] = useState<number | null>(null);
  // The section last jumped to, kept marked while the pane can't scroll it
  // to the top (it is near the end), until the user scrolls away.
  const jumped = useRef<number | null>(null);
  const [jumpTo, setJumpTo] = useState<{ id: number } | null>(null);
  const jump = (id: number) => {
    if (collapsedIds.has(id)) {
      const ids = new Set(collapsedIds);
      ids.delete(id);
      setCollapsedIds(ids);
    }
    // Scrolled once the section has expanded.
    setJumpTo({ id });
  };
  // The pane that scrolls, and where its pinned headword row ends.
  const scroller = () => articleRef.current?.closest<HTMLElement>(".article-pane") ?? null;
  const topEdge = (pane: HTMLElement) =>
    topRef.current?.getBoundingClientRect().bottom ?? pane.getBoundingClientRect().top;
  const spy = useCallback(() => {
    const pane = articleRef.current?.closest<HTMLElement>(".article-pane");
    if (!pane) return;
    const edge = (topRef.current?.getBoundingClientRect().bottom ?? pane.getBoundingClientRect().top) + 1;
    const atEnd = pane.scrollTop + pane.clientHeight >= pane.scrollHeight - 1;
    if (atEnd && jumped.current !== null && sectionRefs.current.has(jumped.current)) {
      setActive(jumped.current);
      return;
    }
    jumped.current = null;
    let current: number | null = null;
    for (const [id, element] of sectionRefs.current) {
      if (current === null || element.getBoundingClientRect().top <= edge + SECTION_GAP) current = id;
    }
    setActive(current);
  }, []);
  // Marked afresh whenever the article or its collapsed sections change (a
  // jump in the same render keeps its mark: it comes after).
  useLayoutEffect(() => {
    jumped.current = null;
    spy();
  }, [loaded, collapsedIds, spy]);
  useLayoutEffect(() => {
    if (jumpTo === null) return;
    const pane = scroller();
    const section = sectionRefs.current.get(jumpTo.id);
    if (!pane || !section) return;
    jumped.current = jumpTo.id;
    pane.scrollTop += section.getBoundingClientRect().top - topEdge(pane) - SECTION_GAP;
    spy();
    // (Only on a new jump: a fresh object each time.)
  }, [jumpTo]);
  // And as the pane scrolls.
  useEffect(() => {
    const pane = scroller();
    if (!pane || dictionaryList === undefined) return;
    // (Listed afresh: its tab may just have become the active one.)
    spy();
    pane.addEventListener("scroll", spy, { passive: true });
    return () => pane.removeEventListener("scroll", spy);
  }, [spy, dictionaryList]);

  // Until the new article arrives, keep showing the previous one rather than
  // flashing an empty pane.
  return (
    <article className="article" ref={articleRef}>
      <div className="article-top" ref={topRef}>
        <h1 className="article-headword">
          {commonRedirect === null ? shownHeadword : strings.redirect(shownHeadword, commonRedirect)}
        </h1>
        {sections.length >= 2 && (
          <div className="article-top-actions">
            <button className="button" onClick={() => setCollapsedIds(NONE)} disabled={allExpanded}>
              {strings.expandAll}
            </button>
            <button
              className="button"
              onClick={() => setCollapsedIds(new Set(sections.map((s) => s.dictionaryId)))}
              disabled={allCollapsed}
            >
              {strings.collapseAll}
            </button>
          </div>
        )}
      </div>
      {loaded !== null && "article" in loaded && loaded.article.seeAlso.length > 0 && (
        <div className="see-also">
          <span>{strings.seeAlso}</span>
          <ul className="word-links">
            {loaded.article.seeAlso.map((word) => (
              <li key={word}>
                <button className="word-link" onClick={() => onOpenEntry(word)}>
                  {word}
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
      {settingError !== null && <p className="article-error">{settingError}</p>}
      {loaded === null ? null : "error" in loaded ? (
        <p className="article-error">{strings.articleFailed(loaded.error)}</p>
      ) : loaded.article.sections.length === 0 ? (
        (noArticle?.(headword) ?? <p className="placeholder">{strings.noArticle}</p>)
      ) : (
        loaded.article.sections.map((section) => {
          const open = !collapsedIds.has(section.dictionaryId);
          const bodyId = `article-section-${section.dictionaryId}`;
          return (
            <section
              className="article-section"
              key={section.dictionaryId}
              ref={(element) => {
                const id = section.dictionaryId;
                if (element) sectionRefs.current.set(id, element);
                else sectionRefs.current.delete(id);
              }}
            >
              <header className="article-section-header">
                <h2 className="article-dictionary">
                  <button
                    className="article-section-toggle"
                    aria-expanded={open}
                    aria-controls={bodyId}
                    onClick={() => toggleSection(section.dictionaryId)}
                  >
                    <span className={"chevron" + (open ? " open" : "")} aria-hidden="true" />
                    {section.dictionaryTitle}
                    {commonRedirect === null && section.redirect !== null && (
                      <span className="article-section-redirect">
                        {strings.redirect(shownHeadword, section.redirect)}
                      </span>
                    )}
                  </button>
                </h2>
                {section.error === null && (
                  <label className="allow-scripts" title={strings.allowScriptsHint}>
                    <input
                      type="checkbox"
                      checked={section.allowScripts}
                      onChange={(e) => setAllowScripts(section.dictionaryId, e.target.checked)}
                    />
                    {strings.allowScripts}
                  </label>
                )}
              </header>
              {/* Collapsed, the frame stays loaded at its width, so its height
                stays current; it is only clipped away and out of reach. */}
              <div id={bodyId} className={"article-section-body" + (open ? "" : " collapsed")} inert={!open}>
                {section.error !== null ? (
                  <p className="article-error">{strings.sectionFailed(section.error)}</p>
                ) : (
                  <EntryFrame
                    title={section.dictionaryTitle}
                    dictionaryId={section.dictionaryId}
                    entries={section.entries}
                    allowScripts={section.allowScripts}
                    onLink={onLink}
                  />
                )}
              </div>
            </section>
          );
        })
      )}
      {dictionaryList !== undefined &&
        createPortal(
          <DictionaryList sections={sections} icons={dictionaryList.icons} active={active} onChoose={jump} />,
          dictionaryList.target,
        )}
      <SoundNotice error={soundError} onDismiss={() => setSoundError(null)} />
    </article>
  );
}

/**
 * Handles the sound and entry links clicked in frames: an entry link calls
 * `onOpenEntry` with its word, a sound plays (`soundError` says why one
 * couldn't, until dismissed or the next one). Anchors within an article
 * (`entry://#name`) never get here: the frames scroll to them.
 */
export function useFrameLinks(onOpenEntry: (word: string) => void) {
  const [soundError, setSoundError] = useState<string | null>(null);
  const latestOnOpenEntry = useLatest(onOpenEntry);
  const onLink = useCallback(
    (dictionaryId: number, href: string) => {
      const link = entryLink(href);
      if (link !== null) {
        if ("word" in link) latestOnOpenEntry.current(link.word);
        return;
      }
      const path = soundPath(href);
      if (path === null) return;
      setSoundError(null);
      void playSound(dictionaryId, path).then((outcome) => {
        if (outcome === "notFound") setSoundError(strings.soundNotFound(path));
        else if (outcome === "unsupported") setSoundError(strings.soundUnsupported(path));
      });
    },
    [latestOnOpenEntry],
  );
  return { onLink, soundError, setSoundError };
}

/** A pronunciation that couldn't play, if any, with its dismiss button. */
export function SoundNotice({ error, onDismiss }: { error: string | null; onDismiss: () => void }) {
  if (error === null) return null;
  return (
    <div className="notice sound-notice" role="alert">
      <span>{error}</span>
      <button className="notice-dismiss" onClick={onDismiss} aria-label={strings.dismiss}>
        ×
      </button>
    </div>
  );
}

const NONE: ReadonlySet<number> = new Set();

// Space left above a section scrolled to the top (px), within its header's
// top margin.
const SECTION_GAP = 8;

interface DictionaryListProps {
  sections: api.ArticleSection[];
  icons: ReadonlySet<number>;
  /** The section at the top of the pane. */
  active: number | null;
  onChoose(dictionaryId: number): void;
}

/** The article's dictionaries, in its order, for the sidebar. */
function DictionaryList({ sections, icons, active, onChoose }: DictionaryListProps) {
  if (sections.length === 0) return null;
  return (
    <nav className="article-dictionaries" aria-label={strings.articleDictionaries}>
      <ul>
        {sections.map((s) => (
          <li key={s.dictionaryId}>
            <button
              className={"article-dictionaries-item" + (s.error === null ? "" : " failed")}
              aria-current={s.dictionaryId === active ? "location" : undefined}
              title={s.error === null ? s.dictionaryTitle : strings.sectionFailed(s.error)}
              onClick={() => onChoose(s.dictionaryId)}
            >
              <DictionaryIcon id={s.dictionaryId} hasIcon={icons.has(s.dictionaryId)} />
              <span className="article-dictionaries-name">{s.dictionaryTitle}</span>
            </button>
          </li>
        ))}
      </ul>
    </nav>
  );
}

// Dictionary CSS assumes a white page; these come first so it can override them.
// Except the root's and body's box: the frame is as tall as its root, so a
// dictionary sizing them from the frame (`html, body { height: 100% }`) would
// keep the frame at its first height, 0, and the article unseen, scrolled
// inside the body. They size to the content instead, and never scroll.
const FRAME_STYLE = `<style>
html { background: #fff; color: #000; color-scheme: light; }
html, body { height: auto !important; min-height: 0 !important; max-height: none !important; }
html { overflow: hidden !important; }
body { overflow: visible !important; }
body { margin: 8px; font-family: system-ui, "Segoe UI", Roboto, Helvetica, Arial, sans-serif; }
.ultra-dict-entry + .ultra-dict-entry { border-top: 1px solid #ddd; margin-top: 12px; padding-top: 12px; }
</style>`;

// Message types a scripted frame posts: its content height, and a click on
// a link the app handles (`sound://`, `entry://`, `bword://`).
const HEIGHT_MESSAGE = "ultra-dict:height";
const LINK_MESSAGE = "ultra-dict:link";
// A back/forward key or mouse button pressed in a scripted frame.
const INPUT_MESSAGE = "ultra-dict:input";

/** A key press or mouse button event, copied out of a frame. */
interface FrameInput {
  type: "keydown" | "mousedown" | "mouseup";
  key: string;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  button: number;
}

/**
 * Replays `input` on the app window, whose listeners handle back/forward
 * (events in a frame never reach them). Returns whether a listener claimed
 * it, so the frame's own event can be cancelled too.
 */
function forwardInput(input: FrameInput): boolean {
  const { type, ...init } = input;
  const event =
    type === "keydown"
      ? new KeyboardEvent(type, { ...init, cancelable: true })
      : new MouseEvent(type, { ...init, cancelable: true });
  window.dispatchEvent(event);
  return event.defaultPrevented;
}

/** `value` as a `FrameInput`, if it is a well-formed one. */
function asFrameInput(value: unknown): FrameInput | null {
  if (typeof value !== "object" || value === null) return null;
  const v = value as Record<string, unknown>;
  const ok =
    (v.type === "keydown" || v.type === "mousedown" || v.type === "mouseup") &&
    typeof v.key === "string" &&
    v.key.length <= 32 &&
    typeof v.button === "number" &&
    ["altKey", "ctrlKey", "metaKey", "shiftKey"].every((k) => typeof v[k] === "boolean");
  return ok ? (v as unknown as FrameInput) : null;
}

// The link a click landed on, if any. Duck-typed: in a scripts-off frame the
// target belongs to the frame's realm, where `instanceof Element` fails.
function linkOf(event: Event): string | null {
  const target = event.target as Partial<Element> | null;
  const anchor = typeof target?.closest === "function" ? target.closest("a[href]") : null;
  return anchor?.getAttribute("href") ?? null;
}

// Links the app handles instead of the frame: sounds play in the app
// window, and entry links open another headword.
function isAppLink(href: string): boolean {
  return soundPath(href) !== null || entryLink(href) !== null;
}

// Runs first in a scripted frame: the parent can't look into an opaque-origin
// document, so the document reports its own height and its link clicks.
const FRAME_SCRIPT = `<script>(() => {
  const root = document.documentElement;
  const report = () => parent.postMessage(
    { type: "${HEIGHT_MESSAGE}", height: Math.ceil(root.getBoundingClientRect().height) }, "*");
  new ResizeObserver(report).observe(root);
  addEventListener("load", report);
  // Sounds and entry links are the app's: hand it the link instead of
  // navigating the frame to a scheme it can't load. A link to an anchor in
  // this article (entry://#name) scrolls to it here. Capture phase on the
  // window, so this runs before the dictionary's own handlers.
  addEventListener("click", (event) => {
    const anchor = event.target instanceof Element ? event.target.closest("a[href]") : null;
    const href = anchor && anchor.getAttribute("href");
    if (!href || !/^\\s*(?:sound|entry|bword):\\/\\//i.test(href)) return;
    event.preventDefault();
    // Mirrors entryLink() and anchorTarget() in links.ts.
    const local = /^\\s*(?:entry|bword):\\/\\/#(.+)$/is.exec(href);
    if (local) {
      let name = local[1].trim();
      try { name = decodeURIComponent(name); } catch {}
      const target = document.getElementById(name) || document.getElementsByName(name)[0];
      if (target) target.scrollIntoView();
      return;
    }
    parent.postMessage({ type: "${LINK_MESSAGE}", href }, "*");
  }, true);
  // Back/forward keys and mouse buttons are the app's too; the webview must
  // not take them as history steps within this frame.
  const forward = (event) => {
    event.preventDefault();
    const { type, key = "", altKey = false, ctrlKey = false, metaKey = false, shiftKey = false,
      button = 0 } = event;
    parent.postMessage(
      { type: "${INPUT_MESSAGE}", input: { type, key, altKey, ctrlKey, metaKey, shiftKey, button } }, "*");
  };
  addEventListener("keydown", (event) => {
    const k = event.key;
    if (k === "BrowserBack" || k === "BrowserForward" ||
        (event.altKey && (k === "ArrowLeft" || k === "ArrowRight")) ||
        (event.metaKey && (k === "[" || k === "]"))) forward(event);
  }, true);
  // So is Esc (it hides the lookup window), unless the article used it:
  // bubble phase, after the dictionary's own handlers.
  addEventListener("keydown", (event) => {
    if (event.key === "Escape" && !event.defaultPrevented && !event.altKey && !event.ctrlKey &&
        !event.metaKey && !event.shiftKey) forward(event);
  });
  for (const type of ["mousedown", "mouseup"]) {
    addEventListener(type, (event) => {
      if (event.button === 3 || event.button === 4) forward(event);
    }, true);
  }
})();</script>`;

// Second layer for a scripted frame, after the opaque origin: its scripts
// come only from the `dict` scheme (or inline), and it can open connections
// to nothing else. That keeps them off Tauri's IPC endpoint and the
// internet whatever Tauri does with opaque origins. Passive content (images,
// styles, fonts, media) may still come from `https:` as in a scripts-off
// frame. A script can't lift a policy once the document has it.
const SCRIPTED_CSP = [
  "default-src 'none'",
  `script-src ${RESOURCE_BASE} 'unsafe-inline' 'unsafe-eval'`,
  `connect-src ${RESOURCE_BASE}`,
  `style-src ${RESOURCE_BASE} 'unsafe-inline' https: data:`,
  `img-src ${RESOURCE_BASE} https: data: blob:`,
  `font-src ${RESOURCE_BASE} https: data:`,
  `media-src ${RESOURCE_BASE} https: data: blob:`,
  "form-action 'none'",
  "base-uri 'none'",
].join("; ");

function frameDocument(dictionaryId: number, entries: string[], allowScripts: boolean): string {
  const body = entries
    .map((html) => `<div class="ultra-dict-entry">${resolveResources(dictionaryId, html)}</div>`)
    .join("");
  // The policy must come before anything it governs.
  const scripted = allowScripts
    ? `<meta http-equiv="Content-Security-Policy" content="${SCRIPTED_CSP}">${FRAME_SCRIPT}`
    : "";
  return `<!doctype html><html><head><meta charset="utf-8">${scripted}${FRAME_STYLE}</head><body>${body}</body></html>`;
}

interface FrameProps {
  title: string;
  dictionaryId: number;
  entries: string[];
  allowScripts: boolean;
  /** A sound or entry link in the frame was clicked. */
  onLink: (dictionaryId: number, href: string) => void;
}

/**
 * One dictionary's entries in an iframe as tall as its content. Their
 * stylesheets, images and fonts load from the `dict` scheme.
 *
 * Isolation (docs/spec-v1.md, "Scripts"): a frame may run scripts or share
 * the app's origin, never both.
 * - Scripts off: `sandbox="allow-same-origin"`. Nothing inside can run; the
 *   shared origin only lets this component read the content height.
 * - Scripts on: `sandbox="allow-scripts"` alone. The frame's origin is
 *   opaque, so its scripts can't reach into this window, and Tauri refuses
 *   their IPC requests. It reports its height by `postMessage`.
 *
 * Toggling renders the other component, so the frame is recreated: a
 * sandbox change only applies to a new document anyway.
 */
export function EntryFrame({ title, dictionaryId, entries, allowScripts, onLink }: FrameProps) {
  const srcDoc = useMemo(
    () => frameDocument(dictionaryId, entries, allowScripts),
    [dictionaryId, entries, allowScripts],
  );
  const onFrameLink = useCallback(
    (href: string) => onLink(dictionaryId, href),
    [onLink, dictionaryId],
  );
  return allowScripts ? (
    <ScriptedFrame title={title} srcDoc={srcDoc} onLink={onFrameLink} />
  ) : (
    <StaticFrame title={title} srcDoc={srcDoc} onLink={onFrameLink} />
  );
}

const ignoreLink = () => {};

/**
 * HTML a dictionary gives about itself (its description), framed like an
 * article with scripts off: its markup and resources show, nothing runs.
 */
export function DictionaryHtmlFrame({ title, dictionaryId, html }: { title: string; dictionaryId: number; html: string }) {
  const srcDoc = useMemo(() => frameDocument(dictionaryId, [html], false), [dictionaryId, html]);
  return <StaticFrame title={title} srcDoc={srcDoc} onLink={ignoreLink} />;
}

interface DocumentFrameProps {
  title: string;
  srcDoc: string;
  /**
   * A sound or entry link in the frame was clicked. Links to an anchor in
   * the same article (`entry://#name`) are handled in the frame.
   */
  onLink: (href: string) => void;
}

/** A ref holding the latest render's `value`, for long-lived listeners. */
function useLatest<T>(value: T) {
  const ref = useRef(value);
  useEffect(() => {
    ref.current = value;
  });
  return ref;
}

/**
 * Scripts off: measured directly through the shared origin, which also lets
 * this component catch clicks on sound and entry links. The listener is the
 * app's code, so it runs although the frame's own scripts can't.
 */
function StaticFrame({ title, srcDoc, onLink }: DocumentFrameProps) {
  const ref = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(0);
  const latestOnLink = useLatest(onLink);

  useEffect(() => {
    const frame = ref.current;
    if (frame === null) return;
    const measure = () => {
      const root = frame.contentDocument?.documentElement;
      if (root) setHeight(Math.ceil(root.getBoundingClientRect().height));
    };
    // The content reflows when the pane's width changes, and grows when
    // late resources (fonts, images without a size) arrive.
    const observer = new ResizeObserver(measure);
    observer.observe(frame);
    let observedRoot: Element | null = null;
    const onClick = (event: MouseEvent) => {
      const href = linkOf(event);
      if (href === null || !isAppLink(href)) return;
      event.preventDefault();
      const link = entryLink(href);
      if (link !== null && "anchor" in link) {
        const doc = frame.contentDocument;
        if (doc) anchorTarget(doc, link.anchor)?.scrollIntoView();
        return;
      }
      latestOnLink.current(href);
    };
    // Back/forward keys and mouse buttons pressed over the article.
    const onInput = (event: Event) => {
      const e = event as KeyboardEvent & MouseEvent;
      const input = {
        type: event.type as FrameInput["type"],
        key: e.key ?? "",
        altKey: e.altKey,
        ctrlKey: e.ctrlKey,
        metaKey: e.metaKey,
        shiftKey: e.shiftKey,
        button: e.button ?? 0,
      };
      if (forwardInput(input)) event.preventDefault();
    };
    const INPUT_EVENTS = ["keydown", "mousedown", "mouseup"];
    const onLoad = () => {
      // A new article is a new document: watch its root and its events
      // instead. The old listeners go with the old document.
      if (observedRoot) observer.unobserve(observedRoot);
      const doc = frame.contentDocument;
      observedRoot = doc?.documentElement ?? null;
      if (observedRoot) observer.observe(observedRoot);
      doc?.addEventListener("click", onClick);
      for (const type of INPUT_EVENTS) doc?.addEventListener(type, onInput);
      measure();
    };
    frame.addEventListener("load", onLoad);
    return () => {
      observer.disconnect();
      frame.removeEventListener("load", onLoad);
      const doc = frame.contentDocument;
      doc?.removeEventListener("click", onClick);
      for (const type of INPUT_EVENTS) doc?.removeEventListener(type, onInput);
    };
  }, [latestOnLink]);

  return (
    <iframe
      ref={ref}
      className="entry-frame"
      title={title}
      sandbox="allow-same-origin"
      srcDoc={srcDoc}
      style={{ height }}
    />
  );
}

// Cap on a reported height: the frame's own scripts can post anything.
const MAX_FRAME_HEIGHT = 200_000;

// Cap on a reported link's length, for the same reason.
const MAX_LINK_LENGTH = 4096;

/**
 * Scripts on: opaque origin; the frame reports its own height and its
 * sound and entry link clicks. Only this frame's messages count, and the
 * most a link can do is play a resource of this frame's dictionary or look
 * a word up.
 */
function ScriptedFrame({ title, srcDoc, onLink }: DocumentFrameProps) {
  const ref = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(0);
  const latestOnLink = useLatest(onLink);

  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      if (event.source === null || event.source !== ref.current?.contentWindow) return;
      const data: unknown = event.data;
      if (typeof data !== "object" || data === null) return;
      const { type, height, href, input } = data as {
        type?: unknown;
        height?: unknown;
        href?: unknown;
        input?: unknown;
      };
      if (type === HEIGHT_MESSAGE && typeof height === "number" && Number.isFinite(height)) {
        setHeight(Math.min(Math.max(Math.ceil(height), 0), MAX_FRAME_HEIGHT));
      } else if (type === INPUT_MESSAGE) {
        // At most a step back or forward, whatever the frame sends.
        const frameInput = asFrameInput(input);
        if (frameInput !== null) forwardInput(frameInput);
      } else if (
        type === LINK_MESSAGE &&
        typeof href === "string" &&
        href.length <= MAX_LINK_LENGTH &&
        isAppLink(href)
      ) {
        latestOnLink.current(href);
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [latestOnLink]);

  return (
    <iframe
      ref={ref}
      className="entry-frame"
      title={title}
      sandbox="allow-scripts"
      srcDoc={srcDoc}
      style={{ height }}
    />
  );
}
