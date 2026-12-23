// The engine compiled to WebAssembly (crates/web), wrapped for a worker or an audio worklet.
export const BLOCK = 128;

export function makeSynth(module) {
  const wasm = new WebAssembly.Instance(module, {}).exports;
  return {
    // `patch` is the bytes of a patch file.
    load(patch, sampleRate) {
      const at = wasm.input(patch.length);
      new Uint8Array(wasm.memory.buffer, at, patch.length).set(patch);
      if (!wasm.load(sampleRate)) throw new Error("the patch could not be read");
    },
    on: (note) => wasm.note_on(note, 0.8),
    off: (note) => wasm.note_off(note),
    render: () => wasm.render(),
    // Views are made afresh: loading a patch can move the memory.
    left: () => new Float32Array(wasm.memory.buffer, wasm.left(), BLOCK),
    right: () => new Float32Array(wasm.memory.buffer, wasm.right(), BLOCK),
  };
}
