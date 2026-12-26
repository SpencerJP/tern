// Plays a song into a WAV file (crates/studio/src/bounce.rs), on a thread of its own and as fast as
// it can. It uses the player that the page plays with.

onmessage = async ({ data: { song, rate } }) => {
  const response = await fetch("./studio.wasm");
  if (!response.ok) throw new Error(`part of the page is missing (${response.status})`);
  const { instance } = await WebAssembly.instantiate(await response.arrayBuffer());
  const wasm = instance.exports;
  // Copies: the memory is written again, and can move.
  const said = () =>
    new Uint8Array(wasm.memory.buffer, wasm.bounce_text(), wasm.bounce_text_length()).slice();
  const at = wasm.bounce_input(song.length);
  new Uint8Array(wasm.memory.buffer, at, song.length).set(song);
  const opened = wasm.bounce_start(rate);
  const text = new TextDecoder().decode(said());
  if (!opened) return postMessage({ error: text });

  // The browser can put these on disk: ten minutes take 230 MB.
  const parts = [];
  let [floats, peak, progress] = [0, 0, 0];
  while (progress >= 0) {
    postMessage({ progress });
    const length = wasm.bounce_step();
    const samples = new Float32Array(wasm.memory.buffer, wasm.bounce_samples(), length);
    for (const sample of samples) peak = Math.max(peak, Math.abs(sample));
    parts.push(new Blob([samples]));
    floats += length;
    progress = wasm.bounce_progress();
  }
  if (!wasm.bounce_header(floats / 2)) {
    return postMessage({ error: "the song is too long for a WAV file" });
  }
  const wav = new Blob([said(), ...parts], { type: "audio/wav" });
  postMessage({ wav, warnings: text, peak });
};
// A promise that fails is not an error to the page unless thrown again.
onunhandledrejection = ({ reason }) => setTimeout(() => { throw reason; });
