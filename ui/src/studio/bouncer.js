// Plays a song into a WAV file (crates/studio/src/bounce.rs), on a thread of its own and as fast as
// it can. It uses the player that the page plays with. Or it measures the song, or, with `reference`, says
// how like that recording it is, or measures the recording if there is no song. Or, with `freeze`, makes a
// recording of a song of one track, for the player to play in place of its notes.

onmessage = async ({ data: { song, rate, freeze, into, alone, reference } }) => {
  const response = await fetch("./studio.wasm");
  if (!response.ok) throw new Error(`part of the page is missing (${response.status})`);
  const { instance } = await WebAssembly.instantiate(await response.arrayBuffer());
  const wasm = instance.exports;
  // Copies: the memory is written again, and can move.
  const said = () =>
    new Uint8Array(wasm.memory.buffer, wasm.bounce_text(), wasm.bounce_text_length()).slice();
  if (reference) {
    const at = wasm.bounce_reference(reference.length / 2);
    new Float32Array(wasm.memory.buffer, at, reference.length).set(reference);
  }
  if (into === "hear") {
    wasm.bounce_hear();
    return postMessage({ done: JSON.parse(new TextDecoder().decode(said())) });
  }

  const at = wasm.bounce_input(song.length);
  new Uint8Array(wasm.memory.buffer, at, song.length).set(song);
  const open = freeze ? wasm.bounce_stem : alone ? wasm.bounce_alone : wasm.bounce_start;
  const opened = open(rate);
  const text = new TextDecoder().decode(said());
  if (!opened) return postMessage({ error: text });

  if (freeze) {
    const parts = [];
    while (wasm.bounce_progress() >= 0) {
      const length = wasm.bounce_pack();
      parts.push(new Uint8Array(wasm.memory.buffer, wasm.bounce_packed(), length).slice());
    }
    return postMessage({ parts }, parts.map((part) => part.buffer));
  }

  if (into === "compare") {
    while (!wasm.bounce_compare());
    const report = JSON.parse(new TextDecoder().decode(said()));
    return postMessage({ done: { ...report, warnings: text } });
  }

  if (into === "measure") {
    while (!wasm.bounce_measure());
    const report = JSON.parse(new TextDecoder().decode(said()));
    return postMessage({ done: { report, warnings: text } });
  }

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
  postMessage({ done: { wav, warnings: text, peak } });
};
// A promise that fails is not an error to the page unless thrown again.
onunhandledrejection = ({ reason }) => setTimeout(() => { throw reason; });
