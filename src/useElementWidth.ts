// The width of an element, followed as it changes.

import { useLayoutEffect, useState } from "react";

/**
 * A callback ref to put on an element, and that element's width (px):
 * `Infinity` until it is mounted and laid out with a width, so a column
 * fitted to it shows as saved meanwhile rather than at its minimum.
 */
export function useElementWidth<E extends HTMLElement>(): [(element: E | null) => void, number] {
  const [element, setElement] = useState<E | null>(null);
  const [width, setWidth] = useState(Infinity);
  useLayoutEffect(() => {
    if (element === null) {
      setWidth(Infinity);
      return;
    }
    const measure = () => setWidth(element.clientWidth > 0 ? element.clientWidth : Infinity);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [element]);
  return [setElement, width];
}
