// What the commands on `tern` share, the page's own and those of features: taking turns, checking what
// they are given, and saying what there is.

import type { ParamInfo, ServerMessage } from "../generated/protocol";
import { withNotes } from "./analysis";
import type { TrackInfo } from "./generated/song";
import { parseNotes, pitch, type TypedNote, VELOCITY } from "./notation";
import { ask, flush, wholeTrack } from "./player";
import { TICKS } from "./song";

let last: Promise<unknown> = Promise.resolve();

/** Does one thing at a time, in the order they were asked for, even if nobody waited. The first waits
 * for the page to have its song. */
export function inTurn<T>(act: () => T | Promise<T>): Promise<T> {
  const done = last.then(act);
  last = done.catch(() => {});
  return done;
}

/** Call as early as can be: what is asked before this is over waits for it. */
export const waitFor = (ready: Promise<unknown>) => void (last = ready);

export type Described = Extract<ServerMessage, { type: "described" }>;
/** A number, or the name of a choice, or whether a switch is on. */
export type Setting = number | string | boolean;
/** As `crates/song`: the last moment of a song. */
export const LONGEST = 1 << 28;

/** Fine enough that a third of a beat comes back as what it was. */
export const short = (value: number) => Math.round(value * 1e4) / 1e4;
export const inBeats = (ticks: number) => short(ticks / TICKS);
export const quoted = (names: readonly string[]) => names.map((n) => `"${n}"`).join(", ");

export function ticks(beats: unknown, what: string): number {
  const at = Math.round(Number(beats) * TICKS);
  if (typeof beats === "number" && at >= 0 && at <= LONGEST) return at;
  throw new Error(`${what} must be a number of beats from 0, not ${JSON.stringify(beats)}`);
}

export function finite(value: unknown, what: string, low: number, high: number): number {
  if (typeof value === "number" && value >= low && value <= high) return value;
  throw new Error(`${what} must be a number from ${low} to ${high}, not ${JSON.stringify(value)}`);
}

/** A misspelt option would otherwise do nothing, and nobody would know. */
export function noOther(rest: object, options: string) {
  const [first] = Object.keys(rest);
  if (first !== undefined) throw new Error(`there is no option "${first}": there is ${options}`);
}

/** What a parameter is to be, as the synth counts it. */
export function real(param: ParamInfo, value: Setting): number {
  const { id, choices, min, max } = param;
  if (typeof value === "string" && choices.length) {
    const found = choices.findIndex((c) => c.toLowerCase() === value.trim().toLowerCase());
    if (found >= 0) return found;
    throw new Error(`${id} has no "${value}": it can be ${quoted(choices)}`);
  }
  return finite(typeof value === "boolean" ? Number(value) : value, id, min, max);
}

/** The other way round. */
export const plain = ({ choices, value }: ParamInfo): Setting => choices[value] ?? short(value);

export function pick(described: Described, id: string): ParamInfo {
  const found = described.params.find((p) => p.id === id);
  if (found) return found;
  const part = id.split(".").at(-1)!.toLowerCase();
  const near = described.params.filter((p) => p.id.includes(part)).slice(0, 8);
  const says = near.length ? `; did you mean ${near.map((p) => p.id).join(", ")}?` : "";
  throw new Error(`there is no parameter "${id}"${says} See track.params("filter1")`);
}

export async function describe(track: number): Promise<Described> {
  const reply = await ask(track, { type: "describe" });
  if (reply.type !== "described") throw new Error("the synth did not describe itself");
  return reply;
}

/** Says so if any of these parameters are of a part that is off, and so do nothing yet. */
export function offNote(params: readonly ParamInfo[], ids: readonly string[]) {
  const off = params.filter((p) => {
    const part = p.id.slice(0, -"on".length);
    return p.id.endsWith(".on") && !p.value && ids.some((id) => id !== p.id && id.startsWith(part));
  });
  if (!off.length) return {};
  const says = off.map((p) => `"${p.id}": true`).join(", ");
  return { note: `not heard while the part it is in is off: set({ ${says} })` };
}

export type Notes = string | readonly TypedNote[];

/** Notes as they are typed, in ticks. */
export const inTicks = (what: Notes) =>
  (typeof what === "string" ? parseNotes(what) : [...what]).map((n) => ({
    at: ticks(n.at, "a note's start"),
    length: Math.max(1, ticks(n.length, "a note's length")),
    note: pitch(n.note),
    velocity: finite(n.velocity ?? VELOCITY, "a note's velocity", 0.01, 1),
  }));

/** The track by itself as a song file: with its own notes, or with these from the song's start. */
export async function alone(track: TrackInfo, notes?: Notes): Promise<Uint8Array> {
  await flush();
  const file = wholeTrack(track);
  if (notes === undefined) return file;
  return withNotes(new TextDecoder().decode(file), inTicks(notes));
}
