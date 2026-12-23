// The engine on the audio thread.
import { makeSynth } from "./synth.js";

class Tern extends AudioWorkletProcessor {
  constructor({ processorOptions }) {
    super();
    this.synth = null;
    // The bytes, not a compiled module: not every browser can send one to this thread.
    this.bytes = processorOptions.bytes;
    this.port.onmessage = ({ data }) => {
      // Loading here can click. The real thing would build the sound before it reaches this thread.
      try {
        if (data.patch) {
          this.synth ??= makeSynth(new WebAssembly.Module(this.bytes));
          this.synth.load(data.patch, sampleRate);
          this.port.postMessage({ ready: true });
        }
        for (const note of data.on ?? []) this.synth?.on(note);
        for (const note of data.off ?? []) this.synth?.off(note);
      } catch (e) {
        this.port.postMessage({ error: String(e) });
      }
    };
  }

  process(_, [output]) {
    if (this.synth) {
      this.synth.render();
      output[0].set(this.synth.left());
      output[1]?.set(this.synth.right());
    }
    return true;
  }
}

registerProcessor("tern", Tern);
