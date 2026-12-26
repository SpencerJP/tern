// The picture of the keyboard on screen: ivory keys with a roll above them, in which what is
// played rises. The keys that take the fingers are buttons laid over this (see Piano.tsx), placed
// by the same `arrange`.

import { clock, held, history, onNotes } from "./notes";

const NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
/** How many white keys are below each semitone of an octave. A black key counts the one before it. */
const WHITES = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];
/** One colour for each note of the octave. */
const COLOURS = [
  "#ff7f66",
  "#ff9a5c",
  "#ffb454",
  "#f4d35e",
  "#b6e36a",
  "#5fe0a8",
  "#45d6dc",
  "#6db3ff",
  "#8f9dff",
  "#c795ff",
  "#e895e8",
  "#ff9ccb",
];
const colour = (note: number) => COLOURS[note % 12]!;
export const noteName = (note: number) => `${NAMES[note % 12]}${Math.floor(note / 12) - 1}`;
export const isBlack = (note: number) => NAMES[note % 12]!.endsWith("#");

export type Key = { note: number; black: boolean; x: number; y: number; w: number; h: number };
/** One keyboard with its roll, which is the space from `top` down to the keys at `y`. */
export type Row = { top: number; x: number; y: number; w: number; h: number; shown: number; keys: Key[] };

/** Where everything goes. `view` is the octave at the left end, and lies between two whole numbers
 * while the keys are sliding. */
export function arrange(width: number, height: number, view: number, full: boolean): Row[] {
  // Full screen on an upright phone: two rows of one octave, the higher one on top.
  const tall = full && height > width;
  // Two octaves where the keys stay wide enough for a finger, and the C that closes them.
  const count = !tall && width >= 560 ? 25 : 13;
  const offsets = tall ? [12, 0] : [0];
  const shown = count === 25 ? 15 : 8;
  const moving = view !== Math.round(view);
  const rowH = height / offsets.length;
  const pad = 8;
  return offsets.map((offset, index) => {
    const top = index * rowH;
    // Docked, the keys matter more than the roll: about 40 to 60.
    const head = Math.round(rowH * (full ? 0.54 : 0.38)) + 4;
    const row: Row = { top, x: pad, y: top + head, w: width - pad * 2, h: rowH - head - 6, shown, keys: [] };
    const white = row.w / shown;
    // Positions are counted in white keys from the lowest C there is.
    const origin = (view + 1) * 7 + (offset / 12) * 7;
    const first = 12 * (Math.floor(view) + 1) + offset - (moving ? 2 : 0);
    const last = first + count + (moving ? 16 : 0);
    for (let note = first; note < last; note++) {
      const black = isBlack(note);
      const at = Math.floor(note / 12) * 7 + WHITES[note % 12]! - origin;
      const x = row.x + at * white - (black ? white * 0.31 : 0);
      const w = black ? white * 0.62 : white;
      if (moving && (x + w <= row.x + 0.5 || x >= row.x + row.w - 0.5)) continue;
      row.keys.push({ note, black, x, y: row.y, w, h: black ? row.h * 0.6 : row.h });
    }
    return row;
  });
}

/* ---- Whether the octave change slides or jumps. */

const SLIDE_MS = 420;
/** Set once a slide has stuttered on this device. */
let slow = false;

const still = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Phones and weak machines jump: drawing every key again each frame is not worth it there. */
function canSlide() {
  const phone = window.matchMedia("(pointer: coarse)").matches && Math.min(screen.width, screen.height) < 600;
  const memory = (navigator as { deviceMemory?: number }).deviceMemory ?? 8;
  return !slow && !still() && !phone && navigator.hardwareConcurrency > 4 && memory >= 4;
}

/* ---- Drawing. */

type Context = CanvasRenderingContext2D;
type Stops = [number, string][];

const clamp = (v: number, low: number, high: number) => Math.min(high, Math.max(low, v));

function mix(a: string, b: string, t: number) {
  const parts = (c: string) => [1, 3, 5].map((n) => parseInt(c.slice(n, n + 2), 16));
  const to = parts(b);
  return `#${parts(a)
    .map((v, n) => Math.round(v + (to[n]! - v) * clamp(t, 0, 1)).toString(16).padStart(2, "0"))
    .join("")}`;
}

function down(c: Context, from: number, to: number, stops: Stops) {
  const gradient = c.createLinearGradient(0, from, 0, to);
  for (const [at, value] of stops) gradient.addColorStop(at, value);
  return gradient;
}

/** A box with rounded corners, the top ones less so. */
function box(c: Context, x: number, y: number, w: number, h: number, r: number, top = 0) {
  c.beginPath();
  c.roundRect(x, y, Math.max(0, w), Math.max(0, h), [top, top, r, r]);
}

function glow(c: Context, x: number, y: number, r: number, value: string, alpha: number) {
  if (alpha <= 0.01 || r <= 0) return;
  const gradient = c.createRadialGradient(x, y, 0, x, y, r);
  gradient.addColorStop(0, value);
  gradient.addColorStop(1, `${value}00`);
  c.save();
  c.globalAlpha = alpha;
  c.globalCompositeOperation = "lighter";
  c.fillStyle = gradient;
  c.fillRect(x - r, y - r, r * 2, r * 2);
  c.restore();
}

/** How fast the roll rises, in pixels a second. */
const speedOf = (row: Row) => Math.max(45, (row.y - row.top) * 0.55);

function drawKeys(c: Context, row: Row, pressed: (note: number) => number) {
  const { x, y, w, h } = row;
  c.fillStyle = "#000";
  c.fillRect(x, y, w, h);
  for (const key of row.keys.filter((k) => !k.black)) {
    const p = pressed(key.note);
    const travel = p * h * 0.035;
    const lip = h * 0.075 * (1 - p * 0.65);
    box(c, key.x + 1, y, key.w - 2, h - lip + travel, 5);
    c.fillStyle = down(c, y, y + h, [
      [0, "#c9c3b6"],
      [0.12, "#f2eee4"],
      [1, "#fffdf6"],
    ]);
    c.fill();
    if (p > 0.02) {
      c.save();
      c.globalAlpha = p;
      c.fillStyle = down(c, y, y + h, [
        [0, `${colour(key.note)}30`],
        [1, `${colour(key.note)}b0`],
      ]);
      c.fill();
      c.restore();
    }
    box(c, key.x + 1, y + h - lip + travel - 3, key.w - 2, lip + 1, 5);
    c.fillStyle = mix("#9d9587", colour(key.note), p * 0.45);
    c.fill();
    if (key.note % 12 === 0) {
      c.fillStyle = "#5d574d";
      c.font = "600 11px system-ui";
      c.textAlign = "center";
      c.fillText(noteName(key.note), key.x + key.w / 2, y + h - lip - 8 + travel);
    }
  }
  for (const key of row.keys.filter((k) => k.black)) {
    const p = pressed(key.note);
    const lift = 1 - p * 0.7;
    const face = key.h * 0.09 * lift + 2;
    c.save();
    c.shadowColor = "rgba(0,0,0,.55)";
    c.shadowBlur = 10;
    c.shadowOffsetX = 4 * lift;
    c.shadowOffsetY = 7 * lift;
    box(c, key.x, y, key.w, key.h, 5);
    c.fillStyle = "#08080a";
    c.fill();
    c.restore();
    box(c, key.x + 2, y, key.w - 4, key.h - face, 4);
    const side = c.createLinearGradient(key.x, 0, key.x + key.w, 0);
    side.addColorStop(0, "#34343c");
    side.addColorStop(0.45, "#17171c");
    side.addColorStop(1, "#0b0b0e");
    c.fillStyle = side;
    c.fill();
    if (p > 0.02) {
      c.save();
      c.globalAlpha = p;
      c.fillStyle = down(c, y, y + key.h, [
        [0, `${colour(key.note)}40`],
        [1, `${colour(key.note)}ee`],
      ]);
      c.fill();
      c.restore();
    }
    box(c, key.x + 4, y + key.h - face - key.h * 0.18, key.w - 8, key.h * 0.18, 4);
    c.fillStyle = down(c, y + key.h * 0.7, y + key.h - face, [
      [0, "#ffffff00"],
      [1, "#ffffff2a"],
    ]);
    c.fill();
  }
  c.fillStyle = down(c, y, y + 14, [
    [0, "#000a"],
    [1, "#0000"],
  ]);
  c.fillRect(x, y, w, 14);
}

type Ring = { note: number; life: number };

function drawRow(c: Context, row: Row, pressed: (note: number) => number, rose: number) {
  const { x, y, w, top } = row;
  const room = y - top;
  const speed = speedOf(row);
  const now = clock();
  const keys = new Map(row.keys.map((k) => [k.note, k]));

  c.save();
  // Keys slide in and out at the sides.
  c.beginPath();
  c.rect(x, top, w, room + row.h + 12);
  c.clip();

  // A lane for each key, and lines that rise with the notes.
  for (const key of row.keys) {
    if (key.black) {
      c.fillStyle = "#00000055";
      c.fillRect(key.x, top, key.w, room);
    } else {
      c.fillStyle = key.note % 12 === 0 ? "#ffffff1c" : "#ffffff08";
      c.fillRect(key.x, top, 1, room);
    }
  }
  c.fillStyle = "#ffffff10";
  for (let s = (rose * speed) % (speed * 0.5); s < room; s += speed * 0.5) c.fillRect(x, y - s, w, 1);

  for (const key of row.keys) {
    const p = pressed(key.note);
    if (p <= 0.02) continue;
    c.save();
    c.globalCompositeOperation = "lighter";
    c.globalAlpha = p * 0.3;
    c.fillStyle = down(c, y, top, [
      [0, `${colour(key.note)}aa`],
      [1, `${colour(key.note)}00`],
    ]);
    c.fillRect(key.x + 3, top, key.w - 6, room);
    c.restore();
  }

  // The notes still in the air.
  c.save();
  c.beginPath();
  c.rect(x, top, w, room);
  c.clip();
  for (const sounding of history) {
    const key = keys.get(sounding.note);
    if (!key) continue;
    const tail = y - (sounding.off === null ? 0 : (now - sounding.off) * speed);
    if (tail < top) continue;
    const head = Math.min(tail - 6, y - (now - sounding.on) * speed);
    const wide = key.black ? key.w * 0.9 : key.w * 0.68;
    const middle = key.x + key.w / 2;
    box(c, middle - wide / 2, head, wide, tail - head, 5, 5);
    c.fillStyle = mix("#1d2028", colour(sounding.note), 0.45 + sounding.velocity * 0.55);
    c.fill();
    c.strokeStyle = colour(sounding.note);
    c.lineWidth = 1.5;
    c.stroke();
    if (tail - head > 16 && wide > 17) {
      c.fillStyle = "#14161b";
      c.font = "700 10px system-ui";
      c.textAlign = "center";
      c.fillText(NAMES[sounding.note % 12]!, middle, Math.min(tail, y) - 5);
    }
  }
  c.restore();
  c.fillStyle = down(c, top, top + room * 0.45, [
    [0, "rgba(13,15,19,1)"],
    [1, "rgba(13,15,19,0)"],
  ]);
  c.fillRect(x, top, w, room * 0.45);

  drawKeys(c, row, pressed);

  // A strip of light where the keys meet the roll, in each sounding note's colour.
  c.save();
  c.shadowColor = "#45d6dc";
  c.shadowBlur = 12;
  c.fillStyle = "#c9fbff";
  c.fillRect(x, y - 3, w, 2);
  c.restore();
  for (const key of row.keys) {
    const p = pressed(key.note);
    if (p <= 0.02) continue;
    c.save();
    c.globalAlpha = p;
    c.shadowColor = colour(key.note);
    c.shadowBlur = 14;
    c.fillStyle = colour(key.note);
    c.fillRect(key.x + 2, y - 5, key.w - 4, 5);
    c.restore();
    glow(c, key.x + key.w / 2, y, key.w * 1.2, colour(key.note), p * 0.5);
  }
  c.restore();
}

/** Draws on one canvas, and only while something on it is moving. */
export function rollOn(canvas: HTMLCanvasElement, octave: number) {
  let width = 0;
  let height = 0;
  let full = false;
  let view = octave;
  let slide: { from: number; to: number; start: number; frames: number } | null = null;
  let frame = 0;
  let last = 0;
  /** Seconds the lines behind the notes have risen for. */
  let rose = 0;
  const pressed = new Map<number, number>();
  let rings: Ring[] = [];

  const wake = () => {
    if (!frame) frame = requestAnimationFrame(draw);
  };

  function draw(time: number) {
    frame = 0;
    const c = canvas.getContext("2d");
    if (!c || !width) return;
    const dt = last ? clamp((time - last) / 1000, 0, 0.033) : 0.016;
    last = time;
    rose += dt;

    let u = 1;
    if (slide) {
      u = clamp((performance.now() - slide.start) / SLIDE_MS, 0, 1);
      slide.frames += 1;
      const eased = u < 0.5 ? 4 * u ** 3 : 1 - (-2 * u + 2) ** 3 / 2;
      view = u < 1 ? slide.from + (slide.to - slide.from) * eased : slide.to;
    }
    const rows = arrange(width, height, view, full);

    let moving = false;
    for (const note of new Set([...pressed.keys(), ...held.keys()])) {
      const target = held.has(note) ? 1 : 0;
      const p = pressed.get(note) ?? 0;
      const next = p + (target - p) * Math.min(1, dt * (target ? 38 : 14));
      if (!target && next < 0.01) pressed.delete(note);
      else pressed.set(note, next);
      moving = true;
    }
    rings = rings.filter((ring) => (ring.life -= dt * 1.7) > 0);

    const ratio = Math.min(2, window.devicePixelRatio || 1);
    c.setTransform(ratio, 0, 0, ratio, 0, 0);
    c.fillStyle = down(c, 0, height, [
      [0, "#0d0f13"],
      [1, "#14161b"],
    ]);
    c.fillRect(0, 0, width, height);
    for (const row of rows) {
      drawRow(c, row, (note) => pressed.get(note) ?? 0, rose);
      c.save();
      c.globalCompositeOperation = "lighter";
      c.lineWidth = 2;
      for (const ring of rings) {
        const key = row.keys.find((k) => k.note === ring.note);
        if (!key) continue;
        const grown = 1 - ring.life;
        c.globalAlpha = ring.life;
        c.strokeStyle = colour(ring.note);
        c.beginPath();
        c.ellipse(key.x + key.w / 2, row.y - 2, grown * 110, grown * 20, 0, 0, Math.PI * 2);
        c.stroke();
      }
      c.restore();
      if (slide) {
        const room = row.y - row.top;
        c.globalAlpha = Math.sin(Math.PI * u) * 0.8;
        c.fillStyle = "#eceef3";
        c.font = `700 ${Math.min(40, room * 0.45)}px system-ui`;
        c.textAlign = "center";
        c.fillText(`Octave ${slide.to}`, row.x + row.w / 2, row.top + room * 0.65);
        c.globalAlpha = 1;
      }
    }

    if (slide && u >= 1) {
      // A device that cannot keep up jumps from now on. A hidden page draws rarely anyway.
      if (!document.hidden && SLIDE_MS / slide.frames > 30) slow = true;
      slide = null;
    }
    const now = clock();
    const airborne = rows.some((row) =>
      history.some((s) => s.off === null || (now - s.off) * speedOf(row) < row.y - row.top),
    );
    if (moving || airborne || rings.length || slide) wake();
    else last = 0;
  }

  const stopListening = onNotes((struck) => {
    if (struck && !still()) rings.push({ note: struck.note, life: 1 });
    wake();
  });

  return {
    resize(w: number, h: number, isFull: boolean) {
      width = w;
      height = h;
      full = isFull;
      const ratio = Math.min(2, window.devicePixelRatio || 1);
      canvas.width = w * ratio;
      canvas.height = h * ratio;
      wake();
    },
    go(target: number) {
      if (target === (slide?.to ?? view)) return;
      if (canSlide()) slide = { from: view, to: target, start: performance.now(), frames: 0 };
      else {
        slide = null;
        view = target;
      }
      wake();
    },
    stop() {
      stopListening();
      cancelAnimationFrame(frame);
      frame = 0;
    },
  };
}
