// The arrangement: every track's clips along the song.

import {
  type PointerEvent,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { store } from "../connection";
import { useSize } from "../size";
import { attempt, clamp, nearest, SHORTEST } from "./actions";
import { barOf, type ClipActions, endOf, type Picked } from "./clips";
import { type Colours, readColours } from "./draw";
import {
  BRACE,
  drawLine,
  drawSong,
  FLAG,
  heightOf,
  type Lanes,
  roofOf,
  rowAt,
  TOP,
  tickAt,
  travelIn,
  xOf,
  yOf,
} from "./drawSong";
import type { ClipInfo, LoopInfo, Point as LanePoint } from "./generated/song";
import { firstFrom, put, type Row, redrawn, rowOf, shownLanes, valueAt } from "./lanes";
import { here, mark, playhead, seek, takenOver, transport, waiting } from "./player";
import { choose, type SongState } from "./song";

/** Pixels to a bar: the least to begin with, and how far it zooms. */
const NARROW = 28;
const LEAST = 3;
const WIDEST = 960;
/** Bars to go on in after the last clip. */
const SPARE = 16;
/** The names and the rows, where there is no list of tracks beside them. */
const HEAD = 72;
const ROW = 52;
/** With automation on show, which needs room to be drawn with a finger. */
const TALL_ROW = 96;
/** Between the rows of that list. */
const GAP = 2;
const STRAY = 8;
const DOUBLE_MS = 350;
/** How near the side a drag has to be to scroll, and how far that goes in a frame. */
const SIDE = 20;
const PUSH = 10;

/** What a pointer is doing. Places are in ticks and rows, so that they hold while it scrolls. */
type Drag =
  | { kind: "ruler" }
  | { kind: "loop"; part: "start" | "end" | "all"; from: LoopInfo; tick: number }
  /** A finger that may yet be scrolling. */
  | { kind: "tap"; x: number; y: number }
  | {
      kind: "move" | "start" | "end";
      held: ClipInfo;
      tick: number;
      row: number;
      x: number;
      y: number;
      copy: boolean;
      /** Whether the press was what picked it. */
      fresh: boolean;
    }
  /** A point of a lane, among the others as they were. One just made is not in there. */
  | {
      kind: "point";
      row: number;
      points: readonly LanePoint[];
      index: number | undefined;
      from: LanePoint;
      tick: number;
      x: number;
      y: number;
    }
  /** The line between two points, or before the first or after the last. */
  | { kind: "line"; row: number; points: readonly LanePoint[]; next: number; tick: number; x: number; y: number }
  | { kind: "tempo"; from: number; tick: number; x: number; y: number }
  | { kind: "box"; tick: number; row: number; x: number; y: number; also: ReadonlySet<number> };

type Point = { x: number; y: number };
type Box = { left: number; top: number; width: number; height: number };

/** A point of a lane that is chosen, by its place in the list. */
export type Dot = { track: number; key: string; index: number };

type Props = {
  state: SongState;
  /** Whether lanes are drawn on, in place of the clips. */
  automation: boolean;
  dot: Dot | null;
  setDot: (dot: Dot | null) => void;
  picked: ReadonlySet<number>;
  setPicked: (ids: ReadonlySet<number>) => void;
  does: ClipActions;
  /** What clips snap to, in ticks, or 0. */
  grid: number;
  /** Whether a finger picks several, instead of scrolling. */
  several: boolean;
  /** The list of tracks beside this, whose rows these go on from. */
  list: RefObject<HTMLUListElement | null> | null;
  /** Shows the notes of the clip being worked on. */
  onOpen: () => void;
};

/** The zoom that was last chosen, in pixels to a bar. */
let kept: number | undefined;

export function Timeline(props: Props) {
  const { state, picked, setPicked, does, grid, several, list, onOpen } = props;
  const { automation, dot, setDot } = props;
  const { info } = state;
  const { tracks } = info;
  const scroller = useRef<HTMLDivElement>(null);
  const room = useRef<HTMLDivElement>(null);
  const sheet = useRef<HTMLCanvasElement>(null);
  const line = useRef<HTMLCanvasElement>(null);
  const size = useSize(scroller, 800, 400);
  const playing = useSyncExternalStore(transport.subscribe, transport.get);
  const [scroll, setScroll] = useState({ left: 0, top: 0 });
  const [row, setRow] = useState(ROW);
  const [zoom, setZoom] = useState(kept);
  kept = zoom;
  /** What has to stay in its place on the screen when the zoom changes. */
  const anchor = useRef<{ tick: number; x: number } | null>(null);
  /** Clips in the hand. The song has them only once they are let go. */
  const [hand, setHand] = useState<readonly Picked[]>([]);
  const [brace, setBrace] = useState<LoopInfo | null>(null);
  const [box, setBox] = useState<Box | null>(null);
  /** A lane in the hand, and which of its points is held. */
  const [curve, setCurve] = useState<{ row: number; points: readonly LanePoint[]; index?: number } | null>(null);
  const [flag, setFlag] = useState<{ from: number; to: number } | null>(null);
  /** Whether Shift is down, for finer changes. */
  const fine = useRef(false);
  const { params } = useSyncExternalStore(store.subscribe, store.get);
  const taken = useSyncExternalStore(takenOver.subscribe, takenOver.get);
  useSyncExternalStore(shownLanes.subscribe, shownLanes.get);
  const drag = useRef<{ pointer: number; does: Drag } | null>(null);
  /** Where the pointer was last, for when the page moves under it. */
  const last = useRef({ x: 0, y: 0 });
  const fingers = useRef(new Map<number, { x: number; y: number }>());
  const pinch = useRef<{ wide: number; perBar: number; tick: number } | null>(null);
  const colours = useRef<Colours | null>(null);
  const lastClick = useRef({ on: "", time: 0 });
  const following = useRef(true);

  const element = scroller.current;
  const [across, tall] = element
    ? [element.offsetWidth - element.clientWidth, element.offsetHeight - element.clientHeight]
    : [0, 0];
  const bar = barOf(info);
  const head = list ? 0 : HEAD;
  const over = Math.max(info.loop?.end ?? 0, ...tracks.flatMap((t) => t.clips.map(endOf)));
  const used = Math.ceil(over / bar);
  const length = (used + SPARE) * bar;
  /** The zoom that shows all of the song, with a little room to add to it. */
  const fit = () => (scroller.current!.clientWidth - head) / Math.max(used + 2, SPARE);
  const perBar = zoom ?? NARROW;
  const roof = roofOf(info);
  const view: Lanes = {
    width: size.width - across,
    height: size.height - tall,
    ...scroll,
    row,
    perTick: perBar / bar,
    head,
    roof,
  };
  const step = grid || SHORTEST;
  const lanes = automation ? tracks.map((t, row) => rowOf(t, row === does.mine, params)) : [];
  const chosenDot = (row: Row) =>
    dot && dot.track === row.track.id && dot.key === row.key && dot.index < row.points.length
      ? dot.index
      : undefined;

  const readScroll = () => {
    const { scrollLeft: left, scrollTop: top } = scroller.current!;
    setScroll((was) => (was.left === left && was.top === top ? was : { left, top }));
    if (list?.current) list.current.scrollTop = top;
  };
  // The rows go on from the list's, which has its own idea of how tall they are and how far it can
  // scroll.
  useLayoutEffect(() => {
    const beside = list?.current;
    const inside = room.current!;
    if (!beside) {
      const tall = automation ? TALL_ROW : ROW;
      inside.style.height = `${roof + tracks.length * tall}px`;
      setRow(tall);
      return;
    }
    const first = beside.firstElementChild as HTMLElement | null;
    if (first) setRow(first.offsetHeight + GAP);
    const more = beside.scrollHeight - beside.clientHeight;
    inside.style.height = `${scroller.current!.clientHeight + more}px`;
  });
  useEffect(() => {
    const beside = list?.current;
    if (!beside) return;
    const follow = () => (scroller.current!.scrollTop = beside.scrollTop);
    follow();
    beside.addEventListener("scroll", follow);
    return () => beside.removeEventListener("scroll", follow);
  }, [list]);

  // Not again when the song grows, or everything would move when a clip is let go.
  useLayoutEffect(() => {
    if (zoom === undefined) setZoom(Math.max(NARROW, fit()));
  }, []);
  useLayoutEffect(() => {
    const at = anchor.current;
    if (!at) return;
    anchor.current = null;
    scroller.current!.scrollLeft = at.tick * view.perTick + head - at.x;
    readScroll();
  }, [zoom]);

  useLayoutEffect(() => {
    colours.current ??= readColours(scroller.current!);
    const from = drag.current?.does;
    drawSong(sheet.current!, view, colours.current, {
      info,
      grid,
      row: does.mine,
      picked,
      hand,
      copies: from?.kind === "move" && from.copy,
      loop: brace ?? info.loop,
      lanes: lanes.map((lane, row) => ({
        ...lane,
        ...(curve?.row === row
          ? { points: curve.points, dot: curve.index }
          : { dot: chosenDot(lane) }),
        off: lane.lane !== undefined && taken.has(lane.lane.id),
      })),
      held: curve?.index !== undefined ? { row: curve.row, point: curve.points[curve.index]! } : null,
      flag,
    });
  });

  const zoomTo = (to: number, tick: number, x: number) => {
    anchor.current = { tick, x };
    setZoom(clamp(to, Math.min(LEAST, fit()), WIDEST));
  };
  /** Makes everything this many times as wide, about a place. */
  const scale = (by: number, x = view.width / 2) => {
    following.current = false;
    const at = Math.max(head, x);
    zoomTo(perBar * by, tickAt(view, at), at);
  };

  const point = (e: { clientX: number; clientY: number }) => {
    const box = scroller.current!.getBoundingClientRect();
    return { x: e.clientX - box.left, y: e.clientY - box.top };
  };

  /** The clip at a place, and which part of it. A finger takes the ends only of one that is picked. */
  const hit = (x: number, y: number, finger: boolean) => {
    if (x < head || y < roof || automation) return undefined;
    const row = rowAt(view, y);
    const slack = finger ? 10 : 2;
    const tick = tickAt(view, x);
    const near = (c: ClipInfo) => Math.max(c.at - tick, tick - endOf(c), 0) * view.perTick;
    let clip: ClipInfo | undefined;
    for (const c of tracks[row]?.clips ?? []) {
      const reach = !finger || picked.has(c.id) ? slack : 0;
      if (near(c) <= reach && (!clip || near(c) < near(clip))) clip = c;
    }
    if (!clip) return undefined;
    const edge = Math.min(finger ? 20 : 8, (clip.length * view.perTick) / 4);
    const ends = !finger || picked.has(clip.id);
    let part: "move" | "start" | "end" = "move";
    if (ends && x < xOf(view, clip.at) + edge) part = "start";
    else if (ends && x > xOf(view, endOf(clip)) - edge) part = "end";
    return { clip, row, part };
  };
  /** The lane at a place, and the point of it there, or else whether its line is there. */
  const hitLane = (x: number, y: number, finger: boolean) => {
    const row = rowAt(view, y);
    const lane = lanes[row];
    if (!lane || x < head || y < roof) return undefined;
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
    return { row, lane, index, line, tick, value };
  };
  /** The tempo change at a place. */
  const hitFlag = (x: number, finger: boolean) =>
    info.tempo.findLast((t) => {
      const by = x - xOf(view, t.at);
      return by >= (finger ? -10 : -3) && by <= FLAG;
    });

  const setLane = (row: Row, points: readonly LanePoint[], index?: number) => {
    const change = redrawn(row, points);
    if (change) attempt(change);
    setDot(index === undefined ? null : { track: row.track.id, key: row.key, index });
  };
  /** Takes a point out of its lane. */
  const drop = (row: Row, index: number) => setLane(row, row.points.filter((_, i) => i !== index));
  const valueOf = (row: number, y: number) => 1 - (y - heightOf(view, row, 1)) / travelIn(view);
  /** Where a new point goes: on the grid, and as high as the pointer. */
  const newAt = (row: number, x: number, y: number): LanePoint => ({
    at: Math.max(0, nearest(tickAt(view, x), grid)),
    value: lanes[row]!.scale.round(valueOf(row, y)),
  });

  /** The part of the loop's brace at a place. */
  const grip = (x: number, finger: boolean) => {
    const { loop } = info;
    if (!loop) return undefined;
    const [from, to] = [xOf(view, loop.start), xOf(view, loop.end)];
    const reach = finger ? 16 : 7;
    if (Math.abs(x - to) <= reach) return "end";
    if (Math.abs(x - from) <= reach) return "start";
    return x > from && x < to ? "all" : undefined;
  };

  const seekTo = (x: number) => seek(Math.max(0, nearest(tickAt(view, x), grid)));

  /** Whether a press is the second of two on one thing. */
  const again = (on: string, time: number) => {
    const twice = lastClick.current.on === on && time - lastClick.current.time < DOUBLE_MS;
    lastClick.current = { on, time: twice ? 0 : time };
    return twice;
  };

  /** A press that went nowhere. */
  const click = (x: number, y: number, finger: boolean, add: boolean, fresh: boolean, time: number) => {
    const over = hit(x, y, finger);
    const row = rowAt(view, y);
    const lane = hitLane(x, y, finger);
    if (lane) {
      // Only a finger gets here: a mouse has hold of what it presses.
      if (row !== does.mine) return choose(lane.lane.track.id);
      const { points, index } = put(lane.lane.points, undefined, newAt(row, x, y));
      return setLane(lane.lane, points, index);
    }
    const on = over ? `clip ${over.clip.id}` : `row ${row}`;
    const twice = again(on, time);
    const track = tracks[row];
    if (over) {
      if (twice) {
        does.pick([over.clip.id]);
        return onOpen();
      }
      if (!add) return does.pick([over.clip.id]);
      // The press has picked it already if it was not.
      if (fresh) return;
      const ids = new Set(picked);
      if (!ids.delete(over.clip.id)) ids.add(over.clip.id);
      return setPicked(ids);
    }
    if (track) choose(track.id);
    if (x < head) return;
    if (twice && track) return does.add(row, tickAt(view, x));
    if (!add) setPicked(new Set());
    seekTo(x);
  };

  const startPinch = () => {
    const [a, b] = [...fingers.current.values()] as [Point, Point];
    drag.current = null;
    letGo();
    pinch.current = { wide: Math.abs(a.x - b.x), perBar, tick: tickAt(view, (a.x + b.x) / 2) };
  };
  const letGo = () => {
    setCurve(null);
    setFlag(null);
    setHand([]);
    setBrace(null);
    setBox(null);
  };

  const down = (e: PointerEvent<HTMLDivElement>) => {
    const { x, y } = point(e);
    // A click on a scroll bar is the browser's.
    if (x > view.width || y > view.height) return;
    const finger = e.pointerType === "touch";
    if (finger) {
      fingers.current.set(e.pointerId, { x, y });
      if (fingers.current.size === 2) startPinch();
      if (fingers.current.size > 1) return;
    }
    if (drag.current || e.button !== 0) return;
    following.current = false;
    last.current = { x, y };
    const begin = (does: Drag) => {
      drag.current = { pointer: e.pointerId, does };
      if (does.kind !== "tap") scroller.current!.setPointerCapture(e.pointerId);
    };
    const tick = tickAt(view, x);
    fine.current = e.shiftKey;
    if (y >= TOP && y < roof && x >= head) {
      const at = hitFlag(x, finger)?.at;
      if (at === undefined) {
        begin({ kind: "ruler" });
        return seekTo(x);
      }
      // The tempo to type in is that of the playhead.
      seek(at);
      return begin({ kind: "tempo", from: at, tick, x, y });
    }
    const lane = hitLane(x, y, finger);
    if (lane) {
      const { row, index } = lane;
      const { points } = lane.lane;
      const mine = row === does.mine;
      // A finger that is not on a point may be about to scroll.
      if (finger && (!mine || index === undefined)) return begin({ kind: "tap", x, y });
      if (!mine) choose(lane.lane.track.id);
      const place = { row, points, tick, x, y };
      if (index !== undefined) {
        return begin({ kind: "point", ...place, index, from: points[index]! });
      }
      if (lane.line && points.length) {
        const next = firstFrom(points, tick);
        return begin({ kind: "line", ...place, next });
      }
      // The first press on another track only chooses it.
      if (!mine) return;
      const from = newAt(row, x, y);
      begin({ kind: "point", ...place, index: undefined, from });
      return setCurve({ row, ...put(points, undefined, from) });
    }
    if (y < TOP && x >= head) {
      const part = grip(x, finger);
      if (y > BRACE || (finger && !part)) {
        begin({ kind: "ruler" });
        return seekTo(x);
      }
      if (part) return begin({ kind: "loop", part, from: info.loop!, tick });
      // A loop drawn where there was none.
      const start = Math.max(0, nearest(tick, grid));
      return begin({ kind: "loop", part: "end", from: { start, end: start, on: true }, tick: start });
    }
    const over = hit(x, y, finger);
    const add = e.shiftKey || several;
    const place = { tick, row: rowAt(view, y), x, y };
    if (over && (!finger || picked.has(over.clip.id))) {
      const fresh = !picked.has(over.clip.id);
      if (fresh && add) setPicked(new Set([...picked, over.clip.id]));
      else if (fresh) does.pick([over.clip.id]);
      const copy = e.ctrlKey || e.metaKey || e.altKey;
      const kind = copy ? "move" : over.part;
      return begin({ kind, held: over.clip, ...place, copy, fresh });
    }
    if (x < head || (finger && (over || !several))) return begin({ kind: "tap", x, y });
    begin({ kind: "box", ...place, also: add ? picked : new Set() });
  };

  /** Takes what is in the hand to a place. */
  const go = (from: Drag, x: number, y: number, finger: boolean) => {
    const tick = tickAt(view, x);
    if (from.kind === "ruler") return seekTo(x);
    if (from.kind === "tap") {
      if (Math.hypot(x - from.x, y - from.y) > STRAY) drag.current = null;
      return;
    }
    if (from.kind === "loop") {
      const { start, end } = from.from;
      const by = tick - from.tick;
      if (from.part === "all") {
        const at = Math.max(0, nearest(start + by, grid));
        return setBrace({ start: at, end: at + end - start, on: true });
      }
      const edges = from.part === "end" ? [start, nearest(end + by, grid)] : [nearest(start + by, grid), end];
      const [low, high] = edges.map((t) => Math.max(0, t)).sort((a, b) => a - b) as [number, number];
      return setBrace({ start: low, end: Math.max(high, low + step), on: true });
    }
    const far = Math.hypot(x - from.x, y - from.y) >= (finger ? STRAY : 3);
    // Along with what has scrolled by meanwhile.
    const across = Math.abs(tick - from.tick) * view.perTick;
    if (from.kind === "tempo") {
      if (from.from === 0 || (!flag && !far)) return;
      const to = Math.max(1, nearest(from.from + tick - from.tick, grid));
      return setFlag({ from: from.from, to });
    }
    if (from.kind === "point" || from.kind === "line") {
      if (!curve && !far) return;
      const { scale } = lanes[from.row]!;
      const up = ((from.y - y) / travelIn(view)) * (fine.current ? 0.1 : 1);
      if (from.kind === "line") {
        const points = from.points.map((p, i) =>
          i === from.next || i === from.next - 1 ? { ...p, value: scale.round(p.value + up) } : p,
        );
        return setCurve({ row: from.row, points });
      }
      // Goes up or down alone until it is clear that it is to move along too.
      const at = across < STRAY && curve?.points[curve.index ?? 0]?.at === from.from.at
        ? from.from.at
        : nearest(from.from.at + tick - from.tick, grid);
      const value = up ? scale.round(from.from.value + up) : from.from.value;
      return setCurve({ row: from.row, ...put(from.points, from.index, { at, value }) });
    }
    if (from.kind === "box") {
      if (!box && !far) return;
      const [left, right] = [from.tick, tick].sort((a, b) => a - b) as [number, number];
      const [low, high] = [from.row, rowAt(view, y)].sort((a, b) => a - b) as [number, number];
      const ids = new Set(from.also);
      tracks.slice(Math.max(0, low), high + 1).forEach((track) => {
        for (const c of track.clips) if (c.at < right && endOf(c) > left) ids.add(c.id);
      });
      setPicked(ids);
      const [x0, x1] = [Math.max(head, xOf(view, left)), Math.min(view.width, xOf(view, right))];
      const [y0, y1] = [Math.max(roof, yOf(view, low)), Math.min(view.height, yOf(view, high + 1))];
      return setBox({ left: x0, top: y0, width: Math.max(0, x1 - x0), height: Math.max(0, y1 - y0) });
    }
    if (!hand.length && !far) return;
    const by = tick - from.tick;
    const { held } = from;
    if (from.kind === "move") {
      return setHand(does.shifted(nearest(held.at + by, grid) - held.at, rowAt(view, y) - from.row));
    }
    const end = endOf(held);
    // No shorter than a step of the grid, or than it is already.
    const least = Math.min(step, held.length);
    if (from.kind === "end") {
      const to = Math.max(held.at + least, nearest(end + by, grid));
      return setHand([{ clip: { ...held, length: to - held.at }, row: from.row }]);
    }
    const at = clamp(nearest(held.at + by, grid), 0, end - least);
    const offset = (((held.offset + at - held.at) % held.loop) + held.loop) % held.loop;
    setHand([{ clip: { ...held, at, length: end - at, offset }, row: from.row }]);
  };

  const move = (e: PointerEvent<HTMLDivElement>) => {
    const { x, y } = point(e);
    if (fingers.current.has(e.pointerId)) fingers.current.set(e.pointerId, { x, y });
    if (pinch.current) {
      const [a, b] = [...fingers.current.values()];
      if (!a || !b) return;
      const { wide, perBar, tick } = pinch.current;
      const by = Math.max(0.1, Math.abs(a.x - b.x) / Math.max(40, wide));
      return zoomTo(perBar * by, tick, (a.x + b.x) / 2);
    }
    if (!drag.current) {
      if (e.pointerType !== "mouse") return;
      const cursor = () => {
        if (x < head) return "pointer";
        if (y < BRACE) {
          const part = grip(x, false);
          return part === "all" ? "grab" : part ? "ew-resize" : "crosshair";
        }
        if (y < TOP) return "pointer";
        if (y < roof) return hitFlag(x, false)?.at ? "ew-resize" : "pointer";
        const lane = hitLane(x, y, false);
        if (lane) return lane.index !== undefined ? "move" : lane.line && lane.lane.points.length ? "ns-resize" : "crosshair";
        const over = hit(x, y, false);
        return over ? (over.part === "move" ? "grab" : "ew-resize") : "default";
      };
      scroller.current!.style.cursor = cursor();
      return;
    }
    if (drag.current.pointer !== e.pointerId) return;
    last.current = { x, y };
    fine.current = e.shiftKey;
    go(drag.current.does, x, y, e.pointerType === "touch");
  };

  const up = (e: PointerEvent<HTMLDivElement>) => {
    fingers.current.delete(e.pointerId);
    if (pinch.current) {
      if (fingers.current.size === 0) pinch.current = null;
      return;
    }
    if (drag.current?.pointer !== e.pointerId) return;
    const from = drag.current.does;
    drag.current = null;
    const finger = e.pointerType === "touch";
    const add = e.shiftKey || several;
    if (from.kind === "tap") click(from.x, from.y, finger, add, false, e.timeStamp);
    else if (from.kind === "loop") {
      if (brace) attempt({ type: "loop", ...brace });
    } else if (from.kind === "box") {
      if (!box) click(from.x, from.y, finger, add, false, e.timeStamp);
    } else if (from.kind === "tempo") {
      if (flag) attempt({ type: "tempo.move", ...flag });
      else if (again(`tempo ${from.from}`, e.timeStamp) && from.from > 0) {
        attempt({ type: "tempo.remove", at: from.from });
      }
    } else if (from.kind === "point") {
      const row = lanes[from.row]!;
      if (curve) setLane(row, curve.points, curve.index);
      else if (from.index !== undefined) {
        const twice = again(`point ${row.key} ${from.from.at} ${from.from.value}`, e.timeStamp);
        if (twice) drop(row, from.index);
        else setDot({ track: row.track.id, key: row.key, index: from.index });
      }
    } else if (from.kind === "line") {
      const row = lanes[from.row]!;
      if (curve) setLane(row, curve.points);
      else if (from.row === does.mine) {
        const { points, index } = put(from.points, undefined, newAt(from.row, from.x, from.y));
        setLane(row, points, index);
      }
    } else if (from.kind !== "ruler") {
      const [first] = hand;
      if (!first) click(from.x, from.y, finger, add, from.fresh, e.timeStamp);
      else if (from.kind === "move") does.put(hand, from.copy);
      else does.trim(first.clip);
    }
    letGo();
  };

  /** The browser took the pointer, as it does to scroll. Nothing was done. */
  const cancel = (e: PointerEvent<HTMLDivElement>) => {
    fingers.current.delete(e.pointerId);
    if (fingers.current.size === 0) pinch.current = null;
    if (drag.current?.pointer !== e.pointerId) return;
    drag.current = null;
    letGo();
  };

  /** What a key does to the chosen track's lane. */
  const laneKey = (key: string, shift: boolean): boolean => {
    const row = lanes[does.mine];
    if (!row) return false;
    const { points, scale } = row;
    const index = chosenDot(row);
    const choose = (to: number) =>
      setDot({ track: row.track.id, key: row.key, index: clamp(to, 0, points.length - 1) });
    if (key === "Escape") setDot(null);
    else if (key === "." || key === ",") {
      if (!points.length) return true;
      const next = firstFrom(points, here());
      choose(index === undefined ? next : index + (key === "." ? 1 : -1));
    } else if (key === "Enter") {
      const at = Math.round(here());
      const value = scale.round(valueAt(points, at, scale.stepped) ?? row.rest);
      const made = put(points, undefined, { at, value });
      setLane(row, made.points, made.index);
    } else if (index === undefined) return false;
    else if (key === "Delete" || key === "Backspace") drop(row, index);
    else {
      const by = { ArrowLeft: -step, ArrowRight: step }[key];
      const up = { ArrowUp: 1, ArrowDown: -1 }[key];
      if (by === undefined && up === undefined) return false;
      const { at, value } = points[index]!;
      // Ten at a time with Shift.
      const more = (up ?? 0) * scale.step * (shift && !scale.stepped ? 10 : 1);
      const to = { at: at + (by ?? 0), value: scale.round(value + more) };
      const made = put(points, index, to);
      setLane(row, made.points, made.index);
    }
    return true;
  };

  const keys = (e: KeyboardEvent) => {
    const target = e.target instanceof Element ? e.target : null;
    if (target?.closest("input, select, .presets") || drag.current || e.defaultPrevented) return;
    const { all } = does;
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    const act = (): boolean => {
      if (automation && (e.ctrlKey || e.metaKey)) return false;
      if (e.ctrlKey || e.metaKey) {
        const named = {
          a: does.everything,
          c: does.copy,
          x: does.cut,
          v: does.paste,
          d: does.duplicate,
          e: does.split,
          l: does.loop,
        }[key];
        named?.();
        return named !== undefined;
      }
      if (key === "+" || key === "=") scale(1.25);
      else if (key === "-") scale(0.8);
      else if (key === "0") zoomTo(fit(), 0, head);
      else if (automation) return !target?.closest("button") && laneKey(key, e.shiftKey);
      else if (key === "Escape") {
        setPicked(new Set());
      } else if (key === ".") does.next(1);
      else if (key === ",") does.next(-1);
      else if (key === "Enter" && !target?.closest("button")) {
        if (all.length) onOpen();
        else does.add();
      } else if (!all.length) return false;
      else if (key === "Delete" || key === "Backspace") does.remove();
      else {
        const by = { ArrowLeft: -step, ArrowRight: step }[key];
        const rows = { ArrowUp: -1, ArrowDown: 1 }[key];
        if (by === undefined && rows === undefined) return false;
        const [only] = all;
        if (!e.shiftKey) does.put(does.shifted(by ?? 0, rows ?? 0), false);
        else if (by && only && all.length === 1) {
          const { clip } = only;
          does.trim({ ...clip, length: Math.max(Math.min(step, clip.length), clip.length + by) });
        }
      }
      return true;
    };
    if (act()) e.preventDefault();
  };

  // Read by listeners and frames that outlast a render.
  const latest = useRef({ view, hit, keys, scale, go });
  latest.current = { view, hit, keys, scale, go };

  useEffect(() => {
    if (playing) following.current = true;
    let frame = 0;
    const paint = () => {
      frame = requestAnimationFrame(paint);
      const { view, go } = latest.current;
      if (!colours.current) return;
      const box = scroller.current!;
      const from = drag.current?.does;
      // At the side of the screen, a drag goes on.
      if (from && from.kind !== "tap" && from.kind !== "ruler") {
        const { x, y } = last.current;
        const by = x > view.width - SIDE ? PUSH : x < view.head + SIDE && view.left > 0 ? -PUSH : 0;
        const begun =
          from.kind === "loop" || (from.kind !== "line" && Math.abs(x - from.x) > SIDE);
        if (by && begun) {
          box.scrollLeft += by;
          go(from, x, y, false);
        }
      }
      const place = playing ? playhead() : mark();
      drawLine(line.current!, view, colours.current, place);
      const at = xOf(view, place);
      const away = at < view.head || at > view.width;
      if (playing && waiting() <= 0 && following.current && !from && away) {
        box.scrollLeft = place * view.perTick;
      }
    };
    paint();
    return () => cancelAnimationFrame(frame);
  }, [playing]);

  // React's own listeners cannot refuse a scroll or a zoom.
  useEffect(() => {
    const box = scroller.current!;
    const touch = (e: TouchEvent) => {
      // `down` has run by now. A finger on nothing in particular is a "tap", which may scroll.
      const busy = pinch.current || (drag.current && drag.current.does.kind !== "tap");
      if (busy) e.preventDefault();
    };
    const drags = (e: TouchEvent) => {
      if (pinch.current && e.cancelable) e.preventDefault();
    };
    const wheel = (e: WheelEvent) => {
      following.current = false;
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      latest.current.scale(Math.exp(-clamp(e.deltaY || e.deltaX, -50, 50) * 0.006), point(e).x);
    };
    const keys = (e: KeyboardEvent) => latest.current.keys(e);
    box.addEventListener("touchstart", touch, { passive: false });
    box.addEventListener("touchmove", drags, { passive: false });
    box.addEventListener("wheel", wheel, { passive: false });
    window.addEventListener("keydown", keys);
    return () => {
      box.removeEventListener("touchstart", touch);
      box.removeEventListener("touchmove", drags);
      box.removeEventListener("wheel", wheel);
      window.removeEventListener("keydown", keys);
    };
  }, []);

  return (
    <div
      className="roll timeline"
      ref={scroller}
      tabIndex={0}
      role="application"
      aria-label={
        automation
          ? "Automation. Page Up and Page Down choose a track. Enter adds a point at the playhead. Comma and full stop choose a point. Arrow keys move it, and with Shift further up or down. Delete removes it."
          : "Arrangement. Page Up and Page Down choose a track. Enter adds a clip at the playhead, or opens the chosen one. Comma and full stop choose a clip. Arrow keys move the chosen clips, and with Shift change the length."
      }
      onScroll={readScroll}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={cancel}
      onContextMenu={(e) => e.preventDefault()}
    >
      <div ref={room} style={{ width: head + Math.floor(length * view.perTick) }}>
        <div className="sheets">
          <canvas ref={sheet} />
          <canvas ref={line} />
          {box && <div className="box" style={box} />}
        </div>
      </div>
    </div>
  );
}
