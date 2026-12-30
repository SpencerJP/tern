// The drum machine on the audio thread: the clock, the sample voices, and one Tern synth (the
// real tern.wasm) for each Tern lane. The page sends the whole beat whenever it changes, so that
// nothing here depends on the page's timers.

const BLOCK = 128;

/** Messages to the synth are JSON, which is ASCII once escaped. This thread has no TextEncoder. */
function ascii(message) {
  const text = JSON.stringify(message).replace(/[\u007f-￿]/g, (c) =>
    "\\u" + c.charCodeAt(0).toString(16).padStart(4, "0"));
  const bytes = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i += 1) bytes[i] = text.charCodeAt(i);
  return bytes;
}

class Synth {
  constructor(module) {
    this.wasm = new WebAssembly.Instance(module, {}).exports;
    this.wasm.app_start(sampleRate);
    this.seq = 0;
    this.preset = null;
    this.sent = {};
    this.held = new Map(); // note -> samples left
    this.left = this.right = new Float32Array(0);
  }
  send(command, now) {
    this.seq += 1;
    const bytes = ascii({ seq: this.seq, ...command });
    const at = this.wasm.app_input(bytes.length);
    new Uint8Array(this.wasm.memory.buffer, at, bytes.length).set(bytes);
    return this.take(this.wasm.app_receive(now));
  }
  take(length) {
    if (!length) return null;
    return new Uint8Array(this.wasm.memory.buffer, this.wasm.app_output(), length).slice();
  }
  render() {
    this.wasm.app_render();
    const { buffer } = this.wasm.memory;
    if (this.left.buffer !== buffer) {
      this.left = new Float32Array(buffer, this.wasm.app_left(), BLOCK);
      this.right = new Float32Array(buffer, this.wasm.app_right(), BLOCK);
    }
  }
}

class Drums extends AudioWorkletProcessor {
  constructor({ processorOptions }) {
    super();
    const { wasm, samples, beat, render } = processorOptions;
    this.module = new WebAssembly.Module(wasm);
    this.samples = new Map(samples);
    this.synths = new Map();
    this.voices = [];
    this.strips = new Map(); // lane id -> smoothed gains and peak
    this.clock = 0; // samples since the start of this processor
    this.playing = false;
    this.step = 0; // the next step to start
    this.until = 0; // samples until it starts
    this.current = -1;
    this.pattern = 0;
    this.queued = null;
    this.countIn = 0;
    this.recording = false;
    this.skip = new Set();
    this.blocks = 0;
    this.master = [0, 0];
    this.seed = 12345;
    this.beat = null;
    this.watch = null;
    this.loopsLeft = render ? render.loops : Infinity;
    this.port.onmessage = ({ data }) => this.receive(data);
    this.scout = new Synth(this.module);
    this.say("presets", this.scout.send({ type: "preset.list" }, 0));
    this.update(beat);
    if (render) {
      this.pattern = render.pattern;
      this.start(0);
    }
  }

  get now() {
    return (this.clock / sampleRate) * 1000;
  }

  say(kind, bytes, lane) {
    if (bytes) this.port.postMessage({ k: kind, bytes, lane }, [bytes.buffer]);
  }

  receive(data) {
    if (data.k === "beat") this.update(data.beat);
    else if (data.k === "sample") this.samples.set(data.name, data.data);
    else if (data.k === "play") this.start(data.countIn ? 4 : 0);
    else if (data.k === "stop") this.stop();
    else if (data.k === "hit") this.hit(data);
    else if (data.k === "record") this.recording = data.on;
    else if (data.k === "pattern") {
      if (this.playing) this.queued = data.index;
      else {
        this.pattern = data.index;
        this.queued = null;
      }
    } else if (data.k === "watch") {
      this.watch = data.lane;
      const synth = this.synths.get(data.lane);
      if (synth) this.describe(data.lane, synth);
    } else if (data.k === "panic") {
      this.voices = [];
      for (const synth of this.synths.values()) this.release(synth);
    }
  }

  update(beat) {
    this.beat = beat;
    const wanted = new Set();
    for (const lane of beat.lanes) {
      if (!this.strips.has(lane.id)) this.strips.set(lane.id, { l: null, r: null, peak: 0 });
      if (lane.type !== "tern") continue;
      wanted.add(lane.id);
      let synth = this.synths.get(lane.id);
      if (!synth) {
        synth = new Synth(this.module);
        this.synths.set(lane.id, synth);
      }
      const gone = Object.keys(synth.sent).some((id) => !(id in lane.params));
      if (synth.preset !== lane.sound || gone) {
        this.release(synth);
        synth.send({ type: "preset.load", name: lane.sound }, this.now);
        synth.preset = lane.sound;
        synth.sent = {};
        // What the preset itself holds, before anything of this lane's is put over it.
        this.describe(lane.id, synth);
      }
      for (const [id, value] of Object.entries(lane.params)) {
        if (synth.sent[id] === value) continue;
        synth.send({ type: "set", id, value }, this.now);
        synth.sent[id] = value;
      }
    }
    for (const id of this.synths.keys()) if (!wanted.has(id)) this.synths.delete(id);
  }

  describe(lane, synth) {
    this.say("described", synth.send({ type: "describe" }, this.now), lane);
  }

  start(countIn) {
    if (this.playing) return;
    this.playing = true;
    this.step = 0;
    this.until = 0;
    this.current = -1;
    this.countIn = countIn;
    this.skip.clear();
  }

  stop() {
    this.playing = false;
    this.recording = false;
    this.countIn = 0;
    this.current = -1;
    if (this.queued !== null) {
      this.pattern = this.queued;
      this.queued = null;
    }
    for (const voice of this.voices) voice.fade = Math.min(voice.fade, 240);
    for (const synth of this.synths.values()) this.release(synth);
    this.port.postMessage({ k: "at", step: -1, pattern: this.pattern, playing: false });
  }

  release(synth) {
    for (const note of synth.held.keys()) synth.send({ type: "note.off", note }, this.now);
    synth.held.clear();
  }

  random() {
    this.seed = (this.seed * 16807) % 2147483647;
    return this.seed / 2147483647;
  }

  /** Samples from one step to the next. Swing holds back every second sixteenth. */
  length(step) {
    const sixteenth = (sampleRate * 60) / this.beat.bpm / 4;
    const late = ((this.beat.swing - 50) / 50) * sixteenth;
    return step % 2 ? sixteenth - late : sixteenth + late;
  }

  /** A pad or a key was struck. */
  hit({ lane: id, velocity }) {
    const lane = this.beat.lanes.find((l) => l.id === id);
    if (!lane) return;
    this.sound(lane, velocity, 0, 0);
    if (!this.recording || !this.playing || this.countIn > 0) return;
    // The nearest step, forward or back, to what has just been heard.
    const steps = this.beat.patterns[this.pattern].length;
    const passed = this.current < 0 ? 0 : 1 - this.until / this.length(this.current);
    const next = passed > 0.5 || this.current < 0;
    const step = next ? this.step % steps : this.current;
    // It has sounded already, so it must not sound again when the clock gets there.
    if (next) this.skip.add(id);
    this.port.postMessage({ k: "recorded", lane: id, step, velocity, pattern: this.pattern });
  }

  sound(lane, velocity, pitch, offset) {
    const strip = this.strips.get(lane.id);
    if (!strip) return;
    this.port.postMessage({ k: "lit", lane: lane.id });
    if (lane.choke) {
      for (const other of this.beat.lanes) {
        if (other.id === lane.id || other.choke !== lane.choke) continue;
        for (const v of this.voices) if (v.lane === other.id) v.fade = Math.min(v.fade, 200);
        const synth = this.synths.get(other.id);
        if (synth) this.release(synth);
      }
    }
    if (lane.type === "tern") {
      const synth = this.synths.get(lane.id);
      if (!synth) return;
      const note = Math.max(0, Math.min(127, Math.round(lane.note + lane.tune + pitch)));
      if (synth.held.has(note)) synth.send({ type: "note.off", note }, this.now);
      synth.send({ type: "note.on", note, velocity }, this.now);
      synth.held.set(note, Math.round(lane.gate * (sampleRate * 60) / this.beat.bpm / 4));
      return;
    }
    const data = this.samples.get(lane.sound);
    if (!data) return;
    // A lane plays one hit at a time, as a drum machine's does.
    for (const v of this.voices) if (v.lane === lane.id) v.fade = Math.min(v.fade, 96);
    const rate = Math.pow(2, (lane.tune + pitch) / 12);
    const start = Math.floor(lane.start * (data.length - 1));
    this.voices.push({
      lane: lane.id,
      data,
      at: lane.reverse ? data.length - 1 - start : start,
      rate: lane.reverse ? -rate : rate,
      // Quieter hits drop away more than in a straight line, as they feel.
      level: velocity * velocity * 0.75 + velocity * 0.25,
      age: 0,
      offset,
      fade: Infinity,
      fading: 0,
      // Seconds to fall by 60 dB. At the top of the knob the sample is left alone.
      fall: lane.decay >= 4 ? 1 : Math.pow(0.001, 1 / (lane.decay * sampleRate)),
      env: 1,
      lp: 0,
      cut: lane.tone >= 19999 ? 1 : 1 - Math.exp((-2 * Math.PI * lane.tone) / sampleRate),
      drive: lane.drive / 100,
    });
  }

  click(offset, high) {
    const data = new Float32Array(Math.round(sampleRate * 0.03));
    const hz = high ? 1760 : 1175;
    for (let i = 0; i < data.length; i += 1) {
      data[i] = Math.sin((2 * Math.PI * hz * i) / sampleRate) * Math.exp(-i / (sampleRate * 0.006));
    }
    this.voices.push({ lane: 0, data, at: 0, rate: 1, level: 0.35, age: 0, offset, fade: Infinity,
      fading: 0, fall: 1, env: 1, lp: 0, cut: 1, drive: 0 });
  }

  /** Starts whatever falls within this block. */
  advance() {
    let at = this.until;
    while (at < BLOCK && this.playing) {
      const offset = Math.max(0, Math.floor(at));
      if (this.countIn > 0) {
        this.click(offset, this.countIn === 4);
        this.countIn -= 1;
        at += (sampleRate * 60) / this.beat.bpm;
        this.port.postMessage({ k: "count", left: this.countIn + 1 });
        continue;
      }
      let pattern = this.beat.patterns[this.pattern];
      if (this.step >= pattern.length) {
        this.step = 0;
        this.loopsLeft -= 1;
        if (this.queued !== null) {
          this.pattern = this.queued;
          this.queued = null;
          pattern = this.beat.patterns[this.pattern];
        }
        if (this.loopsLeft <= 0) {
          this.playing = false;
          return;
        }
      }
      const step = this.step;
      this.current = step;
      if (this.beat.metronome && step % 4 === 0) this.click(offset, step % 16 === 0);
      for (const lane of this.beat.lanes) {
        const cell = pattern.steps[lane.id]?.[step];
        if (this.skip.delete(lane.id)) continue;
        if (cell && (cell.c >= 1 || this.random() < cell.c)) {
          this.sound(lane, cell.v, cell.p, offset);
        }
      }
      this.port.postMessage({ k: "at", step, pattern: this.pattern, playing: true,
        time: currentTime + offset / sampleRate });
      at += this.length(step);
      this.step = step + 1;
    }
    this.until = at - BLOCK;
  }

  process(_, [output]) {
    const [left, right = left] = output;
    if (this.playing) this.advance();
    const lanes = this.beat.lanes;
    const solo = lanes.some((l) => l.solo);
    // Every strip moves in every block, so that a lane that was muted while silent is still muted
    // when its next hit starts. Ramped, so that muting does not click.
    for (const lane of lanes) {
      const strip = this.strips.get(lane.id);
      const on = !lane.mute && (!solo || lane.solo) && lane.gain > -60;
      // Leaves headroom, so that a full kit is not squashed by the limit at the end.
      const gain = on ? 0.6 * Math.pow(10, lane.gain / 20) : 0;
      const wantL = gain * Math.min(1, 1 - lane.pan);
      const wantR = gain * Math.min(1, 1 + lane.pan);
      strip.fromL = strip.l ?? wantL;
      strip.fromR = strip.r ?? wantR;
      strip.l = strip.fromL + (wantL - strip.fromL) * 0.5;
      strip.r = strip.fromR + (wantR - strip.fromR) * 0.5;
    }
    const mix = (id, l, r, from = 0) => {
      // The metronome has no lane.
      const strip = this.strips.get(id) ?? { fromL: 0.6, fromR: 0.6, l: 0.6, r: 0.6, peak: 0 };
      for (let i = from; i < BLOCK; i += 1) {
        const t = i / BLOCK;
        const a = l[i] * (strip.fromL + (strip.l - strip.fromL) * t);
        const b = r[i] * (strip.fromR + (strip.r - strip.fromR) * t);
        left[i] += a;
        right[i] += b;
        strip.peak = Math.max(strip.peak, Math.abs(a), Math.abs(b));
      }
    };

    for (const [id, synth] of this.synths) {
      synth.render();
      mix(id, synth.left, synth.right);
      for (const [note, rest] of synth.held) {
        if (rest > BLOCK) synth.held.set(note, rest - BLOCK);
        else {
          synth.send({ type: "note.off", note }, this.now);
          synth.held.delete(note);
        }
      }
    }

    const buffer = this.buffer ?? (this.buffer = new Float32Array(BLOCK));
    this.voices = this.voices.filter((v) => {
      buffer.fill(0);
      let alive = true;
      for (let i = v.offset; i < BLOCK; i += 1) {
        const at = Math.floor(v.at);
        if (at < 0 || at >= v.data.length || v.env < 0.001 || v.fade <= 0) {
          alive = false;
          break;
        }
        const part = v.at - at;
        let s = v.data[at] * (1 - part) + (v.data[at + 1] ?? 0) * part;
        if (v.drive) s = Math.tanh(s * (1 + v.drive * 8)) / Math.tanh(1 + v.drive * 8 * 0.6);
        v.lp += (s - v.lp) * v.cut;
        if (v.fade !== Infinity) {
          if (!v.fading) v.fading = v.fade;
          v.fade -= 1;
        }
        // A short rise, so that starting in the middle of a sample does not click.
        const rise = Math.min(1, (v.age + 1) / 24);
        buffer[i] = v.lp * v.level * v.env * rise * (v.fading ? v.fade / v.fading : 1);
        v.env *= v.fall;
        v.at += v.rate;
        v.age += 1;
      }
      mix(v.lane, buffer, buffer, v.offset);
      v.offset = 0;
      return alive;
    });

    // Bends the peaks over rather than cutting them off.
    for (const [channel, data] of [left, right].entries()) {
      for (let i = 0; i < BLOCK; i += 1) {
        const s = data[i];
        this.master[channel] = Math.max(this.master[channel], Math.abs(s));
        if (Math.abs(s) > 0.8) data[i] = Math.sign(s) * (0.8 + 0.2 * Math.tanh((Math.abs(s) - 0.8) / 0.2));
      }
      if (left === right) break;
    }

    this.clock += BLOCK;
    this.blocks += 1;
    if (this.blocks % 6 === 0) {
      const peaks = [[0, Math.max(...this.master)]];
      this.master = [0, 0];
      for (const [id, strip] of this.strips) {
        peaks.push([id, strip.peak]);
        strip.peak = 0;
      }
      this.port.postMessage({ k: "peaks", peaks });
      for (const [id, synth] of this.synths) {
        const news = synth.take(synth.wasm.app_changes());
        if (id === this.watch) this.say("changes", news, id);
      }
    }
    return true;
  }
}

registerProcessor("tern-drums", Drums);
