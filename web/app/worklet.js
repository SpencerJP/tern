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
    // Views of the synth's two output buffers, made again only when its memory has moved.
    this.left = this.right = new Float32Array(0);
    const { presets, sound } = processorOptions;
    for (const [name, text] of presets) {
      const both = new Uint8Array(name.length + text.length);
      both.set(name);
      both.set(text, name.length);
      this.give(both);
      this.wasm.app_keep(name.length);
    }
    if (sound) {
      this.give(sound);
      this.wasm.app_restore();
    }
    this.port.onmessage = ({ data }) => {
      // The page is being left.
      if (data === "flush") return this.tell(this.wasm.app_flush(), "sound");
      this.give(data);
      this.tell(this.wasm.app_receive(currentTime * 1000), "messages");
      this.tell(this.wasm.app_changes(), "messages");
      this.tell(this.wasm.app_saves(), "presets");
    };
  }

  /** Writes into the synth's input. */
  give(bytes) {
    const at = this.wasm.app_input(bytes.length);
    new Uint8Array(this.wasm.memory.buffer, at, bytes.length).set(bytes);
  }

  tell(length, kind) {
    if (!length) return;
    // A copy, made afresh each time: the memory can move.
    const out = new Uint8Array(this.wasm.memory.buffer, this.wasm.app_output(), length).slice();
    this.port.postMessage({ kind, bytes: out }, [out.buffer]);
  }

  process(_, [output]) {
    this.wasm.app_render();
    // New objects in every block would be garbage to collect on this thread, and a collection can
    // take longer than the block.
    const { buffer } = this.wasm.memory;
    if (this.left.buffer !== buffer || this.left.length !== output[0].length) {
      this.left = new Float32Array(buffer, this.wasm.app_left(), output[0].length);
      this.right = new Float32Array(buffer, this.wasm.app_right(), output[0].length);
    }
    output[0].set(this.left);
    output[1]?.set(this.right);
    this.blocks += 1;
    if (this.blocks % LOOK_EVERY === 0) {
      this.tell(this.wasm.app_changes(), "messages");
      this.tell(this.wasm.app_autosave(currentTime * 1000), "sound");
    }
    return true;
  }
}

registerProcessor("tern", Tern);
