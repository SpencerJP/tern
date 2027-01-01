// The sound: starts the audio thread, sends it what changes in the song, and says where the
// playhead is. It also stands in for the socket that the synth's own parts talk through, a new one
// for each track they are shown, so those need not know that they are in the studio. See worklet.js.

import { listPresets, type Socket, start } from "../connection";
import { openStorage, type Storage } from "../storage";
import type { Command, ServerMessage } from "../generated/protocol";
import type { Patches } from "./files";
import { changed, keepSound, library, save } from "./saving";
import { settings } from "./settings";
import type { SongInfo, TrackInfo } from "./generated/song";
import { features } from "./feature";
import { openSilent, type Silent } from "./silent";
import { keyOf } from "./lanes";
import {
  automation,
  beatsIn,
  edit,
  follow,
  played,
  song,
  songFile,
  TICKS,
  tempos,
  trackFile,
} from "./song";

type FromWorklet =
  | { kind: "presets" | "warnings" | "levels" | "taken"; bytes: Uint8Array<ArrayBuffer> }
  | { kind: "messages"; track: number; bytes: Uint8Array<ArrayBuffer> }
  | { kind: "sound"; track: number; key: string; bytes: Uint8Array<ArrayBuffer> }
  | { kind: "opened" }
  | { kind: "flushed" }
  | ({ kind: "frozen" } & Frozen)
  | ({ kind: "load" } & Load)
  | ({ kind: "place" } & Place);

/** Where the song was as the block at `time` was made, on the audio clock. `wait` is how many beats
 * of a count-in were left. */
type Place = { beat: number; wait: number; playing: boolean; time: number };
/** A key going down or, with no velocity, up. `time` is as `heard` gives it. */
export type Key = { note: number; velocity: number; time: number };

/** Whether a track now plays a recording. If not, its sound was changed after that was made. */
export type Frozen = { track: number; version: number; plays: boolean };
/** How much of its time the audio thread worked in the last second, and whether it was too slow. */
export type Load = { share: number; late: boolean };

/** Places kept, so that one can be found from before the output's delay. */
const PLACES = 64;
/** How long to wait for the audio thread to hand over the sounds, in case it has stopped. */
const FLUSH_MS = 1000;

const HUSH_SECONDS = 0.01;

const COMPLAINT_MS = 8000;
/** How long the sound breaks up before the page says what to do. Once can be anything. */
const LATE_SECONDS = 3;
/** How long the audio thread may take to answer. A preset of megabytes takes it a while. */
const ANSWER_MS = 10_000;

const encoder = new TextEncoder();
const decoder = new TextDecoder();

let context: AudioContext | undefined;
/** All that the player makes goes through this. */
let output: GainNode | undefined;
let node: AudioWorkletNode | undefined;
let presets: Storage | undefined;
let places: Place[] = [];
let playing = false;
/** Where playing starts, in ticks, and goes back to. */
let from = 0;
const listeners = new Set<() => void>();

/** The sounds of tracks, by the keys the song knows them by. Undo can want one back. */
let sounds: Patches = new Map();
/** Songs the audio thread has yet to open. What it says until then is of the one before. */
let opening = 0;
/** Those who wait for `flush`, in the order they asked. */
const flushing: (() => void)[] = [];
/** Tracks that are to turn to another variation, and the key of the sound they have until then. */
const leaving = new Map<number, string>();
const turning = new Set<Promise<void>>();
/** How far sounds are turned down to be as loud as each other, by their keys, in dB. */
let trims: ReadonlyMap<string, number> = new Map();
/** Sounds on their way to the disk. */
const keeping = new Set<Promise<void>>();
/** The last answer to "preset.list". Every track has the same ones, and making the list reads every
 * preset: tens of milliseconds for a few hundred, in which nothing would be heard. */
let presetList: string | undefined;
/** The track each held key is playing. Another may be on show by the time it is let go. */
const holding = new Map<number, number>();
/** Of a keyboard's bend and pressure, those that are not at rest. */
const leaning = new Set<string>();

function open(track: number) {
  const link = {
    track,
    readyState: (node ? WebSocket.OPEN : WebSocket.CONNECTING) as WebSocket["readyState"],
    onopen: null as Socket["onopen"],
    onmessage: null as Socket["onmessage"],
    onclose: null as Socket["onclose"],
    send(text: string) {
      let to = track;
      if (text.includes('"type":"preset.')) {
        const { type } = JSON.parse(text) as { type: string };
        if (type === "preset.list" && presetList) {
          const data = presetList;
          return queueMicrotask(() => link.onmessage?.({ data }));
        }
        if (type !== "preset.load") presetList = undefined;
      } else if (text.includes('"type":"note.')) to = aim(text, track);
      else if (text.includes('"type":"gesture.begin"')) {
        touch(track, (JSON.parse(text) as { id: string }).id);
      }
      post({ to: "synth", track: to, bytes: encoder.encode(text) });
    },
    close() {},
  };
  return link;
}
let link = open(0);

const send = (track: number, message: Record<string, unknown>) =>
  post({ to: "synth", track, bytes: encoder.encode(JSON.stringify({ seq: 0, ...message })) });

/** Has the synth's editor and the keys act on a track. */
function show(track: number) {
  for (const type of leaning) send(link.track, { type, value: 0 });
  leaning.clear();
  const old = link;
  link = open(track);
  start(() => link);
  if (!node) return;
  post({ to: "choose", track });
  link.onopen?.();
  // Forgets where modulation had the other track's knobs.
  old.onclose?.();
}

type HearHistory = (track: number, undo: number, redo: number) => void;
let historyHeard: HearHistory | undefined;

/** Hears of the steps that a track's synth would undo and redo next, by their numbers, or 0. */
export function hearHistory(listener: HearHistory) {
  historyHeard = listener;
}

/** Has a track's synth undo or redo what was done to its sound. */
export const stepIn = (track: number, again: boolean) => send(track, { type: again ? "redo" : "undo" });

const touching = new Set<(track: number, key: string) => void>();

/** Hears of each control that someone takes hold of: "volume", "pan" or a parameter's ID. */
export const hearTouches = (listener: (track: number, key: string) => void) =>
  void touching.add(listener);

export function touch(track: number, key: string) {
  for (const listener of touching) listener(track, key);
}

let key: ((key: Key) => void) | undefined;

/** Hears every key played, wherever it is: on the screen, the computer or a MIDI keyboard. */
export function hearKeys(listener: (key: Key) => void) {
  key = listener;
}

/** Takes note of what is played, and says which track it is for. */
function aim(text: string, track: number): number {
  const { type, note, velocity, value } = JSON.parse(text) as { type: string; value: number } & Key;
  if (type !== "note.on" && type !== "note.off") {
    if (value && type !== "note.wheel") leaning.add(type);
    else leaning.delete(type);
    return track;
  }
  // When the key itself moved, which can be a while before a busy page gets to it.
  const event = window.event?.timeStamp ?? 0;
  const now = performance.now();
  const time = heard(event > now - 200 && event <= now ? event : now);
  key?.({ note, velocity: type === "note.on" ? velocity : 0, time });
  if (type === "note.on") holding.set(note, track);
  const held = holding.get(note) ?? track;
  if (type === "note.off") holding.delete(note);
  return held;
}

export const post = (message: Record<string, unknown>, transfer: Transferable[] = []) =>
  node?.port.postMessage(message, transfer);

/** Gives the sound the bytes that `studio_<what>` in crates/studio/src/page.rs reads, for one track if it
 * is of one. They are gone from here after. */
const change = (what: string, bytes: Uint8Array, track?: number) =>
  post({ to: "change", what, track, bytes }, [bytes.buffer]);

/** Samples a second, once there is sound. */
export const rate = () => context?.sampleRate;

type Tracks = { started: () => void; sound: (track: number) => void; frozen: (says: Frozen) => void };
let tracksHeard: Tracks | undefined;

/** Hears when the sound starts, when a track's sound was changed, and what came of `record`. */
export function hearTracks(listener: Tracks) {
  tracksHeard = listener;
}

let load: Load = { share: 0, late: false };
/** Seconds in a row that the sound broke up while playing. */
let lateFor = 0;
const weighing = new Set<() => void>();

export const audioLoad = {
  subscribe(listener: () => void) {
    weighing.add(listener);
    return () => void weighing.delete(listener);
  },
  get: () => load,
};

function takeLoad({ share, late }: Load) {
  lateFor = late && playing ? lateFor + 1 : 0;
  if (lateFor === LATE_SECONDS) {
    complain("this device cannot keep up: freeze a track, or turn on Low CPU under More");
  }
  load = { share, late };
  for (const listener of weighing) listener();
}

let complaint = "";
let forgetting: ReturnType<typeof setTimeout> | undefined;
const hearing = new Set<() => void>();

/** What went wrong last, for a while. The synth's own errors go as soon as it says anything else,
 * which it does whenever a track is shown. */
export const complaints = {
  subscribe(listener: () => void) {
    hearing.add(listener);
    return () => void hearing.delete(listener);
  },
  get: () => complaint,
};

export function complain(message: string) {
  complaint = message;
  clearTimeout(forgetting);
  if (message) forgetting = setTimeout(() => complain(""), COMPLAINT_MS);
  for (const listener of hearing) listener();
}

const saying = (e: unknown) => (e instanceof Error ? e.message : String(e));
export const couldNotSave = () => complain("could not save; the browser's storage may be full");

export const transport = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => playing,
};

function setPlaying(now: boolean) {
  if (now === playing) return;
  playing = now;
  for (const listener of listeners) listener();
}

/** Plays from the mark, after so many bars of metronome. */
export function play(bars = 0) {
  if (!node) return;
  post({ to: "seek", tick: from });
  post({ to: "play", bars });
  setPlaying(true);
}

export function stop() {
  post({ to: "stop" });
  post({ to: "seek", tick: from });
  setPlaying(false);
}

export const toggle = () => (playing ? stop() : play());

/** Moves the playhead, and where playing starts. */
export function seek(tick: number) {
  from = Math.max(0, Math.round(tick));
  post({ to: "seek", tick: from });
}

/** Where playing starts, in ticks. */
export const mark = () => from;

/** Where the song is while it plays, or would start from, in ticks. */
export const here = () => (playing ? playhead() : from);

let taken: ReadonlySet<number> = new Set();
const watching = new Set<() => void>();

/** The lanes whose controls someone has moved by hand, which leaves the lanes without effect. */
export const takenOver = {
  subscribe(listener: () => void) {
    watching.add(listener);
    return () => void watching.delete(listener);
  },
  get: () => taken,
};

function setTaken(lanes: Iterable<number>) {
  taken = new Set(lanes);
  for (const listener of watching) listener();
}

/** Has automation move everything again. Playing does too. */
export const backToLanes = () => post({ to: "give back" });

/** The end of the last clip, in ticks. */
function end() {
  const tracks = song.get()?.info.tracks ?? [];
  return Math.max(0, ...tracks.flatMap((t) => t.clips.map((c) => c.at + c.length)));
}

/** What the audio clock says of the sound that is heard at a moment of `performance.now()`. */
export function heard(at = performance.now()): number {
  if (!context) return 0;
  const now = context.currentTime;
  const { contextTime = 0, performanceTime = 0 } = context.getOutputTimestamp();
  const time = contextTime + (at - performanceTime) / 1000;
  // Some browsers do not say, or say nonsense. Then it is what was made this long ago.
  if (contextTime > 0 && time <= now + 0.1 && time > now - 1) return time;
  const late = context.outputLatency || context.baseLatency || 0;
  return now - late - (performance.now() - at) / 1000;
}

/** What the audio thread said last before a time, and the beats gone by since. */
function placeAt(time: number) {
  const place = places.findLast((p) => p.time <= time) ?? places[0];
  if (!place?.playing) return undefined;
  const { tempo } = song.get()!.info;
  return { place, since: beatsIn(tempo, place.beat, Math.max(0, time - place.time), place.wait) };
}

/** Where the song is as it is heard, in ticks. */
export function playhead(time = heard()): number {
  const found = playing ? placeAt(time) : undefined;
  if (!found) return from;
  const { place, since } = found;
  const tick = (place.beat + Math.max(0, since - place.wait)) * TICKS;
  const loop = song.get()?.info.loop;
  if (loop?.on && place.beat * TICKS < loop.end && tick >= loop.end) {
    return loop.start + ((tick - loop.end) % (loop.end - loop.start));
  }
  return tick;
}

/** How many quarter notes of a count-in are left to hear. */
export function waiting(time = heard()): number {
  const found = playing ? placeAt(time) : undefined;
  return found ? Math.max(0, found.place.wait - found.since) : 0;
}

const peaks = new Map<number, [number, number]>();

function takeLevels({ buffer }: Uint8Array<ArrayBuffer>) {
  const [ids, floats] = [new Uint32Array(buffer), new Float32Array(buffer)];
  for (let i = 0; i < ids.length; i += 3) {
    const [left, right] = peaks.get(ids[i]!) ?? [0, 0];
    peaks.set(ids[i]!, [Math.max(left, floats[i + 1]!), Math.max(right, floats[i + 2]!)]);
  }
}

/** How loud a track, or the whole mix as 0, has been on each side since the last call. */
export function takePeaks(track: number): [number, number] {
  const found = peaks.get(track) ?? [0, 0];
  peaks.delete(track);
  return found;
}

const find = (id: number) => tracksNow().find((t) => t.id === id);

/** Whether a sound is kept under a key that only this track can have. A file made by hand may have
 * given it to another. */
const own = (key: string, id: number) =>
  new RegExp(`^track-${id}(v\\d+)?-*$`).test(key) &&
  !tracksNow().some((t) => t.id !== id && (t.patch === key || t.variants.some((v) => v.patch === key)));

const changing = new Set<(track: number) => void>();

/** Hears of each track whose sound was changed, or that turned to another. */
export const hearSounds = (listener: (track: number) => void) => void changing.add(listener);

function tellChanged(id: number) {
  tracksHeard?.sound(id);
  for (const listener of changing) listener(id);
}

/** Keeps a track's sound, and then has the song use it. `at` is the key it has had, which may no longer
 * be the one that the track plays. */
async function keep(id: number, at: string, text: string) {
  let key = own(at, id) ? at : `track-${id}`;
  while (!own(key, id)) key += "-";
  sounds.set(key, text);
  tellChanged(id);
  const { id: open } = library.get().now;
  try {
    await keepSound(key, text);
  } finally {
    // Another song may be open by now, whose tracks have the same IDs. And the track may have been
    // removed, too long ago to come back.
    if (key !== at && library.get().now.id === open && find(id)?.patch === at) {
      edit({ type: "track.patch", track: id, patch: key });
    }
  }
}

/** As `keep`, and `flush` waits for it. */
function keepSoon(id: number, at: string, text: string): Promise<void> {
  const kept = keep(id, at, text)
    .catch(couldNotSave)
    .finally(() => keeping.delete(kept));
  keeping.add(kept);
  return kept;
}

/** Answers still to come from the audio thread, by the numbers of their questions. The synth's own
 * editor counts from 1. */
const asked = new Map<number, (reply: ServerMessage) => void>();
let lastAsked = 2 ** 31;
/** What answers before there is an audio thread. */
let silent: Promise<Silent> | undefined;

/** Asks a synth that makes no sound, and keeps what that changed. With `touch`, its sound is kept even
 * if it did not change. */
async function askSilent(mute: Silent, info: TrackInfo, command: Command, touch = false) {
  const sound = sounds.get(info.patch!) ?? info.patch!;
  const answer = mute.ask(info.id, sound, () => wholeTrack(info), command, touch);
  if (answer.sound) await keepSoon(info.id, info.patch!, answer.sound);
  if (answer.presets.length) await presets?.keepPresets(answer.presets).catch(couldNotSave);
  return answer.reply;
}

const openMute = async () => (silent ??= openSilent((await keptPresets()).saved));

/** Has a track's synth do or tell something, whether there is sound or not. Throws if it will not.
 * Wait for each before the next. */
export async function ask(track: number, command: Command): Promise<ServerMessage> {
  while (turning.size) await Promise.all(turning);
  const mute = node ? undefined : await openMute();
  const info = find(track);
  if (!info) throw new Error("that track is gone");
  if (info.patch === null) throw new Error("that track's instrument is from a later version of Tern");
  let reply: ServerMessage;
  // It may have started since.
  if (node || !mute) {
    reply = await new Promise<ServerMessage>((resolve, reject) => {
      const seq = (lastAsked += 1);
      asked.set(seq, resolve);
      setTimeout(() => {
        if (asked.delete(seq)) reject(new Error("the sound does not answer; reload the page"));
      }, ANSWER_MS);
      post({ to: "synth", track, bytes: encoder.encode(JSON.stringify({ ...command, seq })) });
    });
  } else reply = await askSilent(mute, info, command);
  if (reply.type === "error") throw new Error(reply.message);
  const { type } = command;
  if (type === "preset.load" || type === "preset.save" || type === "patch.rename") {
    // Of its own accord, only the track on show says so.
    edit({ type: "track.preset", track, name: command.name });
  }
  if (type === "preset.save" || type === "preset.delete") {
    presetList = undefined;
    listPresets();
  }
  return reply;
}

/** For the presets when the song has no track to ask. */
const LONE_TRACK = {
  song: {
    format: 1,
    tempo: [{ at: 0, bpm: 120 }],
    tracks: [{ id: 1, instrument: { kind: "tern", patch: "" } }],
  },
};

/** Every preset there is. */
export async function listAllPresets(): Promise<ServerMessage> {
  const [track] = tracksNow().filter((t) => t.patch !== null);
  if (track) return ask(track.id, { type: "preset.list" });
  // A new one each time, as presets may have been saved since the last.
  const mute = await openSilent((await keptPresets()).saved);
  const file = () => encoder.encode(JSON.stringify(LONE_TRACK));
  return mute.ask(1, "", file, { type: "preset.list" }).reply;
}

/** Whether a message was the answer to `ask`. */
function answered(line: string): boolean {
  if (!asked.size || !line.includes('"seq":')) return false;
  const reply = JSON.parse(line) as ServerMessage;
  const heard = "seq" in reply ? asked.get(reply.seq) : undefined;
  if (!heard || !("seq" in reply)) return false;
  asked.delete(reply.seq);
  heard(reply);
  return true;
}

/** Tells the song what a track's preset is called, for those tracks that go by that. */
function heedPreset(id: number, line: string) {
  const track = find(id);
  // All about a synth is long to read, and comes whenever one is shown.
  const news = line.includes('"type":"patch"');
  if (!track || !(news || (!track.preset && line.includes('"type":"described"')))) return;
  const said = JSON.parse(line) as ServerMessage;
  const name = said.type === "patch" ? said.name : said.type === "described" ? said.patch : "";
  if (name && name !== track.preset) edit({ type: "track.preset", track: id, name });
}

function take(message: FromWorklet) {
  if (message.kind === "opened") return void (opening -= 1);
  if (message.kind === "flushed") return flushing.shift()?.();
  if (message.kind === "load") return takeLoad(message);
  if (opening && message.kind !== "presets") return;
  if (message.kind === "place") {
    places.push(message);
    if (places.length > PLACES) places.shift();
    // With nothing to repeat, it stops when the song is over.
    const over = message.beat * TICKS >= end() && !song.get()?.info.loop?.on;
    if (playing && message.playing && over) stop();
    return;
  }
  if (message.kind === "frozen") return tracksHeard?.frozen(message);
  if (message.kind === "levels") return takeLevels(message.bytes);
  // How many there are, and then each.
  if (message.kind === "taken") return setTaken(new Uint32Array(message.bytes.buffer).subarray(1));
  const text = decoder.decode(message.bytes);
  if (message.kind === "sound") {
    void keepSoon(message.track, message.key, text);
  } else if (message.kind === "messages") {
    for (const line of text.split("\n")) {
      if (line.includes('"type":"presets"')) presetList = line;
      if (answered(line)) continue;
      heedPreset(message.track, line);
      if (line.includes('"type":"history"')) {
        const { undo, redo } = JSON.parse(line) as { undo: number; redo: number };
        historyHeard?.(message.track, undo, redo);
      }
      if (line && message.track === link.track) link.onmessage?.({ data: line });
    }
  } else if (message.kind === "warnings") {
    complain(text.split("\n")[0]!);
  } else {
    presets?.keepPresets(JSON.parse(text) as [string, string | null][]).catch(couldNotSave);
  }
}

/** The keys of the patches a track plays, or nothing for an instrument that this version does not
 * know, which may have one but not say which. */
export function patchesOf({ patch, pads }: TrackInfo): string[] | undefined {
  if (pads) return pads.flatMap(({ source }) => (source.kind === "tern" ? [source.patch] : []));
  return patch === null ? undefined : [patch];
}

/** A song file with these tracks' patches in it, which is what the audio thread opens. */
function whole(file: Uint8Array, tracks: readonly TrackInfo[], from: Patches = sounds) {
  const each = tracks.map(patchesOf);
  const used = each.every((keys) => keys) ? new Set(each.flatMap((keys) => keys!)) : undefined;
  const found = [...from].flatMap(([key, patch]) =>
    !used || used.has(key) ? [`${JSON.stringify(key)}:${patch}`] : [],
  );
  // In place of the last brace.
  const rest = encoder.encode(`,"patches":{${found.join(",")}}}`);
  const all = new Uint8Array(file.length - 1 + rest.length);
  all.set(file.subarray(0, -1));
  all.set(rest, file.length - 1);
  return all;
}

/** One track of the open song as a file of its own, if need be with one of its other sounds. */
export function wholeTrack(track: TrackInfo, key = track.patch) {
  const sound = sounds.get(key ?? "");
  const other = key !== track.patch && track.patch !== null && sound !== undefined;
  return whole(trackFile(track.id), [track], other ? new Map([[track.patch!, sound]]) : sounds);
}

const tracksNow = () => song.get()?.info.tracks ?? [];

/** The open song as a file of its own. Call `flush` first. */
export const wholeSong = () => whole(songFile(), tracksNow());

/** The patches that the song has now, without those that come with Tern. */
export const usedSounds = () =>
  tracksNow().flatMap((t) => (patchesOf(t) ?? []).flatMap((key) => sounds.get(key) ?? []));

/** Has the audio thread hand over sounds that were changed a moment ago, and keeps them. */
export async function flush() {
  if (node) {
    await new Promise<void>((resolve) => {
      flushing.push(resolve);
      setTimeout(resolve, FLUSH_MS);
      post({ to: "flush" });
    });
  }
  await Promise.all(keeping);
}

/** The text of the patch that a track has now. */
export async function soundOf(id: number): Promise<string> {
  await flush();
  const kept = () => {
    const key = find(id)?.patch;
    return key && own(key, id) ? sounds.get(key) : undefined;
  };
  if (kept() === undefined) {
    // It came with Tern or in a file, and nobody has changed it yet.
    const mute = node ? undefined : await openMute();
    const info = find(id);
    if (!info?.patch) throw new Error("that track has no sound of this version's");
    if (mute && !node) await askSilent(mute, info, { type: "preset.list" }, true);
    else {
      post({ to: "touch", track: id });
      await flush();
    }
  }
  const text = kept();
  if (text === undefined) throw new Error("the sound could not be copied");
  return text;
}

/** Keeps a patch for a track to have as another sound. Returns its key. */
export async function addSound(id: number, text: string): Promise<string> {
  // One that was dropped can be wanted by undo, so its key is not used again.
  let number = 2;
  while (sounds.has(`track-${id}v${number}`) || !own(`track-${id}v${number}`, id)) number += 1;
  const key = `track-${id}v${number}`;
  sounds.set(key, text);
  await keepSound(key, text).catch(couldNotSave);
  return key;
}

/** Has a track's synth make the sound that the song has turned it to. What it had is kept first. */
function turn(id: number, from: string) {
  tellChanged(id);
  if (!node || leaving.has(id)) return;
  leaving.set(id, from);
  const { opened } = song.get()!;
  const turned = flush().then(() => {
    turning.delete(turned);
    if (song.get()?.opened !== opened) return;
    const had = leaving.get(id);
    leaving.delete(id);
    const key = find(id)?.patch;
    const text = sounds.get(key ?? "");
    if (had === undefined || !key || key === had || text === undefined) return;
    // A copy sounds the same, and need not cut the notes.
    const bytes = text === sounds.get(had) ? undefined : encoder.encode(text);
    post({ to: "turn", track: id, key, bytes, trim: trims.get(key) ?? 0 });
  });
  turning.add(turned);
}

/** Settles once every track plays the variation that the song says. */
export async function turned() {
  while (turning.size) await Promise.all(turning);
}

/** Turns sounds down by so many dB each, by their keys, and all others not. It is only heard: no export
 * has it. */
export function setTrims(to: ReadonlyMap<string, number>) {
  trims = to;
  for (const track of tracksNow()) {
    // One that is turning gets it as it does.
    if (!leaving.has(track.id)) sendTrim(track);
  }
}

const sendTrim = ({ id, patch }: TrackInfo) =>
  post({ to: "trim", track: id, trim: trims.get(patch ?? "") ?? 0 });

/** Has other patches while `open` opens the song they belong to, and from then on if it does. */
export function replaceSounds<T>(patches: Patches, open: () => T): T {
  const before = sounds;
  sounds = patches;
  try {
    return open();
  } catch (error) {
    sounds = before;
    throw error;
  }
}

/** Starts the worker that unpacks wavetables and recordings. See builder.js. */
function startBuilder(bytes: ArrayBuffer): MessagePort | undefined {
  try {
    const worker = new Worker("./builder.js");
    const { port1, port2 } = new MessageChannel();
    worker.onerror = () => {
      worker.terminate();
      post({ to: "alone" });
    };
    worker.postMessage({ bytes, port: port1 }, [port1]);
    return port2;
  } catch {
    // Then the audio thread does it, with a gap in the sound.
    return undefined;
  }
}

/** The presets that the browser has kept, and what went wrong if it will not keep any. */
async function keptPresets() {
  let lost = "";
  presets ??= await openStorage().catch((e: unknown) => {
    lost = `this browser will not keep anything: ${saying(e)}`;
    return undefined;
  });
  return { saved: (await presets?.read())?.presets ?? [], lost };
}

/** For what is to be heard past the mixer, once there is sound. */
export const speakers = () => context;

let stopOther: (() => void) | undefined;
const hushing = new Set<() => void>();

/** What ends the thing that is heard in place of the song, if there is one. */
export const inPlace = {
  subscribe(listener: () => void) {
    hushing.add(listener);
    return () => void hushing.delete(listener);
  },
  get: () => stopOther,
};

/** Has the song play on unheard while something else is heard in its place, or not. */
export function hush(stop: (() => void) | undefined) {
  stopOther = stop;
  for (const listener of hushing) listener();
  if (!output || !context) return;
  const { gain } = output;
  const { currentTime: now } = context;
  gain.cancelScheduledValues(now);
  gain.setValueAtTime(gain.value, now);
  gain.linearRampToValueAtTime(stop ? 0 : 1, now + HUSH_SECONDS);
}

/** Whether there is sound yet. */
export const sounding = () => node !== undefined;

/** Call from a tap or a click: browsers only start sound when asked by one. */
export async function startSound() {
  const audio = new AudioContext({ latencyHint: "interactive" });
  // Before any waiting, while the browser still counts this as part of the tap.
  const resumed = audio.resume();
  if (!audio.audioWorklet) throw new Error("this needs an https address");
  const [response] = await Promise.all([
    fetch("./studio.wasm"),
    audio.audioWorklet.addModule("./worklet.js"),
  ]);
  if (!response.ok) throw new Error(`part of the page is missing (${response.status})`);
  const bytes = await response.arrayBuffer();
  const { saved, lost } = await keptPresets();
  // What `ask` changed until now is in the song that the audio thread opens.
  while (keeping.size) await Promise.all(keeping);
  const builder = startBuilder(bytes);
  const tracks = tracksNow();
  node = new AudioWorkletNode(audio, "tern-studio", {
    numberOfInputs: 0,
    outputChannelCount: [2],
    processorOptions: {
      bytes,
      presets: saved.map((pair) => pair.map((s) => encoder.encode(s))),
      first: {
        bytes: wholeSong(),
        tracks: tracks.map((t) => t.id),
        keys: tracks.map((t) => t.patch),
        track: link.track,
      },
      elsewhere: builder !== undefined,
    },
  });
  node.onprocessorerror = () => complain("the sound stopped; reload the page");
  node.port.onmessage = ({ data }: MessageEvent<FromWorklet>) => take(data);
  if (builder) node.port.postMessage({ to: "builder", port: builder }, [builder]);
  output = new GainNode(audio);
  node.connect(output).connect(audio.destination);
  tracks.forEach(sendTrim);
  await resumed;
  context = audio;
  settings.subscribe(prefer);
  prefer();
  tracksHeard?.started();
  // A phone stops the sound when the page is left; the next touch brings it back.
  document.addEventListener("pointerdown", () => void audio.resume(), { capture: true });
  link.readyState = WebSocket.OPEN;
  link.onopen?.();
  if (lost) complain(lost);
}

function prefer() {
  const { metronome, light } = settings.get();
  post({ to: "metronome", on: metronome });
  post({ to: "lean", on: light });
}

/** Sends another song to the player. */
function sendWhole(tracks: readonly TrackInfo[]) {
  from = 0;
  places = [];
  setTaken([]);
  peaks.clear();
  holding.clear();
  leaving.clear();
  trims = new Map();
  const track = song.get()?.track?.id ?? 0;
  if (node) {
    opening += 1;
    const keys = tracks.map((t) => t.patch);
    post({ to: "open", bytes: wholeSong(), tracks: tracks.map((t) => t.id), keys, track });
    prefer();
  }
  show(track);
}

/** Sends each change in the song to the player and the disk. */
export function followSong() {
  let sent: SongInfo | undefined;
  song.subscribe(() => {
    const track = song.get()?.track?.id ?? 0;
    if (track !== link.track) show(track);
  });
  follow(({ tracks, lanes, sounds: turns, info, fresh: other }) => {
    if (other) {
      sent = info;
      return sendWhole(info.tracks);
    }
    const before = new Map(sent?.tracks.map((t) => [t.id, t]));
    const fresh = new Set<number>();
    for (const track of info.tracks) {
      const { id, gain_db: gain, pan, mute, solo } = track;
      const was = before.get(id);
      before.delete(id);
      if (!was) {
        fresh.add(id);
        post({ to: "add", track: id, key: track.patch, bytes: wholeTrack(track) });
        sendTrim(track);
        continue;
      }
      const moved: string[] = [];
      for (const news of features().flatMap((f) => f.changed?.(track, was) ?? [])) {
        change(news.what, news.bytes, id);
        moved.push(...(news.moved ?? []));
        // A recording of it is of what it was.
        if (news.sound) tracksHeard?.sound(id);
      }
      if (was.patch !== track.patch) {
        if (turns.includes(id)) turn(id, was.patch!);
        else post({ to: "key", track: id, key: track.patch });
      }
      if (gain !== was.gain_db || pan !== was.pan || mute !== was.mute || solo !== was.solo) {
        post({ to: "strip", track: id, gain, pan, mute, solo });
        if (gain !== was.gain_db) moved.push("volume");
        if (pan !== was.pan) moved.push("pan");
      }
      // The player will say the same. Until then the slider would jump back to the lane.
      const mine = track.lanes.filter((l) => moved.includes(keyOf(l.target)));
      if (node && mine.length) setTaken([...taken, ...mine.map((l) => l.id)]);
    }
    for (const track of before.keys()) post({ to: "remove", track });
    for (const track of tracks) {
      if (fresh.has(track)) continue;
      change("notes", played(track), track);
    }
    for (const track of lanes) {
      if (!fresh.has(track) && info.tracks.some((t) => t.id === track)) {
        change("lanes", automation(track), track);
      }
    }
    const changes = (song?: SongInfo) => JSON.stringify(song?.tempo);
    if (changes(info) !== changes(sent)) change("tempo", tempos());
    const { start, end, on } = info.loop ?? { start: 0, end: 0, on: false };
    const loop = sent?.loop;
    if (start !== loop?.start || end !== loop.end || on !== loop.on) {
      post({ to: "loop", start, end: on ? end : start });
    }
    sent = info;
    changed(couldNotSave);
  });
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "hidden") return;
    post({ to: "flush" });
    save().catch(couldNotSave);
  });
}
