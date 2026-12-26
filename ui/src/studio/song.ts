// The song as the page has it. The document itself is in song.wasm (crates/song), on this thread
// and not the audio one. What changes in it goes to whoever listens: the player and the disk.

import type { ClipInfo, Edit, SongInfo, SongReply, TrackInfo } from "./generated/song";

/** As `crates/song`: ticks in a quarter note. */
export const TICKS = 960;

type Wasm = {
  memory: WebAssembly.Memory;
  song_input(length: number): number;
  song_output(): number;
  song_new(): number;
  song_open(): number;
  song_edit(): number;
  song_undo(): number;
  song_redo(): number;
  song_file(): number;
  song_track(track: number): number;
  song_notes(clip: number): number;
  song_played(track: number): number;
};

/** A clip's notes by time, as numbers side by side: thousands are read after every edit. */
export class Notes {
  readonly count: number;
  /** The longest note, so that a search can start early enough to find one that reaches in. */
  readonly longest: number;
  #words: Uint32Array;
  #floats: Float32Array;

  constructor(buffer: ArrayBuffer) {
    this.#words = new Uint32Array(buffer);
    this.#floats = new Float32Array(buffer);
    this.count = this.#words.length / 5;
    let longest = 0;
    for (let i = 0; i < this.count; i++) longest = Math.max(longest, this.length(i));
    this.longest = longest;
  }

  id = (i: number) => this.#words[i * 5]!;
  at = (i: number) => this.#words[i * 5 + 1]!;
  length = (i: number) => this.#words[i * 5 + 2]!;
  note = (i: number) => this.#words[i * 5 + 3]!;
  velocity = (i: number) => this.#floats[i * 5 + 4]!;

  whole = (i: number) => ({
    id: this.id(i),
    at: this.at(i),
    length: this.length(i),
    note: this.note(i),
    velocity: this.velocity(i),
  });

  /** Where a note is in the list, or -1. */
  find(id: number) {
    for (let i = 0; i < this.count; i++) if (this.id(i) === id) return i;
    return -1;
  }

  /** The first note that starts at or after a tick. */
  from(tick: number) {
    let [low, high] = [0, this.count];
    while (low < high) {
      const middle = (low + high) >> 1;
      if (this.at(middle) < tick) low = middle + 1;
      else high = middle;
    }
    return low;
  }
}

export type SongState = {
  info: SongInfo;
  /** The one being worked on. Only a song with no tracks has none. */
  track: TrackInfo | undefined;
  /** Its clip, and the notes in that. */
  clip: ClipInfo | undefined;
  notes: Notes;
};

type Change = { tracks: number[]; info: SongInfo };

let wasm: Wasm | undefined;
let state: SongState | undefined;
const listeners = new Set<() => void>();
const followers = new Set<(change: Change) => void>();
const encoder = new TextEncoder();
const decoder = new TextDecoder();

export const song = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => state,
};

/** Hears of each change once, with the tracks that are new or whose notes it changed. */
export function follow(follower: (change: Change) => void) {
  followers.add(follower);
  return () => void followers.delete(follower);
}

function loaded(): Wasm {
  if (!wasm) throw new Error("the song is not loaded");
  return wasm;
}

function give(text: string) {
  const bytes = encoder.encode(text);
  const at = loaded().song_input(bytes.length);
  new Uint8Array(loaded().memory.buffer, at, bytes.length).set(bytes);
}

/** A copy, because the memory is written again by the next call. */
const said = (length: number) =>
  loaded().memory.buffer.slice(loaded().song_output(), loaded().song_output() + length);

const text = (length: number) => decoder.decode(said(length));

/** The song as it is now, with the track that was being worked on, or else the one in its place. */
function look(info: SongInfo, changed: readonly number[], wanted = state?.track?.id): SongState {
  const place = state?.info.tracks.findIndex((t) => t.id === wanted) ?? 0;
  const near = info.tracks[Math.max(0, Math.min(place, info.tracks.length - 1))];
  const track = info.tracks.find((t) => t.id === wanted) ?? near;
  const clip = track?.clips[0];
  const same = state && clip?.id === state.clip?.id && !changed.includes(track?.id ?? 0);
  const notes = same ? state!.notes : new Notes(said(clip ? loaded().song_notes(clip.id) : 0));
  return { info, track, clip, notes };
}

const tell = () => listeners.forEach((listener) => listener());

/** Works on another track. */
export function choose(track: number) {
  if (!state || state.track?.id === track) return;
  state = look(state.info, [], track);
  tell();
}

/** Takes in the answer to a change. Throws if there was none. */
function take(length: number): SongReply {
  const reply = JSON.parse(text(length)) as SongReply;
  if (reply.error !== null) throw new Error(reply.error);
  const info = reply.song;
  if (info) {
    state = look(info, reply.tracks);
    for (const follower of followers) follower({ tracks: reply.tracks, info });
    tell();
  }
  return reply;
}

/** Loads the song code and opens a saved song. Throws if it cannot be read, with a new one open. */
export async function loadSong(saved: string | undefined) {
  const response = await fetch("./song.wasm");
  if (!response.ok) throw new Error(`part of the page is missing (${response.status})`);
  const { instance } = await WebAssembly.instantiate(await response.arrayBuffer());
  wasm = instance.exports as Wasm;
  if (saved === undefined) return void take(wasm.song_new());
  give(saved);
  try {
    take(wasm.song_open());
  } catch (error) {
    take(wasm.song_new());
    throw error;
  }
}

/** Returns the IDs of any notes it made, or of the track. With `join`, it undoes together with the edit before. */
export function edit(change: Edit, join = false): number[] {
  give(JSON.stringify({ ...change, join }));
  return take(loaded().song_edit()).ids;
}

/** Shows the track that it changed, or it would seem to have done nothing. */
function step(reply: SongReply) {
  const [first] = reply.tracks;
  if (first !== undefined && !reply.tracks.includes(state?.track?.id ?? 0)) choose(first);
}

export const undo = () => step(take(loaded().song_undo()));
export const redo = () => step(take(loaded().song_redo()));

/** The song as a file, without its patches. */
export const songFile = () => text(loaded().song_file());
/** The same with one of its tracks alone. */
export const trackFile = (track: number) => text(loaded().song_track(track));

/** What a track plays, for the player. */
export const played = (track: number) => new Uint8Array(said(loaded().song_played(track)));
