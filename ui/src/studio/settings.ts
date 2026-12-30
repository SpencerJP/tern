// How someone likes to work, kept in this browser. None of it is part of a song.

import { useSyncExternalStore } from "react";

/** What notes snap to, in ticks, and 0 for nothing. */
export const SNAPS: readonly (readonly [string, number])[] = [
  ["1/4", 960],
  ["1/8", 480],
  ["1/8 triplet", 320],
  ["1/16", 240],
  ["1/16 triplet", 160],
  ["1/32", 120],
  ["No snap", 0],
];

/** What clips snap to: the same, or a bar, however long that is. */
export const BAR = -1;
export const GRIDS: readonly (readonly [string, number])[] = [
  ["Bar", BAR],
  ["1/2", 1920],
  ["1/4", 960],
  ["1/8", 480],
  ["1/16", 240],
  ["No snap", 0],
];

export type Settings = {
  /** Drawing adds notes where you click; selecting draws a box around them. */
  tool: "draw" | "select";
  snap: number;
  grid: number;
  metronome: boolean;
  /** Whether the timeline shows automation, to draw it, in place of the clips. */
  automation: boolean;
  /** Whether the velocities are on show under the notes. */
  velocity: boolean;
  /** Whether a drum track's notes are shown on the piano roll, to place them off the steps. */
  roll: boolean;
  /** Which value of a drum step the bars under the grid show. */
  value: "velocity" | "pitch" | "chance";
  /** Whether synths play with fewer voices, to spare a slow machine. Files are made in full. */
  light: boolean;
  /** Whether the panel to compare with a recording is open. */
  reference: boolean;
};

const KEY = "tern-studio";

const roomy = window.matchMedia("(min-height: 640px) and (min-width: 720px)").matches;
const usual: Settings = {
  tool: "draw",
  snap: 240,
  grid: BAR,
  metronome: false,
  automation: false,
  velocity: roomy,
  roll: false,
  value: "velocity",
  light: false,
  reference: false,
};

function read(): Settings {
  try {
    const kept = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<Settings>;
    const settings = { ...usual, ...kept };
    if (!SNAPS.some(([, ticks]) => ticks === settings.snap)) settings.snap = usual.snap;
    if (!GRIDS.some(([, ticks]) => ticks === settings.grid)) settings.grid = usual.grid;
    return settings;
  } catch {
    return usual;
  }
}

let current = read();
const listeners = new Set<() => void>();

export const settings = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => current,
};

export function set(change: Partial<Settings>) {
  current = { ...current, ...change };
  try {
    localStorage.setItem(KEY, JSON.stringify(current));
  } catch {
    // Not kept, then. It still holds for this visit.
  }
  for (const listener of listeners) listener();
}

export const useSettings = () => useSyncExternalStore(settings.subscribe, settings.get);
