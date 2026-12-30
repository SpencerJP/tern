// The one link between the page and a synth, used in the plugin window and in a normal browser.

import { ended, heard } from "./notes";
import type {
  Command,
  LfoInfo,
  ParamInfo,
  PlayheadInfo,
  RouteInfo,
  ServerMessage,
  TableEdit,
} from "./generated/protocol";

export type Param = ParamInfo;
export type Frame = { frame: number; count: number; samples: number[]; harmonics: number[] };
export type Route = RouteInfo;
/** x, y and the curve towards the next point. */
export type Point = [number, number, number];

type PluginInfo = { url: string | null; product: string; branch: string; commit: string };

declare global {
  interface Window {
    __TERN__?: PluginInfo;
    ipc?: { postMessage(message: string): void };
  }
}

// In a browser, pass the address as `#ws=...`. The fragment is never sent to a server.
export const plugin: PluginInfo = window.__TERN__ ?? {
  url: new URLSearchParams(location.hash.slice(1)).get("ws"),
  product: "Tern",
  branch: "",
  commit: "",
};

export type Snapshot = {
  connected: boolean;
  params: ReadonlyMap<string, Param>;
  patch: string;
  error: string;
  routes: readonly Route[];
  sources: readonly string[];
  fxOrder: readonly string[];
  /** Drawn LFO shapes by name, such as "lfo1". */
  lfos: ReadonlyMap<string, Point[]>;
  history: { undo: boolean; redo: boolean };
  presets: readonly string[];
  /** By preset name. */
  tags: Readonly<Record<string, readonly string[] | undefined>>;
  /** Presets that cannot be deleted. */
  builtIn: readonly string[];
  /** Pictures of each oscillator's wavetable. */
  tables: ReadonlyMap<string, number[][]>;
  /** The frame the editor is showing, for each oscillator. */
  frames: ReadonlyMap<string, Frame>;
  /** Goes up whenever something other than a parameter changes. */
  revision: number;
};

let snapshot: Snapshot = {
  connected: false,
  params: new Map(),
  patch: "",
  error: "",
  routes: [],
  sources: [],
  fxOrder: [],
  lfos: new Map(),
  history: { undo: false, redo: false },
  presets: [],
  tags: {},
  builtIn: [],
  tables: new Map(),
  frames: new Map(),
  revision: 0,
};
const listeners = new Set<() => void>();
/** Parameters being dragged here. Their echoes are ignored, or the knob would jump back. */
const dragging = new Set<string>();
/** The LFO being drawn here, for the same reason. */
let drawing = "";
let forgetError: ReturnType<typeof setTimeout> | undefined;

const shapes = (lfos: LfoInfo[]) => new Map(lfos.map((l) => [l.lfo, l.points]));

function complain(error: string) {
  update({ error });
  clearTimeout(forgetError);
  forgetError = setTimeout(() => update({ error: "" }), 6000);
}
export type Socket = Pick<WebSocket, "readyState" | "close"> & {
  send(text: string): void;
  onopen: (() => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onclose: (() => void) | null;
};

/** The web build has its synth inside the page; the others reach one over a WebSocket. */
export const inPage = import.meta.env.MODE === "web";
let socket: Socket | undefined;
/** Set by `start`. */
let open: () => Socket | undefined = () => undefined;

// Kept apart from the rest, because these change many times a second.
function changing<T>(first: T) {
  let value = first;
  const watchers = new Set<() => void>();
  return {
    subscribe(listener: () => void) {
      watchers.add(listener);
      return () => void watchers.delete(listener);
    },
    get: () => value,
    set(next: T) {
      value = next;
      for (const watcher of watchers) watcher();
    },
  };
}
const moving = changing<ReadonlyMap<string, number>>(new Map());
/** Where the envelopes and LFOs have got to, the newest voice's first. */
export const playing = changing<readonly PlayheadInfo[]>([]);
/** Each filter's gain in dB from low to high frequencies. */
export const responses = changing<ReadonlyMap<string, number[]>>(new Map());

/** Where modulation has each parameter it is moving. */
export const live = {
  subscribe: moving.subscribe,
  get: (id: string) => moving.get().get(id),
};
let seq = 0;

function update(change: Partial<Snapshot>) {
  snapshot = { ...snapshot, ...change };
  for (const listener of listeners) listener();
}

function setLocal(id: string, value: number) {
  const param = snapshot.params.get(id);
  if (!param) return;
  update({ params: new Map(snapshot.params).set(id, { ...param, value }) });
}

function send(command: Command) {
  if (socket?.readyState !== WebSocket.OPEN) return;
  seq += 1;
  socket.send(JSON.stringify({ seq, ...command }));
}

function connect() {
  const current = open();
  if (!current) {
    update({ error: "No synth address. Open this page from the plugin." });
    return;
  }
  socket = current;
  current.onopen = () => {
    update({ connected: true, error: "" });
    send({ type: "describe" });
    send({ type: "preset.list" });
  };
  current.onmessage = (event) => {
    const message = JSON.parse(event.data as string) as ServerMessage;
    if (message.type === "described") {
      const params = new Map(message.params.map((p) => [p.id, p]));
      const { patch, routes, sources } = message;
      const lfos = shapes(message.lfos);
      update({ params, patch, routes, sources, lfos, fxOrder: message.fx_order, error: "" });
    } else if (message.type === "modulation") {
      const lfos = shapes(message.lfos);
      const mine = snapshot.lfos.get(drawing);
      if (mine) lfos.set(drawing, mine);
      const revision = snapshot.revision + 1;
      update({ routes: message.routes, fxOrder: message.fx_order, lfos, revision });
    } else if (message.type === "live") {
      moving.set(new Map(message.values.map((v) => [v.id, v.value])));
    } else if (message.type === "playheads") {
      playing.set(message.heads);
    } else if (message.type === "history") {
      update({ history: { undo: message.undo > 0, redo: message.redo > 0 } });
    } else if (message.type === "presets") {
      const { names: presets, tags, built_in: builtIn } = message;
      update({ presets, tags: tags as Snapshot["tags"], builtIn });
    } else if (message.type === "table") {
      update({ tables: new Map(snapshot.tables).set(message.osc, message.frames) });
    } else if (message.type === "frame") {
      update({ frames: new Map(snapshot.frames).set(message.osc, message) });
    } else if (message.type === "response") {
      responses.set(new Map(responses.get()).set(message.filter, message.db));
    } else if (message.type === "patch") {
      update({ patch: message.name });
    } else if (message.type === "changed" && !dragging.has(message.id)) {
      setLocal(message.id, message.value);
    } else if (message.type === "error") {
      complain(message.message);
    } else if (message.type === "ok" && message.note) {
      complain(message.note);
    }
  };
  current.onclose = () => {
    moving.set(new Map());
    playing.set([]);
    if (socket !== current) return;
    update({ connected: false });
    setTimeout(connect, 1000);
  };
}

export const store = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => listeners.delete(listener);
  },
  get: () => snapshot,
};

export function beginEdit(id: string) {
  dragging.add(id);
  send({ type: "gesture.begin", id });
}

export function edit(id: string, value: number) {
  setLocal(id, value);
  send({ type: "set", id, value });
}

export function endEdit(id: string) {
  dragging.delete(id);
  send({ type: "gesture.end", id });
}

export function noteOn(note: number, velocity: number) {
  heard(note, velocity);
  send({ type: "note.on", note, velocity });
}

export function noteOff(note: number) {
  ended(note);
  send({ type: "note.off", note });
}

/** A keyboard's wheels and aftertouch: the bend is -1 to 1, the others 0 to 1. */
export function control(type: "note.bend" | "note.wheel" | "note.pressure", value: number) {
  send({ type, value });
}

export function setRoutes(routes: Route[]) {
  // Shown at once, so a slider does not wait for the round trip.
  update({ routes });
  send({ type: "mod.set", routes });
}

export function setFxOrder(order: string[]) {
  update({ fxOrder: order });
  send({ type: "fx.order", order });
}

export const undo = () => send({ type: "undo" });
export const redo = () => send({ type: "redo" });

export function loadPreset(name: string) {
  send({ type: "preset.load", name });
}

export function savePreset(name: string, tags: string[]) {
  send({ type: "preset.save", name, tags });
  send({ type: "preset.list" });
}

export function deletePreset(name: string) {
  send({ type: "preset.delete", name });
  send({ type: "preset.list" });
}

export const listPresets = () => send({ type: "preset.list" });

export function viewTable(osc: string) {
  send({ type: "wavetable.view", osc });
}

export function viewFrame(osc: string, frame: number) {
  send({ type: "wavetable.frame", osc, frame });
}

export function editTable(osc: string, edit: TableEdit) {
  send({ type: "wavetable.edit", osc, edit });
}

export function viewFilter(filter: string) {
  send({ type: "filter.view", filter });
}

export function setDrawing(lfo: string) {
  drawing = lfo;
}

export function setLfo(lfo: string, points: Point[]) {
  update({ lfos: new Map(snapshot.lfos).set(lfo, points) });
  send({ type: "lfo.set", lfo, points });
}

/** One whole edit of a parameter, as a click makes. */
export function editOnce(id: string, value: number) {
  beginEdit(id);
  edit(id, value);
  endEdit(id);
}

/** Messages about the plugin window itself. Does nothing in a browser. */
export function tellWindow(message: Record<string, unknown>) {
  window.ipc?.postMessage(JSON.stringify(message));
}

/** Connects to a synth, and again whenever the link is lost. `how` opens the link, or gives nothing
 * if there is no synth to reach. */
export function start(how: () => Socket | undefined) {
  open = how;
  connect();
}

// A hot reload of this file does not run `start` again.
if (import.meta.hot?.data.open) start(import.meta.hot.data.open as typeof open);
// Without this, every hot reload of this file would leave another socket open.
import.meta.hot?.dispose((data) => {
  data.open = open;
  const old = socket;
  socket = undefined;
  old?.close();
});
