import { type PointerEvent, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { noteOff, noteOn } from "../connection";
import { useSize } from "../size";
import {
  type Colours,
  drawGrid,
  drawNotes,
  drawPlayhead,
  KEYS,
  nameOf,
  noteAt,
  readColours,
  RULER,
  STEP,
  tickAt,
  type View,
  xOf,
  yOf,
} from "./draw";
import type { ClipInfo, Edit, Note } from "./generated/song";
import { complain, playhead, seek, transport } from "./player";
import { edit, type SongState, TICKS } from "./song";

/** The narrowest a sixteenth may be, so that a finger can hit one. */
const NARROWEST = 18;
/** Room after the last bar. */
const EDGE = 12;
/** How far a finger may stray and still be tapping. */
const STRAY = 8;
const DOUBLE_MS = 350;
const HEARD_MS = 200;
const VELOCITY = 0.8;

const snap = (tick: number) => Math.round(tick / STEP) * STEP;
const clamp = (value: number, low: number, high: number) =>
  Math.max(low, Math.min(Math.max(low, high), value));

/** What a pointer is doing. */
type Drag =
  /** On the keys, playing them. */
  | { kind: "keys" }
  | { kind: "ruler" }
  /** A finger on an empty place: a tap adds a note, and anything else scrolls. */
  | { kind: "tap"; x: number; y: number }
  | { kind: "new"; from: Note; x: number }
  | { kind: "move" | "end"; held: Note; all: Note[]; x: number; y: number };

export function attempt(change: Edit): number[] {
  try {
    return edit(change);
  } catch (error) {
    complain(error instanceof Error ? error.message : String(error));
    return [];
  }
}

/** Plays a note briefly, to hear where it is. Not over a playing song, whose own notes it would
 * end. */
function hear(note: number) {
  if (transport.get()) return;
  noteOn(note, VELOCITY);
  setTimeout(() => noteOff(note), HEARD_MS);
}

/** Moves notes together, keeping them all inside the clip. */
function shift(all: readonly Note[], ticks: number, steps: number, length: number): Note[] {
  const least = Math.min(...all.map((n) => n.at));
  const last = Math.max(...all.map((n) => n.at + n.length));
  const by = clamp(ticks, -least, length - last);
  const up = clamp(
    steps,
    -Math.min(...all.map((n) => n.note)),
    127 - Math.max(...all.map((n) => n.note)),
  );
  return all.map((n) => ({ ...n, at: n.at + by, note: n.note + up }));
}

/** Changes where notes end, leaving none shorter than a step or past the clip. */
const stretch = (all: readonly Note[], ticks: number, length: number): Note[] =>
  all.map((n) => ({
    ...n,
    length: clamp(n.length + ticks, Math.min(STEP, n.length), length - n.at),
  }));

type Props = {
  state: SongState;
  clip: ClipInfo;
  chosen: ReadonlySet<number>;
  onChoose: (ids: ReadonlySet<number>) => void;
};

export function Roll({ state, clip, chosen, onChoose }: Props) {
  const { info, notes } = state;
  const length = clip.loop;
  const scroller = useRef<HTMLDivElement>(null);
  const grid = useRef<HTMLCanvasElement>(null);
  const sheet = useRef<HTMLCanvasElement>(null);
  const line = useRef<HTMLCanvasElement>(null);
  const size = useSize(scroller, 800, 400);
  const playing = useSyncExternalStore(transport.subscribe, transport.get);
  const [scroll, setScroll] = useState({ left: 0, top: 0 });
  const [held, setHeld] = useState<number | null>(null);
  /** Notes in the hand. The song has them only once they are let go. */
  const [moved, setMoved] = useState<readonly Note[]>([]);
  const drag = useRef<{ pointer: number; does: Drag } | null>(null);
  const colours = useRef<Colours | null>(null);
  /** The length of the last note made or resized, which the next one gets. */
  const usual = useRef(STEP * 2);
  const lastDown = useRef({ id: -1, time: 0 });
  /** Whether the view turns the page with the song. Not once someone takes hold of it. */
  const following = useRef(true);

  const coarse = window.matchMedia("(pointer: coarse)").matches;
  const row = coarse ? 24 : 18;
  // The whole clip where it fits.
  const box = scroller.current;
  const bars = box ? box.offsetWidth - box.clientWidth : 0;
  const perStep = Math.max(NARROWEST, (size.width - bars - KEYS - EDGE) / (length / STEP));
  const view: View = { ...size, ...scroll, row, perTick: perStep / STEP };

  // Opens on the notes there are, or around middle C.
  useLayoutEffect(() => {
    const box = scroller.current!;
    let [low, high] = [55, 67];
    if (notes.count) [low, high] = [127, 0];
    for (let i = 0; i < notes.count; i++) {
      low = Math.min(low, notes.note(i));
      high = Math.max(high, notes.note(i));
    }
    box.scrollTop = (127 - (low + high) / 2) * row - (box.clientHeight - RULER) / 2;
  }, []);

  const bar = (info.beats * 4 * TICKS) / info.unit;
  const beat = (4 * TICKS) / info.unit;
  useLayoutEffect(() => {
    colours.current ??= readColours(scroller.current!);
    drawGrid(grid.current!, view, colours.current, { length, bar, beat }, held);
  });
  useLayoutEffect(() => {
    colours.current ??= readColours(scroller.current!);
    drawNotes(sheet.current!, view, colours.current, notes, chosen, moved);
  });

  // Read by the frames below, which outlast a render.
  const latest = useRef({ view, notes, clip });
  latest.current = { view, notes, clip };
  useEffect(() => {
    if (playing) following.current = true;
    let frame = 0;
    const paint = () => {
      frame = requestAnimationFrame(paint);
      const { view, notes, clip } = latest.current;
      if (!colours.current) return;
      const place = playhead() - clip.at;
      drawPlayhead(line.current!, view, colours.current, notes, place, playing);
      const x = xOf(view, place);
      if (playing && following.current && !drag.current && (x < KEYS || x > view.width)) {
        scroller.current!.scrollLeft = place * view.perTick;
      }
    };
    paint();
    return () => cancelAnimationFrame(frame);
  }, [playing]);

  /** The place of the event on the roll, in pixels. */
  const point = (e: { clientX: number; clientY: number }) => {
    const box = scroller.current!.getBoundingClientRect();
    return { x: e.clientX - box.left, y: e.clientY - box.top };
  };

  /** The note at a place, and whether that is its end, which resizes it. */
  const hit = (x: number, y: number, finger: boolean) => {
    const { view, notes } = latest.current;
    if (x < KEYS || y < RULER) return undefined;
    const slack = finger ? 10 : 2;
    const note = noteAt(view, y);
    const tick = tickAt(view, x);
    let near: { note: Note; end: boolean } | undefined;
    for (let i = notes.from(tick + 1) - 1; i >= 0; i--) {
      if (notes.at(i) + notes.longest < tick - slack / view.perTick) break;
      if (notes.note(i) !== note) continue;
      const right = xOf(view, notes.at(i) + notes.length(i));
      if (x > right + slack) continue;
      const wide = notes.length(i) * view.perTick;
      const edge = Math.min(finger ? 20 : 8, wide / 3);
      near = { note: notes.whole(i), end: x > right - edge };
      break;
    }
    return near;
  };

  // A finger on a note, the keys or the ruler must not scroll, and the browser decides that at the
  // first touch. React's own listeners cannot say so.
  useEffect(() => {
    const box = scroller.current!;
    const touch = (e: TouchEvent) => {
      const first = e.changedTouches[0];
      if (!first) return;
      const { x, y } = point(first);
      // `down` has run by now, so a finger on an empty place is already a "tap", which may scroll.
      const busy = drag.current && drag.current.does.kind !== "tap";
      if (busy || x < KEYS || y < RULER || hit(x, y, true)) e.preventDefault();
    };
    box.addEventListener("touchstart", touch, { passive: false });
    return () => box.removeEventListener("touchstart", touch);
  }, []);

  const press = (key: number | null) => {
    if (key === held) return;
    if (held !== null) noteOff(held);
    if (key !== null) noteOn(key, VELOCITY);
    setHeld(key);
  };
  const seekTo = (x: number) => seek(clip.at + clamp(snap(tickAt(view, x)), 0, length - STEP));
  const fresh = (x: number, y: number): Note => {
    const at = clamp(Math.floor(tickAt(view, x) / STEP) * STEP, 0, length - STEP);
    const most = Math.min(usual.current, length - at);
    // No ID yet: those begin at 1.
    return { id: 0, at, length: most, note: noteAt(view, y), velocity: VELOCITY };
  };
  const add = ({ id: _, ...note }: Note) => {
    usual.current = note.length;
    onChoose(new Set(attempt({ type: "notes.add", clip: clip.id, notes: [note] })));
  };
  const remove = (ids: number[]) => {
    attempt({ type: "notes.remove", clip: clip.id, ids });
    onChoose(new Set());
  };
  const picked = (ids: ReadonlySet<number>) => {
    const all: Note[] = [];
    for (let i = 0; i < notes.count; i++) if (ids.has(notes.id(i))) all.push(notes.whole(i));
    return all;
  };

  const down = (e: PointerEvent<HTMLDivElement>) => {
    const { x, y } = point(e);
    // A click on a scroll bar is the browser's.
    const box = scroller.current!;
    if (drag.current || x > box.clientWidth || y > box.clientHeight) return;
    following.current = false;
    const finger = e.pointerType === "touch";
    const begin = (does: Drag) => {
      drag.current = { pointer: e.pointerId, does };
      if (does.kind !== "tap") box.setPointerCapture(e.pointerId);
    };
    const over = hit(x, y, finger);
    if (e.button === 2 && over) return remove([over.note.id]);
    if (e.button !== 0) return;
    if (x < KEYS) {
      begin({ kind: "keys" });
      if (y > RULER) press(noteAt(view, y));
      return;
    }
    if (y < RULER) {
      begin({ kind: "ruler" });
      return seekTo(x);
    }
    if (!over) {
      lastDown.current.id = -1;
      if (x > xOf(view, length)) return;
      if (finger) return begin({ kind: "tap", x, y });
      const note = fresh(x, y);
      setMoved([note]);
      hear(note.note);
      return begin({ kind: "new", from: note, x });
    }
    const { id } = over.note;
    // The same note twice, and not the click that made it.
    const twice = lastDown.current.id === id && e.timeStamp - lastDown.current.time < DOUBLE_MS;
    lastDown.current = { id, time: e.timeStamp };
    if (twice) return remove([id]);
    if (e.shiftKey) {
      const ids = new Set(chosen);
      if (!ids.delete(id)) ids.add(id);
      return onChoose(ids);
    }
    const ids = chosen.has(id) ? chosen : new Set([id]);
    onChoose(ids);
    hear(over.note.note);
    begin({ kind: over.end ? "end" : "move", held: over.note, all: picked(ids), x, y });
  };

  const move = (e: PointerEvent<HTMLDivElement>) => {
    const { x, y } = point(e);
    if (!drag.current) {
      const over = e.pointerType === "mouse" ? hit(x, y, false) : undefined;
      const inRoll = x > KEYS && y > RULER;
      scroller.current!.style.cursor = over
        ? over.end
          ? "ew-resize"
          : "grab"
        : inRoll
          ? "crosshair"
          : "pointer";
      return;
    }
    if (drag.current.pointer !== e.pointerId) return;
    const { does } = drag.current;
    if (does.kind === "keys") press(y > RULER ? noteAt(view, y) : null);
    else if (does.kind === "ruler") seekTo(x);
    else if (does.kind === "tap") {
      if (Math.hypot(x - does.x, y - does.y) > STRAY) drag.current = null;
    } else if (does.kind === "new") {
      // Only a real drag sets the length; a click keeps the usual one.
      if (Math.abs(x - does.x) < 4) return setMoved([does.from]);
      const end = Math.ceil(tickAt(view, x) / STEP) * STEP;
      const long = clamp(end - does.from.at, STEP, length - does.from.at);
      setMoved([{ ...does.from, length: long }]);
    } else {
      if (!moved.length && Math.hypot(x - does.x, y - does.y) < (e.pointerType === "touch" ? STRAY : 3))
        return;
      const ticks = (x - does.x) / view.perTick;
      if (does.kind === "end") {
        const from = does.held.at + does.held.length;
        return setMoved(stretch(does.all, snap(from + ticks) - from, length));
      }
      const steps = noteAt(view, y) - noteAt(view, does.y);
      const next = shift(does.all, snap(does.held.at + ticks) - does.held.at, steps, length);
      const now = (all: readonly Note[]) => all.find((n) => n.id === does.held.id)?.note;
      const sounds = now(next);
      if (sounds !== undefined && sounds !== (now(moved) ?? does.held.note)) hear(sounds);
      setMoved(next);
    }
  };

  const up = (e: PointerEvent<HTMLDivElement>) => {
    if (drag.current?.pointer !== e.pointerId) return;
    const { does } = drag.current;
    drag.current = null;
    if (does.kind === "keys") press(null);
    else if (does.kind === "tap") {
      const note = fresh(does.x, does.y);
      hear(note.note);
      add(note);
    } else if (does.kind === "new") add(moved[0] ?? does.from);
    else if (does.kind !== "ruler" && moved.length) {
      if (does.kind === "end") usual.current = moved.find((n) => n.id === does.held.id)!.length;
      attempt({ type: "notes.change", clip: clip.id, notes: [...moved] });
    }
    setMoved([]);
  };

  /** The browser took the pointer, as it does to scroll. Nothing was done. */
  const cancel = (e: PointerEvent<HTMLDivElement>) => {
    if (drag.current?.pointer !== e.pointerId) return;
    drag.current = null;
    press(null);
    setMoved([]);
  };

  const keys = (e: React.KeyboardEvent) => {
    const all = picked(chosen);
    const command = e.ctrlKey || e.metaKey;
    if (command && e.key.toLowerCase() === "a") {
      const every = Array.from({ length: notes.count }, (_, i) => notes.id(i));
      onChoose(new Set(every));
    } else if (command || drag.current) return;
    else if (e.key === "Escape") onChoose(new Set());
    else if (e.key === "Enter") {
      // Adds a note at the playhead, for those who do not use a pointer.
      const at = clamp(snap(playhead() - clip.at), 0, length - STEP);
      const note = all[0]?.note ?? 60;
      add({ id: 0, at, length: Math.min(usual.current, length - at), note, velocity: VELOCITY });
      hear(note);
    } else if (!all.length) return;
    else if (e.key === "Delete" || e.key === "Backspace") remove(all.map((n) => n.id));
    else {
      const sideways = { ArrowLeft: -STEP, ArrowRight: STEP }[e.key];
      const steps = { ArrowUp: 1, ArrowDown: -1 }[e.key];
      if (sideways === undefined && steps === undefined) return;
      const far = e.shiftKey && steps ? steps * 12 : (steps ?? 0);
      const next =
        e.shiftKey && sideways
          ? stretch(all, sideways, length)
          : shift(all, sideways ?? 0, far, length);
      attempt({ type: "notes.change", clip: clip.id, notes: next });
      if (steps) hear(next[0]!.note);
      const { view } = latest.current;
      const y = yOf(view, next[0]!.note);
      if (y < RULER || y > view.height - row) scroller.current!.scrollTop += y - view.height / 2;
    }
    e.preventDefault();
  };

  const width = KEYS + Math.floor(length * view.perTick) + EDGE;
  return (
    <div
      className="roll"
      ref={scroller}
      tabIndex={0}
      role="application"
      aria-label="Piano roll. Enter adds a note at the playhead. Arrow keys move the chosen notes, and with Shift change their length."
      onScroll={(e) => setScroll({ left: e.currentTarget.scrollLeft, top: e.currentTarget.scrollTop })}
      onWheel={() => (following.current = false)}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={cancel}
      onKeyDown={keys}
      onContextMenu={(e) => e.preventDefault()}
    >
      <div style={{ width, height: 128 * row + RULER }}>
        <div className="sheets">
          <canvas ref={grid} />
          <canvas ref={sheet} />
          <canvas ref={line} />
        </div>
      </div>
    </div>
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
  return `${nameOf(state.notes.note(i))} at ${bar}.${count}.${sixteenth}, ${long} sixteenth${long === 1 ? "" : "s"} long`;
}
