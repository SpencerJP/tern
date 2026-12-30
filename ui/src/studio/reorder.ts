// Dragging an item of a list to another place in it: tracks, and a drum track's pads.

import type { PointerEvent as Pressed } from "react";

/** How far a mouse goes before it is dragging and not clicking, in pixels. */
const SLACK = 5;
/** How long a finger rests on an item before it drags it, rather than scrolls the list. */
const HOLD_MS = 350;
/** What has its own use for a drag. */
const OWN = "input, .mute, .solo, .strip";

/** Call on pointer down in a list. `items` picks out what is in it, and `move` is told where one was
 * taken from and put, counting from 0. The list shows where it would go meanwhile. */
export function startReorder(
  event: Pressed<HTMLElement>,
  items: string,
  along: "down" | "across",
  move: (from: number, to: number) => void,
) {
  const target = event.target as Element;
  const item = target.closest<HTMLElement>(items);
  if (event.button !== 0 || !event.isPrimary || !item || target.closest(OWN)) return;
  const all = [...event.currentTarget.querySelectorAll<HTMLElement>(items)];
  const from = all.indexOf(item);
  const others = all.filter((other) => other !== item);
  if (from < 0 || !others.length) return;
  const { pointerId, pointerType, clientX: x, clientY: y } = event;
  const finger = pointerType === "touch";
  const stop = new AbortController();
  const { signal } = stop;
  let dragging = false;
  let to = from;

  const mark = () => {
    for (const other of others) delete other.dataset.drop;
    const next = others[to];
    const marked = next ?? others[others.length - 1]!;
    if (to !== from) marked.dataset.drop = next ? "before" : "after";
    marked.scrollIntoView({ block: "nearest", inline: "nearest" });
  };
  const begin = () => {
    dragging = true;
    item.dataset.dragged = "";
  };
  const end = () => {
    clearTimeout(hold);
    stop.abort();
    delete item.dataset.dragged;
    for (const other of others) delete other.dataset.drop;
    if (!dragging) return;
    // Letting go over a button is not to click it.
    const swallow = (e: Event) => e.stopPropagation();
    window.addEventListener("click", swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener("click", swallow, true));
  };
  const hold = finger ? setTimeout(begin, HOLD_MS) : undefined;

  window.addEventListener(
    "pointermove",
    (e) => {
      if (e.pointerId !== pointerId) return;
      if (!dragging) {
        if (Math.hypot(e.clientX - x, e.clientY - y) <= SLACK) return;
        // A finger that moves at once is scrolling.
        if (finger) return end();
        begin();
      }
      to = others.filter((other) => {
        const box = other.getBoundingClientRect();
        return along === "down" ? e.clientY > box.top + box.height / 2 : e.clientX > box.left + box.width / 2;
      }).length;
      mark();
    },
    { signal },
  );
  window.addEventListener(
    "pointerup",
    (e) => {
      if (e.pointerId !== pointerId) return;
      const moved = dragging && to !== from;
      end();
      if (moved) move(from, to);
    },
    { signal },
  );
  window.addEventListener("pointercancel", (e) => e.pointerId === pointerId && end(), { signal });
  window.addEventListener("keydown", (e) => e.key === "Escape" && end(), { signal });
  // Once it drags, the finger no longer scrolls.
  window.addEventListener("touchmove", (e) => dragging && e.preventDefault(), { signal, passive: false });
}
