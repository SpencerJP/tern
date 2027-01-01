// The studio from the browser's console, as `tern`, for people and for programs that drive a page. It
// does what the buttons do, by the same code, so what it changes is seen at once and can be undone.
// None of it needs sound. See guide.ts for what it tells its users.

import type { Command, ParamInfo, RouteInfo } from "../generated/protocol";
import type { ClipInfo, Edit, SongInfo, TrackInfo } from "./generated/song";
import {
  alone,
  describe,
  finite,
  inBeats,
  inTicks,
  inTurn,
  LONGEST,
  type Notes,
  noOther,
  offNote,
  pick,
  plain,
  quoted,
  real,
  type Setting,
  short,
  ticks,
  waitFor,
} from "./asking";
import { type Commands, features } from "./feature";
import { guide } from "./guide";
import { nameOfKey } from "./effects";
import { keyOf, LOUDEST, QUIETEST, realAt, travelOf, volumeAt } from "./lanes";
import { nameOf } from "./draw";
import { analyze, together } from "./analysis";
import { ask, flush, listAllPresets, play, seek, sounding, stop, wholeSong, wholeTrack } from "./player";
import { match } from "./matching";
import { library } from "./saving";
import { edit, notesOf, song, TICKS, undo } from "./song";
import { partOfAdding, redo as redoLast, undo as undoLast } from "./undoing";
import { exportMidi, exportSong, exportWav, importFile, newSong, openKept, rename, shareSong } from "./songs";

type Mix = Partial<{ name: string; gainDb: number; pan: number; mute: boolean; solo: boolean }>;

const info = (): SongInfo => song.get()!.info;
/** Ticks in a bar. */
const bar = () => (info().beats * 4 * TICKS) / info().unit;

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
  automated: track.lanes.map((lane) => nameOfKey(track.effects, keyOf(lane.target))),
});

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

  /** Gives every track the commands of a feature. */
  static add(commands: NonNullable<Commands["track"]>) {
    for (const [name, act] of Object.entries(commands)) {
      const value = function (this: Track, ...what: unknown[]) {
        return this.#act((track) => act({ track, now: () => this.#info() }, ...what));
      };
      Object.defineProperty(Track.prototype, name, { value });
    }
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

  /** Has its variations, and what features play beside them, heard as loud as the quietest of them, or
   * no longer. Returns how loud each is, and how far it is turned down. */
  matchLoudness(on = true) {
    return this.#act(async ({ id }) => {
      const matched = await match(id, Boolean(on));
      if (!matched) return null;
      const { loudness, others, level } = matched;
      const said = (l: number | null) => ({
        loudness: l === null ? null : short(l),
        turnedDb: l === null || level === null ? 0 : short(level - l),
      });
      return {
        variants: Object.fromEntries([...loudness].map(([name, l]) => [name, said(l)])),
        ...Object.fromEntries([...others].map(([name, l]) => [name, l === null ? null : said(l)])),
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

  mix(to: Mix) {
    return this.#act((track) => {
      setMix(track, to);
      return trackSaid(this.#info());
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
        if (preset !== undefined) {
          await loadPreset(added.id, preset);
          await flush();
          partOfAdding(added.id);
        }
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

  /** What was done last, in the song or to a sound. Gives what that was in words. */
  undo: () => inTurn(() => flush().then(undoLast)),
  redo: () => inTurn(() => flush().then(redoLast)),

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
  waitFor(ready);
  for (const { commands = {} } of features()) {
    for (const [name, act] of Object.entries(commands.page ?? {})) {
      Object.assign(tern, { [name]: (...what: unknown[]) => inTurn(() => act(...what)) });
    }
    Track.add(commands.track ?? {});
  }
  window.tern = tern;
  console.info("Everything here can be done from this console. Type tern.help()");
}
