// Tries settings of a track's sound against a recording (crates/studio/src/trial.rs), one after another,
// for a search that says which. Each of these has a synth and its own copy of the code.

let wasm;
const encoder = new TextEncoder();
const give = (bytes) => {
  const at = wasm.bounce_input(bytes.length);
  new Uint8Array(wasm.memory.buffer, at, bytes.length).set(bytes);
};

onmessage = async ({ data: { module, song, reference, values } }) => {
  if (module) {
    wasm = (await WebAssembly.instantiate(module, {})).exports;
    const at = wasm.bounce_reference(reference.length / 2);
    new Float32Array(wasm.memory.buffer, at, reference.length).set(reference);
    give(song);
    const length = wasm.trial_open();
    const said = new Uint8Array(wasm.memory.buffer, wasm.trial_text(), length).slice();
    return postMessage({ error: new TextDecoder().decode(said) });
  }
  give(encoder.encode(JSON.stringify(values)));
  postMessage({ score: wasm.trial_score() });
};
// A promise that fails is not an error to the page unless thrown again.
onunhandledrejection = ({ reason }) => setTimeout(() => { throw reason; });
