// Drawing automation on the timeline, by mouse, finger and keyboard.

import { useRef, useState, useSyncExternalStore } from "react";
import { store } from "../../../connection";
import { attempt, clamp, nearest } from "../../actions";
import { rowAt, tickAt, xOf } from "../../drawSong";
import type { Point } from "../../generated/song";
import { firstFrom, valueAt } from "../../lanes";
import type { Layer, LayerProps } from "../../layer";
import { here, takenOver } from "../../player";
import { choose } from "../../song";
import { drawLanes, heightOf, travelIn } from "./drawLanes";
import { dotOf, dots, prefs, put, type Row, redrawn, rowOf, shownLanes } from "./rows";

/** Room to be drawn in with a finger. */
const TALL_ROW = 96;
/** How far along it goes, in pixels, before it is meant to go along at all. */
const STRAY = 8;

/** What a pointer has hold of. Places are in ticks and rows, so that they hold while it scrolls. */
type Held = { row: number; points: readonly Point[]; tick: number; x: number; y: number } & (
  | /** A point, among the others as they were. One just made is not in there. */
  { kind: "point"; index: number | undefined; from: Point }
  /** The line between two points, or before the first or after the last. */
  | { kind: "line"; next: number }
);

export function useLayer({ state, view, mine, grid, step }: LayerProps): Layer | undefined {
  const on = prefs.use().automation;
  const { params } = useSyncExternalStore(store.subscribe, store.get);
  const taken = useSyncExternalStore(takenOver.subscribe, takenOver.get);
  useSyncExternalStore(shownLanes.subscribe, shownLanes.get);
  useSyncExternalStore(dots.subscribe, dots.get);
  const held = useRef<Held | null>(null);
  /** A lane in the hand, and which of its points is held. */
  const [curve, setCurve] = useState<{ row: number; points: readonly Point[]; index?: number } | null>(null);
  if (!on) return undefined;
  const lanes = state.info.tracks.map((t, row) => rowOf(t, row === mine, params));

  /** The lane at a place, and the point of it there, or else whether its line is there. */
  const hit = (x: number, y: number, finger: boolean) => {
    const row = rowAt(view, y);
    const lane = lanes[row];
    if (!lane || x < view.head || y < view.roof) return undefined;
    const { points, scale } = lane;
    const reach = finger ? 20 : 8;
    const tick = tickAt(view, x);
    let index: number | undefined;
    let least = reach;
    for (let i = firstFrom(points, tick - reach / view.perTick); i < points.length; i++) {
      const point = points[i]!;
      const across = xOf(view, point.at) - x;
      if (across > reach) break;
      const far = Math.hypot(across, heightOf(view, row, point.value) - y);
      if (far <= least) [index, least] = [i, far];
    }
    const value = valueAt(points, tick, scale.stepped) ?? lane.rest;
    const line = Math.abs(heightOf(view, row, value) - y) <= 6;
    return { row, lane, index, line, tick };
  };

  const pick = (row: Row, index: number) => dots.set({ track: row.track.id, key: row.key, index });
  const setLane = (row: Row, points: readonly Point[], index?: number) => {
    const change = redrawn(row, points);
    if (change) attempt(change);
    if (index === undefined) dots.set(null);
    else pick(row, index);
  };
  /** Takes a point out of its lane. */
  const remove = (row: Row, index: number) => setLane(row, row.points.filter((_, i) => i !== index));
  /** Where a new point goes: on the grid, and as high as the pointer. */
  const newAt = (row: number, x: number, y: number): Point => ({
    at: Math.max(0, nearest(tickAt(view, x), grid)),
    value: lanes[row]!.scale.round(1 - (y - heightOf(view, row, 1)) / travelIn(view)),
  });
  const add = (row: Row, point: Point) => {
    const { points, index } = put(row.points, undefined, point);
    setLane(row, points, index);
  };

  return {
    row: TALL_ROW,
    label:
      "Automation. Page Up and Page Down choose a track. Enter adds a point at the playhead. Comma and full stop choose a point. Arrow keys move it, and with Shift further up or down. Delete removes it.",

    draw(pen, colours) {
      const drawn = lanes.map((lane, row) => ({
        ...lane,
        ...(curve?.row === row ? { points: curve.points, dot: curve.index } : { dot: dotOf(lane) }),
        off: lane.lane !== undefined && taken.has(lane.lane.id),
      }));
      const point = curve?.points[curve.index ?? -1];
      drawLanes(pen, view, colours, drawn, mine, point && { row: curve!.row, point });
    },

    press(x, y, finger) {
      const over = hit(x, y, finger);
      if (!over) return undefined;
      const { row, lane, index, line, tick } = over;
      const { points } = lane;
      const own = row === mine;
      // A finger that is not on a point may be about to scroll.
      if (finger && (!own || index === undefined)) return "tap";
      if (!own) choose(lane.track.id);
      const place = { row, points, tick, x, y };
      if (index !== undefined) {
        held.current = { kind: "point", ...place, index, from: points[index]! };
        return "held";
      }
      if (line && points.length) {
        held.current = { kind: "line", ...place, next: firstFrom(points, tick) };
        return "slid";
      }
      // The first press on another track only chooses it.
      if (!own) return "done";
      const from = newAt(row, x, y);
      held.current = { kind: "point", ...place, index: undefined, from };
      setCurve({ row, ...put(points, undefined, from) });
      return "held";
    },

    // Only a finger gets here: a mouse has hold of what it presses.
    tap(x, y, finger) {
      const over = hit(x, y, finger);
      if (!over) return false;
      if (over.row !== mine) choose(over.lane.track.id);
      else add(over.lane, newAt(over.row, x, y));
      return true;
    },

    move(x, y, far, fine) {
      const from = held.current;
      if (!from || (!curve && !far)) return;
      const { row } = from;
      const { scale } = lanes[row]!;
      const up = ((from.y - y) / travelIn(view)) * (fine ? 0.1 : 1);
      if (from.kind === "line") {
        const points = from.points.map((p, i) =>
          i === from.next || i === from.next - 1 ? { ...p, value: scale.round(p.value + up) } : p,
        );
        return setCurve({ row, points });
      }
      // Along with what has scrolled by meanwhile.
      const by = tickAt(view, x) - from.tick;
      // Goes up or down alone until it is clear that it is to move along too.
      const still =
        Math.abs(by) * view.perTick < STRAY && curve?.points[curve.index ?? 0]?.at === from.from.at;
      const at = still ? from.from.at : nearest(from.from.at + by, grid);
      const value = up ? scale.round(from.from.value + up) : from.from.value;
      setCurve({ row, ...put(from.points, from.index, { at, value }) });
    },

    drop(again) {
      const from = held.current;
      if (!from) return;
      const row = lanes[from.row]!;
      if (curve) setLane(row, curve.points, curve.index);
      else if (from.kind === "line") {
        if (from.row === mine) add(row, newAt(from.row, from.x, from.y));
      } else if (from.index !== undefined) {
        const { at, value } = from.from;
        if (again(`point ${row.key} ${at} ${value}`)) remove(row, from.index);
        else pick(row, from.index);
      }
    },

    cancel() {
      held.current = null;
      setCurve(null);
    },

    cursor(x, y) {
      const over = hit(x, y, false);
      if (!over) return undefined;
      if (over.index !== undefined) return "move";
      return over.line && over.lane.points.length ? "ns-resize" : "crosshair";
    },

    /** Acts on the chosen track's lane. */
    key(key, shift) {
      const row = lanes[mine];
      if (!row) return false;
      const { points, scale } = row;
      const index = dotOf(row);
      if (key === "Escape") dots.set(null);
      else if (key === "." || key === ",") {
        if (!points.length) return true;
        const to = index === undefined ? firstFrom(points, here()) : index + (key === "." ? 1 : -1);
        pick(row, clamp(to, 0, points.length - 1));
      } else if (key === "Enter") {
        const at = Math.round(here());
        add(row, { at, value: scale.round(valueAt(points, at, scale.stepped) ?? row.rest) });
      } else if (index === undefined) return false;
      else if (key === "Delete" || key === "Backspace") remove(row, index);
      else {
        const by = { ArrowLeft: -step, ArrowRight: step }[key];
        const up = { ArrowUp: 1, ArrowDown: -1 }[key];
        if (by === undefined && up === undefined) return false;
        const { at, value } = points[index]!;
        // Ten at a time with Shift.
        const more = (up ?? 0) * scale.step * (shift && !scale.stepped ? 10 : 1);
        const made = put(points, index, { at: at + (by ?? 0), value: scale.round(value + more) });
        setLane(row, made.points, made.index);
      }
      return true;
    },
  };
}
