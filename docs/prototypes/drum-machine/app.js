// The page of the drum machine prototype. Plain DOM, so that it is one file with nothing to install.
"use strict";

const $ = (id) => document.getElementById(id);
const el = (tag, props = {}, ...children) => {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    // ARIA states are words: "false" says something, and "" is not "true".
    if (value === undefined || (value === false && !key.startsWith("aria-"))) continue;
    if (key === "class") node.className = value;
    else if (key.startsWith("on")) node[key] = value;
    else if (key === "style") node.style.cssText = value;
    else node.setAttribute(key, value === true && !key.startsWith("aria-") ? "" : value);
  }
  node.append(...children.filter((c) => c !== undefined && c !== false && c !== null));
  return node;
};
const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));

/* ---- Icons, from ui/src/Icon.tsx and Studio.tsx */

const PATHS = {
  back: "m15 5-7 7 7 7", next: "m9 5 7 7-7 7", down: "m5 9 7 7 7-7", close: "M6 6l12 12M18 6 6 18",
  save: "M5 4h11l4 4v12H4V4ZM8 4v5h7V4M8 20v-6h8v6", remove: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13",
  undo: "M9 14 4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3", redo: "m15 14 5-5-5-5M20 9H10a6 6 0 0 0 0 12h3",
  play: "M7 4v16l13-8z", stop: "M6 6h12v12H6z", record: "M12 19a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z",
  metronome: "M9 3h6l4 18H5L9 3ZM7 15h10M12 15l6-10",
};
function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("class", "icon");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", PATHS[name]);
  svg.append(path);
  return svg;
}

/* ---- Drum sounds, made here: oscillators and seeded noise, nothing recorded. */

const SAMPLE_TAGS = {
  "Kick Deep": "Kick", "Kick Punch": "Kick", "Snare Crack": "Snare", "Clap": "Snare", "Rim": "Perc",
  "Hat Closed": "Hat", "Hat Open": "Hat", "Shaker": "Perc", "Tom Low": "Tom", "Tom High": "Tom",
  "Cowbell": "Perc", "Crash": "Cymbal",
};

function makeSamples(rate) {
  const make = (seconds, f) => {
    let seed = 7919;
    const noise = () => ((seed = (seed * 16807) % 2147483647) / 1073741823.5 - 1);
    const data = new Float32Array(Math.round(seconds * rate));
    const state = {};
    for (let i = 0; i < data.length; i += 1) data[i] = f(i / rate, noise(), state);
    const peak = data.reduce((m, s) => Math.max(m, Math.abs(s)), 0) || 1;
    const tail = Math.min(data.length, Math.round(0.005 * rate));
    for (let i = 0; i < data.length; i += 1) data[i] *= (0.85 / peak) * Math.min(1, (data.length - i) / tail);
    return data;
  };
  const env = (t, seconds) => Math.exp(-t / seconds);
  // A pitch that falls, added up sample by sample so that it stays smooth.
  const drop = (s, from, to, seconds, t) => {
    s.p = (s.p || 0) + (2 * Math.PI * (to + (from - to) * env(t, seconds))) / rate;
    return Math.sin(s.p);
  };
  const high = (s, x, hz, key = "h") => {
    s[key] = (s[key] || 0) + (x - (s[key] || 0)) * (1 - Math.exp((-2 * Math.PI * hz) / rate));
    return x - s[key];
  };
  const low = (s, x, hz, key = "l") => (s[key] = (s[key] || 0) + (x - (s[key] || 0)) * (1 - Math.exp((-2 * Math.PI * hz) / rate)));
  const metal = (t) => [205, 304, 369, 522, 800, 1047].reduce((a, f) => a + Math.sign(Math.sin(2 * Math.PI * f * 3.2 * t)), 0) / 6;
  return {
    "Kick Deep": make(1.1, (t, n, s) => drop(s, 130, 46, 0.035, t) * env(t, 0.32) + n * env(t, 0.002) * 0.2),
    "Kick Punch": make(0.45, (t, n, s) => Math.tanh(2.5 * drop(s, 260, 55, 0.022, t) * env(t, 0.14)) + n * env(t, 0.003) * 0.3),
    "Snare Crack": make(0.4, (t, n, s) => drop(s, 260, 180, 0.02, t) * env(t, 0.07) * 0.6 + high(s, n, 1400) * env(t, 0.11)),
    "Clap": make(0.5, (t, n, s) => {
      const bursts = t < 0.03 ? env(t % 0.01, 0.003) : env(t - 0.03, 0.09);
      return low(s, high(s, n, 800), 5000) * bursts;
    }),
    "Rim": make(0.12, (t, n, s) => (Math.sin(2 * Math.PI * 1720 * t) + Math.sin(2 * Math.PI * 510 * t)) * env(t, 0.012) + high(s, n, 3000) * env(t, 0.004)),
    "Hat Closed": make(0.12, (t, n, s) => high(s, high(s, metal(t) * 0.6 + n * 0.5, 7000), 7000, "g") * env(t, 0.028)),
    "Hat Open": make(0.7, (t, n, s) => high(s, high(s, metal(t) * 0.6 + n * 0.5, 7000), 7000, "g") * env(t, 0.2)),
    "Shaker": make(0.2, (t, n, s) => low(s, high(s, n, 4500), 9000) * (t < 0.03 ? t / 0.03 : env(t - 0.03, 0.04))),
    "Tom Low": make(0.7, (t, n, s) => drop(s, 170, 90, 0.07, t) * env(t, 0.2) + n * env(t, 0.008) * 0.15),
    "Tom High": make(0.5, (t, n, s) => drop(s, 300, 180, 0.05, t) * env(t, 0.14) + n * env(t, 0.008) * 0.15),
    "Cowbell": make(0.5, (t, n, s) => low(s, high(s, Math.sign(Math.sin(2 * Math.PI * 540 * t)) + Math.sign(Math.sin(2 * Math.PI * 800 * t)), 500), 4000) * (env(t, 0.015) * 0.6 + env(t, 0.14) * 0.4)),
    "Crash": make(1.8, (t, n, s) => high(s, metal(t) * 0.4 + n * 0.8, 4500) * env(t, 0.55)),
  };
}

/* ---- The beat: what is saved, undone and sent to the engine. */

const HUES = ["osc", "filter", "env", "lfo", "macro", "fx", "played"];
const NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const noteName = (n) => `${NAMES[n % 12]}${Math.floor(n / 12) - 1}`;
const PATTERNS = "ABCD";

const BASE = { gain: 0, pan: 0, mute: false, solo: false, choke: 0, tune: 0 };
const SAMPLE = { ...BASE, type: "sample", start: 0, decay: 4, tone: 20000, drive: 0, reverse: false };
const TERN = { ...BASE, type: "tern", note: 60, gate: 1 };
const lane = (id, name, of, sound, more = {}) =>
  ({ ...(of === "tern" ? TERN : SAMPLE), id, name, sound, params: {}, ...more });

/** "x" is a hit, "o" a quiet one, "?" one that only sometimes plays. */
function steps(line, pitches = []) {
  const cells = Array(64).fill(null);
  let at = 0;
  for (let i = 0; i < line.length; i += 1) {
    const c = line[i];
    if (c !== ".") cells[i] = { v: c === "o" ? 0.45 : 0.9, p: pitches[at++] ?? 0, c: c === "?" ? 0.5 : 1 };
  }
  return cells;
}
const pattern = (lines) => ({ length: 16, steps: Object.fromEntries(lines.map(([id, line, p]) => [id, steps(line, p)])) });
const empty = () => ({ length: 16, steps: {} });

const KITS = {
  "Night Drive": () => ({
    bpm: 108, swing: 50,
    lanes: [
      lane(1, "Kick", "tern", "Kick Round", { note: 36, gate: 2 }),
      lane(2, "Snare", "sample", "Snare Crack"),
      lane(3, "Clap", "sample", "Clap", { gain: -6 }),
      lane(4, "Hat", "sample", "Hat Closed", { gain: -8, pan: 0.2, choke: 1 }),
      lane(5, "Open hat", "sample", "Hat Open", { gain: -10, pan: 0.2, choke: 1 }),
      lane(6, "Tick", "tern", "Hat Tick", { note: 72, gain: -12, pan: -0.3 }),
      lane(7, "Bass", "tern", "Acid Line", { note: 33, gain: -7, gate: 1 }),
      lane(8, "Stab", "tern", "Saw Pick", { note: 57, gain: -12, gate: 1 }),
    ],
    patterns: [
      pattern([[1, "x...x...x...x..."], [2, "....x.......x..."], [3, "............x..."], [4, "x.o.x.o.x.o.x.oo"],
        [5, "......x.......x."], [6, ".?...?...?...?.."], [7, "..x...xx..x...xx", [0, 0, 12, 0, 3, 5]], [8, "...x......x.....", [0, 3]]]),
      pattern([[1, "x...x...x...x.x."], [2, "....x.......x..x"], [4, "xoxoxoxoxoxoxoxo"], [5, "..............x."],
        [7, "x.xx..x.x.xx..x.", [0, 0, 12, 0, 0, 7, 0, 10, 0]], [8, "x..x..x.........", [0, 3, 7]]]),
      empty(), empty(),
    ],
  }),
  "Broken Box": () => ({
    bpm: 92, swing: 60,
    lanes: [
      lane(1, "Kick", "sample", "Kick Punch"),
      lane(2, "Snare", "tern", "Snare Paper", { note: 60, gate: 2 }),
      lane(3, "Rim", "sample", "Rim", { gain: -8, pan: -0.25 }),
      lane(4, "Hat", "tern", "Hat Tick", { note: 72, gain: -8, choke: 1 }),
      lane(5, "Shaker", "sample", "Shaker", { gain: -9, pan: 0.35 }),
      lane(6, "Tom", "sample", "Tom Low", { gain: -5 }),
      lane(7, "Sub", "tern", "Sub Floor", { note: 33, gain: -5, gate: 3 }),
      lane(8, "Keys", "tern", "Kalimba Box", { note: 69, gain: -9, gate: 2 }),
    ],
    patterns: [
      pattern([[1, "x......x.x......"], [2, "....x.......x..."], [3, ".........?.....?"], [4, "x.x.x.x.x.x.x.x?"],
        [5, ".o.o.o.o.o.o.o.o"], [6, "..............x."], [7, "x.......x.x.....", [0, -2, 3]], [8, "..x..x....x..x..", [0, 3, 7, 5]]]),
      empty(), empty(), empty(),
    ],
  }),
  "Sample Floor": () => ({
    bpm: 124, swing: 50,
    lanes: [
      lane(1, "Kick", "sample", "Kick Deep", { decay: 0.6 }),
      lane(2, "Clap", "sample", "Clap"),
      lane(3, "Hat", "sample", "Hat Closed", { gain: -9, choke: 1 }),
      lane(4, "Open hat", "sample", "Hat Open", { gain: -9, choke: 1 }),
      lane(5, "Cowbell", "sample", "Cowbell", { gain: -14, pan: 0.3 }),
      lane(6, "Tom", "sample", "Tom High", { gain: -8, pan: -0.3 }),
      lane(7, "Crash", "sample", "Crash", { gain: -12 }),
      lane(8, "Bass", "tern", "808 Drop", { note: 36, gain: -8, gate: 2 }),
    ],
    patterns: [
      pattern([[1, "x...x...x...x..."], [2, "....x.......x..."], [3, "xx.xxx.xxx.xxx.x"], [4, "..x...x...x...x."],
        [5, "...........x...."], [7, "x..............."], [8, "..x...x...x...x.", [0, 0, 3, 5]]]),
      empty(), empty(), empty(),
    ],
  }),
};

const store = {
  get(key, otherwise) {
    try { return JSON.parse(localStorage.getItem(`tern-drums.${key}`)) ?? otherwise; } catch { return otherwise; }
  },
  set(key, value) {
    try { localStorage.setItem(`tern-drums.${key}`, JSON.stringify(value)); } catch { complain("Could not save; the browser's storage may be full."); }
  },
};

const fresh = (kit) => ({ kit, ...KITS[kit]() });
let beat = store.get("beat", null) ?? fresh("Night Drive");
let yours = store.get("kits", {});
/** The kit as it was loaded or saved, which "changed" is measured from. */
let asLoaded = store.get("loaded", null) ?? structuredClone(beat);

const ui = {
  chosen: 1, pattern: 0, page: 0, follow: true, metronome: false, value: "v", cursor: [1, 0],
  playing: false, recording: false, step: -1, queued: null, panel: null, only: "", clip: null,
};
const past = [];
const future = [];
let joined = null;

const laneOf = (id) => beat.lanes.find((l) => l.id === id) ?? beat.lanes[0];
const chosen = () => laneOf(ui.chosen);
const here = () => beat.patterns[ui.pattern];
const cellsOf = (id, p = ui.pattern) => (beat.patterns[p].steps[id] ??= Array(64).fill(null));
const hueOf = (id) => `var(--${HUES[(beat.lanes.findIndex((l) => l.id === id) + HUES.length) % HUES.length]})`;

/** Every edit goes through here. Edits with one `join` key, as of a drag, are one step to undo. */
function edit(join, change) {
  if (!join || join !== joined) {
    past.push(JSON.stringify(beat));
    if (past.length > 200) past.shift();
    future.length = 0;
  }
  joined = join;
  change();
  changed();
}
const settle = () => (joined = null);

let saveTimer = 0;
function changed() {
  send();
  clearTimeout(saveTimer);
  saveTimer = setTimeout(save, 300);
  paint();
}
function save() {
  store.set("beat", beat);
  store.set("loaded", asLoaded);
}
window.addEventListener("pagehide", save);

function travel(from, to) {
  if (!from.length) return;
  to.push(JSON.stringify(beat));
  beat = JSON.parse(from.pop());
  settle();
  if (!beat.lanes.some((l) => l.id === ui.chosen)) ui.chosen = beat.lanes[0].id;
  closePanel();
  changed();
}
const undo = () => travel(past, future);
const redo = () => travel(future, past);

/* ---- The engine */

let context, node, samples = {}, wasmBytes, presets = [], presetTags = {};
/** By lane: the parameters of its preset, as the synth describes them. */
const described = new Map();
const moving = new Map();
const decoder = new TextDecoder();
const lines = (bytes) => decoder.decode(bytes).split("\n").filter(Boolean).map((l) => JSON.parse(l));

const fromBase64 = (text) => Uint8Array.from(atob(text.trim()), (c) => c.charCodeAt(0));
const engineBeat = () => ({ ...beat, metronome: ui.metronome });
const post = (message) => node?.port.postMessage(message);
const send = () => post({ k: "beat", beat: engineBeat() });
const options = (more = {}) => ({
  numberOfInputs: 0, outputChannelCount: [2],
  processorOptions: { wasm: wasmBytes.slice().buffer, samples: Object.entries(samples), beat: engineBeat(), ...more },
});

async function addEngine(to) {
  const code = $("engine").textContent;
  try {
    await to.audioWorklet.addModule(URL.createObjectURL(new Blob([code], { type: "text/javascript" })));
  } catch {
    await to.audioWorklet.addModule(`data:text/javascript;base64,${btoa(unescape(encodeURIComponent(code)))}`);
  }
}

/** Where there is no audio worklet (a phone reading this over plain http), the same class runs on
 * the page's own thread. It may crackle. */
function onThisThread(audio) {
  let Made;
  let port;
  const to = { postMessage: (data) => setTimeout(() => port.onmessage?.({ data })) };
  class Processor { constructor() { this.port = to; } }
  new Function("AudioWorkletProcessor", "registerProcessor", "sampleRate", "currentTime",
    $("engine").textContent)(Processor, (_, c) => (Made = c), audio.sampleRate, 0);
  const made = new Made(options());
  port = { onmessage: null, postMessage: (data) => made.receive(structuredClone(data)) };
  const script = audio.createScriptProcessor(1024, 0, 2);
  const block = [new Float32Array(128), new Float32Array(128)];
  script.onaudioprocess = ({ outputBuffer }) => {
    for (let at = 0; at < 1024; at += 128) {
      block.forEach((c) => c.fill(0));
      made.process([], [block]);
      block.forEach((c, i) => outputBuffer.getChannelData(i).set(c, at));
    }
  };
  script.port = port;
  return script;
}

async function start() {
  const button = $("start");
  button.disabled = true;
  button.textContent = "Starting…";
  try {
    context = new AudioContext({ latencyHint: "interactive" });
    const resumed = context.resume();
    wasmBytes = fromBase64($("wasm").textContent);
    samples = makeSamples(context.sampleRate);
    for (const [name, blob] of await ownSamples()) {
      try { await decode(name, blob); } catch { /* one that will not open is left out */ }
    }
    if (context.audioWorklet) {
      await addEngine(context);
      node = new AudioWorkletNode(context, "tern-drums", options());
      node.onprocessorerror = () => complain("The sound stopped; reload the page.");
    } else {
      node = onThisThread(context);
    }
    node.port.onmessage = ({ data }) => heard(data);
    node.connect(context.destination);
    await resumed;
    document.addEventListener("pointerdown", () => void context.resume(), true);
    post({ k: "watch", lane: ui.chosen });
    button.remove();
    paint();
  } catch (error) {
    button.textContent = `Could not start: ${error.message}`;
  }
}

/** What the engine has to say. Sound leaves late, so what is seen waits as long. */
function heard(data) {
  const late = (f) => setTimeout(f, ((context.outputLatency || context.baseLatency || 0) * 1000));
  if (data.k === "at") {
    late(() => {
      ui.playing = data.playing;
      ui.step = data.step;
      if (data.pattern !== ui.pattern && data.playing) {
        ui.pattern = data.pattern;
        ui.queued = null;
        paint();
      }
      if (!data.playing) ui.recording = false;
      if (ui.follow && data.step >= 0 && Math.floor(data.step / 16) !== ui.page) {
        ui.page = Math.floor(data.step / 16);
        paint();
      }
      playhead();
    });
  } else if (data.k === "lit") late(() => flash(data.lane));
  else if (data.k === "count") late(() => say(`Count in: ${5 - data.left}`));
  else if (data.k === "peaks") meters(data.peaks);
  else if (data.k === "recorded") {
    edit("recording", () => {
      const cells = (beat.patterns[data.pattern].steps[data.lane] ??= Array(64).fill(null));
      cells[data.step] = { v: data.velocity, p: 0, c: 1 };
    });
  } else if (data.k === "presets") {
    for (const m of lines(data.bytes)) {
      if (m.type === "presets") [presets, presetTags] = [m.names, m.tags];
    }
  } else if (data.k === "described") {
    for (const m of lines(data.bytes)) {
      if (m.type !== "described") continue;
      described.set(data.lane, new Map(m.params.map((p) => [p.id, p])));
      // Asked again for a chosen lane, it answers with this lane's own values already on.
      if (data.lane === ui.chosen && !knobHeld) inspector();
    }
  } else if (data.k === "changes") {
    for (const m of lines(data.bytes)) {
      if (m.type !== "live") continue;
      moving.clear();
      for (const v of m.values) moving.set(v.id, v.value);
      for (const knob of document.querySelectorAll(".knob[data-param]")) knob.redraw();
    }
  }
}

function meters(peaks) {
  for (const [id, loud] of peaks) {
    for (const meter of document.querySelectorAll(`[data-meter="${id}"] i`)) {
      const db = 20 * Math.log10(loud || 1e-9);
      const before = Number(meter.dataset.db ?? -60);
      const now = Math.max(-60, before - 0.7, db);
      meter.dataset.db = now;
      meter.style.transform = `scaleX(${clamp((now + 60) / 66, 0, 1)})`;
      meter.classList.toggle("over", id === 0 && now > -0.5);
    }
  }
}

function flash(id) {
  for (const pad of document.querySelectorAll(`.pad[data-lane="${id}"]`)) {
    pad.classList.add("lit");
    clearTimeout(pad.timer);
    pad.timer = setTimeout(() => pad.classList.remove("lit"), 110);
  }
}

/* ---- Transport and playing */

function toggle() {
  if (!node) return;
  if (ui.playing) {
    post({ k: "stop" });
    Object.assign(ui, { playing: false, recording: false, step: -1, queued: null });
  } else {
    ui.playing = true;
    post({ k: "play" });
  }
  header();
  playhead();
  patterns();
}

function record() {
  if (!node) return;
  ui.recording = !ui.recording;
  settle();
  post({ k: "record", on: ui.recording });
  if (ui.recording && !ui.playing) {
    ui.playing = true;
    post({ k: "play", countIn: true });
  }
  header();
}

function strike(id, velocity = 0.85) {
  post({ k: "hit", lane: id, velocity });
}

function choose(id) {
  if (ui.chosen === id) return;
  ui.chosen = id;
  ui.cursor[0] = id;
  moving.clear();
  post({ k: "watch", lane: id });
  paint();
}

function goPattern(index) {
  if (ui.playing && index !== ui.pattern) {
    ui.queued = index;
    post({ k: "pattern", index });
    patterns();
    return;
  }
  ui.pattern = index;
  ui.queued = null;
  ui.page = 0;
  post({ k: "pattern", index });
  paint();
}

/* ---- Explanations: a mouse rests on a control, a finger holds it. */

let tipTimer = 0;
let asked = false;
const hideTip = () => {
  clearTimeout(tipTimer);
  $("tip").hidden = true;
};
function showTip(at, title, text, how) {
  const tip = $("tip");
  tip.replaceChildren(el("strong", {}, title), text === title ? "" : el("p", {}, text), how ? el("small", {}, how) : "");
  tip.hidden = false;
  const box = at.getBoundingClientRect();
  const { offsetWidth: w, offsetHeight: h } = tip;
  const above = box.top - h - 8;
  tip.style.left = `${clamp(box.left + (box.width - w) / 2, 8, innerWidth - w - 8)}px`;
  tip.style.top = `${above >= 8 ? above : Math.min(innerHeight - h - 8, box.bottom + 8)}px`;
}
const tipOf = (at, touch) => {
  const title = at.dataset.title || at.getAttribute("aria-label") || at.textContent.trim();
  const key = at.dataset.key && !touch ? `Shortcut: ${at.dataset.key}` : "";
  showTip(at, title, at.dataset.tip, (touch ? at.dataset.touch : at.dataset.mouse) || key);
};
let pressAt = null;
document.addEventListener("pointerover", (e) => {
  const at = e.target.closest?.("[data-tip]");
  if (e.pointerType !== "mouse" || e.buttons || !at || at.contains(e.relatedTarget)) return;
  clearTimeout(tipTimer);
  tipTimer = setTimeout(() => tipOf(at, false), 450);
});
document.addEventListener("pointerout", (e) => {
  const at = e.target.closest?.("[data-tip]");
  if (e.pointerType === "mouse" && at && !at.contains(e.relatedTarget)) hideTip();
});
document.addEventListener("pointerdown", (e) => {
  hideTip();
  asked = false;
  const at = e.target.closest?.("[data-tip]");
  if (e.pointerType === "mouse" || !at) return;
  pressAt = [e.clientX, e.clientY];
  tipTimer = setTimeout(() => {
    asked = true;
    tipOf(at, true);
  }, 500);
}, true);
document.addEventListener("pointermove", (e) => {
  if (e.pointerType !== "mouse" && pressAt && Math.hypot(e.clientX - pressAt[0], e.clientY - pressAt[1]) > 6) clearTimeout(tipTimer);
}, true);
for (const type of ["pointerup", "pointercancel"]) {
  document.addEventListener(type, (e) => e.pointerType !== "mouse" && clearTimeout(tipTimer), true);
}
// A finger held to ask must not also press the button when it lifts.
document.addEventListener("click", (e) => {
  if (!asked) return;
  asked = false;
  e.preventDefault();
  e.stopPropagation();
}, true);
document.addEventListener("contextmenu", (e) => e.target.closest("[data-tip], .pad, .cell") && e.preventDefault());

// A browser only makes a click for the first finger, so a second one gets its own (see touch.ts).
const seconds = new Map();
addEventListener("pointerdown", (e) => {
  const at = e.pointerType === "touch" && !e.isPrimary && e.target.closest("button:not(.pad)");
  if (at) seconds.set(e.pointerId, at);
}, true);
addEventListener("pointerup", (e) => {
  const at = seconds.get(e.pointerId);
  seconds.delete(e.pointerId);
  if (at && document.elementFromPoint(e.clientX, e.clientY)?.closest("button") === at) setTimeout(() => at.click());
}, true);

let toastTimer = 0;
function complain(text) {
  $("toast").textContent = text;
  $("toast").hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => ($("toast").hidden = true), 4000);
}
const say = (text) => ($("status").textContent = text);

/* ---- Knobs, as ui/src/Knob.tsx: drag up or down, wheel, Shift is finer, double-click resets. */

let knobHeld = false;
const SWEEP = 270;
function arc(from, to) {
  const point = (d) => {
    const a = ((d - 225) * Math.PI) / 180;
    return `${40 + 28 * Math.cos(a)} ${40 + 28 * Math.sin(a)}`;
  };
  return `M ${point(from)} A 28 28 0 ${to - from > 180 ? 1 : 0} 1 ${point(to)}`;
}

function knob({ label, title, text, min, max, step, usual, skew = 1, value, show, param, set }) {
  const travelOf = (v) => Math.pow(clamp((v - min) / (max - min), 0, 1), skew);
  const valueAt = (t) => {
    const v = min + (max - min) * Math.pow(t, 1 / skew);
    return clamp(step ? Math.round(v / step) * step : v, min, max);
  };
  let now = value;
  const root = el("div", { class: "knob", role: "slider", tabindex: 0, "aria-label": title, "aria-valuemin": min, "aria-valuemax": max,
    "data-tip": text, "data-title": title, "data-param": param,
    "data-mouse": "Drag up or down, or scroll. Shift is finer. Double click resets; click the number to type.",
    "data-touch": "Drag the dial up or down. Double tap resets; tap the number to type." });
  root.innerHTML = `<svg class="dial" viewBox="0 0 80 80" aria-hidden="true"><rect class="hit" width="80" height="80"/><path class="track" d="${arc(0, SWEEP)}"/><path class="fill"/><circle class="cap" cx="40" cy="40" r="20"/><path class="set" d="M 40 17 V 9"/><path class="pointer" d="M 40 32 V 23"/></svg>`;
  const output = el("output");
  root.append(el("strong", {}, label), output);
  root.redraw = () => {
    const live = param ? moving.get(param) : undefined;
    const turned = travelOf(live ?? now) * SWEEP;
    const rest = min === -max ? SWEEP / 2 : 0;
    const [low, high] = [Math.min(rest, turned), Math.max(rest, turned)];
    root.querySelector(".fill").setAttribute("d", arc(low, Math.max(high, low + 0.1)));
    root.querySelector(".pointer").setAttribute("transform", `rotate(${turned - SWEEP / 2} 40 40)`);
    const mark = root.querySelector(".set");
    mark.style.display = live === undefined ? "none" : "";
    mark.setAttribute("transform", `rotate(${travelOf(now) * SWEEP - SWEEP / 2} 40 40)`);
    output.textContent = show(now);
    root.setAttribute("aria-valuenow", now);
    root.setAttribute("aria-valuetext", show(now));
    root.classList.toggle("changed", Math.abs(now - usual) > (max - min) * 1e-4);
  };
  const put = (v, join) => {
    now = v;
    set(v, join);
    root.redraw();
  };
  const key = () => `knob ${ui.chosen} ${title}`;
  let drag = null;
  root.onpointerdown = (e) => {
    if (e.button !== 0 || e.target.closest("output, input")) return;
    if (e.pointerType === "touch" && !e.target.closest(".dial")) return;
    root.setPointerCapture(e.pointerId);
    drag = { y: e.clientY, travel: travelOf(now), still: e.pointerType === "touch" };
    knobHeld = true;
    settle();
  };
  root.onpointermove = (e) => {
    if (!drag) return;
    if (drag.still) {
      if (Math.abs(e.clientY - drag.y) <= 6) return;
      drag = { y: e.clientY, travel: drag.travel, still: false };
      return;
    }
    drag.travel = clamp(drag.travel + ((drag.y - e.clientY) * (e.shiftKey ? 0.1 : 1)) / 200, 0, 1);
    drag.y = e.clientY;
    put(valueAt(drag.travel), key());
  };
  root.onpointerup = root.onpointercancel = () => {
    drag = null;
    knobHeld = false;
    settle();
  };
  let wheelTimer = 0;
  root.addEventListener("wheel", (e) => {
    e.preventDefault();
    const up = e.deltaY < 0 ? 1 : -1;
    put(step && step >= (max - min) / 60 ? clamp(now + up * step, min, max) : valueAt(clamp(travelOf(now) + up * (e.shiftKey ? 0.005 : 0.03), 0, 1)), key());
    clearTimeout(wheelTimer);
    wheelTimer = setTimeout(settle, 400);
  }, { passive: false });
  root.ondblclick = (e) => e.target.closest("input") || put(usual, null);
  root.onkeydown = (e) => {
    if (e.target !== root) return;
    const by = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key];
    if (e.key === "Enter") type();
    else if (e.key === "Delete" || e.key === "Backspace") put(usual, null);
    else if (by) {
      const next = valueAt(clamp(travelOf(now) + by * (e.shiftKey ? 0.005 : 0.03), 0, 1));
      put(next === now && step ? clamp(now + by * step, min, max) : next, key());
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const type = () => {
    const field = el("input", { class: "entry", "aria-label": `value of ${title}`, value: String(Math.round(now * 1000) / 1000) });
    let done = false;
    const commit = (keep) => {
      if (done) return;
      done = true;
      const v = parseFloat(field.value);
      field.replaceWith(output);
      if (keep && Number.isFinite(v)) put(clamp(v, min, max), null);
    };
    field.onpointerdown = (e) => e.stopPropagation();
    field.onblur = () => commit(true);
    field.onkeydown = (e) => {
      if (e.key === "Enter") commit(true);
      if (e.key === "Escape") commit(false);
      e.stopPropagation();
    };
    output.replaceWith(field);
    field.focus();
    field.select();
  };
  output.onpointerup = (e) => e.pointerType === "touch" && !asked && type();
  output.ondblclick = (e) => {
    e.stopPropagation();
    type();
  };
  root.redraw();
  return root;
}

/* ---- The header and toolbar */

const KIT_SHAPE = (kit) => JSON.stringify([kit.lanes, kit.patterns, kit.bpm, kit.swing]);

function header() {
  const name = $("kit-name");
  name.replaceChildren(el("span", {}, beat.kit), icon("down"));
  name.setAttribute("aria-label", `Kits: ${beat.kit}`);
  name.classList.toggle("changed", KIT_SHAPE(beat) !== KIT_SHAPE(asLoaded));
  $("play").replaceChildren(icon(ui.playing ? "stop" : "play"));
  $("play").setAttribute("aria-label", ui.playing ? "Stop" : "Play");
  $("record").setAttribute("aria-pressed", ui.recording);
  $("metronome").setAttribute("aria-pressed", ui.metronome);
  for (const [id, value] of [["bpm", beat.bpm], ["swing", beat.swing]]) {
    if (document.activeElement !== $(id)) $(id).value = value;
  }
  $("undo").disabled = !past.length;
  $("redo").disabled = !future.length;
}

function patterns() {
  $("patterns").replaceChildren(...[...PATTERNS].map((letter, i) => {
    const used = Object.values(beat.patterns[i].steps).some((c) => c.slice(0, beat.patterns[i].length).some(Boolean));
    return el("button", {
      type: "button", "aria-pressed": i === ui.pattern, class: `${used ? "lit" : ""} ${i === ui.queued ? "queued" : ""}`,
      "data-title": `Pattern ${letter}`, "data-tip": "While playing, the next pattern starts when this one ends. A dot marks those with steps in them.",
      "data-key": `Shift ${i + 1}`, onclick: () => goPattern(i),
    }, letter);
  }));
  $("steps").value = here().length;
  const pages = here().length / 16;
  ui.page = Math.min(ui.page, pages - 1);
  $("pages").hidden = pages === 1;
  $("pages").replaceChildren(...Array.from({ length: pages }, (_, i) => el("button", {
    type: "button", "aria-pressed": i === ui.page, "aria-label": `Steps ${i * 16 + 1} to ${i * 16 + 16}`,
    onclick: () => { ui.page = i; ui.follow = false; paint(); },
  }, String(i + 1))));
  $("follow").hidden = pages === 1;
  $("follow").setAttribute("aria-pressed", ui.follow);
  $("paste").disabled = !ui.clip;
}

/* ---- The grid */

const LEVEL = (db) => (db <= -60 ? "-inf" : `${db.toFixed(1)} dB`);
const SIDE = (pan) => (Math.abs(pan) < 0.005 ? "Centre" : `${Math.round(Math.abs(pan) * 100)}% ${pan < 0 ? "left" : "right"}`);

const isChanged = (l) => {
  const was = asLoaded.lanes.find((x) => x.id === l.id);
  const sound = (x) => JSON.stringify({ ...x, name: 0, mute: 0, solo: 0 });
  return !was || sound(was) !== sound(l);
};

function setCell(id, step, cell, join) {
  edit(join, () => (cellsOf(id)[step] = cell));
}
const toggled = (cell) => (cell ? null : { v: 0.85, p: 0, c: 1 });

function cellText(lane, cell) {
  if (!cell) return "";
  if (lane.type === "tern" && cell.p) return noteName(clamp(lane.note + lane.tune + cell.p, 0, 127));
  if (cell.p) return (cell.p > 0 ? "+" : "") + cell.p;
  return cell.c < 1 ? `${Math.round(cell.c * 100)}%` : "";
}

let painting = null;
let holdTimer = 0;

function cellEvents(button, id, step) {
  button.onpointerdown = (e) => {
    if (e.button !== 0) return;
    choose(id);
    ui.cursor = [id, step];
    settle();
    const touch = e.pointerType === "touch";
    painting = { to: toggled(cellsOf(id)[step]), touch, x: e.clientX, y: e.clientY, id, step, done: false, key: `paint ${Date.now()}` };
    if (touch) {
      // A finger may be scrolling, so nothing is written until it lifts or goes sideways.
      holdTimer = setTimeout(() => {
        if (!painting) return;
        painting = null;
        stepEditor(id, step);
      }, 500);
    } else {
      setCell(id, step, painting.to && { ...painting.to }, painting.key);
      if (painting.to) strikeQuietly(id);
      painting.done = true;
    }
  };
  button.oncontextmenu = (e) => {
    e.preventDefault();
    if (e.button === 2) stepEditor(id, step);
  };
  // Enter and a tabbed Space arrive as a click with no pointer.
  button.onclick = (e) => {
    if (e.detail !== 0) return;
    ui.cursor = [id, step];
    choose(id);
    setCell(id, step, toggled(cellsOf(id)[step]), null);
  };
  button.addEventListener("wheel", (e) => {
    const cell = cellsOf(id)[step];
    if (!cell) return;
    e.preventDefault();
    setCell(id, step, { ...cell, v: clamp(cell.v + (e.deltaY < 0 ? 0.05 : -0.05), 0.05, 1) }, `wheel ${id} ${step}`);
  }, { passive: false });
}
const strikeQuietly = (id) => !ui.playing && strike(id, 0.7);

addEventListener("pointermove", (e) => {
  if (!painting) return;
  if (painting.touch && !painting.done) {
    const [dx, dy] = [e.clientX - painting.x, e.clientY - painting.y];
    if (Math.hypot(dx, dy) <= 8) return;
    clearTimeout(holdTimer);
    if (Math.abs(dy) > Math.abs(dx)) return void (painting = null);
    setCell(painting.id, painting.step, painting.to && { ...painting.to }, painting.key);
    painting.done = true;
  }
  const at = document.elementFromPoint(e.clientX, e.clientY)?.closest(".cell");
  if (!at || Number(at.dataset.lane) !== painting.id) return;
  const step = Number(at.dataset.step);
  if (Boolean(cellsOf(painting.id)[step]) !== Boolean(painting.to)) setCell(painting.id, step, painting.to && { ...painting.to }, painting.key);
});
addEventListener("pointerup", () => {
  clearTimeout(holdTimer);
  if (painting?.touch && !painting.done) {
    setCell(painting.id, painting.step, painting.to, null);
    if (painting.to) strikeQuietly(painting.id);
  }
  painting = null;
  settle();
});
addEventListener("pointercancel", () => {
  clearTimeout(holdTimer);
  painting = null;
});

/** Velocity, pitch and chance of one step. */
function stepEditor(id, step) {
  closePanel();
  const cell = cellsOf(id)[step] ?? { v: 0.85, p: 0, c: 1 };
  if (!cellsOf(id)[step]) setCell(id, step, cell, null);
  const key = `step ${id} ${step} ${Date.now()}`;
  const slider = (label, field, min, max, by, show) => {
    const out = el("output", {}, show(cellsOf(id)[step][field]));
    return el("label", {}, label, el("input", {
      type: "range", min, max, step: by, value: cellsOf(id)[step][field], "aria-label": `${label} of step ${step + 1}`,
      oninput: (e) => {
        const v = Number(e.target.value);
        setCell(id, step, { ...cellsOf(id)[step], [field]: v }, key);
        out.textContent = show(v);
      },
    }), out);
  };
  const box = el("div", { class: "popover", role: "dialog", "aria-label": `Step ${step + 1}` },
    el("div", { class: "panel-head" }, el("h2", {}, `${laneOf(id).name}, step ${step + 1}`),
      el("button", { type: "button", class: "quiet", "aria-label": "Close", onclick: closePanel }, icon("close"))),
    slider("Velocity", "v", 0.05, 1, 0.01, (v) => `${Math.round(v * 100)}%`),
    slider("Pitch", "p", -12, 12, 1, (v) => `${v > 0 ? "+" : ""}${v} st`),
    slider("Chance", "c", 0.05, 1, 0.05, (v) => `${Math.round(v * 100)}%`),
    el("button", { type: "button", class: "quiet", onclick: () => { setCell(id, step, null, null); closePanel(); } }, "Remove step"));
  openPanel(box);
  const at = document.querySelector(`.cell[data-lane="${id}"][data-step="${step}"]`)?.getBoundingClientRect();
  if (at) {
    box.style.left = `${clamp(at.left - 100, 8, innerWidth - box.offsetWidth - 8)}px`;
    box.style.top = `${at.bottom + box.offsetHeight + 8 < innerHeight ? at.bottom + 8 : Math.max(8, at.top - box.offsetHeight - 8)}px`;
  }
  box.querySelector("input").focus({ preventScroll: true });
}

function grid() {
  const from = ui.page * 16;
  const ruler = el("div", { class: "row ruler", "aria-hidden": "true" }, el("span", {}, ""),
    ...Array.from({ length: 16 }, (_, i) => el("span", { "data-col": from + i }, i % 4 ? "·" : `${Math.floor((from + i) / 16) + 1}.${i / 4 + 1}`)));
  const rows = beat.lanes.map((l) => {
    const cells = cellsOf(l.id);
    const toggleOf = (kind, says, text) => el("button", {
      type: "button", class: kind, "aria-label": `${says} ${l.name}`, "aria-pressed": l[kind],
      "data-title": says, "data-tip": kind === "mute" ? "Silences this lane." : "Hear only this lane, and others with it on.",
      onclick: () => edit(null, () => (laneOf(l.id)[kind] = !l[kind])),
    }, text);
    // Focus first: paint() leaves the grid alone while one of its sliders has it, so the drag goes on.
    const mixed = (field, e) => {
      e.target.focus({ preventScroll: true });
      edit(`mix ${field} ${l.id}`, () => (laneOf(l.id)[field] = Number(e.target.value)));
    };
    const mixOnly = el("div", { class: "mix-only" },
      el("input", { type: "range", min: -60, max: 6, step: 0.5, value: l.gain, "aria-label": `Volume of ${l.name}`,
        oninput: (e) => { mixed("gain", e); e.target.nextSibling.textContent = LEVEL(laneOf(l.id).gain); }, onchange: settle }),
      el("output", {}, LEVEL(l.gain)),
      el("input", { type: "range", min: -1, max: 1, step: 0.02, value: l.pan, "aria-label": `Pan of ${l.name}`,
        oninput: (e) => mixed("pan", e), onchange: settle }));
    return el("div", { class: `row ${l.id === ui.chosen ? "chosen" : ""}`, style: `--hue:${hueOf(l.id)}`, role: "group", "aria-label": l.name },
      el("div", { class: "lane" },
        el("button", { type: "button", class: `name ${isChanged(l) ? "changed" : ""}`, "aria-current": l.id === ui.chosen,
          "data-title": l.name, "data-tip": `${l.type === "tern" ? "Tern patch" : "Sample"}: ${l.sound}. Choose it to edit its sound. A line under it: changed since the kit was loaded.`,
          onclick: () => { choose(l.id); strikeQuietly(l.id); } },
          el("b", { class: `badge ${l.type}` }, l.type === "tern" ? "TERN" : "SMP"), el("span", {}, l.name)),
        toggleOf("mute", "Mute", "M"), toggleOf("solo", "Solo", "S"),
        el("span", { class: "meter", "data-meter": l.id, "aria-hidden": "true" }, el("i")),
        mixOnly),
      ...Array.from({ length: 16 }, (_, i) => {
        const step = from + i;
        const cell = cells[step];
        const button = el("button", {
          type: "button", class: `cell ${Math.floor(i / 4) % 2 ? "alt" : ""} ${cell ? "on" : ""} ${cell && cell.c < 1 ? "maybe" : ""}`,
          style: cell ? `--v:${cell.v}` : undefined, "data-lane": l.id, "data-step": step,
          tabindex: ui.cursor[0] === l.id && ui.cursor[1] === step ? 0 : -1,
          "aria-pressed": Boolean(cell), "aria-label": `${l.name}, step ${step + 1}${cell ? `, velocity ${Math.round(cell.v * 100)}%` : ""}`,
        }, el("small", {}, cellText(l, cell)));
        cellEvents(button, l.id, step);
        return button;
      }));
  });
  $("grid").replaceChildren(ruler, ...rows);
}

const VALUES = {
  v: { name: "Velocity", min: 0, max: 1, to: (f) => Math.max(0.05, Math.round(f * 100) / 100), of: (v) => v },
  p: { name: "Pitch", min: -12, max: 12, to: (f) => Math.round(f * 24 - 12), of: (v) => (v + 12) / 24 },
  c: { name: "Chance", min: 0, max: 1, to: (f) => Math.max(0.05, Math.round(f * 20) / 20), of: (v) => v },
};

function lanebar() {
  const id = chosen().id;
  const what = VALUES[ui.value];
  const cells = cellsOf(id);
  const sticks = Array.from({ length: 16 }, (_, i) => {
    const step = ui.page * 16 + i;
    const cell = cells[step];
    let bar;
    if (cell) {
      const at = what.of(cell[ui.value]);
      const base = ui.value === "p" ? 0.5 : 0;
      bar = el("i", { class: at < base ? "neg" : "", style: `bottom:${Math.min(at, base) * 90 + 2}%;height:${Math.abs(at - base) * 90}%` });
    }
    return el("div", { class: `stick ${ui.value === "p" ? "zero" : ""}`, "data-col": step, "data-step": step }, bar);
  });
  const head = el("div", { class: "what" }, el("select", {
    "aria-label": "Which value the bars show", "data-tip": "Drag across the bars to draw this value for the steps that are on.",
    onchange: (e) => { ui.value = e.target.value; e.target.blur(); lanebar(); },
  }, ...Object.entries(VALUES).map(([key, v]) => el("option", { value: key, selected: key === ui.value }, v.name))),
  el("span", {}, chosen().name));
  $("lanebar").style.setProperty("--hue", hueOf(id));
  $("lanebar").replaceChildren(head, ...sticks);
}
$("lanebar").onpointerdown = (e) => {
  if (!e.target.closest(".stick")) return;
  const key = `draw ${Date.now()}`;
  $("lanebar").setPointerCapture(e.pointerId);
  const draw = (at) => {
    const stick = [...$("lanebar").querySelectorAll(".stick")].find((s) => {
      const box = s.getBoundingClientRect();
      return at.clientX >= box.left && at.clientX < box.right;
    });
    if (!stick) return;
    const step = Number(stick.dataset.step);
    const cell = cellsOf(chosen().id)[step];
    if (!cell) return;
    const box = stick.getBoundingClientRect();
    const value = VALUES[ui.value].to(clamp((box.bottom - at.clientY) / box.height, 0, 1));
    setCell(chosen().id, step, { ...cell, [ui.value]: value }, key);
  };
  draw(e);
  $("lanebar").onpointermove = draw;
  $("lanebar").onpointerup = $("lanebar").onpointercancel = () => {
    $("lanebar").onpointermove = null;
    settle();
  };
};

/* ---- Pads */

function pads() {
  const room = $("padroom");
  if (room.querySelector(".pad")?.held) return;
  const full = room.classList.contains("full");
  const bar = el("div", { class: "padbar" }, el("button", { type: "button", class: "quiet", onclick: () => fullscreen(!full) }, full ? "Exit full screen" : "Full screen"));
  const list = el("div", { class: "pads" }, ...beat.lanes.map((l, i) => {
    const pad = el("button", { type: "button", class: `pad ${isChanged(l) ? "changed" : ""}`, "data-lane": l.id, style: `--hue:${hueOf(l.id)}`,
      "aria-current": l.id === ui.chosen, "aria-label": `Pad ${i + 1}: ${l.name}` }, l.name, el("small", {}, `${i + 1} · ${l.sound}`));
    pad.onpointerdown = (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      const box = pad.getBoundingClientRect();
      // Lower down on it is louder, as on the piano.
      strike(l.id, 0.35 + clamp((e.clientY - box.top) / box.height, 0, 1) * 0.65);
      if (ui.chosen !== l.id) {
        // Not repainted under the finger: only what says which is chosen.
        ui.chosen = ui.cursor[0] = l.id;
        post({ k: "watch", lane: l.id });
        for (const p of list.children) p.setAttribute("aria-current", p === pad);
        grid(); lanebar(); inspector(); status();
      }
    };
    pad.onclick = (e) => e.detail === 0 && strike(l.id);
    return pad;
  }));
  room.replaceChildren(bar, list);
}

/** Over the whole page, and without the browser's bars where it allows that. An iPhone does not. */
function fullscreen(on) {
  const room = $("padroom");
  room.classList.toggle("full", on);
  if (on) room.requestFullscreen?.({ navigationUI: "hide" }).catch(() => {});
  else if (document.fullscreenElement === room) document.exitFullscreen().catch(() => {});
  pads();
}
document.addEventListener("fullscreenchange", () => !document.fullscreenElement && $("padroom").classList.contains("full") && fullscreen(false));

/* ---- The chosen lane's sound */

const setLane = (field) => (value, join) => edit(join, () => (chosen()[field] = value));
const percent = (v) => `${Math.round(v * 100)}%`;
const signed = (v) => `${v > 0 ? "+" : ""}${v}`;

/** The synth's own parameters that are offered here. All of them are in Tern's editor. */
const OFFERED = [
  ["filter1.cutoff", "Cutoff", "Where the filter starts to cut. Lower is darker."],
  ["filter1.resonance", "Resonance", "A peak at the cutoff. A lot of it whistles."],
  ["env1.decay", "Decay", "How long the note takes to fall to its held level."],
  ["env1.release", "Release", "How long it rings after the note ends."],
  ["fx.distortion.drive", "Drive", "How hard the distortion is pushed."],
  ["fx.reverb.mix", "Reverb", "How much of the room is heard."],
];

function inspector() {
  const l = chosen();
  const usual = asLoaded.lanes.find((x) => x.id === l.id) ?? (l.type === "tern" ? TERN : SAMPLE);
  const common = (field, label, title, text, min, max, step, show, skew) =>
    knob({ label, title, text, min, max, step, skew, usual: usual[field], value: l[field], show, set: setLane(field) });
  const pills = (label, field, options, tip) => el("div", { class: "pills", role: "group", "aria-label": label, "data-tip": tip, "data-title": label },
    ...options.map(([says, value]) => el("button", { type: "button", "aria-pressed": l[field] === value, onclick: () => edit(null, () => (chosen()[field] = value)) }, says)));

  const sound = el("button", { type: "button", class: "sound", "aria-haspopup": "dialog", "data-title": "Sound",
    "data-tip": "Choose a sample or a Tern patch for this lane.", onclick: soundPicker },
    el("span", {}, l.sound), el("span", {}, el("b", { class: `badge ${l.type}` }, l.type === "tern" ? "TERN" : "SMP"), " ", icon("down")));
  const top = el("div", { class: "card" },
    el("div", { class: "head" }, el("h2", {}, l.name),
      el("button", { type: "button", class: "quiet", "data-tip": "Play this lane once.", onclick: () => strike(l.id) }, "Play"),
      el("button", { type: "button", class: "quiet", "data-tip": "Put this lane's sound back as the kit has it.", disabled: !isChanged(l),
        onclick: () => edit(null, () => (beat.lanes[beat.lanes.findIndex((x) => x.id === l.id)] = { ...structuredClone(usual), id: l.id })) }, "Reset")),
    sound);

  const main = el("div", { class: "controls" });
  const cards = [top];
  if (l.type === "sample") {
    const canvas = el("canvas", { class: "wave", width: 600, height: 144, "aria-hidden": "true" });
    top.append(canvas);
    drawWave(canvas, l);
    main.append(
      common("tune", "Tune", "Tune", "Faster and higher, or slower and lower, in semitones.", -24, 24, 1, signed),
      common("start", "Start", "Start", "How far into the sample each hit begins.", 0, 0.9, 0.01, percent),
      common("decay", "Decay", "Decay", "How long the hit takes to die away. At the top, the sample is left as it is.", 0.02, 4, 0.01, (v) => (v >= 4 ? "Full" : `${v.toFixed(2)} s`), 0.4),
      common("tone", "Tone", "Tone", "A low-pass filter. Lower is darker.", 200, 20000, 1, (v) => (v >= 19999 ? "Open" : `${Math.round(v)} Hz`), 0.3),
      common("drive", "Drive", "Drive", "Pushes the sample into soft clipping.", 0, 100, 1, (v) => `${Math.round(v)}%`));
    top.append(main, pills("Direction", "reverse", [["Forward", false], ["Reverse", true]], "Plays the sample from its end."));
  } else {
    main.append(
      common("note", "Note", "Note", "The key this lane plays. Steps can move it up or down with Pitch.", 12, 96, 1, noteName),
      common("tune", "Tune", "Tune", "Shifts the note, in semitones.", -24, 24, 1, signed),
      common("gate", "Gate", "Gate", "How long the key is held, in steps.", 0.25, 16, 0.25, (v) => `${v} st`, 0.5));
    top.append(main);
    const params = described.get(l.id);
    const synth = el("div", { class: "controls" });
    for (const [id, label, text] of OFFERED) {
      const p = params?.get(id);
      if (!p) continue;
      // A knob of a part that is switched off would do nothing.
      const of = id.split(".").slice(0, id.startsWith("fx.") ? 2 : 1).join(".");
      const on = params.get(`${of}.on`);
      if (on && !((l.params[`${of}.on`] ?? on.value) >= 0.5)) continue;
      const places = p.unit === "Hz" ? 0 : p.unit === "s" ? 3 : 1;
      synth.append(knob({ label, title: p.name, text, min: p.min, max: p.max, step: p.step, skew: p.skew, usual: p.value,
        value: l.params[id] ?? p.value, param: id, show: (v) => `${v.toFixed(places)} ${p.unit}`,
        set: (v, join) => edit(join, () => (chosen().params[id] = v)) }));
    }
    const switches = el("div", { class: "pills", role: "group", "aria-label": "Parts of the patch" },
      ...[["filter1.on", "Filter"], ["fx.distortion.on", "Distortion"], ["fx.reverb.on", "Reverb"]].flatMap(([id, says]) => {
        const p = params?.get(id);
        if (!p) return [];
        const on = (l.params[id] ?? p.value) >= 0.5;
        return el("button", { type: "button", "aria-pressed": on, class: on !== p.value >= 0.5 ? "changed" : "", "data-title": says,
          "data-tip": `Switches the patch's ${says.toLowerCase()} on or off for this lane only.`,
          onclick: () => edit(null, () => (chosen().params[id] = on ? 0 : 1)) }, says);
      }));
    cards.push(el("div", { class: "card" }, el("div", { class: "head" }, el("h2", {}, "Patch"),
      el("button", { type: "button", class: "quiet", "data-tip": "In the app this opens Tern's editor for this lane, with every page. The prototype does not have it.",
        onclick: () => complain("Not in the prototype: this would open Tern's editor for the lane.") }, "Open in synth")), switches, synth));
  }
  cards.push(el("div", { class: "card" }, el("div", { class: "head" }, el("h2", {}, "Output")),
    el("div", { class: "controls" },
      common("gain", "Volume", `Volume of ${l.name}`, "How loud this lane is.", -60, 6, 0.5, LEVEL, 2),
      common("pan", "Pan", `Pan of ${l.name}`, "Towards the left or the right speaker.", -1, 1, 0.02, SIDE)),
    pills("Choke group", "choke", [["No choke", 0], ["Group 1", 1], ["Group 2", 2]], "A hit cuts off whatever else in its group is sounding, as a closed hat does an open one.")));
  const at = $("inspector").scrollTop;
  $("inspector").style.setProperty("--hue", hueOf(l.id));
  $("inspector").replaceChildren(...cards);
  $("inspector").scrollTop = at;
}

function drawWave(canvas, l) {
  const data = samples[l.sound];
  const pen = canvas.getContext("2d");
  if (!data) return;
  pen.fillStyle = getComputedStyle(document.documentElement).getPropertyValue(`--${HUES[beat.lanes.findIndex((x) => x.id === l.id) % HUES.length]}`);
  const { width, height } = canvas;
  for (let x = 0; x < width; x += 1) {
    let peak = 0;
    const from = Math.floor((x / width) * data.length);
    for (let i = from; i < from + data.length / width; i += 1) peak = Math.max(peak, Math.abs(data[i] ?? 0));
    pen.globalAlpha = x / width < (l.reverse ? 0 : l.start) || (l.reverse && x / width > 1 - l.start) ? 0.3 : 1;
    pen.fillRect(x, height / 2 - (peak * height) / 2, 1, Math.max(1, peak * height));
  }
}

/* ---- Panels: the sound picker, the kits, saving. */

let shut = null;
function openPanel(box, opener) {
  closePanel();
  document.body.append(box);
  opener?.setAttribute("aria-expanded", "true");
  const outside = (e) => !box.contains(e.target) && !opener?.contains(e.target) && closePanel();
  addEventListener("pointerdown", outside, true);
  shut = (refocus) => {
    removeEventListener("pointerdown", outside, true);
    box.remove();
    opener?.setAttribute("aria-expanded", "false");
    if (refocus) opener?.focus();
    shut = null;
  };
}
const closePanel = () => shut?.(false);

/** Search, categories with counts, and a list: the preset browser's shape. */
function browser({ label, items, current, pick, remove, extra, opener }) {
  let search = "";
  let sure = "";
  const categories = el("div", { class: "categories", role: "group", "aria-label": "Category" });
  const results = el("div", { class: "results" });
  const field = el("input", { type: "search", "aria-label": `Search ${label}`, placeholder: `Search ${items().length} ${label}`, autocomplete: "off",
    oninput: (e) => { search = e.target.value.trim().toLowerCase(); list(); },
    onkeydown: (e) => e.key === "Enter" && search && results.querySelector(".load")?.click() });
  const box = el("div", { class: "panel", role: "dialog", "aria-label": label, tabindex: -1 },
    el("div", { class: "panel-head" }, field, el("button", { type: "button", class: "quiet", "aria-label": "Close", onclick: () => shut(true) }, icon("close"))),
    categories, results, extra);
  function list() {
    const all = items();
    const names = ["", ...new Set(all.flatMap((i) => i.tags))];
    if (!names.includes(ui.only)) ui.only = "";
    const inside = (c) => all.filter((i) => !c || i.tags.includes(c));
    categories.replaceChildren(...names.map((c) => el("button", { type: "button", "aria-pressed": ui.only === c, onclick: () => { ui.only = c; list(); } },
      c || "All", el("small", {}, String(inside(c).length)))));
    const shown = inside(ui.only).filter((i) => [i.name, ...i.tags].some((t) => t.toLowerCase().includes(search)));
    results.replaceChildren(shown.length ? el("ul", {}, ...shown.map((item) => el("li", { class: current(item) ? "on" : "" },
      el("button", { type: "button", class: "load", "aria-current": current(item), onclick: () => { shut(true); pick(item); } },
        el("span", {}, item.name), el("small", {}, item.note ?? "")),
      item.yours && remove && el("button", { type: "button", class: sure === item.name ? "sure" : "quiet", "aria-label": `${sure === item.name ? "really delete" : "delete"} ${item.name}`,
        onblur: () => { if (sure === item.name) { sure = ""; list(); } },
        onclick: (e) => {
          if (sure !== item.name) {
            sure = item.name;
            list();
            results.querySelector(".sure")?.focus();
            return;
          }
          sure = "";
          remove(item);
          list();
          box.focus();
        } }, sure === item.name ? "Delete?" : icon("remove")))))
      : el("div", {}, el("p", {}, `Nothing called “${search}” here.`), el("button", { type: "button", class: "solid", onclick: () => { search = field.value = ""; ui.only = ""; list(); } }, `Show all ${label}`)));
  }
  list();
  openPanel(box, opener);
  if (matchMedia("(pointer: fine)").matches) field.focus();
  else box.focus();
}

function soundPicker(e) {
  const l = chosen();
  ui.only = "";
  const items = () => [
    ...Object.keys(samples).map((name) => ({ name, type: "sample", note: SAMPLE_TAGS[name] ?? "Yours", tags: ["Samples", SAMPLE_TAGS[name] ?? "Yours"] })),
    ...presets.map((name) => ({ name, type: "tern", note: "Tern", tags: ["Tern", ...(presetTags[name] ?? [])] })),
  ];
  const pick = (item) => {
    edit(null, () => {
      const at = beat.lanes.findIndex((x) => x.id === l.id);
      const was = beat.lanes[at];
      // What belongs to the lane stays; what belongs to the sound starts afresh.
      const keep = { id: was.id, name: was.name, gain: was.gain, pan: was.pan, mute: was.mute, solo: was.solo, choke: was.choke };
      beat.lanes[at] = { ...(item.type === "tern" ? TERN : SAMPLE), note: was.note ?? 48, gate: was.gate ?? 1, ...keep, type: item.type, sound: item.name, params: {} };
    });
    setTimeout(() => strike(l.id), 60);
  };
  const extra = el("button", { type: "button", class: "quiet", onclick: () => { closePanel(); $("file").click(); } }, "Load your own WAV…");
  browser({ label: "sounds", items, current: (i) => i.type === l.type && i.name === l.sound, pick, extra, opener: e.currentTarget });
}

/* Your own samples are kept in the browser's database. */
function database(act) {
  return new Promise((resolve) => {
    let open;
    // Some sandboxed views of a file refuse the database altogether.
    try { open = indexedDB.open("tern-drums", 1); } catch { return resolve([]); }
    open.onupgradeneeded = () => open.result.createObjectStore("samples");
    open.onerror = () => resolve([]);
    open.onsuccess = () => {
      const tx = open.result.transaction("samples", "readwrite");
      const out = act(tx.objectStore("samples"));
      tx.oncomplete = () => resolve(out);
      tx.onerror = () => resolve([]);
    };
  });
}
async function ownSamples() {
  let keys, values;
  await database((s) => { keys = s.getAllKeys(); values = s.getAll(); });
  return (keys?.result ?? []).map((k, i) => [k, values.result[i]]);
}
async function decode(name, blob) {
  const audio = await context.decodeAudioData(await blob.arrayBuffer());
  const channels = Array.from({ length: audio.numberOfChannels }, (_, i) => audio.getChannelData(i));
  const data = new Float32Array(Math.min(audio.length, Math.round(context.sampleRate * 10)));
  for (let i = 0; i < data.length; i += 1) data[i] = channels.reduce((a, c) => a + c[i], 0) / channels.length;
  samples[name] = data;
  post({ k: "sample", name, data });
}
async function loadFile(file) {
  if (!file) return;
  let name = file.name.replace(/\.[^.]*$/, "").slice(0, 48) || "Sample";
  while (name in SAMPLE_TAGS) name += " (yours)";
  try {
    await decode(name, file);
  } catch {
    return complain(`${file.name} is not audio this browser can read.`);
  }
  await database((s) => s.put(file, name));
  const id = chosen().id;
  edit(null, () => {
    const at = beat.lanes.findIndex((x) => x.id === id);
    const { gain, pan, mute, solo, choke } = beat.lanes[at];
    beat.lanes[at] = { ...SAMPLE, id, name: beat.lanes[at].name, gain, pan, mute, solo, choke, sound: name, params: {} };
  });
  setTimeout(() => strike(id), 60);
}
$("file").onchange = (e) => { loadFile(e.target.files[0]); e.target.value = ""; };
addEventListener("dragover", (e) => e.preventDefault());
addEventListener("drop", (e) => {
  e.preventDefault();
  const at = e.target.closest?.(".row")?.querySelector("[data-lane]");
  if (at) choose(Number(at.dataset.lane));
  if (node) loadFile(e.dataTransfer.files[0]);
});

/* Kits */

const allKits = () => [...Object.keys(KITS), ...Object.keys(yours).filter((n) => !(n in KITS))];
function loadKit(name) {
  edit(null, () => {
    beat = yours[name] ? structuredClone(yours[name]) : fresh(name);
    asLoaded = structuredClone(beat);
    ui.pattern = ui.page = 0;
    ui.chosen = beat.lanes[0].id;
    ui.cursor = [ui.chosen, 0];
  });
  post({ k: "pattern", index: 0 });
  post({ k: "watch", lane: ui.chosen });
}
const stepKit = (by) => {
  const names = allKits();
  loadKit(names[(Math.max(0, names.indexOf(beat.kit)) + by + names.length) % names.length]);
};
$("kit-prev").onclick = () => stepKit(-1);
$("kit-next").onclick = () => stepKit(1);
$("kit-name").onclick = (e) => {
  ui.only = "";
  const items = () => allKits().map((name) => {
    const kit = yours[name] ?? KITS[name]();
    return { name, yours: name in yours, note: `${kit.bpm} BPM`, tags: [name in yours ? "Yours" : "Built in"] };
  });
  browser({ label: "kits", items, current: (i) => i.name === beat.kit, pick: (i) => loadKit(i.name), opener: e.currentTarget,
    remove: (i) => { delete yours[i.name]; store.set("kits", yours); } });
};
$("kit-save").onclick = (e) => {
  const opener = e.currentTarget;
  const note = el("p", { class: "note", "aria-live": "polite" });
  const submit = el("button", { type: "submit", class: "solid" });
  const field = el("input", { value: beat.kit, maxlength: 64, autocomplete: "off", "aria-label": "Name", oninput: () => check() });
  const check = () => {
    const name = field.value.trim();
    const wrong = name ? "" : "Give the kit a name.";
    const taken = name in yours || name in KITS;
    note.textContent = wrong || (!taken ? "A new kit." : name in yours ? `Replaces your kit “${name}”.` : `Replaces the built-in “${name}”. Deleting yours brings it back.`);
    note.className = `note ${wrong ? "wrong" : taken ? "warn" : ""}`;
    submit.textContent = taken ? "Replace" : "Save";
    submit.disabled = Boolean(wrong);
  };
  const form = el("form", { class: "panel", role: "dialog", "aria-label": "Save kit",
    onsubmit: (ev) => {
      ev.preventDefault();
      const name = field.value.trim();
      if (!name) return;
      beat.kit = name;
      yours[name] = structuredClone(beat);
      asLoaded = structuredClone(beat);
      store.set("kits", yours);
      closePanel();
      changed();
      say(`Saved “${name}”`);
    } },
    el("div", { class: "panel-head" }, el("h2", {}, "Save kit"), el("button", { type: "button", class: "quiet", "aria-label": "Close", onclick: () => shut(true) }, icon("close"))),
    field, note, submit);
  check();
  openPanel(form, opener);
  if (matchMedia("(pointer: fine)").matches) field.select();
};

/* ---- Files out */

function download(name, bytes, type) {
  const url = URL.createObjectURL(new Blob([bytes], { type }));
  el("a", { href: url, download: name }).click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
const fileName = (end) => `${beat.kit} ${PATTERNS[ui.pattern]}.${end}`.replace(/[\\/:*?"<>|]/g, "");

async function exportWav() {
  if (!node) return;
  if (!context.audioWorklet) return complain("This address cannot export; open the file from disk or over https.");
  $("wav").disabled = true;
  say("Rendering…");
  try {
    const rate = context.sampleRate;
    const seconds = (here().length * 2 * 15) / beat.bpm + 1.5;
    const offline = new OfflineAudioContext(2, Math.ceil(seconds * rate), rate);
    await addEngine(offline);
    const player = new AudioWorkletNode(offline, "tern-drums", options({ beat: { ...beat, metronome: false }, render: { pattern: ui.pattern, loops: 2 } }));
    player.connect(offline.destination);
    const audio = await offline.startRendering();
    const frames = audio.length;
    const view = new DataView(new ArrayBuffer(44 + frames * 4));
    const text = (at, s) => [...s].forEach((c, i) => view.setUint8(at + i, c.charCodeAt(0)));
    text(0, "RIFF"); view.setUint32(4, 36 + frames * 4, true); text(8, "WAVEfmt ");
    view.setUint32(16, 16, true); view.setUint16(20, 1, true); view.setUint16(22, 2, true);
    view.setUint32(24, rate, true); view.setUint32(28, rate * 4, true); view.setUint16(32, 4, true); view.setUint16(34, 16, true);
    text(36, "data"); view.setUint32(40, frames * 4, true);
    const [left, right] = [audio.getChannelData(0), audio.getChannelData(1)];
    let peak = 0;
    for (let i = 0; i < frames; i += 1) {
      peak = Math.max(peak, Math.abs(left[i]), Math.abs(right[i]));
      view.setInt16(44 + i * 4, clamp(left[i], -1, 1) * 32767, true);
      view.setInt16(46 + i * 4, clamp(right[i], -1, 1) * 32767, true);
    }
    window.lastRender = { seconds: frames / rate, peak };
    download(fileName("wav"), view.buffer, "audio/wav");
    say(`Saved ${fileName("wav")}`);
  } catch (error) {
    complain(`Could not render: ${error.message}`);
  }
  $("wav").disabled = false;
}

/** Sample lanes go to channel 10 from note 36 up; each Tern lane has a channel of its own. */
function exportMidi() {
  const events = [];
  let channel = 0;
  beat.lanes.forEach((l, index) => {
    const to = l.type === "tern" ? channel++ : 9;
    cellsOf(l.id).slice(0, here().length).forEach((c, step) => {
      if (!c) return;
      const note = l.type === "tern" ? clamp(l.note + l.tune + c.p, 0, 127) : 36 + index;
      const length = Math.max(1, Math.round((l.type === "tern" ? l.gate : 1) * 120));
      events.push([step * 120, 0x90 | to, note, Math.round(c.v * 127)], [step * 120 + length, 0x80 | to, note, 0]);
    });
  });
  events.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const long = (n) => (n > 127 ? [...long(n >> 7).map((b) => b | 128), n & 127] : [n]);
  const tempo = Math.round(60000000 / beat.bpm);
  const track = [0, 0xff, 0x51, 3, (tempo >> 16) & 255, (tempo >> 8) & 255, tempo & 255];
  let at = 0;
  for (const [when, ...bytes] of events) {
    track.push(...long(when - at), ...bytes);
    at = when;
  }
  track.push(0, 0xff, 0x2f, 0);
  const size = track.length;
  download(fileName("mid"), new Uint8Array([77, 84, 104, 100, 0, 0, 0, 6, 0, 0, 0, 1, 1, 224, 77, 84, 114, 107,
    (size >> 24) & 255, (size >> 16) & 255, (size >> 8) & 255, size & 255, ...track]), "audio/midi");
}

/* ---- Painting the whole page. Cheap enough to do on every edit but while a knob is turning. */

function status() {
  const l = chosen();
  const hits = cellsOf(l.id).slice(0, here().length).filter(Boolean).length;
  say(`${ui.recording ? "Recording. " : ""}${l.name}: ${l.sound}, ${hits} step${hits === 1 ? "" : "s"}`);
}

function paint() {
  const focus = document.activeElement;
  const cell = focus?.classList?.contains("cell");
  header();
  patterns();
  // A slider or a knob in use is left where it is.
  if (!(focus?.type === "range" && $("grid").contains(focus) && $("studio").dataset.view === "mix")) grid();
  lanebar();
  pads();
  if (!knobHeld && !$("inspector").contains(document.activeElement)) inspector();
  else if (!knobHeld && !focus.classList.contains("knob")) inspector();
  if (cell) document.querySelector(`.cell[data-lane="${ui.cursor[0]}"][data-step="${ui.cursor[1]}"]`)?.focus({ preventScroll: true });
  status();
  playhead();
}

function playhead() {
  for (const node of document.querySelectorAll(".here:not(.pages button)")) node.classList.remove("here");
  const on = ui.playing && ui.step >= 0;
  if (on) {
    for (const node of document.querySelectorAll(`.cell[data-step="${ui.step}"], [data-col="${ui.step}"]`)) node.classList.add("here");
  }
  [...$("pages").children].forEach((b, i) => b.classList.toggle("here", on && Math.floor(ui.step / 16) === i));
  if (!ui.playing) header();
}

/* ---- Wiring */

$("kit-prev").append(icon("back"));
$("kit-next").append(icon("next"));
$("kit-save").append(icon("save"));
$("record").append(icon("record"));
$("metronome").append(icon("metronome"));
$("undo").append(icon("undo"));
$("redo").append(icon("redo"));
$("start").onclick = start;
$("play").onclick = toggle;
$("record").onclick = record;
$("metronome").onclick = () => { ui.metronome = !ui.metronome; send(); header(); };
$("undo").onclick = undo;
$("redo").onclick = redo;
$("follow").onclick = () => { ui.follow = !ui.follow; patterns(); };
$("steps").onchange = (e) => {
  const length = Number(e.target.value);
  e.target.blur();
  edit(null, () => (here().length = length));
};
function doubled() {
  if (here().length === 64) return complain("64 steps is the most a pattern holds.");
  edit(null, () => {
    const p = here();
    for (const cells of Object.values(p.steps)) {
      for (let i = 0; i < p.length; i += 1) cells[p.length + i] = cells[i] && { ...cells[i] };
    }
    p.length *= 2;
  });
}
const copy = () => { ui.clip = structuredClone(cellsOf(chosen().id)); patterns(); say(`Copied ${chosen().name}`); };
const paste = () => ui.clip && edit(null, () => (here().steps[chosen().id] = structuredClone(ui.clip)));
const clear = (all) => edit(null, () => {
  if (all) here().steps = {};
  else delete here().steps[chosen().id];
});
$("double").onclick = doubled;
$("copy").onclick = copy;
$("paste").onclick = paste;
$("clear").onclick = (e) => clear(e.shiftKey);
$("wav").onclick = exportWav;
$("mid").onclick = exportMidi;
$("keys").onclick = () => {
  const on = $("studio").classList.toggle("showpads");
  $("keys").setAttribute("aria-expanded", on);
  $("keys").textContent = on ? "Hide pads" : "Show pads";
};
for (const button of $("views").children) {
  button.onclick = () => {
    $("studio").dataset.view = button.dataset.view;
    for (const b of $("views").children) b.setAttribute("aria-pressed", b === button);
    paint();
  };
}
for (const [id, min, max] of [["bpm", 40, 240], ["swing", 50, 75]]) {
  const field = $(id);
  const set = (to) => {
    if (Number.isFinite(to)) edit(`${id} typed`, () => (beat[id] = clamp(Math.round(to * 10) / 10, min, max)));
    settle();
    field.value = beat[id];
  };
  field.onfocus = () => field.select();
  field.onchange = () => set(parseFloat(field.value));
  field.onkeydown = (e) => {
    if (e.key === "Enter") field.blur();
    else if (e.key === "Escape") { field.value = beat[id]; field.blur(); }
    else if (e.key === "ArrowUp" || e.key === "ArrowDown") { set(beat[id] + (e.key === "ArrowUp" ? 1 : -1)); e.preventDefault(); }
  };
}

$("midi").onclick = async () => {
  try {
    const access = await navigator.requestMIDIAccess();
    const wire = () => {
      for (const input of access.inputs.values()) {
        input.onmidimessage = ({ data: [status, note, velocity] }) => {
          const l = beat.lanes[note - 36];
          if ((status & 0xf0) === 0x90 && velocity && l) strike(l.id, velocity / 127);
        };
      }
      say(access.inputs.size ? `MIDI: ${[...access.inputs.values()].map((i) => i.name).join(", ")}` : "No MIDI keyboard found.");
    };
    access.onstatechange = wire;
    wire();
  } catch {
    complain("This browser would not give access to MIDI.");
  }
};

// Space plays wherever the focus is but in a field, or on a button reached with Tab.
let tabbed = false;
addEventListener("pointerdown", () => (tabbed = false), true);
const PAD_KEYS = ["KeyA", "KeyS", "KeyD", "KeyF", "KeyG", "KeyH", "KeyJ", "KeyK"];
addEventListener("keydown", (e) => {
  if (e.key === "Tab") tabbed = true;
  if (e.key === "Escape") {
    hideTip();
    if (shut) return shut(true);
    if ($("padroom").classList.contains("full")) return fullscreen(false);
  }
  const target = e.target;
  const field = (target.tagName === "INPUT" && target.type !== "range") || target.tagName === "SELECT";
  if (field || !node || shut) return;
  const command = e.ctrlKey || e.metaKey;
  const key = e.key.toLowerCase();
  const inGrid = target.classList?.contains("cell");
  const digit = /^Digit([1-8])$/.exec(e.code)?.[1];
  if (command && (key === "z" || key === "y")) (key === "y" || e.shiftKey ? redo : undo)();
  else if (command && key === "c") copy();
  else if (command && key === "v") paste();
  else if (command && key === "d") doubled();
  else if (command && (key === "delete" || key === "backspace")) clear(e.shiftKey);
  else if (command || e.altKey) return;
  else if (key === " " && !(tabbed && target.tagName === "BUTTON")) { if (!e.repeat) toggle(); }
  else if (key === "r" && !e.repeat) record();
  else if (key === "m" && !e.repeat) $("metronome").click();
  else if (digit && e.shiftKey) { if (digit <= 4) goPattern(digit - 1); }
  else if (digit || PAD_KEYS.includes(e.code)) {
    const l = beat.lanes[digit ? digit - 1 : PAD_KEYS.indexOf(e.code)];
    if (l && !e.repeat) strike(l.id);
  } else if (key === "pageup" || key === "pagedown") {
    const at = beat.lanes.findIndex((l) => l.id === ui.chosen) + (key === "pageup" ? -1 : 1);
    if (beat.lanes[at]) choose(beat.lanes[at].id);
  } else if (inGrid && ["arrowleft", "arrowright", "arrowup", "arrowdown", "home", "end"].includes(key)) {
    const perRow = getComputedStyle(target.parentElement).gridTemplateColumns.split(" ").length === 4 ? 4 : 0;
    let [id, step] = ui.cursor;
    let at = beat.lanes.findIndex((l) => l.id === id);
    if (key === "arrowleft") step -= 1;
    if (key === "arrowright") step += 1;
    if (key === "home") step = 0;
    if (key === "end") step = here().length - 1;
    const down = key === "arrowdown" ? 1 : key === "arrowup" ? -1 : 0;
    if (perRow) step += down * perRow;
    else at = clamp(at + down, 0, beat.lanes.length - 1);
    step = clamp(step, 0, here().length - 1);
    ui.cursor = [beat.lanes[at].id, step];
    ui.page = Math.floor(step / 16);
    ui.chosen = beat.lanes[at].id;
    post({ k: "watch", lane: ui.chosen });
    paint();
    document.querySelector(`.cell[data-lane="${ui.chosen}"][data-step="${step}"]`)?.focus();
  } else if (inGrid && (key === "delete" || key === "backspace")) setCell(...ui.cursor, null, null);
  else if (inGrid && (key === "+" || key === "=" || key === "-")) {
    const cell = cellsOf(ui.cursor[0])[ui.cursor[1]];
    if (cell) setCell(...ui.cursor, { ...cell, v: clamp(cell.v + (key === "-" ? -0.05 : 0.05), 0.05, 1) }, `key ${ui.cursor}`);
  } else if (inGrid && key === "e") stepEditor(...ui.cursor);
  else return;
  e.preventDefault();
});
// A clicked button would still answer to Space when it is let go.
addEventListener("keyup", (e) => {
  if (e.key === " " && !tabbed && e.target.tagName === "BUTTON") e.preventDefault();
});

paint();
