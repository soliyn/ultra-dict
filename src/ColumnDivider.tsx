// A divider between two columns that sets one column's width: drag it, or
// focus it and use ←/→; a double click puts the default width back. The
// width shown follows every move (`onResize`), and the final one is reported
// once, when the drag or key press ends or on the reset (`onCommit`), so the
// caller saves it then.

import { useRef } from "react";

// One arrow-key step (px).
const DEFAULT_STEP = 16;

export interface ColumnDividerProps {
  /** The column's width now (px). */
  value: number;
  /** The width a reset gives (px), before `clamp`. */
  defaultValue: number;
  /** Fits a wanted width into the room available. */
  clamp(width: number): number;
  /**
   * Every width while it changes, already clamped, or `defaultValue` itself
   * on a reset (the caller shows it fitted to the room).
   */
  onResize(width: number): void;
  /**
   * The width once a drag or key press ends, or `defaultValue` itself (not
   * clamped) after a reset.
   */
  onCommit(width: number): void;
  /** Its accessible name and tooltip. */
  label: string;
  /**
   * The side the column grows towards as the divider moves: "right" for a
   * column left of the divider (the default), "left" for one right of it.
   */
  growsTo?: "right" | "left";
  /** One arrow-key step (px). */
  step?: number;
}

export function ColumnDivider({
  value,
  defaultValue,
  clamp,
  onResize,
  onCommit,
  label,
  growsTo = "right",
  step = DEFAULT_STEP,
}: ColumnDividerProps) {
  const sign = growsTo === "right" ? 1 : -1;
  // The drag under way: where it started, and the width it has reached
  // (null until the pointer moves, so a click commits nothing).
  const drag = useRef<{ x: number; width: number; reached: number | null } | null>(null);
  // The width the arrow keys reached, committed when the key goes up.
  const keyed = useRef<number | null>(null);

  const resize = (width: number) => {
    const clamped = clamp(width);
    onResize(clamped);
    return clamped;
  };
  const endDrag = () => {
    const reached = drag.current?.reached ?? null;
    drag.current = null;
    if (reached !== null) onCommit(reached);
  };

  return (
    <div
      className="split-divider"
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={value}
      title={label}
      tabIndex={0}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        drag.current = { x: e.clientX, width: value, reached: null };
      }}
      onPointerMove={(e) => {
        const d = drag.current;
        if (d !== null) d.reached = resize(d.width + sign * (e.clientX - d.x));
      }}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onDoubleClick={() => {
        // The default itself, not clamped: the caller shows it fitted to the
        // room, so a wider window brings the whole default back.
        onResize(defaultValue);
        onCommit(defaultValue);
      }}
      onKeyDown={(e) => {
        if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
        e.preventDefault();
        e.stopPropagation();
        const towards = e.key === "ArrowRight" ? 1 : -1;
        keyed.current = resize((keyed.current ?? value) + sign * towards * step);
      }}
      onKeyUp={(e) => {
        if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
        e.stopPropagation();
        const reached = keyed.current;
        keyed.current = null;
        if (reached !== null) onCommit(reached);
      }}
      onBlur={() => {
        // A key let go elsewhere still ends its press.
        const reached = keyed.current;
        keyed.current = null;
        if (reached !== null) onCommit(reached);
      }}
    />
  );
}
