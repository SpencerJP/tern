// Plays the part of a reference that counts, past the mixer. In place of the song, too, to turn between
// the two as between variations.

import { hush, speakers } from "../../player";
import { hear, type Reference } from "./references";

/** How long it takes to fade out, in seconds. */
const FADE = 0.01;

/** `instead` while the song is not heard for it. */
type Hearing = { id: string; loop: boolean; instead: boolean } | undefined;

let hearingNow: Hearing;
let source: AudioBufferSourceNode | undefined;
let gain: GainNode | undefined;
const listeners = new Set<() => void>();

export const hearing = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => hearingNow,
};

function tell(now: Hearing) {
  hearingNow = now;
  hush(now?.instead ? stopReference : undefined);
  for (const listener of listeners) listener();
}

export function stopReference() {
  const context = speakers();
  if (!source || !gain || !context) return;
  const { currentTime: now } = context;
  gain.gain.setTargetAtTime(0, now, FADE / 5);
  source.stop(now + FADE);
  source = undefined;
  tell(undefined);
}

/** `db` turns it down. */
export async function playReference({ id, start, length }: Reference, how: { loop: boolean; instead: boolean; db: number }) {
  const { audio } = await hear(id);
  const context = speakers();
  stopReference();
  if (!context) return;
  const { loop, instead, db } = how;
  const node = new AudioBufferSourceNode(context, {
    buffer: audio,
    loop,
    loopStart: start,
    loopEnd: start + length,
  });
  gain = new GainNode(context, { gain: 10 ** (db / 20) });
  node.connect(gain).connect(context.destination);
  node.onended = () => source === node && stopReference();
  if (loop) node.start(0, start);
  else node.start(0, start, length);
  source = node;
  tell({ id, loop, instead });
}

/** Has what plays go by another part, and be turned down by so much. */
export function followReference({ start, length }: { start: number; length: number }, db: number) {
  if (source?.loop) [source.loopStart, source.loopEnd] = [start, start + length];
  const context = speakers();
  if (source && gain && context) gain.gain.setTargetAtTime(10 ** (db / 20), context.currentTime, FADE / 3);
}
