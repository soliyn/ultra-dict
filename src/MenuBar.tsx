// The main window's menu bar, drawn in the page so it follows the app's
// theme, and driven from the keyboard the way a Windows menu bar is:
//
// - Alt alone or F10 moves focus to the bar (and back), Alt+letter opens a
//   menu by its access key, and the access keys are underlined while Alt is
//   held or the bar has keyboard focus. An Alt chord that isn't an access
//   key (Alt+←, the history shortcut) leaves the bar alone.
// - In the bar, ←/→ move between menus and ↓, Enter or Space open one; in a
//   menu, ↑/↓/Home/End move, a letter or Enter runs an item, ←/→ switch
//   menus, Esc closes the menu and Tab leaves the bar.
// - Once a menu is open, hovering another title opens that one. A click or
//   focus anywhere else closes it.
//
// Labels mark their access key with "&" ("E&xit"). `SEPARATOR` between
// items draws a line; the keyboard skips it.

import { KeyboardEvent as ReactKeyboardEvent, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { inDialog } from "./Dialog";

export interface MenuItem {
  label: string;
  /** Shown beside the label; the shortcut itself is handled elsewhere. */
  shortcut?: string;
  onSelect(): void;
}

/** A line between groups of items. */
export const SEPARATOR = "separator";

export interface Menu {
  label: string;
  items: (MenuItem | typeof SEPARATOR)[];
}

/** A menu's items without its separators. */
function actions(menu: Menu): MenuItem[] {
  return menu.items.filter((item): item is MenuItem => item !== SEPARATOR);
}

interface Props {
  menus: Menu[];
  label: string;
  /** Ignore the keyboard (a modal dialog is open). */
  inactive: boolean;
}

/** A label's text, and its access key (lower case) and where it is. */
function parseLabel(label: string): { text: string; key: string | null; at: number } {
  const at = label.indexOf("&");
  if (at < 0 || at === label.length - 1) return { text: label, key: null, at: -1 };
  return { text: label.slice(0, at) + label.slice(at + 1), key: label[at + 1].toLowerCase(), at };
}

function accessKey(label: string): string | null {
  return parseLabel(label).key;
}

function AccessLabel({ label }: { label: string }) {
  const { text, at } = parseLabel(label);
  if (at < 0) return <>{text}</>;
  return (
    <>
      {text.slice(0, at)}
      <span className="access-key">{text[at]}</span>
      {text.slice(at + 1)}
    </>
  );
}

/** The menu whose access key `key` is, if any. */
function menuByKey(menus: Menu[], key: string): number {
  return menus.findIndex((m) => accessKey(m.label) === key.toLowerCase());
}

export function MenuBar({ menus, label, inactive }: Props) {
  const barRef = useRef<HTMLDivElement>(null);
  const titleRefs = useRef<(HTMLButtonElement | null)[]>([]);
  // The open menu's items, by place among its `actions`.
  const itemRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const [openIndex, setOpenIndex] = useState<number | null>(null);
  // Whether the access keys are underlined.
  const [cues, setCues] = useState(false);
  // The item to focus once the open menu has rendered: an index, or -1 for
  // the last.
  const [focusItem, setFocusItem] = useState<number | null>(null);
  // Where focus was before the bar took it, to give it back.
  const returnFocus = useRef<HTMLElement | null>(null);
  // Alt is down and nothing else has been pressed since.
  const altAlone = useRef(false);

  const hasFocus = () => barRef.current?.contains(document.activeElement) ?? false;

  /** Moves focus into the bar, remembering where it was. */
  const focusTitle = useCallback((index: number) => {
    if (!barRef.current?.contains(document.activeElement)) {
      const active = document.activeElement;
      returnFocus.current = active instanceof HTMLElement && active !== document.body ? active : null;
    }
    titleRefs.current[index]?.focus();
  }, []);

  /**
   * Opens menu `index` with focus on its item `item` (-1: the last; null:
   * focus stays on the title).
   */
  const openMenu = useCallback(
    (index: number, item: number | null = 0) => {
      focusTitle(index);
      setOpenIndex(index);
      setFocusItem(item);
    },
    [focusTitle],
  );

  /** Closes any menu and gives focus back to where it was. */
  const leave = useCallback(() => {
    setOpenIndex(null);
    setFocusItem(null);
    setCues(false);
    const target = returnFocus.current;
    returnFocus.current = null;
    if (target !== null && target.isConnected) target.focus();
    else if (barRef.current?.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  }, []);

  useLayoutEffect(() => {
    if (openIndex === null || focusItem === null) return;
    const items = itemRefs.current.slice(0, actions(menus[openIndex]).length);
    items[focusItem < 0 ? items.length - 1 : focusItem]?.focus();
    setFocusItem(null);
  }, [openIndex, focusItem, menus]);

  // Alt, Alt+letter and F10, anywhere in the window.
  useEffect(() => {
    if (inactive) return;
    const onKeyDown = (e: KeyboardEvent) => {
      // A modeless dialog's controls have the keyboard while focused.
      if (inDialog(e.target)) {
        altAlone.current = false;
        return;
      }
      if (e.key === "Alt") {
        if (!e.repeat) altAlone.current = !e.ctrlKey && !e.shiftKey && !e.metaKey;
        if (altAlone.current) setCues(true);
        e.preventDefault();
        return;
      }
      altAlone.current = false;
      if (e.key === "F10" && !e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey) {
        e.preventDefault();
        if (hasFocus()) leave();
        else {
          setCues(true);
          focusTitle(0);
        }
        return;
      }
      if (e.altKey && !e.ctrlKey && !e.metaKey && e.key.length === 1) {
        const index = menuByKey(menus, e.key);
        if (index < 0) return;
        e.preventDefault();
        setCues(true);
        openMenu(index);
      }
    };
    const onKeyUp = (e: KeyboardEvent) => {
      if (e.key !== "Alt") return;
      const alone = altAlone.current;
      altAlone.current = false;
      if (!alone) {
        if (!hasFocus()) setCues(false);
        return;
      }
      e.preventDefault();
      if (hasFocus()) leave();
      else focusTitle(0);
    };
    const reset = () => {
      altAlone.current = false;
      if (!hasFocus()) setCues(false);
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("mousedown", reset);
    window.addEventListener("blur", reset);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("mousedown", reset);
      window.removeEventListener("blur", reset);
    };
  }, [inactive, menus, leave, focusTitle, openMenu]);

  const run = (item: MenuItem) => {
    leave();
    item.onSelect();
  };

  const neighbour = (index: number, step: number) => (index + step + menus.length) % menus.length;

  const onTitleKeyDown = (index: number, e: ReactKeyboardEvent) => {
    let handled = true;
    switch (e.key) {
      case "ArrowLeft":
      case "ArrowRight": {
        const next = neighbour(index, e.key === "ArrowLeft" ? -1 : 1);
        if (openIndex === null) focusTitle(next);
        else openMenu(next);
        break;
      }
      case "ArrowDown":
      case "Enter":
      case " ":
        openMenu(index);
        break;
      case "ArrowUp":
        openMenu(index, -1);
        break;
      case "Escape":
        if (openIndex === null) leave();
        else setOpenIndex(null);
        break;
      case "Tab":
        leave();
        break;
      default: {
        const next = e.altKey || e.ctrlKey || e.metaKey || e.key.length !== 1 ? -1 : menuByKey(menus, e.key);
        if (next >= 0) openMenu(next);
        else handled = false;
      }
    }
    if (handled) {
      e.preventDefault();
      e.stopPropagation();
    }
  };

  const onItemKeyDown = (menu: number, index: number, e: ReactKeyboardEvent) => {
    const items = actions(menus[menu]);
    const focus = (i: number) => itemRefs.current[(i + items.length) % items.length]?.focus();
    let handled = true;
    switch (e.key) {
      case "ArrowDown":
        focus(index + 1);
        break;
      case "ArrowUp":
        focus(index - 1);
        break;
      case "Home":
        focus(0);
        break;
      case "End":
        focus(items.length - 1);
        break;
      case "ArrowLeft":
      case "ArrowRight":
        openMenu(neighbour(menu, e.key === "ArrowLeft" ? -1 : 1));
        break;
      case "Escape":
        titleRefs.current[menu]?.focus();
        setOpenIndex(null);
        break;
      case "Tab":
        leave();
        break;
      default: {
        const key = e.altKey || e.ctrlKey || e.metaKey || e.key.length !== 1 ? null : e.key.toLowerCase();
        const item = key === null ? undefined : items.find((it) => accessKey(it.label) === key);
        if (item !== undefined) run(item);
        else handled = false;
      }
    }
    if (handled) {
      e.preventDefault();
      e.stopPropagation();
    }
  };

  return (
    <div
      ref={barRef}
      className={"menubar" + (cues ? " cues" : "")}
      role="menubar"
      aria-label={label}
      onBlur={(e) => {
        if (barRef.current?.contains(e.relatedTarget as Node | null)) return;
        // Focus went elsewhere: what it left isn't where to return.
        returnFocus.current = null;
        setOpenIndex(null);
        setCues(false);
      }}
    >
      {menus.map((menu, index) => {
        const open = openIndex === index;
        return (
          <div key={menu.label} className="menubar-entry">
            <button
              ref={(el) => {
                titleRefs.current[index] = el;
              }}
              className={"menubar-title" + (open ? " open" : "")}
              role="menuitem"
              aria-haspopup="menu"
              aria-expanded={open}
              tabIndex={-1}
              onMouseDown={(e) => {
                // Keep focus where it is until the click decides.
                e.preventDefault();
                if (open) leave();
                else openMenu(index, null);
              }}
              onMouseEnter={() => {
                if (openIndex !== null && !open) openMenu(index, null);
              }}
              onKeyDown={(e) => onTitleKeyDown(index, e)}
            >
              <AccessLabel label={menu.label} />
            </button>
            {open && (
              <div className="menu" role="menu" aria-label={parseLabel(menu.label).text}>
                {menu.items.map((item, at) => {
                  if (item === SEPARATOR) return <div key={at} className="menu-separator" role="separator" />;
                  const i = actions(menu).indexOf(item);
                  return (
                    <button
                      key={item.label}
                      ref={(el) => {
                        itemRefs.current[i] = el;
                      }}
                      className="menu-item"
                      role="menuitem"
                      tabIndex={-1}
                      aria-keyshortcuts={item.shortcut}
                      onClick={() => run(item)}
                      onMouseEnter={(e) => e.currentTarget.focus()}
                      onKeyDown={(e) => onItemKeyDown(index, i, e)}
                    >
                      <span className="menu-item-label">
                        <AccessLabel label={item.label} />
                      </span>
                      {item.shortcut && <span className="menu-item-shortcut">{item.shortcut}</span>}
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}
