// The picture of the keyboard on screen: ivory keys with a roll above them, in which what is
// played rises, seen from a little in front. The keys that take the fingers are buttons laid over
// this (see Piano.tsx), placed by the same `arrange` and shaped by the same `outline`.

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

/* ---- The view. `arrange` lays everything out flat, and this is how that is seen. */

/** How much narrower the back of the keys looks than the front. The roll above goes on narrowing. */
const LEAN = 0.042;
/** A black key's top stands above the white keys, so it looks this much further out. */
const RAISED = 1.0105;

export type Point = [number, number];

/** Where a point of the flat layout is seen. Only across: straight lines stay straight, and the
 * front of the keys keeps the whole width. */
function seen(row: Row, x: number, y: number, raised = false): Point {
  const far = (row.y + row.h - y) / row.h;
  const scale = (1 - LEAN * far) * (raised ? RAISED : 1);
  const middle = row.x + row.w / 2;
  return [middle + (x - middle) * scale, y];
}

/** A flat rectangle, as seen. */
const quad = (row: Row, left: number, right: number, from: number, to: number, raised = false) => [
  seen(row, left, from, raised),
  seen(row, right, from, raised),
  seen(row, right, to, raised),
  seen(row, left, to, raised),
];

/** How tall the front of a black key looks. */
const riseOf = (key: Key) => Math.min(10, key.h * 0.07);

/** The part of a key a finger can see. */
export function outline(row: Row, key: Key): Point[] {
  const end = key.y + key.h;
  if (!key.black) return quad(row, key.x, key.x + key.w, key.y, end);
  const front = end - riseOf(key);
  return [
    seen(row, key.x, key.y, true),
    seen(row, key.x + key.w, key.y, true),
    seen(row, key.x + key.w, front, true),
    seen(row, key.x + key.w, end),
    seen(row, key.x, end),
    seen(row, key.x, front, true),
  ];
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

/** A path round some points, each corner rounded by its own radius. */
function shape(c: Context, points: Point[], radii: number[] = []) {
  const last = points[points.length - 1]!;
  c.beginPath();
  c.moveTo((last[0] + points[0]![0]) / 2, (last[1] + points[0]![1]) / 2);
  points.forEach(([x, y], n) => {
    const next = points[(n + 1) % points.length]!;
    c.arcTo(x, y, next[0], next[1], radii[n] ?? 0);
  });
  c.closePath();
}

function fill(c: Context, points: Point[], style: string | CanvasGradient, radii?: number[]) {
  shape(c, points, radii);
  c.fillStyle = style;
  c.fill();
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
  const middle = x + w / 2;
  fill(c, quad(row, x, x + w, y, y + h), "#000");
  for (const key of row.keys.filter((k) => !k.black)) {
    const p = pressed(key.note);
    const travel = p * h * 0.035;
    const lip = h * 0.086 * (1 - p * 0.65);
    const edge = y + h - lip + travel;
    fill(
      c,
      quad(row, key.x + 1, key.x + key.w - 1, y, edge),
      down(c, y, y + h, [
        [0, "#c9c3b6"],
        [0.12, "#f2eee4"],
        [1, "#fffdf6"],
      ]),
      [0, 0, 4, 4],
    );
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
    // The front of the key.
    fill(
      c,
      quad(row, key.x + 1, key.x + key.w - 1, edge - 2, y + h - 1 + travel),
      down(c, edge, edge + lip, [
        [0, mix("#b4ac9e", colour(key.note), p * 0.45)],
        [1, mix("#7d766a", colour(key.note), p * 0.45)],
      ]),
      [0, 0, 5, 5],
    );
    if (key.note % 12 === 0) {
      c.fillStyle = "#5d574d";
      c.font = '600 11px "IBM Plex Sans", system-ui';
      c.textAlign = "center";
      c.fillText(noteName(key.note), seen(row, key.x + key.w / 2, edge)[0], edge - 8);
    }
  }
  for (const key of row.keys.filter((k) => k.black)) {
    const p = pressed(key.note);
    const lift = 1 - p * 0.7;
    const left = key.x;
    const right = key.x + key.w;
    const end = y + key.h;
    const front = end - riseOf(key) * lift - 1;
    c.save();
    c.shadowColor = "rgba(0,0,0,.55)";
    c.shadowBlur = 10;
    c.shadowOffsetX = 3 * lift;
    c.shadowOffsetY = 7 * lift;
    fill(c, quad(row, left, right, y, end), "#08080a", [0, 0, 4, 4]);
    c.restore();
    // The side that faces the middle, which is where we look from.
    const flank = left + key.w / 2 < middle ? right : left;
    fill(
      c,
      [
        seen(row, flank, y, true),
        seen(row, flank, front, true),
        seen(row, flank, end),
        seen(row, flank, y),
      ],
      "#2b2b33",
    );
    fill(
      c,
      [
        seen(row, left, front, true),
        seen(row, right, front, true),
        seen(row, right, end),
        seen(row, left, end),
      ],
      down(c, front, end, [
        [0, mix("#4a4a55", colour(key.note), p * 0.6)],
        [1, mix("#1b1b21", colour(key.note), p * 0.4)],
      ]),
      [0, 0, 3, 3],
    );
    const face = quad(row, left + 1, right - 1, y, front, true);
    const side = c.createLinearGradient(key.x, 0, right, 0);
    side.addColorStop(0, "#2c2c34");
    side.addColorStop(0.45, "#17171c");
    side.addColorStop(1, "#0b0b0e");
    fill(c, face, side, [0, 0, 4, 4]);
    if (p > 0.02) {
      c.save();
      c.globalAlpha = p;
      c.fillStyle = down(c, y, end, [
        [0, `${colour(key.note)}40`],
        [1, `${colour(key.note)}ee`],
      ]);
      c.fill();
      c.restore();
    }
    c.fillStyle = down(c, y + key.h * 0.7, front, [
      [0, "#ffffff00"],
      [1, "#ffffff1f"],
    ]);
    c.fill();
  }
  fill(
    c,
    quad(row, x, x + w, y, y + 14),
    down(c, y, y + 14, [
      [0, "#000a"],
      [1, "#0000"],
    ]),
  );
}

/** Cuts the picture's corners to the shape of the box it lies in. Done here and not by the page,
 * which would clip the whole picture again on every frame. */
function roundOff(c: Context, width: number, height: number, radius: number) {
  if (!radius) return;
  c.save();
  c.globalCompositeOperation = "destination-out";
  c.beginPath();
  c.rect(0, 0, width, height);
  c.roundRect(0, 0, width, height, radius);
  c.fill("evenodd");
  c.restore();
}

/** A lane above each key, up which its notes rise. */
function drawLanes(c: Context, row: Row) {
  for (const key of row.keys) {
    if (key.black) fill(c, quad(row, key.x, key.x + key.w, row.top, row.y), "#00000055");
    else {
      const line = key.note % 12 === 0 ? "#ffffff1c" : "#ffffff08";
      fill(c, quad(row, key.x, key.x + 1, row.top, row.y), line);
    }
  }
}

/** A strip of light where the keys meet the roll. It lies over the keys. */
function drawStrip(c: Context, row: Row) {
  c.save();
  c.shadowColor = "#45d6dc";
  c.shadowBlur = 12;
  fill(c, quad(row, row.x, row.x + row.w, row.y - 3, row.y - 1), "#c9fbff");
  c.restore();
}

function drawBackground(c: Context, width: number, height: number) {
  c.fillStyle = down(c, 0, height, [
    [0, "#0d0f13"],
    [1, "#14161b"],
  ]);
  c.fillRect(0, 0, width, height);
}

/* ---- Most of the picture stays as it is while notes are played. Where the graphics card does not
 * help, drawing all of it on every frame is slow, so those parts are drawn once, each on a canvas
 * of its own, and copied from there. While the keys slide, everything moves and nothing is kept. */

/** Keeps what follows inside the row, whose sides slant in like the keys'. */
function clipToRow(c: Context, row: Row) {
  shape(c, quad(row, row.x, row.x + row.w, row.top, row.y + row.h + 12));
  c.clip();
}

type Layers = {
  of: string;
  back: HTMLCanvasElement;
  keys: HTMLCanvasElement;
  strip: HTMLCanvasElement;
};
/** How far the strip's light reaches from where the keys begin. */
const GLOW = 20;
/** How far a key's shadow reaches, and so how much around a pressed key changes. */
const SPILL = 16;

function makeLayers(of: string, width: number, height: number, ratio: number, rows: Row[]): Layers {
  const layer = () => {
    const canvas = document.createElement("canvas");
    canvas.width = width * ratio;
    canvas.height = height * ratio;
    const c = canvas.getContext("2d")!;
    c.setTransform(ratio, 0, 0, ratio, 0, 0);
    return [canvas, c] as const;
  };
  const [back, behind] = layer();
  const [keys, resting] = layer();
  const [strip, light] = layer();
  drawBackground(behind, width, height);
  for (const row of rows) {
    drawLanes(behind, row);
    drawKeys(resting, row, () => 0);
    light.save();
    clipToRow(light, row);
    drawStrip(light, row);
    light.restore();
  }
  return { of, back, keys, strip };
}

/** Copies a band of a layer to the same place, pixel for pixel. */
function copy(c: Context, layer: HTMLCanvasElement, from: number, to: number) {
  const ratio = c.getTransform().a;
  const top = Math.max(0, Math.floor(from * ratio));
  const tall = Math.min(layer.height, Math.ceil(to * ratio)) - top;
  if (tall <= 0) return;
  c.save();
  c.setTransform(1, 0, 0, 1, 0, 0);
  c.drawImage(layer, 0, top, layer.width, tall, 0, top, layer.width, tall);
  c.restore();
}

/** The resting keys, with the ones that are not at rest drawn afresh over them. */
function restingKeys(
  c: Context,
  row: Row,
  pressed: (note: number) => number,
  layer: HTMLCanvasElement,
) {
  const bottom = row.y + row.h + 12;
  copy(c, layer, row.y - GLOW, bottom);
  const span = (key: Key) => {
    const across = outline(row, key).map((p) => p[0]);
    return [Math.min(...across), Math.max(...across)] as const;
  };
  const changed = row.keys
    .filter((key) => pressed(key.note) > 0.02)
    .map((key) => {
      const [left, right] = span(key);
      const end = key.black ? row.y + key.h + SPILL : bottom;
      return { left: Math.floor(left - SPILL), right: Math.ceil(right + SPILL), end };
    });
  if (!changed.length) return;
  // On whole pixels of the screen: an edge through a pixel would show as a hairline.
  const ratio = c.getTransform().a;
  const whole = (v: number) => Math.round(v * ratio) / ratio;
  const top = whole(row.y);
  c.save();
  c.beginPath();
  for (const area of changed) {
    const left = whole(area.left);
    c.rect(left, top, whole(area.right) - left, whole(area.end) - top);
  }
  c.clip();
  const near = row.keys.filter((key) => {
    const [left, right] = span(key);
    return changed.some((area) => right + SPILL > area.left && left - SPILL < area.right);
  });
  drawKeys(c, { ...row, keys: near }, pressed);
  c.restore();
}

type Ring = { note: number; life: number };

function drawRow(
  c: Context,
  row: Row,
  pressed: (note: number) => number,
  rose: number,
  layers: Layers | null,
) {
  const { x, y, w, top } = row;
  const room = y - top;
  const speed = speedOf(row);
  const now = clock();
  const keys = new Map(row.keys.map((k) => [k.note, k]));

  c.save();
  // Keys slide in and out at the sides. At rest they all lie within, and clipping to a shape with
  // slanted sides is slow.
  if (!layers) {
    clipToRow(c, row);
    drawLanes(c, row);
  }

  // Lines that rise with the notes.
  for (let s = (rose * speed) % (speed * 0.5); s < room; s += speed * 0.5)
    fill(c, quad(row, x, x + w, y - s, y - s + 1), "#ffffff10");

  for (const key of row.keys) {
    const p = pressed(key.note);
    if (p <= 0.02) continue;
    c.save();
    c.globalCompositeOperation = "lighter";
    c.globalAlpha = p * 0.3;
    fill(
      c,
      quad(row, key.x + 3, key.x + key.w - 3, top, y),
      down(c, y, top, [
        [0, `${colour(key.note)}aa`],
        [1, `${colour(key.note)}00`],
      ]),
    );
    c.restore();
  }

  // The notes still in the air.
  c.save();
  if (layers) {
    c.beginPath();
    c.rect(x, top, w, room);
  } else shape(c, quad(row, x, x + w, top, y));
  c.clip();
  for (const sounding of history) {
    const key = keys.get(sounding.note);
    if (!key) continue;
    const tail = y - (sounding.off === null ? 0 : (now - sounding.off) * speed);
    if (tail < top) continue;
    const head = Math.min(tail - 6, y - (now - sounding.on) * speed);
    const wide = key.black ? key.w * 0.9 : key.w * 0.68;
    const middle = key.x + key.w / 2;
    fill(
      c,
      quad(row, middle - wide / 2, middle + wide / 2, head, tail),
      mix("#1d2028", colour(sounding.note), 0.45 + sounding.velocity * 0.55),
      [5, 5, 5, 5],
    );
    c.strokeStyle = colour(sounding.note);
    c.lineWidth = 1.5;
    c.stroke();
    if (tail - head > 16 && wide > 17) {
      const at = Math.min(tail, y) - 5;
      c.fillStyle = "#14161b";
      c.font = '700 10px "IBM Plex Sans", system-ui';
      c.textAlign = "center";
      c.fillText(NAMES[sounding.note % 12]!, seen(row, middle, at)[0], at);
    }
  }
  c.restore();
  c.fillStyle = down(c, top, top + room * 0.45, [
    [0, "rgba(13,15,19,1)"],
    [1, "rgba(13,15,19,0)"],
  ]);
  c.fillRect(x, top, w, room * 0.45);

  if (layers) {
    restingKeys(c, row, pressed, layers.keys);
    copy(c, layers.strip, y - GLOW, y + GLOW);
  } else {
    drawKeys(c, row, pressed);
    drawStrip(c, row);
  }

  // The strip takes each sounding note's colour.
  for (const key of row.keys) {
    const p = pressed(key.note);
    if (p <= 0.02) continue;
    const at = seen(row, key.x + key.w / 2, y)[0];
    const reach = key.w * 1.2;
    c.save();
    // Only an end key's light reaches past the side.
    if (layers && (at - reach < x || at + reach > x + w)) clipToRow(c, row);
    c.save();
    c.globalAlpha = p;
    c.shadowColor = colour(key.note);
    c.shadowBlur = 14;
    fill(c, quad(row, key.x + 2, key.x + key.w - 2, y - 5, y), colour(key.note));
    c.restore();
    glow(c, at, y, reach, colour(key.note), p * 0.5);
    c.restore();
  }
  c.restore();
}

/** Draws on one canvas, and only while something on it is moving. */
export function rollOn(canvas: HTMLCanvasElement, octave: number) {
  let width = 0;
  let height = 0;
  let full = false;
  let corner = 0;
  let view = octave;
  let slide: { from: number; to: number; start: number; frames: number } | null = null;
  let frame = 0;
  let last = 0;
  /** Seconds the lines behind the notes have risen for. */
  let rose = 0;
  const pressed = new Map<number, number>();
  let layers: Layers | null = null;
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
    let kept: Layers | null = null;
    if (view === Math.round(view)) {
      const of = `${width} ${height} ${full} ${view} ${ratio}`;
      if (layers?.of !== of) layers = makeLayers(of, width, height, ratio, rows);
      kept = layers;
      copy(c, kept.back, 0, height);
    } else drawBackground(c, width, height);
    for (const row of rows) {
      drawRow(c, row, (note) => pressed.get(note) ?? 0, rose, kept);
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
        const [at] = seen(row, key.x + key.w / 2, row.y);
        c.ellipse(at, row.y - 2, grown * 110, grown * 20, 0, 0, Math.PI * 2);
        c.stroke();
      }
      c.restore();
      if (slide) {
        const room = row.y - row.top;
        c.globalAlpha = Math.sin(Math.PI * u) * 0.8;
        c.fillStyle = "#eceef3";
        c.font = `700 ${Math.min(40, room * 0.45)}px "IBM Plex Sans", system-ui`;
        c.textAlign = "center";
        c.fillText(`Octave ${slide.to}`, row.x + row.w / 2, row.top + room * 0.65);
        c.globalAlpha = 1;
      }
    }

    roundOff(c, width, height, corner);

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
      corner = parseFloat(getComputedStyle(canvas.parentElement!).borderTopLeftRadius) || 0;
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
