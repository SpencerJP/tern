// What the parts of a drum track's screens share: which pad is being worked on, and how to play one.

import { useSyncExternalStore } from "react";
import { noteOff, noteOn } from "../../../connection";
import { attempt } from "../../actions";
import type { Pad } from "../../generated/song";
import { transport } from "../../player";
import { kept } from "../../settings";

export const prefs = kept("drums", {
  /** Whether the notes are shown on the piano roll, to place them off the steps. */
  roll: false,
  /** Which value of a step the bars under the grid show. */
  value: "velocity" as "velocity" | "pitch" | "chance",
});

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

/** Puts the pad that was at `from` in the list at `to`. */
export function movePad(track: number, pads: readonly Pad[], from: number, to: number) {
  const next = [...pads];
  next.splice(to, 0, ...next.splice(from, 1));
  attempt({ type: "drums.kit", track, pads: next });
}

/** A colour for each pad, from those of the synth's parts. It goes by the pad's note, so that a pad
 * keeps it wherever it is put. */
const HUES = ["osc", "filter", "env", "lfo", "macro", "fx", "played"];
export const padHue = ({ note }: Pad) => `var(--${HUES[(note - LOWEST) % HUES.length]})`;
