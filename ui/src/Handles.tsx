import type { MouseEvent, PointerEvent as ReactPointerEvent } from "react";

export type Handle = {
  key: string;
  label: string;
  hint?: string;
  x: number;
  y: number;
  /** Small and hollow, for bending the line between two others. */
  curve?: boolean;
  down: (e: ReactPointerEvent) => void;
  double?: () => void;
};

/** How far off a handle a press may land. A fingertip covers far more than a mouse pointer. */
const REACH = { mouse: 12, touch: 30 };

/** The handle nearest a press on the drawing they are in, if any is close enough. */
export function nearest(handles: Handle[], e: MouseEvent, touch = false) {
  const box = e.currentTarget.getBoundingClientRect();
  const [x, y] = [e.clientX - box.left, e.clientY - box.top];
  let best: Handle | undefined;
  let reach = touch ? REACH.touch : REACH.mouse;
  for (const handle of handles) {
    const away = Math.hypot(handle.x - x, handle.y - y);
    if (away > reach) continue;
    best = handle;
    reach = away;
  }
  return best;
}

export function Handles({ handles }: { handles: Handle[] }) {
  return handles.map((h) => (
    <circle
      key={h.key}
      className={h.curve ? "dot curve" : "dot"}
      aria-label={h.label}
      cx={h.x}
      cy={h.y}
      r={h.curve ? 5 : 7}
    >
      <title>{h.hint ?? h.label}</title>
    </circle>
  ));
}
