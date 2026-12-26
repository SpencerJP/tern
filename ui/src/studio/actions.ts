// What can be done to notes, for the mouse, the keyboard and the buttons alike.

import type { ClipInfo, Edit, NewNote, Note } from "./generated/song";
import { complain, mark } from "./player";
import { edit, inClip, type SongState } from "./song";

/** The shortest a note can be made by hand: a 128th. */
export const SHORTEST = 30;
const SIXTEENTH = 240;

/** At least `low`, even where `high` is below it. */
export const clamp = (value: number, low: number, high: number) =>
  Math.max(low, Math.min(high, value));

/** To the nearest line of the grid. */
export const nearest = (tick: number, snap: number) =>
  snap ? Math.round(tick / snap) * snap : Math.round(tick);

export function attempt(change: Edit, join = false): number[] {
  try {
    return edit(change, join);
  } catch (error) {
    complain(error instanceof Error ? error.message : String(error));
    return [];
  }
}

/** Moves notes together, keeping them all inside the clip. */
export function shift(all: readonly Note[], ticks: number, steps: number, length: number): Note[] {
  const least = Math.min(...all.map((n) => n.at));
  const last = Math.max(...all.map((n) => n.at + n.length));
  const by = clamp(ticks, -least, Math.max(-least, length - last));
  const low = Math.min(...all.map((n) => n.note));
  const high = Math.max(...all.map((n) => n.note));
  const up = clamp(steps, -low, 127 - high);
  return all.map((n) => ({ ...n, at: n.at + by, note: n.note + up }));
}

/** Changes where notes end, leaving none too short or past the clip. */
export const stretch = (all: readonly Note[], ticks: number, least: number, length: number) =>
  all.map((n) => ({
    ...n,
    length: clamp(n.length + ticks, Math.min(least, n.length), length - n.at),
  }));

export const level = (all: readonly Note[], by: number): Note[] =>
  all.map((n) => ({ ...n, velocity: clamp(n.velocity + by, 0.01, 1) }));

/** Notes by when they start after the first line of the grid before them all. */
let copied: { notes: NewNote[]; span: number } = { notes: [], span: 0 };

function lift(all: readonly Note[], snap: number) {
  const grid = snap || SIXTEENTH;
  const start = Math.floor(Math.min(...all.map((n) => n.at)) / grid) * grid;
  const end = Math.ceil(Math.max(...all.map((n) => n.at + n.length)) / grid) * grid;
  const notes = all.map(({ id: _, ...n }) => ({ ...n, at: n.at - start }));
  return { notes, span: end - start, end };
}

export type Actions = ReturnType<typeof actions>;

/** Everything here acts on the chosen notes, and leaves chosen what it made. */
export function actions(
  { notes }: SongState,
  clip: ClipInfo,
  chosen: ReadonlySet<number>,
  snap: number,
  choose: (ids: ReadonlySet<number>) => void,
) {
  const all: Note[] = [];
  if (chosen.size) {
    for (let i = 0; i < notes.count; i++) if (chosen.has(notes.id(i))) all.push(notes.whole(i));
  }
  const add = (made: readonly NewNote[]) => {
    // What does not fit in the clip is left out, or cut short.
    const fit = made
      .filter((n) => n.at < clip.loop)
      .map((n) => ({ ...n, length: Math.min(n.length, clip.loop - n.at) }));
    if (fit.length) choose(new Set(attempt({ type: "notes.add", clip: clip.id, notes: fit })));
  };
  const change = (to: readonly Note[]) => {
    if (to.length) attempt({ type: "notes.change", clip: clip.id, notes: [...to] });
  };
  const remove = (ids = all.map((n) => n.id)) => {
    if (ids.length) attempt({ type: "notes.remove", clip: clip.id, ids });
    choose(new Set());
  };
  const copy = () => {
    if (all.length) copied = lift(all, snap);
  };
  return {
    all,
    add,
    change,
    remove,
    copy,
    cut() {
      copy();
      remove();
    },
    /** Where playing starts, as in Live. */
    paste() {
      const at = Math.round(inClip(clip, mark()) ?? 0);
      add(copied.notes.map((n) => ({ ...n, at: n.at + at })));
    },
    duplicate() {
      if (!all.length) return;
      const { notes, end } = lift(all, snap);
      add(notes.map((n) => ({ ...n, at: n.at + end })));
    },
    /** All the notes, if none are chosen. */
    quantise() {
      const some = all.length ? all : Array.from({ length: notes.count }, (_, i) => notes.whole(i));
      change(
        some.map((n) => {
          // Played just before the loop came round, it was meant for the start.
          const at = nearest(n.at, snap || SIXTEENTH) % clip.loop;
          return { ...n, at, length: Math.min(n.length, clip.loop - at) };
        }),
      );
    },
    everything: () => choose(new Set(Array.from({ length: notes.count }, (_, i) => notes.id(i)))),
    /** Chooses the note after the chosen one, or before it. */
    next(by: 1 | -1) {
      if (!notes.count) return;
      const from = all.length ? notes.find(all[0]!.id) : by > 0 ? -1 : 0;
      choose(new Set([notes.id((from + by + notes.count) % notes.count)]));
    },
  };
}
