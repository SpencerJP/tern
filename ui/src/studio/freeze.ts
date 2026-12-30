// Frozen tracks. A worker plays each one alone into a recording, which the audio thread then plays in
// place of its notes. Whatever changes how the track sounds has it play its notes again at once, and
// a new recording is made when that is over. Recordings are not kept: they are quick to make again.

import type { SongInfo, TrackInfo } from "./generated/song";
import { complain, hearTracks, post, rate, takenOver, wholeTrack } from "./player";
import { follow, song } from "./song";

/** How long a track is left alone before it is recorded, in ms. */
const SETTLE = 1200;
/** The most room for all of them, in bytes: 17 minutes of sound at 48 kHz. Beyond this a phone can run
 * out, and then the sound stops for good. */
const ROOM = 200e6;

/** `held` while its sound is being changed, or someone has a knob that automation moves. */
export type Freezing = "making" | "held" | "playing" | "failed";

type One = {
  state: Freezing;
  /** Goes up whenever it sounds different, so that a recording from before is known by it. */
  version: number;
  /** Its automation, as far as a recording has it in it. */
  lanes: string;
  bytes: number;
};

const ones = new Map<number, One>();
let making: { track: number; worker: Worker } | undefined;
let settling: ReturnType<typeof setTimeout> | undefined;
let tempo = "";
let shown: ReadonlyMap<number, Freezing> = new Map();
const listeners = new Set<() => void>();

export const freezing = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => shown,
};

function tell() {
  shown = new Map([...ones].map(([track, { state }]) => [track, state]));
  for (const listener of listeners) listener();
}

const knobs = (track: TrackInfo) => track.lanes.filter((l) => l.target.kind === "param");
const lanesOf = (track: TrackInfo) =>
  JSON.stringify(knobs(track).map(({ target, points }) => [target, points]));

function cancel(track?: number) {
  if (!making || (track !== undefined && making.track !== track)) return;
  making.worker.terminate();
  making = undefined;
}

function settle() {
  clearTimeout(settling);
  settling = setTimeout(next, SETTLE);
}

/** Has a track play its notes, for now. */
function change(track: number) {
  const one = ones.get(track);
  if (!one) return;
  cancel(track);
  post({ to: "thaw", track });
  Object.assign(one, { state: "making", version: one.version + 1, bytes: 0 });
  tell();
  settle();
}

function drop(track: number) {
  cancel(track);
  post({ to: "thaw", track });
  ones.delete(track);
  // Another may have been waiting for this one.
  settle();
}

/** Records the next track that wants it. One at a time: a slow machine has little to spare. */
function next() {
  const at = rate();
  if (making || !at) return;
  const taken = takenOver.get();
  const wanting = song.get()?.info.tracks.find((track) => {
    const state = ones.get(track.id)?.state;
    if (state !== "making" && state !== "held") return false;
    return !knobs(track).some((lane) => taken.has(lane.id));
  });
  if (!wanting) return;
  const { id: track } = wanting;
  const one = ones.get(track)!;
  const worker = new Worker("./bouncer.js");
  making = { track, worker };
  const over = (state: Freezing, wrong?: string) => {
    cancel(track);
    one.state = state;
    if (wrong) complain(`could not freeze ${wanting.title}: ${wrong}`);
    tell();
    settle();
  };
  worker.onerror = (e) => over("failed", e.message || "part of the page is missing");
  worker.onmessage = ({ data }: MessageEvent<{ parts?: Uint8Array[]; error?: string }>) => {
    if (!data.parts) return over("failed", data.error);
    const bytes = data.parts.reduce((sum, part) => sum + part.length, 0);
    const others = [...ones.values()].reduce((sum, other) => sum + other.bytes, 0);
    if (others + bytes > ROOM) return over("failed", "frozen tracks would take too much memory");
    one.bytes = bytes;
    const buffers = data.parts.map((part) => part.buffer as ArrayBuffer);
    post({ to: "record", track, version: one.version, parts: data.parts }, buffers);
    // `frozen` says if it does not. Until then it is not to be made again.
    over("playing");
  };
  const file = wholeTrack(wanting);
  worker.postMessage({ song: file, rate: at, freeze: true }, [file.buffer]);
}

/** Keeps up with which tracks are to be frozen. */
function heed(info: SongInfo, notes: readonly number[]) {
  const before = tempo;
  tempo = JSON.stringify(info.tempo);
  for (const track of ones.keys()) {
    if (!info.tracks.some((t) => t.id === track && t.frozen)) drop(track);
  }
  for (const track of info.tracks) {
    if (!track.frozen) continue;
    const lanes = lanesOf(track);
    const one = ones.get(track.id);
    if (!one) {
      ones.set(track.id, { state: "making", version: 0, lanes, bytes: 0 });
      settle();
    } else if (tempo !== before || lanes !== one.lanes || notes.includes(track.id)) {
      one.lanes = lanes;
      change(track.id);
    }
  }
  tell();
}

/** Call after `followSong`, which has the player follow the song. */
export function followFrozen() {
  follow(({ info, tracks, fresh }) => {
    if (fresh) {
      cancel();
      ones.clear();
    }
    heed(info, tracks);
  });
  hearTracks({
    started: settle,
    sound: change,
    frozen({ track, version, plays }) {
      const one = ones.get(track);
      if (one?.version !== version || plays) return;
      Object.assign(one, { state: "held", bytes: 0 });
      tell();
    },
  });
  takenOver.subscribe(() => {
    if ([...ones.values()].some(({ state }) => state === "held" || state === "making")) settle();
  });
}
