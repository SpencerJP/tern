// What the parts of a drum track's screens share: which pad is being worked on, and how to play one.

import { useSyncExternalStore } from "react";
import { noteOff, noteOn } from "../connection";
import { attempt } from "./actions";
import type { Pad } from "./generated/song";
import { transport } from "./player";

/** As `crates/song`: the notes that pads can be on. */
export const LOWEST = 36;
export const HIGHEST = 99;
const HEARD_MS = 200;

/** The note of the pad last chosen, in whichever track. */
let chosen = LOWEST;
const listeners = new Set<() => void>();

export function choosePad(note: number) {
  if (note === chosen) return;
  chosen = note;
  for (const listener of listeners) listener();
}

/** The pad being worked on: the one chosen, or the first. */
export function usePad(pads: readonly Pad[]): Pad | undefined {
  const note = useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    () => chosen,
  );
  return pads.find((p) => p.note === note) ?? pads[0];
}

/** Plays a pad briefly, to hear it. Not over a playing song. */
export function hearPad(note: number, velocity = 0.8) {
  if (transport.get()) return;
  noteOn(note, velocity);
  setTimeout(() => noteOff(note), HEARD_MS);
}

/** Changes a pad. With `join`, it undoes together with the change before. */
export const setPad = (track: number, pad: Pad, join = false, note = pad.note) =>
  attempt({ type: "pad.set", track, note, pad }, join);

/** A colour for each pad, from those of the synth's parts. */
const HUES = ["osc", "filter", "env", "lfo", "macro", "fx", "played"];
export const padHue = (index: number) => `var(--${HUES[index % HUES.length]})`;
