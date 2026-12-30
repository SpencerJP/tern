// The song as the page has it. The document itself is in song.wasm (crates/song), on this thread
// and not the audio one. What changes in it goes to whoever listens: the player and the disk.

import type { ClipInfo, Edit, Pad, SongInfo, SongReply, Tempo, TrackInfo } from "./generated/song";

/** As `crates/song`: ticks in a quarter note. */
export const TICKS = 960;

type Wasm = {
  memory: WebAssembly.Memory;
  song_input(length: number): number;
  song_output(): number;
  song_new(): number;
  song_open(): number;
  song_open_midi(): number;
  song_beside(): void;
  song_variants(): number;
  song_midi(): number;
  song_edit(): number;
  song_undo(): number;
  song_redo(): number;
  song_file(): number;
  song_track(track: number): number;
  song_notes(clip: number): number;
  song_played(track: number): number;
  song_lanes(track: number): number;
  song_tempo(): number;
};

/** The numbers of one note in what `song_notes` says. */
const WORDS = 7;

/** A clip's notes by time, as numbers side by side: thousands are read after every edit. */
export class Notes {
  readonly count: number;
  /** The longest note, so that a search can start early enough to find one that reaches in. */
  readonly longest: number;
  /** The lowest and highest pitch, or middle C. */
  readonly low: number;
  readonly high: number;
  #words: Uint32Array;
  #floats: Float32Array;

  constructor(buffer: ArrayBuffer) {
    this.#words = new Uint32Array(buffer);
    this.#floats = new Float32Array(buffer);
    this.count = this.#words.length / WORDS;
    let [longest, low, high] = [0, 127, 0];
    for (let i = 0; i < this.count; i++) {
      longest = Math.max(longest, this.length(i));
      low = Math.min(low, this.note(i));
      high = Math.max(high, this.note(i));
    }
    this.longest = longest;
    [this.low, this.high] = this.count ? [low, high] : [60, 60];
  }

  id = (i: number) => this.#words[i * WORDS]!;
  at = (i: number) => this.#words[i * WORDS + 1]!;
  length = (i: number) => this.#words[i * WORDS + 2]!;
  note = (i: number) => this.#words[i * WORDS + 3]!;
  velocity = (i: number) => this.#floats[i * WORDS + 4]!;
  /** Semitones, which may be below none. */
  pitch = (i: number) => this.#words[i * WORDS + 5]! | 0;
  chance = (i: number) => this.#floats[i * WORDS + 6]!;

  whole = (i: number) => ({
    id: this.id(i),
    at: this.at(i),
    length: this.length(i),
    note: this.note(i),
    velocity: this.velocity(i),
    pitch: this.pitch(i),
    chance: this.chance(i),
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

/** The pads by their notes, as the computer's keys play them. The list of them may be in another
 * order, which is the player's own. */
export const byNote = (pads: readonly Pad[]) => [...pads].sort((a, b) => a.note - b.note);

export type SongState = {
  info: SongInfo;
  /** How many songs have been opened before this one. IDs mean nothing in another. */
  opened: number;
  /** The one being worked on. Only a song with no tracks has none. */
  track: TrackInfo | undefined;
  /** One of its clips, and the notes in that. */
  clip: ClipInfo | undefined;
  notes: Notes;
};

/** `fresh` when it is another song, of which nothing is known. */
type Change = { tracks: number[]; lanes: number[]; sounds: number[]; info: SongInfo; fresh: boolean };
/** A song file, a MIDI file, or neither for a new song. `beside` is what `variantsNow` said of it. */
export type Opening = { song?: Uint8Array; midi?: Uint8Array; beside?: Uint8Array };

let wasm: Wasm | undefined;
let state: SongState | undefined;
let opened = -1;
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

/** Hears of each change once, with the tracks that are new or whose notes it changed, and those whose
 * automation it did, and those that turned to another variation of their sound. */
export function follow(follower: (change: Change) => void) {
  followers.add(follower);
  return () => void followers.delete(follower);
}

function loaded(): Wasm {
  if (!wasm) throw new Error("the song is not loaded");
  return wasm;
}

function give(bytes: Uint8Array) {
  const at = loaded().song_input(bytes.length);
  new Uint8Array(loaded().memory.buffer, at, bytes.length).set(bytes);
}

/** A copy, because the memory is written again by the next call. */
const said = (length: number) =>
  loaded().memory.buffer.slice(loaded().song_output(), loaded().song_output() + length);

const text = (length: number) => decoder.decode(said(length));

/** The notes of clips that have been looked at since they last changed. */
const known = new Map<number, Notes>();
const none = new Notes(new ArrayBuffer(0));

export function notesOf(clip: number): Notes {
  let notes = known.get(clip);
  if (!notes) {
    notes = new Notes(said(loaded().song_notes(clip)));
    known.set(clip, notes);
  }
  return notes;
}

function forget(info: SongInfo | undefined, changed: readonly number[]) {
  for (const { id, clips } of info?.tracks ?? []) {
    if (changed.includes(id)) for (const clip of clips) known.delete(clip.id);
  }
}

/** The clip of a track that a time is in. */
export const clipAt = (track: TrackInfo, tick: number) =>
  track.clips.find((c) => tick >= c.at && tick < c.at + c.length);

/** Where in a clip's loop it is at a time in the song, or nothing when that is outside the clip. */
export function inClip(clip: ClipInfo, tick: number): number | undefined {
  const by = tick - clip.at;
  return by >= 0 && by < clip.length ? (by + clip.offset) % clip.loop : undefined;
}

/** When a place in a clip's loop is played: in the same pass as `near` if it can be, or else in the
 * first. Nothing if the clip never comes to it. */
export function inSong(clip: ClipInfo, place: number, near: number): number | undefined {
  const { at, length, loop, offset } = clip;
  const first = at + ((((place - offset) % loop) + loop) % loop);
  const pass = Math.floor((near - at + offset) / loop) * loop + at - offset + place;
  const good = (tick: number) => tick >= at && tick < at + length;
  return inClip(clip, near) !== undefined && good(pass) ? pass : good(first) ? first : undefined;
}

/** The tempo in force at a time, which is the last that starts by then. */
export const tempoAt = (tempo: readonly Tempo[], tick: number): Tempo =>
  tempo.findLast((t) => t.at <= tick) ?? tempo[0]!;

/** How far the song goes from a place in so many seconds, in beats. `wait` is how many beats of a
 * count-in come first, at the tempo of that place. */
export function beatsIn(tempo: readonly Tempo[], beat: number, seconds: number, wait = 0): number {
  let gone = -wait;
  let left = seconds;
  let at = beat * TICKS;
  for (;;) {
    const { bpm } = tempoAt(tempo, at);
    const next = tempo.find((t) => t.at > at);
    const reach = next ? next.at / TICKS - beat - gone : Number.POSITIVE_INFINITY;
    const by = (left * bpm) / 60;
    if (!next || by <= reach) return gone + by + wait;
    gone += reach;
    left -= (reach * 60) / bpm;
    at = next.at;
  }
}

/** The song as it is now, with what was being worked on, or else what is nearest to it. */
function look(info: SongInfo, wanted = state?.track?.id, one = state?.clip?.id): SongState {
  const place = state?.info.tracks.findIndex((t) => t.id === wanted) ?? 0;
  const near = info.tracks[Math.max(0, Math.min(place, info.tracks.length - 1))];
  // A clip can have gone to another track, and is followed there.
  const its = info.tracks.find((t) => t.clips.some((c) => c.id === one));
  const track = its ?? info.tracks.find((t) => t.id === wanted) ?? near;
  let clip = track?.clips.find((c) => c.id === one);
  if (!clip && track) {
    const from = state?.clip?.at ?? 0;
    const far = (c: ClipInfo) => Math.max(c.at - from, from - (c.at + c.length - 1), 0);
    for (const c of track.clips) if (!clip || far(c) < far(clip)) clip = c;
  }
  const notes = clip ? notesOf(clip.id) : none;
  return { info, opened: state?.opened ?? opened, track, clip, notes };
}

const tell = () => listeners.forEach((listener) => listener());

/** Works on another track, on its clip nearest to the one before, or on a clip and its track. */
export function choose(track: number | null, clip?: number) {
  if (!state) return;
  if (clip === undefined ? state.track?.id === track : state.clip?.id === clip) return;
  state = look(state.info, track ?? undefined, clip ?? -1);
  tell();
}

/** Takes in the answer to a change. Throws if there was none. */
function take(length: number, fresh = false): SongReply {
  const reply = JSON.parse(text(length)) as SongReply;
  if (reply.error !== null) throw new Error(reply.error);
  const info = reply.song;
  if (info) {
    if (fresh) {
      known.clear();
      state = undefined;
      opened += 1;
    }
    forget(state?.info, reply.tracks);
    forget(info, reply.tracks);
    state = look(info);
    for (const follower of followers) {
      follower({ tracks: reply.tracks, lanes: reply.lanes, sounds: reply.sounds, info, fresh });
    }
    tell();
  }
  return reply;
}

/** Loads the song code. Call `openSong` next. */
export async function loadCode() {
  const response = await fetch("./song.wasm");
  if (!response.ok) throw new Error(`part of the page is missing (${response.status})`);
  const { instance } = await WebAssembly.instantiate(await response.arrayBuffer());
  wasm = instance.exports as Wasm;
}

/** Opens another song. Returns what is not as it was in its file. Throws if it cannot be read, and
 * leaves the one there was. */
export function openSong({ song, midi, beside = new Uint8Array() }: Opening): string[] {
  const wasm = loaded();
  give(beside);
  wasm.song_beside();
  const file = song ?? midi;
  if (file) give(file);
  const length = song ? wasm.song_open() : midi ? wasm.song_open_midi() : wasm.song_new();
  return take(length, true).warnings;
}

/** Returns the IDs of any notes or clips it made, or of the track or the lane. With `join`, it undoes together with the edit before. */
export function edit(change: Edit, join = false): number[] {
  give(encoder.encode(JSON.stringify({ ...change, join })));
  return take(loaded().song_edit()).ids;
}

/** Shows the track that it changed, or it would seem to have done nothing. */
function step(reply: SongReply): SongReply {
  const changed = [...reply.tracks, ...reply.lanes, ...reply.sounds];
  const [first] = changed;
  if (first !== undefined && !changed.includes(state?.track?.id ?? 0)) choose(first);
  return reply;
}

/** The song's own steps alone. ./undoing.ts has those of the synths as well, in turn. */
export const undo = () => step(take(loaded().song_undo()));
export const redo = () => step(take(loaded().song_redo()));

/** The song as a file, without its patches. */
export const songFile = () => new Uint8Array(said(loaded().song_file()));
/** The variations of its tracks' sounds, which no file has, or nothing if there are none. */
export function variantsNow(): Uint8Array | undefined {
  const length = loaded().song_variants();
  return length ? new Uint8Array(said(length)) : undefined;
}
export const songMidi = () => new Uint8Array(said(loaded().song_midi()));
/** The same with one of its tracks alone. */
export const trackFile = (track: number) => new Uint8Array(said(loaded().song_track(track)));

/** What a track plays, for the player. */
export const played = (track: number) => new Uint8Array(said(loaded().song_played(track)));
export const automation = (track: number) => new Uint8Array(said(loaded().song_lanes(track)));
export const tempos = () => new Uint8Array(said(loaded().song_tempo()));
