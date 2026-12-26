import { type PointerEvent, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { noteOff, noteOn } from "../connection";
import { useSize } from "../size";
import { type Actions, clamp, level, nearest, SHORTEST, shift, stretch } from "./actions";
import {
  type Colours,
  drawGrid,
  drawNotes,
  drawPlayhead,
  floorOf,
  KEYS,
  nameOf,
  noteAt,
  readColours,
  RULER,
  STEP,
  tickAt,
  velocityAt,
  type View,
  xOf,
  yOf,
} from "./draw";
import type { ClipInfo, Note } from "./generated/song";
import { playhead, seek, transport, waiting } from "./player";
import { held as recorded } from "./record";
import { type Settings, set } from "./settings";
import { inClip, inSong, type SongState, TICKS } from "./song";

/** The least width of a sixteenth to begin with, for a finger and for a mouse, and the widest. */
const NARROW = [18, 11] as const;
const WIDEST = 160;
const ROWS = [10, 48] as const;
const LANE = 64;
/** Room after the last bar. */
const EDGE = 12;
/** How far a finger may stray and still be tapping. */
const STRAY = 8;
const DOUBLE_MS = 350;
const HEARD_MS = 200;

/** What a pointer is doing. */
type Drag =
  /** On the keys, playing them. */
  | { kind: "keys" }
  | { kind: "ruler" }
  /** A finger on an empty place: a tap adds a note, and anything else scrolls. */
  | { kind: "tap"; x: number; y: number }
  | { kind: "new"; from: Note; x: number }
  /** `copy` leaves the notes where they are and adds others. */
  | { kind: "move" | "end"; held: Note; all: Note[]; x: number; y: number; copy: boolean }
  /** Choosing what is in a box from here, besides `also`. */
  | { kind: "box"; tick: number; high: number; x: number; y: number; also: ReadonlySet<number> }
  /** Raising and lowering the chosen notes' velocities together. */
  | { kind: "level"; all: Note[]; from: number }
  /** Setting the velocity of each note passed. */
  | { kind: "paint"; x: number; notes: Map<number, Note> };

type Box = { left: number; top: number; width: number; height: number };
/** Two fingers, how far apart they began, and what was between them. */
type Pinch = { wide: number; tall: number; perStep: number; row: number; tick: number; rows: number };

/** Plays a note briefly, to hear where it is. Not over a playing song, whose own notes it would
 * end. */
function hear(note: number, velocity = 0.8) {
  if (transport.get()) return;
  noteOn(note, velocity);
  setTimeout(() => noteOff(note), HEARD_MS);
}

/** The parts of a clip's loop that it is too short to come to. */
function unheard({ length, loop, offset }: ClipInfo): [number, number][] {
  if (length >= loop) return [];
  const end = offset + length;
  return end <= loop ? [[0, offset], [end, loop]] : [[end - loop, offset]];
}

type Props = {
  state: SongState;
  clip: ClipInfo;
  chosen: ReadonlySet<number>;
  onChoose: (ids: ReadonlySet<number>) => void;
  does: Actions;
  settings: Settings;
};

/** The zoom that was last chosen. Each track has a roll of its own, and they share this. */
let kept: { perStep: number | null; row: number } | undefined;

export function Roll({ state, clip, chosen, onChoose, does, settings }: Props) {
  const { info, notes } = state;
  const { snap, tool } = settings;
  const length = clip.loop;
  const scroller = useRef<HTMLDivElement>(null);
  const grid = useRef<HTMLCanvasElement>(null);
  const sheet = useRef<HTMLCanvasElement>(null);
  const line = useRef<HTMLCanvasElement>(null);
  const counter = useRef<HTMLDivElement>(null);
  const size = useSize(scroller, 800, 400);
  const playing = useSyncExternalStore(transport.subscribe, transport.get);
  const [scroll, setScroll] = useState({ left: 0, top: 0 });
  const coarse = window.matchMedia("(pointer: coarse)").matches;
  /** `perStep` is null for as wide as it needs to be. */
  const [zoom, setZoom] = useState(kept ?? { perStep: null, row: coarse ? 24 : 18 });
  kept = zoom;
  /** What has to stay in its place on the screen when the zoom changes. */
  const anchor = useRef<{ tick: number; rows: number; x: number; y: number } | null>(null);
  const [held, setHeld] = useState<number | null>(null);
  /** Notes in the hand. The song has them only once they are let go. */
  const [moved, setMoved] = useState<readonly Note[]>([]);
  const [box, setBox] = useState<Box | null>(null);
  const drag = useRef<{ pointer: number; does: Drag } | null>(null);
  const fingers = useRef(new Map<number, { x: number; y: number }>());
  const pinch = useRef<Pinch | null>(null);
  const colours = useRef<Colours | null>(null);
  /** The last note made or resized, whose length and velocity the next one gets. */
  const usual = useRef({ length: STEP * 2, velocity: 0.8 });
  const lastDown = useRef({ id: -1, time: 0, x: 0, y: 0 });
  /** Whether the view turns the page with the song. Not once someone takes hold of it. */
  const following = useRef(true);

  const element = scroller.current;
  const [across, tall] = element
    ? [element.offsetWidth - element.clientWidth, element.offsetHeight - element.clientHeight]
    : [0, 0];
  const { row } = zoom;
  // The whole clip where it fits.
  const fit = (size.width - across - KEYS - EDGE) / (length / STEP);
  const least = coarse ? NARROW[0] : NARROW[1];
  const narrowest = Math.min(fit, least);
  const perStep = zoom.perStep === null ? Math.max(least, fit) : zoom.perStep;
  const view: View = {
    width: size.width - across,
    height: size.height - tall,
    ...scroll,
    row,
    perTick: perStep / STEP,
    lane: settings.velocity ? LANE : 0,
  };
  const step = snap || SHORTEST;

  // A new grid is a wish for notes of that length.
  useEffect(() => {
    if (snap) usual.current.length = snap;
  }, [snap]);

  // Opens on the notes there are, or around middle C.
  useLayoutEffect(() => {
    const box = scroller.current!;
    let [low, high] = [55, 67];
    if (notes.count) [low, high] = [127, 0];
    for (let i = 0; i < notes.count; i++) {
      low = Math.min(low, notes.note(i));
      high = Math.max(high, notes.note(i));
    }
    const middle = (127 - (low + high) / 2) * row;
    box.scrollTop = middle - (box.clientHeight - RULER - view.lane) / 2;
  }, []);

  const readScroll = () => {
    const { scrollLeft: left, scrollTop: top } = scroller.current!;
    setScroll((was) => (was.left === left && was.top === top ? was : { left, top }));
  };
  useLayoutEffect(() => {
    const at = anchor.current;
    if (!at) return;
    anchor.current = null;
    scroller.current!.scrollLeft = at.tick * view.perTick + KEYS - at.x;
    scroller.current!.scrollTop = at.rows * row - (at.y - RULER);
    readScroll();
  }, [zoom]);

  const bar = (info.beats * 4 * TICKS) / info.unit;
  const beat = (4 * TICKS) / info.unit;
  useLayoutEffect(() => {
    colours.current ??= readColours(scroller.current!);
    const song = { length, bar, beat, snap, unheard: unheard(clip) };
    drawGrid(grid.current!, view, colours.current, song, held);
  });
  useLayoutEffect(() => {
    colours.current ??= readColours(scroller.current!);
    drawNotes(sheet.current!, view, colours.current, notes, chosen, moved);
  });

  const zoomTo = (perStep: number, row: number, at: { tick: number; rows: number }, x: number, y: number) => {
    anchor.current = { ...at, x, y };
    setZoom({
      perStep: clamp(perStep, narrowest, WIDEST),
      row: clamp(row, ROWS[0], ROWS[1]),
    });
  };
  /** What is at a place, for `zoomTo` to keep there. */
  const under = (x: number, y: number) => ({
    tick: tickAt(view, x),
    rows: (y - RULER + view.top) / row,
  });
  /** Makes everything this many times as wide and tall, about a place. */
  const scale = (wide: number, tall: number, x = view.width / 2, y = view.height / 2) => {
    following.current = false;
    zoomTo(perStep * wide, row * tall, under(Math.max(KEYS, x), y), Math.max(KEYS, x), y);
  };

  /** The place of the event on the roll, in pixels. */
  const point = (e: { clientX: number; clientY: number }) => {
    const box = scroller.current!.getBoundingClientRect();
    return { x: e.clientX - box.left, y: e.clientY - box.top };
  };

  /** The note at a place, and whether that is its end, which resizes it. */
  const hit = (x: number, y: number, finger: boolean) => {
    if (x < KEYS || y < RULER || y > floorOf(view)) return undefined;
    const slack = finger ? 10 : 2;
    const note = noteAt(view, y);
    const tick = tickAt(view, x);
    for (let i = notes.from(tick + 1) - 1; i >= 0; i--) {
      if (notes.at(i) + notes.longest < tick - slack / view.perTick) break;
      if (notes.note(i) !== note) continue;
      const right = xOf(view, notes.at(i) + notes.length(i));
      if (x > right + slack) continue;
      const wide = notes.length(i) * view.perTick;
      const edge = Math.min(finger ? 20 : 8, wide / 3);
      return { note: notes.whole(i), end: x > right - edge };
    }
    return undefined;
  };

  const press = (key: number | null) => {
    if (key === held) return;
    if (held !== null) noteOff(held);
    if (key !== null) noteOn(key, 0.8);
    setHeld(key);
  };
  const seekTo = (x: number) => {
    const to = inSong(clip, clamp(nearest(tickAt(view, x), snap), 0, length - step), playhead());
    if (to !== undefined) seek(to);
  };
  const fresh = (x: number, y: number): Note => {
    const at = clamp(Math.floor(tickAt(view, x) / step) * step, 0, length - step);
    const { length: long, velocity } = usual.current;
    // No ID yet: those begin at 1.
    return { id: 0, at, length: Math.min(long, length - at), note: noteAt(view, y), velocity };
  };
  const add = ({ id: _, ...note }: Note) => {
    usual.current = { length: note.length, velocity: note.velocity };
    does.add([note]);
  };

  /** Chooses the notes in the box from where the drag began to here. */
  const choose = (from: Extract<Drag, { kind: "box" }>, x: number, y: number) => {
    const [left, right] = [from.tick, tickAt(view, x)].sort((a, b) => a - b) as [number, number];
    const [low, high] = [from.high, noteAt(view, y)].sort((a, b) => a - b) as [number, number];
    const ids = new Set(from.also);
    for (let i = notes.from(left - notes.longest); i < notes.count && notes.at(i) < right; i++) {
      const inside = notes.at(i) + notes.length(i) > left;
      if (inside && notes.note(i) >= low && notes.note(i) <= high) ids.add(notes.id(i));
    }
    onChoose(ids);
    const [x0, y0] = [xOf(view, from.tick), yOf(view, high)];
    setBox({
      left: Math.max(KEYS, Math.min(x0, x)),
      top: Math.max(RULER, y0),
      width: Math.abs(x - x0),
      height: Math.min(floorOf(view), yOf(view, low - 1)) - Math.max(RULER, y0),
    });
  };

  /** Sets the velocity of the notes that start between the last place and this one. */
  const paint = (from: Extract<Drag, { kind: "paint" }>, x: number, y: number) => {
    const [left, right] = [from.x, x].sort((a, b) => a - b) as [number, number];
    from.x = x;
    const end = tickAt(view, right + 5);
    for (let i = notes.from(tickAt(view, left - 5)); i < notes.count && notes.at(i) <= end; i++) {
      from.notes.set(notes.id(i), { ...notes.whole(i), velocity: velocityAt(view, y) });
    }
    setMoved([...from.notes.values()]);
  };

  const startPinch = () => {
    const [a, b] = [...fingers.current.values()] as [{ x: number; y: number }, { x: number; y: number }];
    drag.current = null;
    press(null);
    setMoved([]);
    setBox(null);
    pinch.current = {
      wide: Math.abs(a.x - b.x),
      tall: Math.abs(a.y - b.y),
      perStep,
      row,
      ...under((a.x + b.x) / 2, (a.y + b.y) / 2),
    };
  };
  const movePinch = (from: Pinch) => {
    const [a, b] = [...fingers.current.values()];
    if (!a || !b) return;
    // Fingers side by side say nothing of the height, and one above the other nothing of the width.
    const ratio = (now: number, then: number) => (then > 60 ? Math.max(0.1, now / then) : 1);
    zoomTo(
      from.perStep * ratio(Math.abs(a.x - b.x), from.wide),
      from.row * ratio(Math.abs(a.y - b.y), from.tall),
      from,
      (a.x + b.x) / 2,
      (a.y + b.y) / 2,
    );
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
    if (drag.current) return;
    following.current = false;
    const begin = (does: Drag) => {
      drag.current = { pointer: e.pointerId, does };
      if (does.kind !== "tap") scroller.current!.setPointerCapture(e.pointerId);
    };
    const over = hit(x, y, finger);
    if (e.button === 2 && over) return does.remove([over.note.id]);
    if (e.button !== 0) return;
    if (x < KEYS) {
      if (y > floorOf(view)) return;
      begin({ kind: "keys" });
      if (y > RULER) press(noteAt(view, y));
      return;
    }
    if (y < RULER) {
      begin({ kind: "ruler" });
      return seekTo(x);
    }
    if (y > floorOf(view)) {
      // On a chosen note's stem, all the chosen ones go together. Anywhere else sets each passed.
      const near = does.all.some((n) => Math.abs(xOf(view, n.at) - x) < (finger ? 14 : 7));
      if (near) return begin({ kind: "level", all: does.all, from: velocityAt(view, y) });
      const from: Drag = { kind: "paint", x, notes: new Map() };
      paint(from, x, y);
      return begin(from);
    }
    const last = lastDown.current;
    const id = over?.note.id ?? -1;
    // Twice on the same note, and not the click that made it.
    const twice =
      last.id === id &&
      e.timeStamp - last.time < DOUBLE_MS &&
      Math.hypot(last.x - x, last.y - y) < STRAY * 2;
    lastDown.current = { id, time: e.timeStamp, x, y };
    if (!over) {
      if (x > xOf(view, length)) return;
      if (tool === "select" || e.shiftKey) {
        if (twice) {
          const note = fresh(x, y);
          hear(note.note);
          return add(note);
        }
        const also: ReadonlySet<number> = e.shiftKey ? chosen : new Set();
        onChoose(also);
        return begin({ kind: "box", tick: tickAt(view, x), high: noteAt(view, y), x, y, also });
      }
      if (finger) return begin({ kind: "tap", x, y });
      const note = fresh(x, y);
      setMoved([note]);
      hear(note.note);
      return begin({ kind: "new", from: note, x });
    }
    if (twice) return does.remove([id]);
    if (e.shiftKey) {
      const ids = new Set(chosen);
      if (!ids.delete(id)) ids.add(id);
      return onChoose(ids);
    }
    const all = chosen.has(id) ? does.all : [over.note];
    if (!chosen.has(id)) onChoose(new Set([id]));
    hear(over.note.note, over.note.velocity);
    const copy = e.ctrlKey || e.metaKey || e.altKey;
    begin({ kind: over.end && !copy ? "end" : "move", held: over.note, all, x, y, copy });
  };

  const move = (e: PointerEvent<HTMLDivElement>) => {
    const { x, y } = point(e);
    if (fingers.current.has(e.pointerId)) fingers.current.set(e.pointerId, { x, y });
    if (pinch.current) return movePinch(pinch.current);
    if (!drag.current) {
      if (e.pointerType !== "mouse") return;
      const over = hit(x, y, false);
      const cursor = () => {
        if (over) return over.end ? "ew-resize" : "grab";
        if (x < KEYS || y < RULER) return "pointer";
        if (y > floorOf(view)) return "ns-resize";
        return tool === "draw" ? "crosshair" : "default";
      };
      scroller.current!.style.cursor = cursor();
      return;
    }
    if (drag.current.pointer !== e.pointerId) return;
    const from = drag.current.does;
    if (from.kind === "keys") press(y > RULER && y < floorOf(view) ? noteAt(view, y) : null);
    else if (from.kind === "ruler") seekTo(x);
    else if (from.kind === "tap") {
      if (Math.hypot(x - from.x, y - from.y) > STRAY) drag.current = null;
    } else if (from.kind === "box") {
      if (box || Math.hypot(x - from.x, y - from.y) > 3) choose(from, x, y);
    } else if (from.kind === "paint") paint(from, x, y);
    else if (from.kind === "level") setMoved(level(from.all, velocityAt(view, y) - from.from));
    else if (from.kind === "new") {
      // Only a real drag sets the length; a click keeps the usual one.
      if (Math.abs(x - from.x) < 4) return setMoved([from.from]);
      const end = Math.ceil(tickAt(view, x) / step) * step;
      const long = clamp(end - from.from.at, step, length - from.from.at);
      setMoved([{ ...from.from, length: long }]);
    } else {
      const least = e.pointerType === "touch" ? STRAY : 3;
      if (!moved.length && Math.hypot(x - from.x, y - from.y) < least) return;
      const ticks = (x - from.x) / view.perTick;
      const { at, length: long, note } = from.held;
      if (from.kind === "end") {
        const by = nearest(at + long + ticks, snap) - (at + long);
        return setMoved(stretch(from.all, by, step, length));
      }
      const steps = noteAt(view, y) - noteAt(view, from.y);
      const next = shift(from.all, nearest(at + ticks, snap) - at, steps, length);
      const mine = from.all.findIndex((n) => n.id === from.held.id);
      const now = next[mine]?.note;
      if (now !== undefined && now !== (moved[mine]?.note ?? note)) hear(now);
      setMoved(from.copy ? next.map((n) => ({ ...n, id: 0 })) : next);
    }
  };

  const up = (e: PointerEvent<HTMLDivElement>) => {
    fingers.current.delete(e.pointerId);
    if (pinch.current) {
      // The finger still down does nothing until it is lifted too.
      if (fingers.current.size === 0) pinch.current = null;
      return;
    }
    if (drag.current?.pointer !== e.pointerId) return;
    const from = drag.current.does;
    drag.current = null;
    if (from.kind === "keys") press(null);
    else if (from.kind === "tap") {
      const note = fresh(from.x, from.y);
      hear(note.note);
      add(note);
    } else if (from.kind === "new") add(moved[0] ?? from.from);
    else if (from.kind === "box") {
      // A click on nothing says where to play and paste from, as in Live.
      if (!box && !e.shiftKey) seekTo(from.x);
    } else if (from.kind !== "ruler" && moved.length) {
      if (from.kind === "end") {
        usual.current.length = moved.find((n) => n.id === from.held.id)!.length;
      } else if (from.kind === "level" || from.kind === "paint") {
        usual.current.velocity = moved[0]!.velocity;
      }
      if (from.kind === "move" && from.copy) does.add(moved.map(({ id: _, ...n }) => n));
      else does.change(moved);
    }
    setMoved([]);
    setBox(null);
  };

  /** The browser took the pointer, as it does to scroll. Nothing was done. */
  const cancel = (e: PointerEvent<HTMLDivElement>) => {
    fingers.current.delete(e.pointerId);
    if (fingers.current.size === 0) pinch.current = null;
    if (drag.current?.pointer !== e.pointerId) return;
    drag.current = null;
    press(null);
    setMoved([]);
    setBox(null);
  };

  const keys = (e: KeyboardEvent) => {
    const target = e.target instanceof Element ? e.target : null;
    if (target?.closest("input, select, .presets") || drag.current || e.defaultPrevented) return;
    const { all } = does;
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    const command = e.ctrlKey || e.metaKey;
    const act = (): boolean => {
      if (command) {
        const by = { ArrowUp: 0.05, ArrowDown: -0.05 }[key];
        const named = {
          a: does.everything,
          c: does.copy,
          x: does.cut,
          v: does.paste,
          d: does.duplicate,
        }[key];
        if (by && all.length) does.change(level(all, by));
        else if (named) named();
        else return false;
        return true;
      }
      if (key === "q") does.quantise();
      else if (key === "b") set({ tool: tool === "draw" ? "select" : "draw" });
      else if (key === "+" || key === "=") scale(1.25, 1);
      else if (key === "-") scale(0.8, 1);
      else if (key === "0") setZoom({ ...zoom, perStep: null });
      else if (key === "Escape") onChoose(new Set());
      else if (key === ".") does.next(1);
      else if (key === ",") does.next(-1);
      else if (key === "Enter" && !target?.closest("button")) {
        // Adds a note at the playhead, for those who do not use a pointer.
        const at = clamp(nearest(inClip(clip, playhead()) ?? 0, snap), 0, length - step);
        const { length: long, velocity } = usual.current;
        const note = all[0]?.note ?? 60;
        add({ id: 0, at, length: Math.min(long, length - at), note, velocity });
        hear(note);
      } else if (!all.length) return false;
      else if (key === "Delete" || key === "Backspace") does.remove();
      else {
        const sideways = { ArrowLeft: -step, ArrowRight: step }[key];
        const steps = { ArrowUp: 1, ArrowDown: -1 }[key];
        if (sideways === undefined && steps === undefined) return false;
        const far = (steps ?? 0) * (e.shiftKey ? 12 : 1);
        const next =
          e.shiftKey && sideways
            ? stretch(all, sideways, step, length)
            : shift(all, sideways ?? 0, far, length);
        does.change(next);
        if (steps) hear(next[0]!.note);
        const y = yOf(view, next[0]!.note);
        if (y < RULER || y > floorOf(view) - row) scroller.current!.scrollTop += y - view.height / 2;
      }
      return true;
    };
    if (act()) e.preventDefault();
  };

  // Read by listeners and frames that outlast a render.
  const latest = useRef({ view, notes, clip, hit, keys, scale });
  latest.current = { view, notes, clip, hit, keys, scale };

  useEffect(() => {
    if (playing) following.current = true;
    let frame = 0;
    const paint = () => {
      frame = requestAnimationFrame(paint);
      const { view, notes, clip } = latest.current;
      if (!colours.current) return;
      // Outside the clip there is nowhere to show it.
      const place = inClip(clip, playhead()) ?? Number.NEGATIVE_INFINITY;
      const left = playing ? Math.ceil((waiting() * TICKS) / beat - 0.001) : 0;
      counter.current!.textContent = left > 0 ? String(left) : "";
      const [canvas, inks] = [line.current!, colours.current];
      drawPlayhead(canvas, view, inks, notes, place, playing && left <= 0, recorded());
      const x = xOf(view, place);
      const away = x < KEYS || x > view.width;
      if (playing && left <= 0 && following.current && !drag.current && away && place >= 0) {
        scroller.current!.scrollLeft = place * view.perTick;
      }
    };
    paint();
    return () => cancelAnimationFrame(frame);
  }, [playing, beat]);

  // React's own listeners cannot refuse a scroll or a zoom, which the browser decides on at the
  // first touch.
  useEffect(() => {
    const box = scroller.current!;
    const touch = (e: TouchEvent) => {
      const first = e.changedTouches[0];
      if (!first) return;
      const { x, y } = point(first);
      const { view, hit } = latest.current;
      // `down` has run by now, so a finger on an empty place is already a "tap", which may scroll.
      const busy = pinch.current || (drag.current && drag.current.does.kind !== "tap");
      const fixed = x < KEYS || y < RULER || y > floorOf(view);
      if (busy || fixed || hit(x, y, true)) e.preventDefault();
    };
    const drags = (e: TouchEvent) => {
      if (pinch.current && e.cancelable) e.preventDefault();
    };
    const wheel = (e: WheelEvent) => {
      following.current = false;
      // Two fingers on a trackpad arrive as this too.
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      const by = Math.exp(-clamp(e.deltaY || e.deltaX, -50, 50) * 0.006);
      const { x, y } = point(e);
      latest.current.scale(e.shiftKey ? 1 : by, e.shiftKey ? by : 1, x, y);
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

  const width = KEYS + Math.floor(length * view.perTick) + EDGE;
  // Said outright, or a browser that rounds its scroll bars shows one with nowhere to go.
  const overflowX = width > view.width + 1 ? "auto" : "hidden";
  return (
    <>
      <div
        className="roll"
        ref={scroller}
        style={{ overflowX }}
        tabIndex={0}
        role="application"
        aria-label="Piano roll. Enter adds a note at the playhead. Comma and full stop choose a note. Arrow keys move the chosen notes, with Shift change their length, and with Control their velocity."
        onScroll={readScroll}
        onPointerDown={down}
        onPointerMove={move}
        onPointerUp={up}
        onPointerCancel={cancel}
        onContextMenu={(e) => e.preventDefault()}
      >
        <div style={{ width, height: 128 * row + RULER + view.lane }}>
          <div className="sheets">
            <canvas ref={grid} />
            <canvas ref={sheet} />
            <canvas ref={line} />
            {box && <div className="box" style={box} />}
          </div>
        </div>
      </div>
      <div className="counter" ref={counter} aria-hidden />
    </>
  );
}

/** What is chosen, in words. */
export function describe(state: SongState, chosen: ReadonlySet<number>) {
  if (chosen.size > 1) return `${chosen.size} notes chosen`;
  const [id] = chosen;
  const i = id === undefined ? -1 : state.notes.find(id);
  if (i < 0) return "";
  const { beats, unit } = state.info;
  const beat = (4 * TICKS) / unit;
  const at = state.notes.at(i);
  const [bar, count] = [Math.floor(at / (beat * beats)) + 1, Math.floor((at / beat) % beats) + 1];
  const sixteenth = Math.floor((at % beat) / STEP) + 1;
  const long = Math.round((state.notes.length(i) / STEP) * 100) / 100;
  const loud = Math.round(state.notes.velocity(i) * 127);
  return `${nameOf(state.notes.note(i))} at ${bar}.${count}.${sixteenth}, ${long} sixteenth${long === 1 ? "" : "s"} long, velocity ${loud}`;
}
