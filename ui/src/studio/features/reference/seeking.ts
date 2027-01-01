// Looks for the settings that bring a track's sound nearer to a reference. searching.ts says what to try,
// and workers, one for each core that can be spared, try it (seeker.js).

import type { ParamInfo, RouteInfo } from "../../../generated/protocol";
import { compare, type Comparison } from "./comparing";
import { realAt, travelOf } from "../../lanes";
import { ask, flush, soundOf, wholeTrack } from "../../player";
import { partOf, type Reference } from "./references";
import { Search } from "./searching";
import { song } from "../../song";
import { addVariant, checkRoom } from "../../variants";

/** What a sound is made of, as far as a search needs to know. */
type Described = { params: readonly ParamInfo[]; routes: readonly RouteInfo[] };

export type Progress = {
  /** How much of the time is used up, 0 to 1. */
  done: number;
  tries: number;
  /** The best so far. */
  score: number;
};

export type Sought = {
  /** The variation that was made, or null if nothing was nearer than the sound was. */
  variant: string | null;
  /** The scores of the sound as it was and as it is now. */
  before: number;
  after: number;
  changed: Record<string, { from: number | string; to: number | string }>;
  tries: number;
  seconds: number;
  /** How the new one compares. */
  comparison: Comparison;
};

export type Seek = {
  /** Parameters, or parts such as "filter1", for all of theirs that go evenly, or modulation that there
   * is, as "env2>filter1.cutoff". */
  params?: readonly string[] | undefined;
  /** How long to look for. */
  seconds?: number | undefined;
  name?: string | undefined;
  /** The track's file, if it is to play other notes than its own. */
  file?: ((track: number) => Promise<Uint8Array>) | undefined;
  progress?: ((now: Progress) => void) | undefined;
  /** Stops it early, with what it has found by then. */
  signal?: AbortSignal | undefined;
};

export const SECONDS = 20;
/** Near enough to be the same sound. */
const SAME = 99.5;
/** What is left for comparing the best once more, besides twice the time of a try. */
const LAST_LOOK = 0.4;
/** A gain smaller than this is not worth another variation. */
const WORTH = 0.1;

/** Those a search leaves alone unless they are named: it cannot hear them, as it listens in mono. */
const UNHEARD = /\.pan$/;
/** Switches, kinds, and whole numbers such as octaves, which jump. */
const jumps = (p: ParamInfo) => p.choices.length > 0 || p.step > 0;

/** Between a source and what it moves, as in crates/studio/src/trial.rs. */
const ROUTE = ">";

/** The amount of a modulation, as if it were a parameter. */
function routeParam({ params, routes }: Described, name: string): ParamInfo {
  const route = routes.find((r) => `${r.src}${ROUTE}${r.dst}` === name);
  const moved = params.find((p) => p.id === route?.dst);
  if (!route || !moved) {
    const there = routes.map((r) => `"${r.src}${ROUTE}${r.dst}"`).join(", ") || "none";
    throw new Error(`there is no modulation "${name}" to change, but ${there}: modulate() adds one`);
  }
  return { ...moved, id: name, min: -1, max: 1, skew: 1, step: 0, choices: [], unit: "", value: route.amount };
}

const partOfId = (id: string) => id.split(".").slice(0, id.startsWith("fx.") ? 2 : 1).join(".");

/** What a sound is mostly made of, for when nobody says what to change. */
export function mainParams({ params, routes }: Described): string[] {
  const value = (id: string) => params.find((p) => p.id === id)?.value ?? 0;
  const on = (part: string) => value(`${part}.on`) > 0;
  const moved = (source: string) => routes.some((r) => r.src === source || r.via === source);
  const several = ["osc1", "osc2", "osc3", "sub", "noise"].filter(on).length > 1;
  const main: string[] = [];
  const add = (part: string, ...names: string[]) => main.push(...names.map((name) => `${part}.${name}`));
  add("env1", "attack", "decay", "sustain", "release");
  for (const filter of ["filter1", "filter2"]) if (on(filter)) add(filter, "cutoff", "resonance");
  if (moved("env2")) add("env2", "attack", "decay", "sustain");
  for (const osc of ["osc1", "osc2", "osc3"].filter(on)) {
    if (several) add(osc, "level");
    if (value(`${osc}.type`) > 0) add(osc, "wt.position");
    if (value(`${osc}.unison`) > 1) add(osc, "detune");
    if (value(`${osc}.warp`) > 0) add(osc, "warp.amount");
  }
  for (const part of ["sub", "noise"]) if (several && on(part)) add(part, "level");
  if (on("fx.distortion")) add("fx.distortion", "drive");
  for (const part of ["fx.chorus", "fx.delay", "fx.reverb"]) if (on(part)) add(part, "mix");
  return main.filter((id) => params.some((p) => p.id === id));
}

/** The parameters that are meant. `automated` are those that the song moves, which it goes on doing. */
export function chosenParams(
  described: Described,
  named: readonly string[] | undefined,
  automated: readonly string[] = [],
): ParamInfo[] {
  const { params } = described;
  const found = new Set<ParamInfo>();
  for (const name of named ?? mainParams(described).filter((id) => !automated.includes(id))) {
    const one = name.includes(ROUTE) ? routeParam(described, name) : params.find((p) => p.id === name);
    const all = params.filter((p) => partOfId(p.id) === name && !jumps(p) && !UNHEARD.test(p.id));
    if (!one && !all.length) {
      throw new Error(`there is no parameter or part "${name}": name such as "filter1.cutoff" or "filter1"`);
    }
    if (one && automated.includes(name)) {
      throw new Error(`${name} is automated, so what it is set to is not heard: leave it out`);
    }
    for (const p of one ? [one] : all) if (!automated.includes(p.id)) found.add(p);
  }
  if (!found.size) throw new Error("there is no parameter to change");
  return [...found];
}

const axisOf = (p: ParamInfo) => ({
  values: jumps(p) ? Math.round(p.max - p.min) + 1 : 0,
  kinds: p.choices.length > 0,
});

/** What a place along a parameter's travel stands for, with no more digits than can be heard. */
function valueAt(p: ParamInfo, place: number) {
  const value = jumps(p) ? Math.round(p.min + place * (p.max - p.min)) : Number(realAt(p, place).toPrecision(4));
  return Math.max(p.min, Math.min(p.max, value));
}

const placeOf = (p: ParamInfo) => (jumps(p) ? (p.value - p.min) / (p.max - p.min) : travelOf(p, p.value));

/** A patch with these in place of its own. */
function withValues(text: string, values: Record<string, number>): string {
  type Route = { src: string; dst: string; amount: number };
  const patch = JSON.parse(text) as { params?: Record<string, unknown>; mod?: Route[] };
  const set = Object.fromEntries(Object.entries(values).filter(([id]) => !id.includes(ROUTE)));
  const mod = patch.mod?.map((r) => ({ ...r, amount: values[`${r.src}${ROUTE}${r.dst}`] ?? r.amount }));
  return JSON.stringify({ ...patch, params: { ...patch.params, ...set }, ...(mod && { mod }) });
}

type Seeker = { worker: Worker; send: (what: object, parts?: Transferable[]) => Promise<{ error?: string; score?: number }> };

function hire(): Seeker {
  const worker = new Worker("./seeker.js");
  const send = (what: object, parts: Transferable[] = []) =>
    new Promise<{ error?: string; score?: number }>((resolve, reject) => {
      worker.onerror = (e) => reject(new Error(e.message || "part of the page is missing"));
      worker.onmessage = ({ data }) => resolve(data);
      worker.postMessage(what, parts);
    });
  return { worker, send };
}

let module: Promise<WebAssembly.Module> | undefined;

async function compile() {
  const response = await fetch("./studio.wasm");
  if (!response.ok) throw new Error(`part of the page is missing (${response.status})`);
  return WebAssembly.compile(await response.arrayBuffer());
}

/** Tries settings until the time is up, and makes the best a variation, which the track then plays. The
 * sound it had is left as it was. */
export async function seek(id: number, reference: Reference, wanted: Seek = {}): Promise<Sought> {
  const { params: named, seconds = SECONDS, name, progress, signal } = wanted;
  const began = performance.now();
  const spent = () => (performance.now() - began) / 1000;
  const info = () => song.get()?.info.tracks.find((t) => t.id === id);
  // Another song may have a track with the same ID.
  const opened = song.get()?.opened;
  const gone = () => song.get()?.opened !== opened || !info();
  const fileOf = wanted.file ?? (async () => wholeTrack(info()!));
  // What would fail at the end fails now.
  checkRoom(id, name);

  const described = await ask(id, { type: "describe" });
  if (described.type !== "described") throw new Error("the synth did not describe itself");
  const params = chosenParams(described, named, info()!.lanes.flatMap((l) => (l.target.kind === "param" ? [l.target.param] : [])));
  await flush();
  const text = await soundOf(id);
  const file = await fileOf(id);
  const recording = await partOf(reference);
  module ??= compile();
  const code = await module.catch((error: unknown) => {
    module = undefined;
    throw error;
  });

  const search = new Search(params.map(axisOf), params.map(placeOf));
  // Each takes a thread, and the memory of a synth.
  const count = Math.max(1, Math.min(4, (navigator.hardwareConcurrency || 2) - 1));
  const seekers = Array.from({ length: count }, hire);
  let tries = 0;
  let before = Number.NaN;
  /** How long a try takes. */
  let each = 0;
  const over = () => signal?.aborted || gone() || spent() + 3 * each + LAST_LOOK > seconds || (search.best?.score ?? 0) >= SAME;
  let late: ReturnType<typeof setTimeout> | undefined;
  let stop = () => {};
  /** Nothing waits for a try that is not back by then. */
  const end = new Promise<void>((resolve) => {
    late = setTimeout(resolve, Math.max(0, seconds - LAST_LOOK - spent()) * 1000);
    stop = resolve;
    signal?.addEventListener("abort", stop);
  });
  const work = async ({ send }: Seeker) => {
    const song = file.slice();
    const heard = recording.slice();
    const { error } = await send({ module: code, song, reference: heard }, [song.buffer, heard.buffer]);
    if (error) throw new Error(error);
    while (!over()) {
      const first = !tries++;
      const point = search.next(spent() / seconds);
      const values = Object.fromEntries(params.map((p, i) => [p.id, valueAt(p, point[i]!)]));
      const from = performance.now();
      // As it is, to the last digit.
      const { score = Number.NaN } = await send({ values: first ? {} : values });
      each = (performance.now() - from) / 1000;
      if (first) before = Number.isNaN(score) ? 0 : score;
      search.tell(point, Number.isNaN(score) ? null : score);
      const best = search.best?.score ?? 0;
      progress?.({ done: Math.min(1, spent() / seconds), tries, score: Math.max(0, best) });
    }
  };
  try {
    await Promise.race([Promise.all(seekers.map(work)), end]);
  } finally {
    clearTimeout(late);
    signal?.removeEventListener("abort", stop);
    for (const { worker } of seekers) worker.terminate();
  }

  if (gone()) throw new Error("the track was closed before the search was over");
  const { best } = search;
  if (Number.isNaN(before) && !signal?.aborted) {
    throw new Error(`one try takes longer than ${seconds} seconds: choose a shorter part of the reference`);
  }
  const found: Sought["changed"] = {};
  const values: Record<string, number> = {};
  if (best && best.score > Math.max(0, before) + WORTH) {
    params.forEach((p, i) => {
      const value = valueAt(p, best.point[i]!);
      const said = (v: number) => p.choices[v] ?? Number(v.toPrecision(4));
      if (said(value) === said(p.value)) return;
      values[p.id] = value;
      found[p.id] = { from: said(p.value), to: said(value) };
    });
  }
  let variant: string | null = null;
  if (Object.keys(values).length) {
    variant = await addVariant(id, name, withValues(text, values));
    await flush();
  }
  const comparison = await compare(await fileOf(id), reference);
  const tenth = (v: number) => Math.round(Math.max(0, v) * 10) / 10;
  return {
    variant,
    before: tenth(Number.isNaN(before) ? comparison.score : before),
    after: comparison.score,
    changed: found,
    tries,
    seconds: tenth(spent()),
    comparison,
  };
}
