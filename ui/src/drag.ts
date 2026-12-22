import type { PointerEvent as ReactPointerEvent } from "react";

/** Follows the pointer from a press until it is let go, wherever it goes. */
export function follow(
  start: ReactPointerEvent,
  moved: (dx: number, dy: number, event: PointerEvent) => void,
  ended?: (event: PointerEvent) => void,
) {
  if (start.button !== 0) return;
  start.preventDefault();
  start.stopPropagation();
  const { clientX, clientY, pointerId } = start;
  const element = start.currentTarget;
  element.setPointerCapture(pointerId);
  const move = (event: Event) => {
    const e = event as PointerEvent;
    moved(e.clientX - clientX, e.clientY - clientY, e);
  };
  const end = (event: Event) => {
    element.removeEventListener("pointermove", move);
    element.removeEventListener("pointerup", end);
    element.removeEventListener("pointercancel", end);
    ended?.(event as PointerEvent);
  };
  element.addEventListener("pointermove", move);
  element.addEventListener("pointerup", end);
  element.addEventListener("pointercancel", end);
}

export const clamp = (value: number, low = 0, high = 1) => Math.min(high, Math.max(low, value));
