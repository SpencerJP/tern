// Writes down what is played while the song plays. A note goes where the song was heard to be when
// its key went down, which is earlier than where the player has got to by then.

import { attempt, SHORTEST } from "./actions";
import type { ClipInfo } from "./generated/song";
import { follow, song, TICKS } from "./song";
import { heard, hearKeys, mark, play, playhead, transport, waiting } from "./player";

/** Bars of metronome before a recording that starts the song. */
const COUNT_IN = 1;
/** How early a first note can be, in beats, and still be meant for the start. */
const EARLY = 0.5;

/** `into` is the clip that was on show when its key went down. */
type Open = { at: number; velocity: number; begun: number; into: ClipInfo };

let armed = false;
const open = new Map<number, Open>();
/** The clip that the last change to the song put a note of this take in, so that they undo together. */
let mine: number | undefined;
let adding = false;
const listeners = new Set<() => void>();

export const recording = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => armed,
};

function arm(now: boolean) {
  if (now === armed) return;
  if (!now) for (const note of [...open.keys()]) end(note, heard());
  armed = now;
  mine = undefined;
  for (const listener of listeners) listener();
}

export function record() {
  arm(!armed);
  if (armed && !transport.get()) play(COUNT_IN);
}

function begin(note: number, velocity: number, time: number) {
  const into = song.get()?.clip;
  const wait = waiting(time);
  if (!into || wait > EARLY) return;
  const at = Math.round((wait > 0 ? mark() : playhead(time)) - into.at);
  if (at >= 0 && at < into.loop) open.set(note, { at, velocity, begun: time, into });
}

function end(note: number, time: number) {
  const from = open.get(note);
  open.delete(note);
  if (!from) return;
  const { into } = from;
  const { bpm } = song.get()!.info;
  const long = Math.round(((time - from.begun) * bpm * TICKS) / 60);
  const length = Math.max(1, Math.min(Math.max(SHORTEST, long), into.loop - from.at));
  adding = true;
  const made = { at: from.at, length, note, velocity: from.velocity };
  attempt({ type: "notes.add", clip: into.id, notes: [made] }, mine === into.id);
  adding = false;
  mine = into.id;
}

/** The notes whose keys are down, as far as they have got. */
export function held() {
  const shown = song.get()?.clip;
  if (!open.size || !shown) return [];
  const now = playhead() - shown.at;
  const here = [...open].filter(([, { into }]) => into.id === shown.id);
  return here.map(([note, { at, velocity, into }]) => {
    // Past the end of the loop, it ends there.
    const length = Math.max(SHORTEST, (now < at ? into.loop : now) - at);
    return { id: 0, at, length, note, velocity };
  });
}

/** Starts listening to the keys. Call once, when a song is open. */
export function followKeys() {
  hearKeys(({ note, velocity, time }) => {
    if (velocity === 0) end(note, time);
    else if (armed && transport.get()) begin(note, velocity, time);
  });
  follow(() => {
    if (!adding) mine = undefined;
  });
  transport.subscribe(() => {
    if (!transport.get()) arm(false);
  });
}
