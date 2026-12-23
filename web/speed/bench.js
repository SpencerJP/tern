// Renders as fast as it can, off the page's thread, and reports render time over audio time.
import { BLOCK, makeSynth } from "./synth.js";

const RATE = 48000;

// Spread over five octaves, without repeats up to 32.
export const chord = (count) => Array.from({ length: count }, (_, i) => 36 + ((i * 7) % 60));

function load(synth, patch, voices) {
  synth.load(patch, RATE);
  for (const note of chord(voices)) synth.on(note);
  const blocks = (seconds) => Math.round((seconds * RATE) / BLOCK);
  // The first blocks settle the smoothing and let the browser optimise the code.
  for (let i = 0; i < blocks(0.1); i++) synth.render();
  const count = blocks(1);
  const start = performance.now();
  for (let i = 0; i < count; i++) synth.render();
  return (performance.now() - start) / ((count * BLOCK * 1000) / RATE);
}

onmessage = ({ data: { module, patches } }) => {
  const synth = makeSynth(module);
  // Once through unmeasured, so the first result is not the compiler warming up.
  load(synth, patches[0].bytes, 8);
  const all = patches.map((p) => {
    postMessage({ status: `Trying ${p.name}…` });
    return { name: p.name, load: load(synth, p.bytes, 8) };
  });
  all.sort((a, b) => b.load - a.load);
  const sweep = [all[0], all[Math.floor(all.length / 2)]].map(({ name }) => {
    const patch = patches.find((p) => p.name === name);
    const loads = [1, 4, 8, 16, 32].map((voices) => {
      postMessage({ status: `${name} with ${voices} notes…` });
      return { voices, load: load(synth, patch.bytes, voices) };
    });
    return { name, loads };
  });
  postMessage({ done: { all, sweep } });
};
