// The sound: starts the audio thread, sends it what changes in the song, and says where the
// playhead is. It also stands in for the socket that the synth's own parts talk through, a new one
// for each track they are shown, so those need not know that they are in the studio. See worklet.js.

import { type Socket, start } from "../connection";
import { openStorage, type Storage } from "../storage";
import { type Files, keepPatch, keepSong } from "./files";
import { settings } from "./settings";
import type { TrackInfo } from "./generated/song";
import { edit, follow, played, song, songFile, TICKS, trackFile } from "./song";

type FromWorklet =
  | { kind: "presets" | "warnings" | "levels"; bytes: Uint8Array<ArrayBuffer> }
  | { kind: "messages" | "sound"; track: number; bytes: Uint8Array<ArrayBuffer> }
  | ({ kind: "place" } & Place);

/** Where the song was as the block at `time` was made, on the audio clock. `wait` is how many beats
 * of a count-in were left. */
type Place = { beat: number; wait: number; playing: boolean; time: number };
/** A key going down or, with no velocity, up. `time` is as `heard` gives it. */
export type Key = { note: number; velocity: number; time: number };

/** Places kept, so that one can be found from before the output's delay. */
const PLACES = 64;
/** How long after an edit the song is saved. */
const QUIET_MS = 500;

const encoder = new TextEncoder();
const decoder = new TextDecoder();

let context: AudioContext | undefined;
let node: AudioWorkletNode | undefined;
let presets: Storage | undefined;
let places: Place[] = [];
let playing = false;
/** Where playing starts, in ticks, and goes back to. */
let from = 0;
const listeners = new Set<() => void>();

/** The sounds of tracks, by the keys the song knows them by. Undo can want one back. */
let sounds: Files["patches"] = new Map();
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

const post = (message: Record<string, unknown>) => node?.port.postMessage(message);

/** Shown by the page as the synth's own errors are. */
export function complain(message: string) {
  link.onmessage?.({ data: JSON.stringify({ type: "error", seq: 0, message }) });
}

const saying = (e: unknown) => (e instanceof Error ? e.message : String(e));
const unsaved = () => complain("could not save; the browser's storage may be full");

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
  const { bpm } = song.get()!.info;
  return { place, since: (Math.max(0, time - place.time) * bpm) / 60 };
}

/** Where the song is as it is heard, in ticks. */
export function playhead(time = heard()): number {
  const found = playing ? placeAt(time) : undefined;
  if (!found) return from;
  const { place, since } = found;
  const tick = (place.beat + since) * TICKS;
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

function take(message: FromWorklet) {
  if (message.kind === "place") {
    places.push(message);
    if (places.length > PLACES) places.shift();
    // With nothing to repeat, it stops when the song is over.
    const over = message.beat * TICKS >= end() && !song.get()?.info.loop?.on;
    if (playing && message.playing && over) stop();
    return;
  }
  if (message.kind === "levels") return takeLevels(message.bytes);
  const text = decoder.decode(message.bytes);
  if (message.kind === "sound") {
    const { track: id } = message;
    const key = `track-${id}`;
    sounds.set(key, text);
    keepPatch(key, text)
      .then(() => {
        const track = song.get()?.info.tracks.find((t) => t.id === id);
        if (track?.patch === key) return;
        try {
          edit({ type: "track.patch", track: id, patch: key });
        } catch {
          // Removed, and too long ago to come back.
        }
      })
      .catch(unsaved);
  } else if (message.kind === "messages") {
    for (const line of text.split("\n")) {
      if (line.includes('"type":"presets"')) presetList = line;
      if (line && message.track === link.track) link.onmessage?.({ data: line });
    }
  } else if (message.kind === "warnings") {
    complain(text.split("\n")[0]!);
  } else {
    presets?.keepPresets(JSON.parse(text) as [string, string | null][]).catch(unsaved);
  }
}

/** A song file with these tracks' patches in it, which is what the audio thread opens. */
function whole(file: string, tracks: readonly TrackInfo[]) {
  const found = tracks.flatMap(({ patch: key }) => {
    const patch = key === null ? undefined : sounds.get(key);
    return patch === undefined ? [] : [`${JSON.stringify(key)}:${patch}`];
  });
  return encoder.encode(`${file.slice(0, -1)},"patches":{${found.join(",")}}}`);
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

/** Call from a tap or a click: browsers only start sound when asked by one. */
export async function startSound(patches: Files["patches"]) {
  const audio = new AudioContext({ latencyHint: "interactive" });
  // Before any waiting, while the browser still counts this as part of the tap.
  const resumed = audio.resume();
  if (!audio.audioWorklet) throw new Error("this needs an https address");
  const [response] = await Promise.all([
    fetch("./studio.wasm"),
    audio.audioWorklet.addModule("./worklet.js"),
  ]);
  if (!response.ok) throw new Error(`part of the page is missing (${response.status})`);
  let lost = "";
  presets = await openStorage().catch((e: unknown) => {
    lost = `this browser will not keep anything: ${saying(e)}`;
    return undefined;
  });
  const saved = (await presets?.read())?.presets ?? [];
  const bytes = await response.arrayBuffer();
  sounds = patches;
  const builder = startBuilder(bytes);
  const tracks = song.get()?.info.tracks ?? [];
  node = new AudioWorkletNode(audio, "tern-studio", {
    numberOfInputs: 0,
    outputChannelCount: [2],
    processorOptions: {
      bytes,
      presets: saved.map((pair) => pair.map((s) => encoder.encode(s))),
      song: whole(songFile(), tracks),
      tracks: tracks.map((t) => t.id),
      chosen: link.track,
      elsewhere: builder !== undefined,
    },
  });
  node.onprocessorerror = () => complain("the sound stopped; reload the page");
  node.port.onmessage = ({ data }: MessageEvent<FromWorklet>) => take(data);
  if (builder) node.port.postMessage({ to: "builder", port: builder }, [builder]);
  node.connect(audio.destination);
  await resumed;
  context = audio;
  const metronome = () => post({ to: "metronome", on: settings.get().metronome });
  settings.subscribe(metronome);
  metronome();
  // A phone stops the sound when the page is left; the next touch brings it back.
  document.addEventListener("pointerdown", () => void audio.resume(), { capture: true });
  link.readyState = WebSocket.OPEN;
  link.onopen?.();
  if (lost) complain(lost);
}

let saving: ReturnType<typeof setTimeout> | undefined;

function saveNow() {
  if (saving === undefined) return;
  clearTimeout(saving);
  saving = undefined;
  keepSong(songFile()).catch(unsaved);
}

/** Sends each change in the song to the player and the disk. */
export function followSong() {
  let sent = song.get()?.info;
  show(song.get()?.track?.id ?? 0);
  song.subscribe(() => {
    const track = song.get()?.track?.id ?? 0;
    if (track !== link.track) show(track);
  });
  follow(({ tracks, info }) => {
    const before = new Map(sent?.tracks.map((t) => [t.id, t]));
    const fresh = new Set<number>();
    for (const track of info.tracks) {
      const { id, gain_db: gain, pan, mute, solo } = track;
      const was = before.get(id);
      before.delete(id);
      if (!was) {
        fresh.add(id);
        post({ to: "add", track: id, bytes: whole(trackFile(id), [track]) });
      } else if (gain !== was.gain_db || pan !== was.pan || mute !== was.mute || solo !== was.solo) {
        post({ to: "strip", track: id, gain, pan, mute, solo });
      }
    }
    for (const track of before.keys()) post({ to: "remove", track });
    for (const track of tracks) {
      if (fresh.has(track)) continue;
      const bytes = played(track);
      node?.port.postMessage({ to: "notes", track, bytes }, [bytes.buffer]);
    }
    if (info.bpm !== sent?.bpm) post({ to: "tempo", bpm: info.bpm });
    const { start, end, on } = info.loop ?? { start: 0, end: 0, on: false };
    const loop = sent?.loop;
    if (start !== loop?.start || end !== loop.end || on !== loop.on) {
      post({ to: "loop", start, end: on ? end : start });
    }
    sent = info;
    clearTimeout(saving);
    saving = setTimeout(saveNow, QUIET_MS);
  });
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "hidden") return;
    post({ to: "flush" });
    saveNow();
  });
}
