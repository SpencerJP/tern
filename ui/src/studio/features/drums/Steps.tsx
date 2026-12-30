// A drum track's notes as steps: a row for each pad and a square for each sixteenth, with one
// value of the chosen pad's hits as bars under them.

import {
  type CSSProperties,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { attempt, clamp } from "../../actions";
import { choosePad, hearPad, movePad, padHue, prefs, setPad, usePad } from "./drums";
import { startReorder } from "../../reorder";
import type { ClipInfo, Note, Pad } from "../../generated/song";
import { playhead, transport, waiting } from "../../player";
import { inClip, type Notes, notesOf, type SongState, TICKS } from "../../song";

/** Ticks in a step, a sixteenth. */
export const STEP = TICKS / 4;
/** How far a finger may stray and still be tapping. */
const STRAY = 8;
/** The furthest the bars show a hit pitched, either way. */
const BEND = 12;

/** The steps a clip's loop has. A note a little early or late is on the nearest. */
export const stepsOf = (loop: number) => Math.max(1, Math.ceil(loop / STEP));
export const stepOf = (at: number, loop: number) => Math.min(stepsOf(loop) - 1, Math.round(at / STEP));

/** Each pad's hits, by step. */
function hits(notes: Notes, loop: number) {
  const found = new Map<string, Note[]>();
  for (let i = 0; i < notes.count; i++) {
    const key = `${notes.note(i)} ${stepOf(notes.at(i), loop)}`;
    const there = found.get(key);
    if (there) there.push(notes.whole(i));
    else found.set(key, [notes.whole(i)]);
  }
  return found;
}

/** Puts a hit on a step, or takes those there away. */
function put(clip: ClipInfo, note: number, step: number, on: boolean, join: boolean) {
  const there = hits(notesOf(clip.id), clip.loop).get(`${note} ${step}`);
  if (on === Boolean(there)) return false;
  if (there) attempt({ type: "notes.remove", clip: clip.id, ids: there.map((n) => n.id) }, join);
  else {
    const at = step * STEP;
    const made = { at, length: Math.min(STEP, clip.loop - at), note, velocity: 0.8 };
    attempt({ type: "notes.add", clip: clip.id, notes: [made] }, join);
  }
  return true;
}

export type What = ReturnType<typeof prefs.get>["value"];
/** How each value is shown as a bar from 0 to 1, and read back from one. */
const VALUES: Record<What, { name: string; of: (n: Note) => number; to: (at: number) => Partial<Note>; say: (n: Note) => string }> = {
  velocity: {
    name: "Velocity",
    of: (n) => n.velocity,
    to: (at) => ({ velocity: clamp(Math.round(at * 100) / 100, 0.01, 1) }),
    say: (n) => String(Math.round(n.velocity * 127)),
  },
  pitch: {
    name: "Pitch",
    of: (n) => clamp((n.pitch ?? 0) / (2 * BEND) + 0.5, 0, 1),
    to: (at) => ({ pitch: Math.round(at * 2 * BEND - BEND) }),
    say: (n) => `${(n.pitch ?? 0) > 0 ? "+" : ""}${n.pitch ?? 0}`,
  },
  chance: {
    name: "Chance",
    of: (n) => n.chance ?? 1,
    to: (at) => ({ chance: clamp(Math.round(at * 20) / 20, 0.05, 1) }),
    say: (n) => `${Math.round((n.chance ?? 1) * 100)}%`,
  },
};

/** What is written on a step that is on, where it is not as usual. */
function mark(n: Note) {
  if (n.pitch) return VALUES.pitch.say(n);
  return (n.chance ?? 1) < 1 ? VALUES.chance.say(n) : "";
}

type Props = {
  state: SongState;
  clip: ClipInfo;
  pads: readonly Pad[];
};

/** A finger or the mouse going along a row, making its steps all on or all off. */
type Paint = { pointer: number; note: number; on: boolean; x: number; y: number; step: number; begun: boolean };

export function Steps({ state, clip, pads }: Props) {
  const settings = prefs.use();
  const { info, track } = state;
  const chosen = usePad(pads);
  const all = stepsOf(clip.loop);
  const bar = (info.beats * 4 * TICKS) / info.unit;
  const beat = Math.max(1, Math.round((4 * TICKS) / info.unit / STEP));
  // A bar to a page.
  const each = clamp(Math.round(bar / STEP), 1, 32);
  const pages = Math.ceil(all / each);
  const [turned, setPage] = useState(0);
  const page = Math.min(turned, pages - 1);
  const shown = Array.from({ length: Math.min(each, all - page * each) }, (_, i) => page * each + i);
  const found = hits(state.notes, clip.loop);
  const what = VALUES[settings.value];
  const playing = useSyncExternalStore(transport.subscribe, transport.get);
  const box = useRef<HTMLDivElement>(null);
  const counter = useRef<HTMLDivElement>(null);
  const paint = useRef<Paint | null>(null);
  const [cursor, setCursor] = useState<[row: number, step: number]>([0, 0]);
  const row = Math.min(cursor[0], pads.length - 1);
  const column = clamp(cursor[1], page * each, page * each + shown.length - 1);
  /** Whether the pages turn with the song. Not once someone turns one. */
  const following = useRef(true);

  // Read by frames and listeners that outlast a render.
  const latest = useRef({ clip, each, page });
  latest.current = { clip, each, page };

  useEffect(() => {
    if (playing) following.current = true;
    let frame = 0;
    const move = () => {
      frame = requestAnimationFrame(move);
      const { clip, each, page } = latest.current;
      const left = playing ? Math.ceil((waiting() * info.unit) / 4 - 0.001) : 0;
      counter.current!.textContent = left > 0 ? String(left) : "";
      const place = playing && left <= 0 ? inClip(clip, playhead()) : undefined;
      const now = place === undefined ? -1 : Math.floor(place / STEP);
      if (now >= 0 && following.current && !paint.current && Math.floor(now / each) !== page) {
        setPage(Math.floor(now / each));
      }
      for (const cell of box.current!.querySelectorAll("[data-col]")) {
        cell.classList.toggle("now", Number((cell as HTMLElement).dataset.col) === now);
      }
    };
    move();
    return () => cancelAnimationFrame(frame);
  }, [playing, info.unit]);

  const cellAt = (e: { clientX: number; clientY: number }) =>
    document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>("button[data-step]");

  const down = (e: PointerEvent) => {
    const cell = (e.target as Element).closest<HTMLElement>("button[data-step]");
    // A second finger's tap arrives as a click: see touch.ts.
    if (!cell || !e.isPrimary) return;
    const [note, step] = [Number(cell.dataset.pad), Number(cell.dataset.step)];
    choosePad(note);
    setCursor([pads.findIndex((p) => p.note === note), step]);
    const on = !hits(notesOf(clip.id), clip.loop).has(`${note} ${step}`);
    if (e.button === 2) return void put(clip, note, step, false, false);
    if (e.button !== 0) return;
    paint.current = { pointer: e.pointerId, note, on, x: e.clientX, y: e.clientY, step, begun: false };
    // A finger may be scrolling, so nothing is written until it lifts or goes sideways.
    if (e.pointerType === "touch") return;
    paint.current.begun = put(clip, note, step, on, false);
    if (on) hearPad(note);
  };
  const move = (e: PointerEvent) => {
    const from = paint.current;
    if (!from || from.pointer !== e.pointerId) return;
    if (e.pointerType === "touch" && !from.begun) {
      const [dx, dy] = [e.clientX - from.x, e.clientY - from.y];
      if (Math.hypot(dx, dy) <= STRAY) return;
      if (Math.abs(dy) > Math.abs(dx)) return void (paint.current = null);
      from.begun = put(clip, from.note, from.step, from.on, false);
    }
    const cell = cellAt(e);
    if (!cell || Number(cell.dataset.pad) !== from.note) return;
    // A quick pointer is heard of only here and there, so every step on the way is done too.
    const to = Number(cell.dataset.step);
    const by = Math.sign(to - from.step);
    while (from.step !== to) {
      from.step += by;
      if (put(clip, from.note, from.step, from.on, from.begun)) from.begun = true;
    }
  };
  const up = (e: PointerEvent) => {
    const from = paint.current;
    if (!from || from.pointer !== e.pointerId) return;
    paint.current = null;
    if (e.pointerType !== "touch" || from.begun) return;
    put(clip, from.note, from.step, from.on, false);
    if (from.on) hearPad(from.note);
  };

  // Enter, a Space reached with Tab and a second finger all arrive as a click with no pointer.
  const click = (e: MouseEvent, note: number, step: number) => {
    if (e.detail !== 0) return;
    choosePad(note);
    const on = !hits(notesOf(clip.id), clip.loop).has(`${note} ${step}`);
    put(clip, note, step, on, false);
    if (on) hearPad(note);
  };

  const keys = (e: KeyboardEvent) => {
    const cell = (e.target as Element).closest<HTMLElement>("button[data-step]");
    if (!cell || e.ctrlKey || e.metaKey || e.altKey) return;
    const [note, step] = [Number(cell.dataset.pad), Number(cell.dataset.step)];
    if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      return void put(clip, note, step, false, false);
    }
    const by = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] }[e.key];
    if (!by) return;
    e.preventDefault();
    const next: [number, number] = [
      clamp(pads.findIndex((p) => p.note === note) + by[0]!, 0, pads.length - 1),
      clamp(step + by[1]!, 0, all - 1),
    ];
    setCursor(next);
    choosePad(pads[next[0]]!.note);
    following.current = false;
    setPage(Math.floor(next[1] / each));
    requestAnimationFrame(() =>
      box.current?.querySelector<HTMLElement>(`button[data-pad="${pads[next[0]]!.note}"][data-step="${next[1]}"]`)?.focus(),
    );
  };

  // The wheel turns a hit up and down. React's own listeners cannot refuse the scroll.
  useEffect(() => {
    const grid = box.current!;
    let last = "";
    let when = 0;
    const wheel = (e: WheelEvent) => {
      const cell = (e.target as Element).closest<HTMLElement>("button[data-step]");
      if (!cell || e.ctrlKey) return;
      const { clip } = latest.current;
      const there = hits(notesOf(clip.id), clip.loop).get(`${cell.dataset.pad} ${cell.dataset.step}`);
      if (!there) return;
      e.preventDefault();
      const key = `${cell.dataset.pad} ${cell.dataset.step}`;
      const join = key === last && e.timeStamp - when < 400;
      [last, when] = [key, e.timeStamp];
      const by = e.deltaY < 0 ? 0.05 : -0.05;
      const changed = there.map((n) => ({ ...n, velocity: clamp(n.velocity + by, 0.01, 1) }));
      attempt({ type: "notes.change", clip: clip.id, notes: changed }, join);
    };
    grid.addEventListener("wheel", wheel, { passive: false });
    return () => grid.removeEventListener("wheel", wheel);
  }, []);

  /** Sets the values of the hits under the pointer, and under all of the way it has come. */
  const drawing = useRef({ begun: false, x: 0, y: 0 });
  const draw = (e: PointerEvent, begin: boolean) => {
    if (begin) drawing.current = { begun: false, x: e.clientX, y: e.clientY };
    else if (!(e.currentTarget as Element).hasPointerCapture(e.pointerId)) return;
    const { x, y } = drawing.current;
    const [left, right] = [Math.min(x, e.clientX), Math.max(x, e.clientX)];
    if (!chosen) return;
    const there = hits(notesOf(clip.id), clip.loop);
    const changed: Note[] = [];
    let differs = false;
    for (const stick of (e.currentTarget as Element).querySelectorAll<HTMLElement>("[data-stick]")) {
      const at = stick.getBoundingClientRect();
      if (at.right <= left || at.left > right) continue;
      // How high the pointer was as it passed the middle of this bar.
      const along = e.clientX === x ? 1 : clamp((at.left + at.width / 2 - x) / (e.clientX - x), 0, 1);
      const height = y + (e.clientY - y) * along;
      const to = what.to(clamp((at.bottom - height) / at.height, 0, 1));
      for (const note of there.get(`${chosen.note} ${stick.dataset.stick}`) ?? []) {
        const next = { ...note, ...to };
        differs ||= what.of(next) !== what.of(note);
        changed.push(next);
      }
    }
    drawing.current.x = e.clientX;
    drawing.current.y = e.clientY;
    if (!differs) return;
    attempt({ type: "notes.change", clip: clip.id, notes: changed }, drawing.current.begun);
    drawing.current.begun = true;
  };

  if (!chosen || !track) return <p className="empty">This drum track has no pads. Add one under Sound.</p>;
  const columns = { "--steps": shown.length } as CSSProperties;
  const beside = (step: number) => (Math.floor(step / beat) % 2 ? " other" : "");
  return (
    <div className="steps" ref={box} style={columns}>
      {pages > 1 && (
        <div className="pages" role="group" aria-label="Which bar">
          {Array.from({ length: pages }, (_, i) => (
            <button
              key={i}
              type="button"
              aria-pressed={i === page}
              onClick={() => {
                following.current = false;
                setPage(i);
              }}
            >
              {i + 1}
            </button>
          ))}
        </div>
      )}
      <div
        className="chooser"
        role="group"
        aria-label="Pad"
        onPointerDown={(e) => startReorder(e, "button", "across", (from, to) => movePad(track.id, pads, from, to))}
      >
        {pads.map((pad, i) => (
          <button
            key={pad.note}
            type="button"
            style={{ "--hue": padHue(pad) } as CSSProperties}
            aria-pressed={pad.note === chosen.note}
            onClick={() => {
              choosePad(pad.note);
              hearPad(pad.note);
            }}
          >
            {pad.name || `Pad ${i + 1}`}
          </button>
        ))}
      </div>
      <div
        className="grid"
        onPointerDownCapture={(e) => {
          if ((e.target as Element).closest(".padname")) {
            startReorder(e, ".row", "down", (from, to) => movePad(track.id, pads, from, to));
          }
        }}
        onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={() => (paint.current = null)} onKeyDown={keys} onContextMenu={(e) => e.preventDefault()}>
        {pads.map((pad, i) => {
          const name = pad.name || `Pad ${i + 1}`;
          return (
            <div
              key={pad.note}
              className={pad.note === chosen.note ? "row chosen" : "row"}
              role="group"
              aria-label={name}
              style={{ "--hue": padHue(pad) } as CSSProperties}
            >
              <div className="head">
                <button
                  type="button"
                  className="padname"
                  aria-current={pad.note === chosen.note}
                  title={`${name}. Click to choose it and hear it, drag to move it; its sound is under Sound.`}
                  onClick={() => {
                    choosePad(pad.note);
                    hearPad(pad.note);
                  }}
                >
                  <span>{name}</span>
                </button>
                <button type="button" className="mute" aria-label={`Mute ${name}`} title="Mute" aria-pressed={pad.mute ?? false} onClick={() => setPad(track.id, { ...pad, mute: !pad.mute })}>
                  M
                </button>
                <button type="button" className="solo" aria-label={`Solo ${name}`} title="Solo: hear only this pad, and others with it on" aria-pressed={pad.solo ?? false} onClick={() => setPad(track.id, { ...pad, solo: !pad.solo })}>
                  S
                </button>
              </div>
              {shown.map((step) => {
                const there = found.get(`${pad.note} ${step}`);
                const first = there?.[0];
                const off = there?.some((n) => n.at !== step * STEP);
                return (
                  <button
                    key={step}
                    type="button"
                    className={`cell${beside(step)}${first ? " on" : ""}${(first?.chance ?? 1) < 1 ? " maybe" : ""}${off ? " off" : ""}`}
                    style={first && ({ "--v": first.velocity } as CSSProperties)}
                    data-pad={pad.note}
                    data-step={step}
                    data-col={step}
                    tabIndex={i === row && step === column ? 0 : -1}
                    aria-pressed={Boolean(first)}
                    aria-label={`${name}, step ${step + 1}${first ? `, velocity ${VALUES.velocity.say(first)}${off ? ", off the grid" : ""}` : ""}`}
                    onClick={(e) => click(e, pad.note, step)}
                  >
                    {first && <small>{mark(first)}</small>}
                  </button>
                );
              })}
            </div>
          );
        })}
      </div>
      <div
        className="values"
        style={{ "--hue": padHue(chosen) } as CSSProperties}
        onPointerDown={(e) => {
          if (e.button !== 0 || !(e.target as Element).closest("[data-stick]")) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          draw(e, true);
        }}
        onPointerMove={(e) => draw(e, false)}
      >
        <div className="head">
          <select
            aria-label="Which value the bars show"
            title="Drag across the bars to draw this value for the steps that are on."
            value={settings.value}
            onChange={(e) => {
              prefs.set({ value: e.target.value as What });
              e.target.blur();
            }}
          >
            {Object.entries(VALUES).map(([key, v]) => (
              <option key={key} value={key}>
                {v.name}
              </option>
            ))}
          </select>
          <span>{chosen.name}</span>
        </div>
        {shown.map((step) => {
          const first = found.get(`${chosen.note} ${step}`)?.[0];
          const at = first ? what.of(first) : 0;
          const base = settings.value === "pitch" ? 0.5 : 0;
          return (
            <div
              key={step}
              className={`stick${beside(step)}${settings.value === "pitch" ? " middle" : ""}`}
              data-stick={step}
              data-col={step}
              title={first && `${what.name} ${what.say(first)}`}
            >
              {first && <i style={{ bottom: `${Math.min(at, base) * 92 + 2}%`, height: `${Math.abs(at - base) * 92 + 2}%` }} />}
            </div>
          );
        })}
      </div>
      <div className="counter" ref={counter} aria-hidden />
    </div>
  );
}
