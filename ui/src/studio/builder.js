// Unpacks wavetables and recordings for the audio thread (crates/studio/src/builder.rs), which has
// no time to. The two talk directly, so a busy page delays nothing.

onmessage = async ({ data: { bytes, port } }) => {
  // Compiled once, and a new instance for each job: a large table takes over 100 MB to build, and an
  // instance never gives memory back.
  const module = await WebAssembly.compile(bytes);
  port.onmessage = ({ data: { job, data } }) => {
    // Out of memory, say, throws here. The page hears of it and has the audio thread do the work.
    const wasm = new WebAssembly.Instance(module, {}).exports;
    const at = wasm.builder_input(data.length);
    new Uint8Array(wasm.memory.buffer, at, data.length).set(data);
    const length = wasm.builder_run();
    const result = new Uint8Array(wasm.memory.buffer, wasm.builder_output(), length).slice();
    port.postMessage({ job, result, scale: wasm.builder_scale() }, [result.buffer]);
  };
};
// A promise that fails is not an error to the page unless thrown again.
onunhandledrejection = ({ reason }) => setTimeout(() => { throw reason; });
