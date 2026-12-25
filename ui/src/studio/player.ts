// The sound: starts the audio thread, sends it what changes in the song, and says where the
// playhead is. It also stands in for the socket that the synth's own parts talk through, so those
// need not know that they are in the studio. See worklet.js.

import type { Socket } from "../connection";
import { openStorage, type Storage } from "../storage";
import { type Files, keepPatch, keepSong } from "./files";
import { edit, follow, played, song, songFile, TICKS } from "./song";

type FromWorklet =
  | { kind: "messages" | "presets" | "warnings"; bytes: Uint8Array<ArrayBuffer> }
  | { kind: "sound"; track: number; bytes: Uint8Array<ArrayBuffer> }
  | { kind: "place"; beat: number; playing: boolean; time: number };

/** Where the song was as the block at `time` was made, on the audio clock. */
type Place = { beat: number; playing: boolean; time: number };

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
let mark = 0;
const listeners = new Set<() => void>();

const link = {
  readyState: WebSocket.CONNECTING as WebSocket["readyState"],
  onopen: null as (() => void) | null,
  onmessage: null as ((event: { data: unknown }) => void) | null,
  onclose: null as (() => void) | null,
  send: (text: string) => post({ to: "synth", bytes: encoder.encode(text) }),
  close() {},
};
/** For `start` in ../connection. */
export const socket: Socket = link;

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

export function play() {
  if (!node) return;
  post({ to: "seek", tick: mark });
  post({ to: "play" });
  setPlaying(true);
}

export function stop() {
  post({ to: "stop" });
  post({ to: "seek", tick: mark });
  setPlaying(false);
}

export const toggle = () => (playing ? stop() : play());

/** Moves the playhead, and where playing starts. */
export function seek(tick: number) {
  mark = Math.max(0, Math.round(tick));
  post({ to: "seek", tick: mark });
}

/** The end of the last clip, in ticks. */
function end() {
  const tracks = song.get()?.info.tracks ?? [];
  return Math.max(0, ...tracks.flatMap((t) => t.clips.map((c) => c.at + c.length)));
}

/** Where the song is as it is heard now, in ticks. */
export function playhead(): number {
  const info = song.get()?.info;
  if (!context || !info || !playing) return mark;
  // What is heard now was made this long ago. Not every browser says.
  const now = context.currentTime - (context.outputLatency || context.baseLatency || 0);
  const place = places.findLast((p) => p.time <= now) ?? places[0];
  if (!place?.playing) return mark;
  const beats = place.beat + (Math.max(0, now - place.time) * info.bpm) / 60;
  const { loop } = info;
  const tick = beats * TICKS;
  if (loop?.on && place.beat * TICKS < loop.end && tick >= loop.end) {
    return loop.start + ((tick - loop.end) % (loop.end - loop.start));
  }
  return tick;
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
  // A phone stops the sound when the page is left; the next touch brings it back.
  document.addEventListener("pointerdown", () => void audio.resume(), { capture: true });
  link.readyState = WebSocket.OPEN;
  link.onopen?.();
  if (lost) complain(lost);
}

let waiting: ReturnType<typeof setTimeout> | undefined;

function saveNow() {
  if (waiting === undefined) return;
  clearTimeout(waiting);
  waiting = undefined;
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
    clearTimeout(waiting);
    waiting = setTimeout(saveNow, QUIET_MS);
  });
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "hidden") return;
    post({ to: "flush" });
    saveNow();
  });
}
