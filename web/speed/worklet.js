// The engine on the audio thread.
import { makeSynth } from "./synth.js";

class Tern extends AudioWorkletProcessor {
  constructor({ processorOptions }) {
    super();
    this.synth = null;
    this.module = processorOptions.module;
    this.port.onmessage = ({ data }) => {
      // Loading here can click. The real thing would build the sound before it reaches this thread.
      if (data.patch) {
        this.synth ??= makeSynth(this.module);
        this.synth.load(data.patch, sampleRate);
      }
      for (const note of data.on ?? []) this.synth?.on(note);
      for (const note of data.off ?? []) this.synth?.off(note);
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
