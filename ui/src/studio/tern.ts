// The studio from the browser's console, as `tern`, for people and for programs that drive a page. It
// does what the buttons do, by the same code, so what it changes is seen at once and can be undone.
// None of it needs sound. See guide.ts for what it tells its users.

import type { Command, ParamInfo, RouteInfo, ServerMessage } from "../generated/protocol";
import type { ClipInfo, Edit, Point, SongInfo, TrackInfo } from "./generated/song";
import { guide } from "./guide";
import { keyOf, LOUDEST, panAt, QUIETEST, realAt, targetOf, travelOf, volumeAt } from "./lanes";
import { nameOf } from "./draw";
import { parseNotes, pitch, type TypedNote, VELOCITY } from "./notation";
import { analyze, analyzeReference, compare, together, withNotes } from "./analysis";
import { ask, flush, listAllPresets, play, seek, sounding, stop, wholeSong, wholeTrack } from "./player";
import { match } from "./matching";
import {
  addReference,
  findReference,
  openReferences,
  type Part,
  type Reference as Kept,
  removeReference,
  setPart,
} from "./references";
import { library } from "./saving";
import { edit, notesOf, redo, song, TICKS, undo } from "./song";
import { type Progress, seek as nearer } from "./seeking";
import { addVariant, inUse, keepVariant, useVariant, variantsOf } from "./variants";
import { exportMidi, exportSong, exportWav, importFile, newSong, openKept, rename, shareSong } from "./songs";

type Described = Extract<ServerMessage, { type: "described" }>;
/** A number, or the name of a choice, or whether a switch is on. */
type Setting = number | string | boolean;
type Mix = Partial<{ name: string; gainDb: number; pan: number; mute: boolean; solo: boolean }>;

/** As `crates/song`: the last moment of a song. */
const LONGEST = 1 << 28;

let last: Promise<unknown> = Promise.resolve();

/** Does one thing at a time, in the order they were asked for, even if nobody waited. The first waits
 * for the page to have its song. */
function inTurn<T>(act: () => T | Promise<T>): Promise<T> {
  const done = last.then(act);
  last = done.catch(() => {});
  return done;
}

const info = (): SongInfo => song.get()!.info;
/** Fine enough that a third of a beat comes back as what it was. */
const short = (value: number) => Math.round(value * 1e4) / 1e4;
const inBeats = (ticks: number) => short(ticks / TICKS);
const quoted = (names: readonly string[]) => names.map((n) => `"${n}"`).join(", ");

function ticks(beats: unknown, what: string): number {
  const at = Math.round(Number(beats) * TICKS);
  if (typeof beats === "number" && at >= 0 && at <= LONGEST) return at;
  throw new Error(`${what} must be a number of beats from 0, not ${JSON.stringify(beats)}`);
}

function finite(value: unknown, what: string, low: number, high: number): number {
  if (typeof value === "number" && value >= low && value <= high) return value;
  throw new Error(`${what} must be a number from ${low} to ${high}, not ${JSON.stringify(value)}`);
}

/** A misspelt option would otherwise do nothing, and nobody would know. */
function noOther(rest: object, options: string) {
  const [first] = Object.keys(rest);
  if (first !== undefined) throw new Error(`there is no option "${first}": there is ${options}`);
}

/** Ticks in a bar. */
const bar = () => (info().beats * 4 * TICKS) / info().unit;

/** What a parameter is to be, as the synth counts it. */
function real(param: ParamInfo, value: Setting): number {
  const { id, choices, min, max } = param;
  if (typeof value === "string" && choices.length) {
    const found = choices.findIndex((c) => c.toLowerCase() === value.trim().toLowerCase());
    if (found >= 0) return found;
    throw new Error(`${id} has no "${value}": it can be ${quoted(choices)}`);
  }
  return finite(typeof value === "boolean" ? Number(value) : value, id, min, max);
}

/** The other way round. */
const plain = ({ choices, value }: ParamInfo): Setting => choices[value] ?? short(value);

function pick(described: Described, id: string): ParamInfo {
  const found = described.params.find((p) => p.id === id);
  if (found) return found;
  const part = id.split(".").at(-1)!.toLowerCase();
  const near = described.params.filter((p) => p.id.includes(part)).slice(0, 8);
  const says = near.length ? `; did you mean ${near.map((p) => p.id).join(", ")}?` : "";
  throw new Error(`there is no parameter "${id}"${says} See track.params("filter1")`);
}

async function describe(track: number): Promise<Described> {
  const reply = await ask(track, { type: "describe" });
  if (reply.type !== "described") throw new Error("the synth did not describe itself");
  return reply;
}

/** How far something moves a parameter: a share of its travel, or in the parameter's own unit. */
type Amount = number | { semitones: number } | { hz: number } | { db: number } | { to: number };

const UNITS: Record<string, string> = { semitones: "st", hz: "Hz", db: "dB" };

function shareOf(param: ParamInfo, amount: Amount): number {
  if (typeof amount !== "object" || amount === null) return finite(amount, "amount", -1, 1);
  const [[unit, by] = ["", 0], ...more] = Object.entries(amount);
  if (more.length || !(unit in UNITS || unit === "to")) {
    throw new Error("an amount is a number from -1 to 1, or { to }, { semitones }, { hz } or { db }");
  }
  const { id, min, max } = param;
  if (unit === "to") return travelOf(param, finite(by, "to", min, max)) - travelOf(param, param.value);
  if (UNITS[unit] !== param.unit) throw new Error(`${id} is not in ${unit}, but in ${param.unit || "no unit"}`);
  if (param.skew !== 1) {
    throw new Error(`${id} does not go evenly in ${unit}: say how far it is to go, as { to: ${short(max / 2)} }`);
  }
  return finite(by, unit, min - max, max - min) / (max - min);
}

/** With the lowest and the highest that it brings its parameter to, by itself. */
function reaching(route: RouteInfo, params: readonly ParamInfo[]) {
  const param = params.find((p) => p.id === route.dst);
  if (!param) return route;
  const at = travelOf(param, param.value);
  const ends = [route.bipolar ? at - route.amount : at, at + route.amount];
  const real = ends.map((end) => short(realAt(param, Math.max(0, Math.min(1, end)))));
  return { ...route, reach: real.sort((a, b) => a - b) };
}

/** Says so if any of these parameters are of a part that is off, and so do nothing yet. */
function offNote(params: readonly ParamInfo[], ids: readonly string[]) {
  const off = params.filter((p) => {
    const part = p.id.slice(0, -"on".length);
    return p.id.endsWith(".on") && !p.value && ids.some((id) => id !== p.id && id.startsWith(part));
  });
  if (!off.length) return {};
  const says = off.map((p) => `"${p.id}": true`).join(", ");
  return { note: `not heard while the part it is in is off: set({ ${says} })` };
}

/** For commands that say what they could not do, but not as an error. */
async function insist(track: number, command: Command) {
  const reply = await ask(track, command);
  return reply.type === "ok" && reply.note ? { note: reply.note } : {};
}

const clipSaid = (clip: ClipInfo) => ({
  clip: clip.id,
  at: inBeats(clip.at),
  length: inBeats(clip.length),
  loop: inBeats(clip.loop),
  ...(clip.offset ? { offset: inBeats(clip.offset) } : {}),
});

const trackSaid = (track: TrackInfo) => ({
  id: track.id,
  name: track.title,
  // A song file may not say.
  preset: track.preset || null,
  gainDb: short(track.gain_db),
  pan: short(track.pan),
  mute: track.mute,
  solo: track.solo,
  clips: track.clips.map((clip) => ({ ...clipSaid(clip), notes: notesOf(clip.id).count })),
  automated: track.lanes.map((lane) => keyOf(lane.target)),
});

type Notes = string | readonly TypedNote[];

/** Notes as they are typed, in ticks. */
const inTicks = (what: Notes) =>
  (typeof what === "string" ? parseNotes(what) : [...what]).map((n) => ({
    at: ticks(n.at, "a note's start"),
    length: Math.max(1, ticks(n.length, "a note's length")),
    note: pitch(n.note),
    velocity: finite(n.velocity ?? VELOCITY, "a note's velocity", 0.01, 1),
  }));

/** The track by itself as a song file: with its own notes, or with these from the song's start. */
async function alone(track: TrackInfo, notes?: Notes): Promise<Uint8Array> {
  await flush();
  const file = wholeTrack(track);
  if (notes === undefined) return file;
  return withNotes(new TextDecoder().decode(file), inTicks(notes));
}

/** The variations of a track's sound. */
function variantsSaid(track: TrackInfo) {
  const used = inUse(track);
  return variantsOf(track).map((v) => ({
    name: v.name,
    preset: v.preset || null,
    inUse: v.patch === used?.patch,
  }));
}

const referenceSaid = ({ name, seconds, start, length }: Kept) => ({
  name,
  seconds: short(seconds),
  start: short(start),
  length: short(length),
});

/** A recording that this browser keeps, to compare with. Its times are in seconds. */
class Reference {
  readonly name: string;

  constructor(name: string) {
    this.name = name;
  }

  info() {
    return inTurn(async () => referenceSaid(await findReference(this.name)));
  }

  /** Measures the part of it that counts. */
  analyze() {
    return inTurn(async () => analyzeReference(await findReference(this.name)));
  }

  /** Has the browser forget it. */
  remove() {
    return inTurn(async () => removeReference((await findReference(this.name)).id));
  }
}

type Match = {
  notes?: Notes;
  params?: string | readonly string[];
  seconds?: number;
  name?: string;
  progress?: (now: Progress) => void;
  signal?: AbortSignal;
};

function keptAs(reference: Reference | string, asker: string) {
  const name = reference instanceof Reference ? reference.name : reference;
  if (typeof name !== "string") throw new Error(`${asker}() takes a reference, or the name of one`);
  return findReference(name);
}

/** One track of the open song. Its ID and name are what is seen of it where only plain values are. */
class Track {
  readonly id: number;
  declare readonly name: string;
  /** IDs mean nothing in another song. */
  readonly #song = song.get()!.opened;

  constructor(id: number) {
    this.id = id;
    const get = () => this.#info().title;
    Object.defineProperty(this, "name", { get, enumerable: true });
  }

  #info(): TrackInfo {
    const found = info().tracks.find((t) => t.id === this.id);
    if (found && song.get()!.opened === this.#song) return found;
    throw new Error("that track is gone, or was in a song that is no longer open: use tern.track()");
  }

  #act<T>(act: (track: TrackInfo) => T | Promise<T>): Promise<T> {
    return inTurn(() => act(this.#info()));
  }

  info() {
    return this.#act(trackSaid);
  }

  /** Puts a clip with these notes at `at`, in place of whatever is there. */
  notes(
    what: Notes,
    { at = 0, length, loop, ...rest }: { at?: number; length?: number; loop?: number } = {},
  ) {
    return this.#act((track) => {
      // With what `read` says of a clip, it makes the same again.
      const { clip: _clip, notes: _notes, ...others } = rest as { clip?: unknown; notes?: unknown };
      noOther(others, "at, length, loop");
      const notes = inTicks(what);
      const end = Math.max(1, ...notes.map((n) => n.at + n.length));
      const whole = Math.ceil(end / bar()) * bar();
      const long = length === undefined ? whole : ticks(length, "length");
      // Notes that would start again and be cut off are more likely meant to be followed by silence.
      const fits = long < whole || long % whole === 0;
      const round = loop === undefined ? (fits ? whole : long) : ticks(loop, "loop");
      if (notes.some((n) => n.at >= round)) {
        throw new Error(`a note starts after the loop of ${inBeats(round)} beats has ended`);
      }
      const clip = {
        track: track.id,
        at: ticks(at, "at"),
        length: length === undefined ? round : long,
        loop: round,
        offset: 0,
        // Playing stops at the end of the loop in any case.
        notes: notes.map((n) => ({ ...n, length: Math.min(n.length, round - n.at) })),
      };
      const [id] = edit({ type: "clips.add", clips: [clip] });
      const made = this.#info().clips.find((c) => c.id === id)!;
      return { ...clipSaid(made), notes: notesOf(made.id).count };
    });
  }

  /** Its clips, with their notes as `notes` takes them. */
  read() {
    return this.#act((track) =>
      track.clips.map((clip) => {
        const notes = notesOf(clip.id);
        const said = Array.from({ length: notes.count }, (_, i) => {
          const [at, length] = [inBeats(notes.at(i)), inBeats(notes.length(i))];
          return `${nameOf(notes.note(i))}:${at}:${length}:${short(notes.velocity(i))}`;
        });
        return { ...clipSaid(clip), notes: said.join(" ") };
      }),
    );
  }

  /** Takes all its clips away. */
  clear() {
    return this.#act(({ clips }) => {
      if (clips.length) edit({ type: "clips.remove", clips: clips.map((c) => c.id) });
    });
  }

  /** Sets one parameter, or several at once. */
  set(what: string | Record<string, Setting>, value?: Setting) {
    return this.#act(async ({ id }) => {
      const described = await describe(id);
      const wanted = typeof what === "string" ? { [what]: value as Setting } : what;
      // All of them are looked at before any is set.
      const all = Object.entries(wanted).map(([name, to]) => {
        const param = pick(described, name);
        return { ...param, value: real(param, to) };
      });
      for (const param of all) await ask(id, { type: "set", id: param.id, value: param.value });
      const now = Object.fromEntries(all.map((p) => [p.id, plain(p)]));
      return { ...now, ...offNote((await describe(id)).params, Object.keys(now)) };
    });
  }

  get(name: string) {
    return this.#act(async ({ id }) => plain(pick(await describe(id), name)));
  }

  /** The parameters with this in their IDs or names. */
  params(filter = "") {
    return this.#act(async ({ id }) => {
      const wanted = filter.toLowerCase();
      const { params } = await describe(id);
      const found = params.filter((p) => `${p.id} ${p.name}`.toLowerCase().includes(wanted));
      return Object.fromEntries(
        found.map((p) => {
          const { choices, min, max, unit } = p;
          const range = choices.length ? { choices } : { min, max, ...(unit ? { unit } : {}) };
          return [p.id, { value: plain(p), ...range }];
        }),
      );
    });
  }

  /** What makes its sound differ from that of a new synth. */
  sound() {
    return this.#act(async ({ id }) => {
      const { patch, params, routes, lfos, sources, fx_order: effects } = await describe(id);
      const changed = params.filter((p) => Math.abs(p.value - p.default) > 1e-6);
      return {
        preset: patch,
        changed: Object.fromEntries(changed.map((p) => [p.id, plain(p)])),
        routes: routes.map((r) => reaching(r, params)),
        drawnLfos: lfos.map((l) => l.lfo),
        effects,
        sources,
      };
    });
  }

  preset(name: string) {
    return this.#act(({ id }) => loadPreset(id, name));
  }

  /** Keeps its sound in this browser as a preset, in place of any that has the name. */
  savePreset(name: string, tags: string[] = []) {
    return this.#act(({ id }) => insist(id, { type: "preset.save", name, tags }));
  }

  /** Copies its sound, and has it play the copy from now on. */
  variant(name?: string) {
    return this.#act(async ({ id }) => {
      await addVariant(id, name);
      return variantsSaid(this.#info());
    });
  }

  variants() {
    return this.#act(variantsSaid);
  }

  /** Has it play another of its variations. */
  use(name: string) {
    return this.#act(async ({ id }) => {
      await useVariant(id, name);
      return variantsSaid(this.#info());
    });
  }

  /** Has it play one of its variations, and drops the others. */
  keep(name: string) {
    return this.#act(async ({ id }) => {
      await keepVariant(id, name);
      return variantsSaid(this.#info());
    });
  }

  /** Has its variations and the reference heard as loud as the quietest of them, or no longer. Returns
   * how loud each is, and how far it is turned down. */
  matchLoudness(on = true) {
    return this.#act(async ({ id }) => {
      const matched = await match(id, Boolean(on));
      if (!matched) return null;
      const { loudness, reference, level } = matched;
      const said = (l: number | null) => ({
        loudness: l === null ? null : short(l),
        turnedDb: l === null || level === null ? 0 : short(level - l),
      });
      return {
        variants: Object.fromEntries([...loudness].map(([name, l]) => [name, said(l)])),
        reference: reference === null ? null : said(reference),
      };
    });
  }

  /** Has a source move a parameter, or with an amount of 0 no longer do so. */
  modulate(
    src: string,
    dst: string,
    amount: Amount,
    { bipolar = false, via = null, ...rest }: { bipolar?: boolean; via?: string | null } = {},
  ) {
    return this.#act(async ({ id }) => {
      noOther(rest, "bipolar, via");
      const described = await describe(id);
      for (const source of via === null ? [src] : [src, via]) {
        if (!described.sources.includes(source)) {
          throw new Error(`there is no source "${source}": use one of ${described.sources.join(", ")}`);
        }
      }
      const param = pick(described, dst);
      if (!param.modulatable) throw new Error(`${dst} cannot be modulated`);
      const share = shareOf(param, amount);
      const others = described.routes.filter((r) => r.src !== src || r.dst !== dst);
      const route: RouteInfo = { src, dst, amount: share, bipolar, via };
      const routes = share ? [...others, route] : others;
      const { note } = await insist(id, { type: "mod.set", routes });
      if (note) throw new Error(note);
      return routes.map((r) => reaching(r, described.params));
    });
  }

  /** How much a filter lets through, in dB, at a dozen frequencies. */
  response(filter: string) {
    return this.#act(async ({ id }) => {
      const reply = await ask(id, { type: "filter.view", filter });
      if (reply.type !== "response") throw new Error("the synth did not say");
      const { db } = reply;
      const last = db.length - 1;
      const point = (i: number): [hz: number, db: number] => [
        Number((20 * 1000 ** (i / last)).toPrecision(3)),
        Math.round(db[i]! * 10) / 10,
      ];
      const top = db.indexOf(Math.max(...db));
      return {
        points: Array.from({ length: 12 }, (_, i) => point(Math.round((i * last) / 11))),
        peak: point(top),
        ...offNote((await describe(id)).params, [`${filter}.cutoff`]),
      };
    });
  }

  /** Measures it by itself, with its volume and pan, even if it is muted. With `notes`, as if it had
   * those and no others. */
  analyze({ notes, ...rest }: { notes?: Notes } = {}) {
    return this.#act(async (track) => {
      noOther(rest, "notes");
      return analyze(await alone(track, notes), true);
    });
  }

  /** How near it is to a reference, from its first note, or with these notes instead of its own. With
   * `detail`, also where in time and pitch the two differ. */
  compare(
    reference: Reference | string,
    { notes, detail = false, ...rest }: { notes?: Notes; detail?: boolean } = {},
  ) {
    return this.#act(async (track) => {
      noOther(rest, "notes, detail");
      return compare(await alone(track, notes), await keptAs(reference, "compare"), detail);
    });
  }

  /** Looks for settings of these parameters that bring it nearer to a reference, and makes the best a
   * variation. */
  match(
    reference: Reference | string,
    { notes, params, seconds, name, progress, signal, ...rest }: Match = {},
  ) {
    return this.#act(async (track) => {
      noOther(rest, "notes, params, seconds, name, progress, signal");
      const kept = await keptAs(reference, "match");
      const named = typeof params === "string" ? [params] : params;
      return nearer(track.id, kept, {
        params: named,
        seconds: seconds === undefined ? undefined : finite(seconds, "seconds", 1, 600),
        name,
        progress,
        signal,
        file: () => alone(this.#info(), notes),
      });
    });
  }

  mix(to: Mix) {
    return this.#act((track) => {
      setMix(track, to);
      return trackSaid(this.#info());
    });
  }

  /** Has "volume", "pan" or a parameter go from point to point, in place of any automation it has.
   * With an empty list it has none, and without one nothing changes. Returns the points there are. */
  automate(target: string, points?: readonly (readonly [beat: number, value: Setting])[]) {
    return this.#act(async (track) => {
      let along: (value: Setting) => number;
      let back: (value: number) => Setting;
      let note = {};
      if (target === "volume") {
        along = (v) => (finite(v, "volume", QUIETEST, LOUDEST) - QUIETEST) / (LOUDEST - QUIETEST);
        back = volumeAt;
      } else if (target === "pan") {
        along = (v) => (finite(v, "pan", -1, 1) + 1) / 2;
        back = panAt;
      } else {
        const described = await describe(track.id);
        const param = pick(described, target);
        along = (v) => travelOf(param, real(param, v));
        back = (v) => plain({ ...param, value: param.choices.length ? Math.round(realAt(param, v)) : realAt(param, v) });
        note = offNote(described.params, [target]);
      }
      const said = () => {
        const now = this.#info().lanes.find((l) => keyOf(l.target) === target)?.points ?? [];
        const rounded = (v: Setting) => (typeof v === "number" ? Math.round(v * 100) / 100 : v);
        return { points: now.map((p) => [inBeats(p.at), rounded(back(p.value))]), ...note };
      };
      if (!points) return said();
      const made: Point[] = points.map(([at, value]) => ({
        at: ticks(at, "a point's time"),
        value: along(value),
      }));
      const lane = track.lanes.find((l) => keyOf(l.target) === target);
      if (lane) edit({ type: "lane.draw", lane: lane.id, start: 0, end: LONGEST, points: made });
      else if (made.length) {
        edit({ type: "lane.add", track: track.id, target: targetOf(target), points: made });
      }
      return said();
    });
  }

  remove() {
    return this.#act(({ id }) => void edit({ type: "track.remove", track: id }));
  }

  /** Sends the synth any message there is (crates/protocol). */
  ask(command: Command) {
    return this.#act(({ id }) => ask(id, command));
  }
}

async function presetList() {
  const reply = await listAllPresets();
  if (reply.type !== "presets") throw new Error("the synth did not list its presets");
  return reply;
}

async function loadPreset(track: number, name: string) {
  const { names } = await presetList();
  const wanted = name.toLowerCase();
  const found = names.find((n) => n === name) ?? names.find((n) => n.toLowerCase() === wanted);
  if (!found) throw new Error(`there is no preset "${name}": see tern.presets()`);
  return insist(track, { type: "preset.load", name: found });
}

/** With `join`, it undoes together with the edit before. */
function setMix(track: TrackInfo, to: Mix, join = false) {
  const { gain_db, frozen } = track;
  const { name, gainDb, pan, mute, solo, ...rest } = to;
  noOther(rest, "gainDb, pan, mute, solo, name");
  const settings = {
    name: String(name ?? track.name),
    gain_db: gainDb === undefined ? gain_db : finite(gainDb, "gainDb", QUIETEST, LOUDEST),
    pan: pan === undefined ? track.pan : finite(pan, "pan", -1, 1),
    mute: Boolean(mute ?? track.mute),
    solo: Boolean(solo ?? track.solo),
    frozen,
  };
  edit({ type: "track.set", track: track.id, settings }, join);
}

function find(which: number | string): Track {
  const { tracks } = info();
  const found =
    tracks.find((t) => t.id === which) ??
    tracks.find((t) => t.title.toLowerCase() === String(which).toLowerCase());
  if (found) return new Track(found.id);
  const says = tracks.map((t) => `${t.id} "${t.title}"`).join(", ") || "none";
  throw new Error(`there is no track ${JSON.stringify(which)}; there are: ${says}`);
}

function said() {
  const { tempo, beats, unit, loop, tracks } = info();
  const ends = tracks.flatMap((t) => t.clips.map((c) => c.at + c.length));
  return {
    name: library.get().now.name,
    tempo: tempo.map((t) => ({ at: inBeats(t.at), bpm: short(t.bpm) })),
    meter: `${beats}/${unit}`,
    beats: inBeats(Math.max(0, ...ends)),
    loop: loop?.on ? { start: inBeats(loop.start), end: inBeats(loop.end) } : null,
    tracks: tracks.map(trackSaid),
  };
}

const tern = {
  help: (topic?: string) => guide(topic),

  song: () => inTurn(said),
  songs: () => inTurn(() => library.get().songs.map((s) => s.name)),

  /** Opens a new song without tracks. What was open is kept. */
  newSong: (
    name?: string,
    { bpm = 120, meter = "4/4", ...rest }: { bpm?: number; meter?: string } = {},
  ) =>
    inTurn(async () => {
      noOther(rest, "bpm, meter");
      if (!/^\d+\/\d+$/.test(meter)) throw new Error(`meter must be such as "3/4", not "${meter}"`);
      const [beats, unit] = meter.split("/").map(Number);
      const empty = {
        song: {
          format: 1,
          tempo: [{ at: 0, bpm: finite(bpm, "bpm", 20, 999) }],
          meter: [{ at: 0, beats, unit }],
        },
      };
      await newSong(false, name, { song: new TextEncoder().encode(JSON.stringify(empty)) });
      return said();
    }),

  openSong: (name: string) =>
    inTurn(async () => {
      const { songs } = library.get();
      const found = songs.find((s) => s.name.toLowerCase() === name.toLowerCase());
      if (!found) throw new Error(`there is no song "${name}"; there are: ${quoted(songs.map((s) => s.name))}`);
      await openKept(found);
      return said();
    }),

  /** Opens a song file, as text or an object, or the bytes of that or of a MIDI file. */
  importSong: (what: string | object, name = "Imported") =>
    inTurn(async () => {
      const bytes = what instanceof ArrayBuffer || ArrayBuffer.isView(what) || what instanceof Blob;
      const part = bytes ? (what as BlobPart) : typeof what === "string" ? what : JSON.stringify(what);
      const warnings = await importFile(new File([part], `${name}.json`));
      return { ...said(), warnings };
    }),

  rename: (name: string) => inTurn(() => rename(name)),

  tempo: (bpm: number, at = 0) =>
    inTurn(() => void edit({ type: "tempo.set", at: ticks(at, "at"), bpm: finite(bpm, "bpm", 20, 999) })),

  /** Has playing repeat a part, or with false not. Exports never do. */
  loop: (start: number | false, end = 0) =>
    inTurn(() => {
      const now = info().loop;
      if (start !== false) {
        edit({ type: "loop", start: ticks(start, "start"), end: ticks(end, "end"), on: true });
      } else if (now) edit({ type: "loop", start: now.start, end: now.end, on: false });
    }),

  presets: (filter = "") =>
    inTurn(async () => {
      const { names, tags } = await presetList();
      const wanted = filter.toLowerCase();
      const all = names.map((name) => [name, tags[name] ?? []] as const);
      return Object.fromEntries(all.filter((p) => p.flat().join(" ").toLowerCase().includes(wanted)));
    }),

  /** Adds a track without clips. */
  addTrack: ({ preset, ...mix }: Mix & { preset?: string } = {}) =>
    inTurn(async () => {
      const [id] = edit({ type: "track.add", after: null });
      const added = info().tracks.find((t) => t.id === id)!;
      edit({ type: "clips.remove", clips: added.clips.map((c) => c.id) }, true);
      try {
        setMix(added, mix, true);
        if (preset !== undefined) await loadPreset(added.id, preset);
      } catch (error) {
        // All of it is one step.
        undo();
        throw error;
      }
      return new Track(added.id);
    }),

  /** Turns the whole song up or down by turning every track, with its volume automation. */
  turn: (db: number) =>
    inTurn(() => {
      const by = finite(db, "the change in dB", QUIETEST, -QUIETEST);
      const { tracks } = info();
      const by01 = by / (LOUDEST - QUIETEST);
      const volume = (t: TrackInfo) => t.lanes.find((l) => l.target.kind === "volume");
      for (const t of tracks) {
        const most = Math.max(t.gain_db, ...(volume(t)?.points ?? []).map((p) => volumeAt(p.value)));
        if (most + by > LOUDEST) {
          throw new Error(`"${t.title}" can be turned up by ${short(LOUDEST - most)} dB at most`);
        }
      }
      let join = false;
      for (const t of tracks) {
        setMix(t, { gainDb: Math.max(QUIETEST, t.gain_db + by) }, join);
        join = true;
        const lane = volume(t);
        if (!lane?.points.length) continue;
        // Silence stays that.
        const points = lane.points.map((p) => ({ ...p, value: p.value && Math.max(0, p.value + by01) }));
        edit({ type: "lane.draw", lane: lane.id, start: 0, end: LONGEST, points }, true);
      }
      return Object.fromEntries(info().tracks.map((t) => [t.title, short(t.gain_db)]));
    }),

  /** A track by its ID or name. */
  track: (which: number | string) => inTurn(() => find(which)),

  /** Keeps the bytes of an audio file to compare with, or finds one that is kept by its name. `start`
   * and `length` say which part of it counts, in seconds. */
  reference: (
    what: string | ArrayBuffer | ArrayBufferView | Blob,
    { name, start, length, ...rest }: Part & { name?: string } = {},
  ) =>
    inTurn(async () => {
      noOther(rest, "name, start, length");
      if (typeof what === "string") {
        const found = await findReference(what);
        if (start !== undefined || length !== undefined) await setPart(found.id, { start, length });
        return new Reference(found.name);
      }
      if (!(what instanceof ArrayBuffer || ArrayBuffer.isView(what) || what instanceof Blob)) {
        throw new Error("reference() takes the bytes of an audio file, or the name of one that is kept");
      }
      const called = name ?? (what instanceof File ? what.name : "Reference");
      const added = await addReference(new Blob([what as BlobPart]), String(called), { start, length });
      return new Reference(added.name);
    }),

  /** The references that this browser keeps. */
  references: () => inTurn(async () => (await openReferences()).map(referenceSaid)),

  undo: () => inTurn(() => undo()),
  redo: () => inTurn(() => redo()),

  /** Plays from a beat. */
  play: (from = 0) =>
    inTurn(() => {
      if (!sounding()) {
        throw new Error('there is no sound until "Tap to start" is clicked; everything else works without');
      }
      seek(ticks(from, "from"));
      play();
    }),
  stop: () => inTurn(() => stop()),

  /** Measures the song, and each track by itself. */
  analyze: () =>
    inTurn(async () => {
      await flush();
      const { tracks } = info();
      const [whole, ...each] = await together([undefined, ...tracks], async (track) =>
        track
          ? { track: track.title, ...(await analyze(wholeTrack(track), true)) }
          : analyze(wholeSong()),
      );
      return { song: whole, tracks: each };
    }),

  /** These download a file, and return its name. */
  exportWav: (name?: string) =>
    inTurn(async () => {
      const { file, peak, says } = await exportWav(() => {}, undefined, name);
      return { file, peakDb: peak > 0 ? short(20 * Math.log10(peak)) : null, warnings: says };
    }),
  exportMidi: (name?: string) => inTurn(() => ({ file: exportMidi(name) })),
  exportSong: (name?: string) => inTurn(async () => ({ file: await exportSong(name) })),

  /** A link that opens a copy of the song anywhere. */
  link: () => inTurn(shareSong),

  /** Makes any change there is to the song (crates/song/src/edit.rs), with times in ticks. */
  edit: (change: Edit) => inTurn(() => edit(change)),
};

declare global {
  interface Window {
    tern: typeof tern;
  }
}

/** Call as early as can be: what is asked before `ready` waits for it. */
export function installTern(ready: Promise<unknown>) {
  last = ready;
  window.tern = tern;
  console.info("Everything here can be done from this console. Type tern.help()");
}
