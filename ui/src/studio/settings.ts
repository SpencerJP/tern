// How someone likes to work, kept in this browser. None of it is part of a song.

import { useSyncExternalStore } from "react";
import type { View } from "./feature";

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
  /** Whether the velocities are on show under the notes. */
  velocity: boolean;
  /** Whether the keys or pads are on show, by what is above them. */
  keys: Partial<Record<View, boolean>>;
  /** Whether synths play with fewer voices, to spare a slow machine. Files are made in full. */
  light: boolean;
};

const KEY = "tern-studio";

const roomy = window.matchMedia("(min-height: 640px) and (min-width: 720px)").matches;
const usual: Settings = {
  tool: "draw",
  snap: 240,
  grid: BAR,
  metronome: false,
  velocity: roomy,
  keys: {},
  light: false,
};

/** What is kept under a name, or nothing. */
function read(key: string): Record<string, unknown> {
  try {
    return (JSON.parse(localStorage.getItem(key) ?? "{}") as Record<string, unknown> | null) ?? {};
  } catch {
    return {};
  }
}

/** Keeps some settings in this browser. */
function store<T extends object>(key: string, first: T) {
  let current = first;
  const listeners = new Set<() => void>();
  const subscribe = (listener: () => void) => {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  };
  const get = () => current;
  return {
    subscribe,
    get,
    set(change: Partial<T>) {
      current = { ...current, ...change };
      try {
        localStorage.setItem(key, JSON.stringify(current));
      } catch {
        // Not kept, then. It still holds for this visit.
      }
      for (const listener of listeners) listener();
    },
    use: () => useSyncExternalStore(subscribe, get),
  };
}

function usualOr(kept: Partial<Settings>): Settings {
  const settings = { ...usual, ...kept };
  if (!SNAPS.some(([, ticks]) => ticks === settings.snap)) settings.snap = usual.snap;
  if (!GRIDS.some(([, ticks]) => ticks === settings.grid)) settings.grid = usual.grid;
  return settings;
}

export const settings = store(KEY, usualOr(read(KEY)));
export const { set, use: useSettings } = settings;

/** A feature's own settings, under its name. Some were once kept among the rest, and are found there. */
export function kept<T extends object>(feature: string, usual: T) {
  const old = Object.entries(read(KEY)).filter(([name]) => name in usual);
  const key = `${KEY}:${feature}`;
  return store<T>(key, { ...usual, ...Object.fromEntries(old), ...read(key) });
}
