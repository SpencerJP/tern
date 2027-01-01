// One Undo for all there is. The song keeps its own steps and so does the editor of each synth, which
// knows nothing of songs. Both number them, and this notes in what order they came.

import type { View } from "./feature";
import type { SongInfo, SongReply, TrackInfo } from "./generated/song";
import { hearHistory, stepIn } from "./player";
import { choose, follow, redo as redoSong, song, undo as undoSong } from "./song";

/** The song among what has steps. The others are its tracks, by their IDs. */
const SONG = 0;
/** How long a synth is waited for, in milliseconds, in case it has gone. */
const PATIENCE = 500;
/** How long it is said what was undone. */
const SAID_MS = 2500;

/** The numbers of the steps next in turn, or 0, and the highest seen. */
type Steps = { undo: number; redo: number; seen: number };
const steps = new Map<number, Steps>();
/** When each step was made, counting all of them. */
const made = new Map<string, number>();
/** Steps that were undone when something new was done elsewhere, and are not to come back over it. */
const over = new Set<string>();
let count = 0;

const key = (where: number, step: number) => `${where}/${step}`;

/** Where the next step to undo, or to redo, is. */
function next(again: boolean): number | undefined {
  let found: number | undefined;
  let best = again ? Number.POSITIVE_INFINITY : 0;
  for (const [where, { undo, redo }] of steps) {
    const step = key(where, again ? redo : undo);
    const at = made.get(step);
    if (at === undefined || (again && over.has(step))) continue;
    if (again ? at < best : at > best) [found, best] = [where, at];
  }
  return found;
}

export type Undoing = {
  undo: boolean;
  redo: boolean;
  /** What either of them did last, for a while, and where that is seen. */
  said: { text: string; where: View | "header" } | undefined;
};
let state: Undoing = { undo: false, redo: false, said: undefined };
const listeners = new Set<() => void>();
let forgetting: ReturnType<typeof setTimeout> | undefined;

export const undoing = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => state,
};

function tell(said: Undoing["said"]) {
  state = { undo: next(false) !== undefined, redo: next(true) !== undefined, said };
  for (const listener of listeners) listener();
}

function say(said: Undoing["said"]) {
  clearTimeout(forgetting);
  if (said) forgetting = setTimeout(() => tell(undefined), SAID_MS);
  tell(said);
}

/** What was undone is no longer said: the page shows something else now. */
export const hush = () => say(undefined);

/** Runs once a synth's steps are others than before. */
const waiting = new Map<number, () => void>();

function hear(where: number, undo: number, redo: number) {
  const old = steps.get(where);
  if (old?.undo === undo && old.redo === redo) return;
  const seen = old?.seen ?? 0;
  const top = Math.max(undo, redo);
  for (let step = seen + 1; step <= top; step++) made.set(key(where, step), ++count);
  if (undo > seen) {
    for (const [other, { redo: from, seen: to }] of steps) {
      if (other === where || !from) continue;
      for (let step = from; step <= to; step++) over.add(key(other, step));
    }
  }
  steps.set(where, { undo, redo, seen: Math.max(seen, top) });
  // With none left it may be a new synth, which counts from 1.
  if (!undo && !redo) forget(where);
  waiting.get(where)?.();
  tell(state.said);
}

function forget(where: number) {
  const seen = steps.get(where)?.seen ?? 0;
  for (let step = 1; step <= seen; step++) {
    made.delete(key(where, step));
    over.delete(key(where, step));
  }
  steps.delete(where);
}

/** Has all that was done to a new track's sound be part of adding it, which one step takes away. Call
 * once the synth has said what it did. */
export function partOfAdding(track: number) {
  const seen = steps.get(track)?.seen ?? 0;
  for (let step = 1; step <= seen; step++) made.delete(key(track, step));
  tell(state.said);
}

const SETTINGS: readonly (readonly [part: keyof TrackInfo, word: string, where: View])[] = [
  ["gain_db", "volume", "tracks"],
  ["pan", "pan", "tracks"],
  ["mute", "mute", "tracks"],
  ["solo", "solo", "tracks"],
  ["frozen", "freezing", "tracks"],
  ["name", "name", "tracks"],
  ["pads", "drum sounds", "sound"],
  ["effects", "effects", "sound"],
  ["clips", "clips", "song"],
];

/** What a step of the song changed, in words, and where that is seen. */
function difference(was: SongInfo, now: SongInfo, { tracks, lanes, sounds }: SongReply): NonNullable<Undoing["said"]> {
  const before = new Map(was.tracks.map((t) => [t.id, t]));
  const added = now.tracks.find((t) => !before.has(t.id));
  const gone = was.tracks.find((t) => !now.tracks.some((n) => n.id === t.id));
  if (added) return { text: `${added.title} is back`, where: "tracks" };
  if (gone) return { text: `${gone.title} is gone`, where: "tracks" };
  const differ = (part: (info: SongInfo) => unknown) => JSON.stringify(part(was)) !== JSON.stringify(part(now));
  if (differ((info) => info.tracks.map((t) => t.id))) return { text: "order of the tracks", where: "tracks" };
  for (const [part, word, where] of SETTINGS) {
    const found = now.tracks.find((t) => JSON.stringify(t[part]) !== JSON.stringify(before.get(t.id)![part]));
    if (found) return { text: `${word} of ${found.title}`, where };
  }
  const of = (ids: readonly number[]) => now.tracks.find((t) => ids.includes(t.id))?.title ?? "a track";
  if (sounds.length) return { text: `variation of ${of(sounds)}`, where: "sound" };
  if (lanes.length) return { text: `automation of ${of(lanes)}`, where: "song" };
  if (tracks.length) return { text: `notes of ${of(tracks)}`, where: "notes" };
  if (differ((info) => info.tempo)) return { text: "tempo", where: "header" };
  if (differ((info) => info.loop)) return { text: "loop", where: "song" };
  return { text: "variations", where: "sound" };
}

async function turn(again: boolean): Promise<string> {
  const where = next(again);
  if (where === undefined) return "";
  const word = again ? "Redone" : "Undone";
  if (where === SONG) {
    const was = song.get()!.info;
    const reply = (again ? redoSong : undoSong)();
    const found = difference(was, song.get()!.info, reply);
    say({ ...found, text: `${word}: ${found.text}` });
    return found.text;
  }
  // Shown, as what the song changes is.
  choose(where);
  const text = `sound of ${song.get()?.track?.title}`;
  await new Promise<void>((resolve) => {
    const late = setTimeout(resolve, PATIENCE);
    waiting.set(where, () => {
      clearTimeout(late);
      resolve();
    });
    stepIn(where, again);
  });
  waiting.delete(where);
  say({ text: `${word}: ${text}`, where: "sound" });
  return text;
}

/** One after another, as what is next is only known once a synth has answered. */
const asked: (() => Promise<void>)[] = [];
let busy = false;

async function work() {
  if (busy) return;
  busy = true;
  for (let act = asked.shift(); act; act = asked.shift()) await act();
  busy = false;
}

const step = (again: boolean) =>
  new Promise<string>((resolve, reject) => {
    // One of the song's is done by the time this returns, if nothing is waited for.
    asked.push(() => turn(again).then(resolve, reject));
    void work();
  });

/** Undoes what was done last, wherever that was. Gives what it was in words, or nothing if there is none. */
export const undo = () => step(false);
export const redo = () => step(true);

/** Call when the song code is there and before a song is open. */
export function followSteps() {
  hearHistory(hear);
  follow(({ info, sounds, fresh }) => {
    const there = new Set(info.tracks.map((t) => t.id));
    for (const where of [...steps.keys()]) {
      // A synth that turns to another sound starts anew.
      if (fresh || (where !== SONG && (!there.has(where) || sounds.includes(where)))) forget(where);
    }
    if (fresh) say(undefined);
    hear(SONG, info.undo, info.redo);
  });
}
