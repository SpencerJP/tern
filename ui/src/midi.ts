// A MIDI keyboard plugged into the computer, for the web build. The plugin gets its notes from
// the host, and `tern serve` reads keyboards itself.

import { control, inPage, noteOff, noteOn } from "./connection";

export const midiSupported = inPage && "requestMIDIAccess" in navigator;

/** `inputs` is how many keyboards are plugged in, once access is given. */
export type MidiState = { status: "off" | "asking" | "on" | "refused"; inputs: number };

let state: MidiState = { status: "off", inputs: 0 };
const listeners = new Set<() => void>();

function update(next: MidiState) {
  state = next;
  for (const listener of listeners) listener();
}

export const midi = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => state,
};

/** Keys that are down, and notes let go of that the pedal still holds. */
const down = new Set<number>();
const sustained = new Set<number>();
let pedal = false;

function receive({ data }: MIDIMessageEvent) {
  if (!data) return;
  const [status = 0, first = 0, second = 0] = data;
  const kind = status & 0xf0;
  if (kind === 0x90 && second > 0) {
    down.add(first);
    sustained.delete(first);
    noteOn(first, second / 127);
  } else if (kind === 0x80 || kind === 0x90) {
    if (!down.delete(first)) return;
    if (pedal) sustained.add(first);
    else noteOff(first);
  } else if (kind === 0xe0) {
    const value = ((second << 7) | first) - 8192;
    control("note.bend", value / (value < 0 ? 8192 : 8191));
  } else if (kind === 0xd0) {
    control("note.pressure", first / 127);
  } else if (kind === 0xb0 && first === 1) {
    control("note.wheel", second / 127);
  } else if (kind === 0xb0 && first === 64) {
    pedal = second >= 64;
    if (pedal) return;
    sustained.forEach(noteOff);
    sustained.clear();
  } else if (kind === 0xb0 && (first === 120 || first === 123)) {
    release();
  }
}

/** Ends every note this keyboard started. */
function release() {
  [...down, ...sustained].forEach(noteOff);
  down.clear();
  sustained.clear();
  pedal = false;
}

function listen(access: MIDIAccess) {
  const inputs = [...access.inputs.values()].filter((input) => input.state === "connected");
  // A keyboard pulled out never says its keys came up.
  if (inputs.length < state.inputs) {
    release();
    control("note.bend", 0);
    control("note.wheel", 0);
    control("note.pressure", 0);
  }
  for (const input of inputs) input.onmidimessage = receive;
  update({ status: "on", inputs: inputs.length });
}

/** Asks the browser for MIDI, which it may put to the person first. */
export async function connectMidi() {
  if (!midiSupported || state.status === "asking" || state.status === "on") return;
  update({ status: "asking", inputs: 0 });
  try {
    const access = await navigator.requestMIDIAccess();
    // Keyboards plugged in or pulled out from now on.
    access.onstatechange = () => listen(access);
    listen(access);
  } catch {
    update({ status: "refused", inputs: 0 });
  }
}

// Allowed on an earlier visit, so there is nothing to ask.
if (midiSupported) {
  navigator.permissions
    ?.query({ name: "midi" as PermissionName })
    .then((permission) => (permission.state === "granted" ? connectMidi() : undefined))
    .catch(() => {});
}
