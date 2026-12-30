// The synths without sound. A browser gives a page no audio thread until someone taps, but a synth
// can be asked and changed without one: this is the code that worklet.js runs, on this thread, with
// one track in it at a time.

import type { Command, ServerMessage } from "../generated/protocol";

type Wasm = {
  memory: WebAssembly.Memory;
  studio_start(rate: number): void;
  studio_input(length: number): number;
  studio_output(): number;
  studio_keep(name: number): void;
  studio_open(): number;
  studio_receive(track: number, now: number): number;
  studio_touch(track: number): void;
  studio_flush(track: number): number;
  studio_saves(): number;
};

/** Of no consequence, as nothing is played. */
const RATE = 48_000;

export type Answer = {
  reply: ServerMessage;
  /** The track's patch, if it was changed. */
  sound: string | undefined;
  /** Presets to save, or with null to delete. */
  presets: [string, string | null][];
};

export type Silent = {
  /** `sound` is the track's patch, or the key of one that comes with Tern. `file` gives the track as
   * a song of its own, and is only called if it is not the one that was asked last. With `touch`, the
   * answer has its patch in any case. */
  ask(track: number, sound: string, file: () => Uint8Array, command: Command, touch?: boolean): Answer;
};

export async function openSilent(presets: readonly [string, string][]): Promise<Silent> {
  const response = await fetch("./studio.wasm");
  if (!response.ok) throw new Error(`part of the page is missing (${response.status})`);
  const { instance } = await WebAssembly.instantiate(await response.arrayBuffer());
  const wasm = instance.exports as Wasm;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  const give = (text: Uint8Array) => {
    const at = wasm.studio_input(text.length);
    new Uint8Array(wasm.memory.buffer, at, text.length).set(text);
  };
  const said = (length: number) =>
    decoder.decode(new Uint8Array(wasm.memory.buffer, wasm.studio_output(), length));

  wasm.studio_start(RATE);
  for (const [name, text] of presets) {
    give(encoder.encode(name + text));
    wasm.studio_keep(encoder.encode(name).length);
  }
  let open: { track: number; sound: string } | undefined;
  return {
    ask(track, sound, file, command, touch = false) {
      if (open?.track !== track || open.sound !== sound) {
        give(file());
        wasm.studio_open();
        open = { track, sound };
      }
      give(encoder.encode(JSON.stringify({ seq: 0, ...command })));
      const reply = JSON.parse(said(wasm.studio_receive(track, 0))) as ServerMessage;
      if (touch) wasm.studio_touch(track);
      const saves = said(wasm.studio_saves());
      const changed = said(wasm.studio_flush(track)) || undefined;
      if (changed) open.sound = changed;
      return { reply, sound: changed, presets: saves ? JSON.parse(saves) : [] };
    },
  };
}
