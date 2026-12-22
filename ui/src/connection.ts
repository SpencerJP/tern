// The one link between the page and a synth, used in the plugin window and in a normal browser.

export type Param = {
  id: string;
  name: string;
  min: number;
  max: number;
  default: number;
  unit: string;
  value: number;
  choices: string[];
  skew: number;
  step: number;
};

type ServerMessage =
  | { type: "described"; seq: number; params: Param[]; patch: string }
  | { type: "patch"; name: string }
  | { type: "changed"; id: string; value: number }
  | { type: "value"; seq: number; id: string; value: number }
  | { type: "ok"; seq: number; note: string | null }
  | { type: "error"; seq: number; message: string };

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
  product: "Tern (browser)",
  branch: "",
  commit: "",
};

export type Snapshot = {
  connected: boolean;
  params: ReadonlyMap<string, Param>;
  patch: string;
  error: string;
};

let snapshot: Snapshot = { connected: false, params: new Map(), patch: "", error: "" };
const listeners = new Set<() => void>();
/** Parameters being dragged here. Their echoes are ignored, or the knob would jump back. */
const dragging = new Set<string>();
/** True while the name is being typed here, for the same reason. */
let naming = false;
let socket: WebSocket | undefined;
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

function send(command: Record<string, unknown>) {
  if (socket?.readyState !== WebSocket.OPEN) return;
  seq += 1;
  socket.send(JSON.stringify({ seq, ...command }));
}

function connect() {
  if (!plugin.url) {
    update({ error: "No synth address. Open this page from the plugin." });
    return;
  }
  const current = new WebSocket(plugin.url);
  socket = current;
  current.onopen = () => {
    update({ connected: true, error: "" });
    send({ type: "describe" });
  };
  current.onmessage = (event) => {
    const message = JSON.parse(event.data as string) as ServerMessage;
    if (message.type === "described") {
      const params = new Map(message.params.map((p) => [p.id, p]));
      update({ params, patch: message.patch });
    } else if (message.type === "patch" && !naming) {
      update({ patch: message.name });
    } else if (message.type === "changed" && !dragging.has(message.id)) {
      setLocal(message.id, message.value);
    } else if (message.type === "error") {
      update({ error: message.message });
    }
  };
  current.onclose = () => {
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

export function setNaming(active: boolean) {
  naming = active;
}

export function rename(name: string) {
  update({ patch: name });
  send({ type: "patch.rename", name });
}

/** Messages about the plugin window itself. Does nothing in a browser. */
export function tellWindow(message: Record<string, unknown>) {
  window.ipc?.postMessage(JSON.stringify(message));
}

connect();
// Without this, every hot reload of this file would leave another socket open.
import.meta.hot?.dispose(() => {
  const old = socket;
  socket = undefined;
  old?.close();
});
