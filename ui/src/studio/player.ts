// The sound: starts the audio thread, sends it what changes in the song, and says where the
// playhead is. It also stands in for the socket that the synth's own parts talk through, so those
// need not know that they are in the studio. See worklet.js.

import type { Socket } from "../connection";
import { openStorage, type Storage } from "../storage";
import { type Files, keepPatch, keepSong } from "./files";
import { settings } from "./settings";
import { edit, follow, played, song, songFile, TICKS } from "./song";

type FromWorklet =
  | { kind: "messages" | "presets" | "warnings"; bytes: Uint8Array<ArrayBuffer> }
  | { kind: "sound"; track: number; bytes: Uint8Array<ArrayBuffer> }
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

const link = {
  readyState: WebSocket.CONNECTING as WebSocket["readyState"],
  onopen: null as (() => void) | null,
  onmessage: null as ((event: { data: unknown }) => void) | null,
  onclose: null as (() => void) | null,
  send(text: string) {
    post({ to: "synth", bytes: encoder.encode(text) });
    if (key) tellKey(text);
  },
  close() {},
};
/** For `start` in ../connection. */
export const socket: Socket = link;

let key: ((key: Key) => void) | undefined;

/** Hears every key played, wherever it is: on the screen, the computer or a MIDI keyboard. */
export function hearKeys(listener: (key: Key) => void) {
  key = listener;
}

function tellKey(text: string) {
  if (!text.includes('"note.o')) return;
  const { type, note, velocity } = JSON.parse(text) as { type: string } & Key;
  // When the key itself moved, which can be a while before a busy page gets to it.
  const event = window.event?.timeStamp ?? 0;
  const now = performance.now();
  const time = heard(event > now - 200 && event <= now ? event : now);
  key?.({ note, velocity: type === "note.on" ? velocity : 0, time });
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

function take(message: FromWorklet) {
  if (message.kind === "place") {
    places.push(message);
    if (places.length > PLACES) places.shift();
    // With nothing to repeat, it stops when the song is over.
    const over = message.beat * TICKS >= end() && !song.get()?.info.loop?.on;
    if (playing && message.playing && over) stop();
    return;
  }
  const text = decoder.decode(message.bytes);
  if (message.kind === "sound") {
    const { track: id } = message;
    const key = `track-${id}`;
    keepPatch(key, text)
      .then(() => {
        const track = song.get()?.info.tracks.find((t) => t.id === id);
        if (track?.patch !== key) edit({ type: "track.patch", track: id, patch: key });
      })
      .catch(unsaved);
  } else if (message.kind === "messages") {
    for (const line of text.split("\n")) if (line) link.onmessage?.({ data: line });
  } else if (message.kind === "warnings") {
    complain(text.split("\n")[0]!);
  } else {
    presets?.keepPresets(JSON.parse(text) as [string, string | null][]).catch(unsaved);
  }
}

/** The song with its patches in it, which is what the audio thread opens. */
function whole(patches: Files["patches"]) {
  const used = song.get()?.info.tracks.map((t) => t.patch) ?? [];
  const found = used.flatMap((key) => {
    const patch = key === null ? undefined : patches.get(key);
    return patch === undefined ? [] : [`${JSON.stringify(key)}:${patch}`];
  });
  return `${songFile().slice(0, -1)},"patches":{${found.join(",")}}}`;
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
  node = new AudioWorkletNode(audio, "tern-studio", {
    numberOfInputs: 0,
    outputChannelCount: [2],
    processorOptions: {
      bytes: await response.arrayBuffer(),
      presets: saved.map((pair) => pair.map((s) => encoder.encode(s))),
      song: encoder.encode(whole(patches)),
      tracks: song.get()?.info.tracks.map((t) => t.id) ?? [],
    },
  });
  node.onprocessorerror = () => complain("the sound stopped; reload the page");
  node.port.onmessage = ({ data }: MessageEvent<FromWorklet>) => take(data);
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
  follow(({ tracks, info }) => {
    for (const track of tracks) {
      const bytes = played(track);
      node?.port.postMessage({ to: "notes", track, bytes }, [bytes.buffer]);
    }
    if (info.bpm !== sent?.bpm) post({ to: "tempo", bpm: info.bpm });
    const { start, end, on } = info.loop ?? { start: 0, end: 0, on: false };
    const before = sent?.loop;
    if (start !== before?.start || end !== before.end || on !== before.on) {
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
