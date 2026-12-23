// The synth on the audio thread (crates/web/src/app.rs). This thread has no TextDecoder, so
// messages travel as bytes and the page turns them into text.

/** Blocks between looks for changes: about 16 ms, as the PC's server waits. */
const LOOK_EVERY = 6;

class Tern extends AudioWorkletProcessor {
  constructor({ processorOptions }) {
    super();
    // The bytes, not a compiled module: not every browser can send one to this thread.
    const module = new WebAssembly.Module(processorOptions.bytes);
    this.wasm = new WebAssembly.Instance(module, {}).exports;
    this.wasm.app_start(sampleRate);
    this.blocks = 0;
    this.port.onmessage = ({ data }) => {
      const at = this.wasm.app_input(data.length);
      new Uint8Array(this.wasm.memory.buffer, at, data.length).set(data);
      this.tell(this.wasm.app_receive(currentTime * 1000));
      this.tell(this.wasm.app_changes());
    };
  }

  tell(length) {
    if (!length) return;
    // A copy, made afresh each time: the memory can move.
    const out = new Uint8Array(this.wasm.memory.buffer, this.wasm.app_output(), length).slice();
    this.port.postMessage(out, [out.buffer]);
  }

  process(_, [output]) {
    this.wasm.app_render();
    const block = (at) => new Float32Array(this.wasm.memory.buffer, at, output[0].length);
    output[0].set(block(this.wasm.app_left()));
    output[1]?.set(block(this.wasm.app_right()));
    this.blocks += 1;
    if (this.blocks % LOOK_EVERY === 0) this.tell(this.wasm.app_changes());
    return true;
  }
}

registerProcessor("tern", Tern);
