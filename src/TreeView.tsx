// A navigation tree (WAI-ARIA tree pattern) for a dialog's pages. Selection
// follows focus: ↑/↓ move between the visible nodes, → expands a node or
// moves to its first child, ← collapses it or moves to its parent, Home/End
// go to the ends. ↑ on the first node calls `onExitTop` (back to a search
// box above, say).

import { KeyboardEvent, useRef } from "react";

export interface TreeNode {
  id: string;
  label: string;
  children?: TreeNode[];
}

interface Props {
  nodes: TreeNode[];
  label: string;
  selected: string | null;
  onSelect(id: string): void;
  /** Ids of the expanded nodes. */
  expanded: ReadonlySet<string>;
  onToggle(id: string): void;
  onExitTop?(): void;
}

interface Visible {
  node: TreeNode;
  depth: number;
  parent: string | null;
}

/** The nodes shown, in order: every root, and the children of expanded nodes. */
function flatten(nodes: TreeNode[], expanded: ReadonlySet<string>, depth = 0, parent: string | null = null): Visible[] {
  return nodes.flatMap((node) => [
    { node, depth, parent },
    ...(node.children && expanded.has(node.id) ? flatten(node.children, expanded, depth + 1, node.id) : []),
  ]);
}

export function TreeView({ nodes, label, selected, onSelect, expanded, onToggle, onExitTop }: Props) {
  const refs = useRef(new Map<string, HTMLDivElement>());
  const visible = flatten(nodes, expanded);
  // The node that takes Tab focus: the selected one, else the first.
  const focusable = visible.some((v) => v.node.id === selected) ? selected : (visible[0]?.node.id ?? null);

  const go = (id: string) => {
    onSelect(id);
    refs.current.get(id)?.focus();
  };

  const onKeyDown = (e: KeyboardEvent, at: number) => {
    const { node, parent } = visible[at];
    const hasChildren = (node.children?.length ?? 0) > 0;
    const open = expanded.has(node.id);
    switch (e.key) {
      case "ArrowDown":
        if (at < visible.length - 1) go(visible[at + 1].node.id);
        break;
      case "ArrowUp":
        if (at > 0) go(visible[at - 1].node.id);
        else onExitTop?.();
        break;
      case "ArrowRight":
        if (hasChildren && !open) onToggle(node.id);
        else if (hasChildren) go(node.children![0].id);
        break;
      case "ArrowLeft":
        if (hasChildren && open) onToggle(node.id);
        else if (parent !== null) go(parent);
        break;
      case "Home":
        go(visible[0].node.id);
        break;
      case "End":
        go(visible[visible.length - 1].node.id);
        break;
      case "Enter":
      case " ":
        if (hasChildren) onToggle(node.id);
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  return (
    <div className="tree" role="tree" aria-label={label}>
      {visible.map(({ node, depth }, at) => {
        const hasChildren = (node.children?.length ?? 0) > 0;
        const open = expanded.has(node.id);
        return (
          <div
            key={node.id}
            ref={(el) => {
              if (el) refs.current.set(node.id, el);
              else refs.current.delete(node.id);
            }}
            className={"tree-node" + (node.id === selected ? " selected" : "")}
            role="treeitem"
            aria-level={depth + 1}
            aria-selected={node.id === selected}
            aria-expanded={hasChildren ? open : undefined}
            tabIndex={node.id === focusable ? 0 : -1}
            style={{ paddingLeft: 8 + depth * 16 }}
            onClick={() => go(node.id)}
            onKeyDown={(e) => onKeyDown(e, at)}
          >
            <span
              className={"tree-twisty" + (hasChildren ? "" : " leaf")}
              onClick={(e) => {
                if (!hasChildren) return;
                e.stopPropagation();
                onToggle(node.id);
              }}
              aria-hidden="true"
            >
              {hasChildren ? (open ? "▾" : "▸") : ""}
            </span>
            {node.label}
          </div>
        );
      })}
    </div>
  );
}

/** Focuses the tree inside `container` on its node that takes Tab focus. */
export function focusTree(container: HTMLElement | null) {
  container?.querySelector<HTMLElement>('[role="treeitem"][tabindex="0"]')?.focus();
}
