// What a feature can add to the studio, and the list of those there are. The rest of the studio goes by
// this and never names one, so that any of them can be left out (PLAN-FEATURES.md, part 2).

import type { ComponentType, ReactNode } from "react";
import type { Guide } from "./guide";
import type { ClipInfo, TrackInfo } from "./generated/song";
import type { LayerView } from "./layer";
import type { SongState } from "./song";

/** What is on show. On a wide screen the tracks always are, beside one of the others. */
export type View = "tracks" | "song" | "notes" | "sound";

/**
 * Where a part can go. Each says where and in what order, and never how the page is laid out.
 *
 * - `tracks`: after the button that adds a track
 * - `transport`: after the loop
 * - `sound`: in the bar beside the preset
 * - `chain`: in the sound's chain, between the instrument and the volume
 * - `link`: what one of the chain's links has to set, while that is open in place of the instrument
 * - `header`: in its menu, where a `Press` says in words what it does
 * - `panel`: across the page, under the header
 */
export type PlaceName = "tracks" | "transport" | "sound" | "chain" | "link" | "header" | "panel";

/** `order` counts among the parts of one place. */
export type Part = { place: PlaceName; order?: number; Part: ComponentType<{ track: TrackInfo | undefined }> };

/** How the tracks of a kind of instrument are shown, for any but the synth. */
export type InstrumentView = {
  shows: (track: TrackInfo) => boolean;
  /** What to call it. */
  name: string;
  /** How many bars of a new clip repeat. Without it, all do. */
  repeats?: number;
  /** Where the computer's keys play. */
  octave: number;
  /** In place of the presets, the piano, and the synth's editor. */
  Picker: ComponentType<{ track: TrackInfo }>;
  Keys: ComponentType<{ track: TrackInfo; open: boolean; onOpen: (open: boolean) => void }>;
  Sound: ComponentType<{ track: TrackInfo }>;
  /** `roll` is the piano roll of the clip, with something before its other tools. */
  Notes: ComponentType<{ state: SongState; clip: ClipInfo; roll: (before: ReactNode) => ReactNode }>;
  Hint: ComponentType<{ view: View }>;
};

/** A track as a command gets it, once its turn has come. `now` is as it is by then. */
export type Doing = { track: TrackInfo; now: () => TrackInfo };

export type Commands = {
  /** On `tern`. They run in turn, as all of its own do. Each says what it takes, and checks it. */
  page?: Record<string, (...what: any[]) => unknown>;
  /** On each track. */
  track?: Record<string, (on: Doing, ...what: any[]) => unknown>;
};

/** Something that is heard besides a track, to match its loudness. */
export type Rival = {
  subscribe: (listener: () => void) => () => void;
  /** What it is now. Another one is measured again. */
  get: () => unknown;
  /** In LUFS, or null if it is silent. Only asked if there is one. */
  loudness: () => Promise<number | null>;
};

/** Something of a track that its feature knows the sound has to hear of. */
export type News = {
  /** Which function in crates/studio/src/page.rs reads the bytes: `studio_<what>`. */
  what: string;
  bytes: Uint8Array;
  /** Whether the instrument sounds different now, so that a frozen track has to be recorded again. */
  sound: boolean;
  /** What was moved by hand, as `keyOf` has it. Its automation has no effect from then on. */
  moved?: readonly string[];
};

export type Feature = {
  id: string;
  /** Runs once, when the song code is there and before a song is open. */
  start?: () => void;
  parts?: readonly Part[];
  instrument?: InstrumentView;
  /** Compares a track with what it was before an edit. A track that is new is sent whole without this. */
  changed?: (now: TrackInfo, was: TrackInfo) => News | undefined;
  /** Something to draw on the timeline in place of clips. */
  layer?: LayerView;
  rival?: Rival;
  commands?: Commands;
  guide?: Guide;
};

let all: readonly Feature[] = [];

/** Call before anything is drawn. */
export const useOnly = (features: readonly Feature[]) => void (all = features);

export const features = () => all;

export const partsOf = (place: PlaceName): readonly Part[] =>
  all
    .flatMap(({ parts = [] }) => parts)
    .filter((part) => part.place === place)
    .sort((a, b) => (a.order ?? 0) - (b.order ?? 0));

/** How a track is shown, if not as a synth. */
export const instrumentOf = (track: TrackInfo | undefined): InstrumentView | undefined =>
  track && all.find(({ instrument }) => instrument?.shows(track))?.instrument;

/** The one there is. With a second, the page would need a way to choose. */
export const layerView = (): LayerView | undefined => all.find(({ layer }) => layer)?.layer;
