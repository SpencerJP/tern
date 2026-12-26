// Writes down what is played while the song plays. A note goes where the song was heard to be when
// its key went down, which is earlier than where the player has got to by then.

import { attempt, SHORTEST } from "./actions";
import { barOf } from "./clips";
import { beatsIn, choose, clipAt, follow, inClip, song, TICKS } from "./song";
import { heard, hearKeys, mark, play, playhead, transport, waiting } from "./player";

/** Bars of metronome before a recording that starts the song. */
const COUNT_IN = 1;
/** How early a first note can be, in beats, and still be meant for the start. */
const EARLY = 0.5;

/** `at` is when in the song its key went down, and `track` the one that was being worked on. */
type Open = { at: number; velocity: number; begun: number; track: number };

let armed = false;
const open = new Map<number, Open>();
/** The track that the last change to the song put a note of this take in, so that they undo together. */
let mine: number | undefined;
/** The clip this take made, where there was none. */
let made: number | undefined;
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
  mine = made = undefined;
  for (const listener of listeners) listener();
}

export function record() {
  arm(!armed);
  if (armed && !transport.get()) play(COUNT_IN);
}

function begin(note: number, velocity: number, time: number) {
  const track = song.get()?.track;
  const wait = waiting(time);
  if (!track || wait > EARLY) return;
  const at = Math.round(wait > 0 ? mark() : playhead(time));
  open.set(note, { at, velocity, begun: time, track: track.id });
  // Shows where it goes.
  const into = clipAt(track, at);
  if (into) choose(null, into.id);
}

/** Makes room for a note where there is no clip: whole bars, as far as the next clip. */
function room(track: number, at: number, length: number) {
  const { info } = song.get()!;
  const clips = info.tracks.find((t) => t.id === track)?.clips;
  if (!clips) return;
  const bar = barOf(info);
  const end = Math.ceil((at + length) / bar) * bar;
  const before = clips.findLast((c) => c.at <= at);
  if (before && before.id === made) {
    // The clip this take made goes on.
    attempt({ type: "clip.loop", clip: made, loop: end - before.at, fill: false }, mine === track);
  } else {
    const next = Math.min(end, ...clips.filter((c) => c.at > at).map((c) => c.at));
    const start = Math.max(Math.floor(at / bar) * bar, before ? before.at + before.length : 0);
    const long = Math.max(1, next - start);
    const clip = { track, at: start, length: long, loop: Math.max(SHORTEST, long), offset: 0, notes: [] };
    [made] = attempt({ type: "clips.add", clips: [clip] }, mine === track);
  }
  mine = track;
}

function end(note: number, time: number) {
  const from = open.get(note);
  open.delete(note);
  if (!from) return;
  const { track, at, velocity } = from;
  const { tempo } = song.get()!.info;
  const long = Math.round(beatsIn(tempo, at / TICKS, time - from.begun) * TICKS);
  const find = () => {
    const now = song.get()!.info.tracks.find((t) => t.id === track);
    return now && clipAt(now, at);
  };
  adding = true;
  if (!find()) room(track, at, Math.max(SHORTEST, long));
  const into = find();
  if (into?.loop) {
    const start = inClip(into, at)!;
    const length = Math.max(1, Math.min(Math.max(SHORTEST, long), into.loop - start));
    const notes = [{ at: start, length, note, velocity }];
    attempt({ type: "notes.add", clip: into.id, notes }, mine === track);
    mine = track;
    if (song.get()?.track?.id === track) choose(null, into.id);
  }
  adding = false;
}

/** The notes whose keys are down, as far as they have got. */
export function held() {
  const shown = song.get()?.clip;
  if (!open.size || !shown) return [];
  const { track } = song.get()!;
  const now = inClip(shown, playhead());
  return [...open].flatMap(([note, { at: begun, velocity, track: its }]) => {
    const at = its === track?.id ? inClip(shown, begun) : undefined;
    if (at === undefined) return [];
    // Past the end of the loop, it ends there.
    const length = Math.max(SHORTEST, (now === undefined || now < at ? shown.loop : now) - at);
    return [{ id: 0, at, length, note, velocity }];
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
