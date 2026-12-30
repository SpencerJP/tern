// The studio on the audio thread (crates/studio/src/page.rs). This thread has no TextDecoder, so
// text travels as bytes, and the page turns it into messages.

/** Blocks between looks for news: about 16 ms. */
const LOOK_EVERY = 6;
/** Bytes of a result to take in each block. All of a large wavetable would take several blocks. */
const PART = 1 << 19;
/** How often to say how busy this thread is, in seconds. */
const LOAD_EVERY = 1;
/** How far the sound may fall behind the time of day in that, in ms, before it counts as broken. */
const LATE_MS = 30;

class Studio extends AudioWorkletProcessor {
  constructor({ processorOptions }) {
    super();
    const { bytes, presets, first, elsewhere } = processorOptions;
    // The bytes, not a compiled module: not every browser can send one to this thread.
    const module = new WebAssembly.Module(bytes);
    this.wasm = new WebAssembly.Instance(module, {}).exports;
    this.wasm.studio_start(sampleRate);
    this.blocks = 0;
    // Views of the two output buffers, made again only when the memory has moved.
    this.left = this.right = new Float32Array(0);
    this.moved = true;
    /** Whether anything was heard at the last look. */
    this.loud = false;
    /** Where imported things are unpacked (builder.js), and the results that have come. */
    this.builder = undefined;
    this.built = [];
    this.taken = 0;
    /** Recordings of tracks that are on their way in: `{ track, version, parts, next }`. */
    this.recordings = [];
    /** How long the blocks took to make since `loadFrom`, in ms. */
    this.busy = 0;
    this.loadFrom = undefined;
    this.wasm.studio_elsewhere(elsewhere);
    for (const [name, text] of presets) {
      const both = new Uint8Array(name.length + text.length);
      both.set(name);
      both.set(text, name.length);
      this.give(both);
      this.wasm.studio_keep(name.length);
    }
    /** By track, the key that the song knows its patch by. */
    this.keys = new Map();
    this.open(first);
    this.port.onmessage = ({ data }) => this.act(data);
  }

  /** Plays another song from now on, and shows the editor of one of its tracks. */
  open({ bytes, tracks, keys, track }) {
    this.tracks = tracks;
    this.keys = new Map(tracks.map((id, i) => [id, keys[i]]));
    this.chosen = track;
    this.give(bytes);
    this.tell(this.wasm.studio_open(), "warnings");
  }

  act(message) {
    const { to, track, tracks, key, bytes, start, end, tick, bars, on, gain, pan, mute, solo } = message;
    const { wasm } = this;
    if (to === "builder") {
      this.builder = message.port;
      this.builder.onmessage = ({ data }) => this.built.push(data);
    } else if (to === "alone") {
      // The builder is lost.
      this.builder = undefined;
      this.built = [];
      this.taken = 0;
      this.tell(wasm.studio_elsewhere(false), "warnings");
    } else if (to === "synth") {
      this.give(bytes);
      this.tell(wasm.studio_receive(track, currentTime * 1000), "messages", track);
      this.tell(wasm.studio_changes(this.chosen), "messages", this.chosen);
      // One that is not on show is not looked at again and again.
      if (track !== this.chosen) this.tell(wasm.studio_changes(track), "messages", track);
      this.tell(wasm.studio_saves(), "presets");
    } else if (to === "open") {
      // Whatever it says after this is of the new one.
      this.port.postMessage({ kind: "opened" });
      this.recordings = [];
      this.open({ bytes, tracks, keys: message.keys, track });
    } else if (to === "change") {
      // `what` names the part of the studio that reads the bytes: its notes, say. This passes them on.
      this.give(bytes);
      this.tell(wasm[`studio_${message.what}`](track), "warnings");
    } else if (to === "give back") wasm.studio_give_back();
    else if (to === "strip") wasm.studio_strip(track, gain, pan, mute, solo);
    else if (to === "choose") {
      this.chosen = track;
      wasm.studio_choose(track);
    } else if (to === "add") {
      this.give(bytes);
      this.tell(wasm.studio_add(), "warnings");
      this.tracks.push(track);
      this.keys.set(track, key);
    } else if (to === "key") this.keys.set(track, key);
    else if (to === "turn") {
      // What was last done to the sound that it had.
      this.keep(wasm.studio_flush(track), track);
      this.keys.set(track, key);
      if (bytes) {
        this.give(bytes);
        this.forgetRecording(track);
        this.tell(wasm.studio_turn(track), "warnings");
      }
      wasm.studio_trim(track, message.trim);
    } else if (to === "trim") wasm.studio_trim(track, message.trim);
    else if (to === "touch") {
      wasm.studio_touch(track);
    } else if (to === "remove") {
      // What was last done to its sound, in case it is brought back.
      this.keep(wasm.studio_flush(track), track);
      wasm.studio_remove(track);
      this.tracks = this.tracks.filter((t) => t !== track);
      this.forgetRecording(track);
    } else if (to === "record") {
      this.forgetRecording(track);
      this.recordings.push({ track, version: message.version, parts: message.parts, next: 0 });
    } else if (to === "thaw") {
      this.forgetRecording(track);
      wasm.studio_thaw(track);
    } else if (to === "lean") wasm.studio_lean(on);
    else if (to === "loop") wasm.studio_loop(start, end);
    else if (to === "metronome") wasm.studio_metronome(on);
    else if (to === "play" && bars) wasm.studio_count_in(bars);
    else if (to === "play") wasm.studio_play();
    else if (to === "stop") wasm.studio_stop();
    else if (to === "seek") wasm.studio_seek(tick);
    // The page or the song is being left.
    else if (to === "flush") {
      this.save((track) => wasm.studio_flush(track));
      this.port.postMessage({ kind: "flushed" });
    }
    this.moved = true;
    this.order();
  }

  /** Hands out the work there is. */
  order() {
    if (!this.builder) return;
    for (let length = this.wasm.studio_job(); length; length = this.wasm.studio_job()) {
      const from = this.wasm.studio_output();
      const out = new Uint8Array(this.wasm.memory.buffer, from, length).slice();
      const job = new DataView(out.buffer).getUint32(0, true);
      this.builder.postMessage({ job, data: out.subarray(4) }, [out.buffer]);
    }
  }

  /** Takes in some more of a result. */
  receive() {
    const [{ job, result, scale }] = this.built;
    this.give(result.subarray(this.taken, this.taken + PART));
    this.taken += PART;
    this.tell(this.wasm.studio_result(job, result.length, scale), "warnings");
    if (this.taken < result.length) return;
    this.built.shift();
    this.taken = 0;
  }

  forgetRecording(track) {
    this.recordings = this.recordings.filter((r) => r.track !== track);
  }

  /** Takes in some more of a recording. */
  record() {
    const [recording] = this.recordings;
    const { track, version, parts, next } = recording;
    const last = next === parts.length - 1;
    this.give(parts[next]);
    const said = this.wasm.studio_record(track, next, last);
    recording.next += 1;
    if (!last) return;
    this.recordings.shift();
    this.port.postMessage({ kind: "frozen", track, version, plays: said === 1 });
  }

  /** Says how much of the time there is goes into making the sound, and whether that was too much.
   * The clock here only counts whole milliseconds, which evens out over hundreds of blocks. */
  load(before, after) {
    this.busy += after - before;
    this.loadFrom ??= { wall: before, sound: currentTime };
    const { wall, sound } = this.loadFrom;
    const made = (currentTime - sound) * 1000;
    if (made < LOAD_EVERY * 1000) return;
    // Without the sound of far longer, the browser had paused it.
    const behind = after - wall - made;
    const late = behind > LATE_MS && behind < 2 * made;
    this.port.postMessage({ kind: "load", share: this.busy / made, late });
    this.busy = 0;
    this.loadFrom = undefined;
  }

  save(sound) {
    for (const track of this.tracks) this.keep(sound(track), track);
  }

  keep(length, track) {
    this.tell(length, "sound", track, this.keys.get(track));
  }

  /** Says how loud things are, until all is quiet. */
  meter() {
    const length = this.wasm.studio_levels();
    const from = this.wasm.studio_output();
    // The last is the whole mix, on the left and on the right.
    const [left, right] = new Float32Array(this.wasm.memory.buffer, from + length - 8, 2);
    const loud = left > 0 || right > 0;
    if (loud || this.loud) this.tell(length, "levels");
    this.loud = loud;
  }

  /** Writes into the studio's input. */
  give(bytes) {
    const at = this.wasm.studio_input(bytes.length);
    new Uint8Array(this.wasm.memory.buffer, at, bytes.length).set(bytes);
  }

  /** Passes on what a call left to be read, if it says that there is any. */
  tell(length, kind, track, key) {
    if (!length) return;
    // A copy, made afresh each time: the memory can move.
    const from = this.wasm.studio_output();
    const out = new Uint8Array(this.wasm.memory.buffer, from, length).slice();
    this.port.postMessage({ kind, track, key, bytes: out }, [out.buffer]);
  }

  process(_, [output]) {
    const { wasm } = this;
    const before = Date.now();
    const look = this.blocks % LOOK_EVERY === 0;
    this.blocks += 1;
    const playing = wasm.studio_playing() !== 0;
    if (this.built.length) this.receive();
    else if (this.recordings.length) this.record();
    // Where the song is as this block starts, so the page can tell when it will be heard.
    if (this.moved || (look && playing)) {
      this.moved = false;
      const beat = wasm.studio_beat();
      const wait = wasm.studio_waiting();
      this.port.postMessage({ kind: "place", beat, wait, playing, time: currentTime });
    }
    wasm.studio_render();
    // New objects in every block would be garbage to collect on this thread, and a collection can
    // take longer than the block.
    const { buffer } = wasm.memory;
    if (this.left.buffer !== buffer || this.left.length !== output[0].length) {
      this.left = new Float32Array(buffer, wasm.studio_left(), output[0].length);
      this.right = new Float32Array(buffer, wasm.studio_right(), output[0].length);
    }
    output[0].set(this.left);
    output[1]?.set(this.right);
    if (look) {
      // A piece of an instrument that is still to be made, one at a look so that none is heard as a gap.
      this.tell(wasm.studio_build(), "warnings");
      this.tell(wasm.studio_changes(this.chosen), "messages", this.chosen);
      this.tell(wasm.studio_taken(), "taken");
      this.meter();
      this.save((track) => wasm.studio_autosave(track, currentTime * 1000));
    }
    this.load(before, Date.now());
    return true;
  }
}

registerProcessor("tern-studio", Studio);
