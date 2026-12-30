// Paints the piano roll. Three canvases lie on top of each other, because they change at different
// rates: the grid when it scrolls, the notes when they are edited, the playhead in every frame.

import type { Note } from "./generated/song";
import { type Notes, TICKS } from "./song";

export const NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
export const isBlack = (note: number) => NAMES[note % 12]!.length > 1;
export const nameOf = (note: number) => `${NAMES[note % 12]}${Math.floor(note / 12) - 1}`;

/** A sixteenth, which the width of the grid is counted in. */
export const STEP = TICKS / 4;
export const KEYS = 48;
export const RULER = 24;

/** What part of the song is on the screen, and how large. All but `perTick` are in pixels. */
export type View = {
  width: number;
  height: number;
  left: number;
  top: number;
  row: number;
  perTick: number;
  /** The height of the velocities at the bottom, or 0. */
  lane: number;
};

/** Where the rows end and the velocities begin. */
export const floorOf = (view: View) => view.height - view.lane;

export const xOf = (view: View, tick: number) => KEYS + tick * view.perTick - view.left;
export const yOf = (view: View, note: number) => RULER + (127 - note) * view.row - view.top;
export const tickAt = (view: View, x: number) => (x - KEYS + view.left) / view.perTick;
export const noteAt = (view: View, y: number) =>
  Math.min(127, Math.max(0, 127 - Math.floor((y - RULER + view.top) / view.row)));

const TOKENS = [
  ...(["well", "card", "raised", "lifted", "text", "quiet", "accent", "ground", "danger"] as const),
  ...(["osc", "filter", "env", "lfo", "macro", "fx", "played"] as const),
];
export type Colours = Record<(typeof TOKENS)[number], string>;

export function readColours(element: Element): Colours {
  const style = getComputedStyle(element);
  const read = (name: string) => [name, style.getPropertyValue(`--${name}`).trim()];
  return Object.fromEntries(TOKENS.map(read)) as Colours;
}

/** Clears a canvas at the screen's own resolution, for drawing in page pixels. */
export function begin(canvas: HTMLCanvasElement, { width, height }: { width: number; height: number }) {
  const sharp = window.devicePixelRatio || 1;
  const [w, h] = [Math.round(width * sharp), Math.round(height * sharp)];
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
    canvas.style.width = `${width}px`;
    canvas.style.height = `${height}px`;
  }
  const pen = canvas.getContext("2d")!;
  pen.setTransform(sharp, 0, 0, sharp, 0, 0);
  pen.clearRect(0, 0, width, height);
  return pen;
}

/** Keeps drawing off the keys and the ruler. */
function inside(pen: CanvasRenderingContext2D, view: View) {
  pen.beginPath();
  pen.rect(KEYS, RULER, view.width - KEYS, floorOf(view) - RULER);
  pen.clip();
}

type Song = {
  length: number;
  bar: number;
  beat: number;
  snap: number;
  /** The parts that the clip never comes to. */
  unheard: readonly (readonly [from: number, to: number])[];
};

export function drawGrid(
  canvas: HTMLCanvasElement,
  view: View,
  colours: Colours,
  { length, bar, beat, snap, unheard }: Song,
  held: number | null,
) {
  const pen = begin(canvas, view);
  const { width, row } = view;
  const height = floorOf(view);
  const right = Math.min(width, xOf(view, length));
  const [high, low] = [noteAt(view, RULER), noteAt(view, height)];

  pen.save();
  inside(pen, view);
  for (let note = low; note <= high; note++) {
    pen.fillStyle = isBlack(note) ? colours.well : colours.card;
    pen.fillRect(KEYS, yOf(view, note), right - KEYS, row - 1);
  }
  // The lines that notes snap to, unless they would run together.
  let step = snap || STEP;
  while (step * view.perTick < 7) step = step < beat ? beat : step * 2;
  const first = Math.max(0, Math.floor(tickAt(view, KEYS) / step) * step);
  for (let tick = first; tick <= length; tick += step) {
    const x = Math.round(xOf(view, tick));
    if (x > width) break;
    pen.globalAlpha = tick % bar === 0 ? 1 : tick % beat === 0 ? 0.7 : 0.25;
    pen.fillStyle = tick % bar === 0 ? colours.quiet : colours.lifted;
    pen.fillRect(x, RULER, 1, height);
  }
  pen.globalAlpha = 0.65;
  pen.fillStyle = colours.ground;
  for (const [from, to] of unheard) {
    pen.fillRect(xOf(view, from), RULER, (to - from) * view.perTick, height);
  }
  pen.restore();

  pen.font = "11px 'IBM Plex Sans', system-ui, sans-serif";
  pen.textBaseline = "middle";
  pen.fillStyle = colours.quiet;
  for (let at = 0, n = 1; at < length; at += bar, n++) {
    const x = xOf(view, at);
    if (x > KEYS - bar * view.perTick && x < width) pen.fillText(String(n), x + 5, RULER / 2);
  }

  // The keys, over any bar number that has slid under them.
  pen.fillStyle = colours.ground;
  pen.fillRect(0, 0, KEYS, view.height);
  pen.save();
  pen.beginPath();
  pen.rect(0, RULER, KEYS, height - RULER);
  pen.clip();
  for (let note = low; note <= high; note++) {
    const y = yOf(view, note);
    const black = isBlack(note);
    pen.fillStyle = note === held ? colours.accent : black ? colours.raised : colours.text;
    pen.fillRect(0, y, KEYS - 4, row - 1);
    if (note % 12 !== 0 && note !== held) continue;
    pen.fillStyle = black && note !== held ? colours.text : colours.ground;
    pen.fillText(nameOf(note), 6, y + row / 2);
  }
  pen.restore();

  if (!view.lane) return;
  pen.fillStyle = colours.well;
  pen.fillRect(KEYS, height + GAP, right - KEYS, view.lane - GAP);
  pen.fillStyle = colours.quiet;
  pen.fillText("Vel", 6, height + view.lane / 2);
}

/** Above the velocities. */
const GAP = 4;
/** The velocity at a height, and the height of a velocity. */
export const velocityAt = (view: View, y: number) =>
  Math.min(1, Math.max(0.01, (view.height - y) / (view.lane - GAP * 2)));
const levelOf = (view: View, velocity: number) => view.height - velocity * (view.lane - GAP * 2);

function box(pen: CanvasRenderingContext2D, view: View, at: number, length: number, note: number) {
  const x = xOf(view, at);
  pen.beginPath();
  // A gap at the end, so that repeated notes can be told apart.
  pen.roundRect(x, yOf(view, note) + 1, Math.max(3, length * view.perTick - 1), view.row - 3, 3);
  pen.fill();
}

/** `moved` are notes in the hand, drawn in place of the ones with their IDs. */
export function drawNotes(
  canvas: HTMLCanvasElement,
  view: View,
  colours: Colours,
  notes: Notes,
  chosen: ReadonlySet<number>,
  moved: readonly Note[],
) {
  const pen = begin(canvas, view);
  pen.save();
  inside(pen, view);
  pen.font = "10px 'IBM Plex Sans', system-ui, sans-serif";
  pen.textBaseline = "middle";
  const inHand = new Set(moved.map((n) => n.id));
  const one = (id: number, at: number, length: number, note: number, velocity: number) => {
    pen.fillStyle = chosen.has(id) ? colours.text : colours.accent;
    pen.globalAlpha = chosen.has(id) ? 1 : 0.35 + 0.6 * velocity;
    box(pen, view, at, length, note);
    if (length * view.perTick < 30 || view.row < 16) return;
    pen.globalAlpha = 1;
    pen.fillStyle = colours.ground;
    pen.fillText(nameOf(note), xOf(view, at) + 5, yOf(view, note) + view.row / 2);
  };
  const end = tickAt(view, view.width);
  for (let i = notes.from(tickAt(view, KEYS) - notes.longest); i < notes.count; i++) {
    const at = notes.at(i);
    if (at > end) break;
    if (inHand.has(notes.id(i))) continue;
    one(notes.id(i), at, notes.length(i), notes.note(i), notes.velocity(i));
  }
  for (const n of moved) one(n.id, n.at, n.length, n.note, n.velocity);
  pen.restore();
  if (!view.lane) return;

  pen.save();
  pen.beginPath();
  pen.rect(KEYS, floorOf(view), view.width - KEYS, view.lane);
  pen.clip();
  const stem = (id: number, at: number, velocity: number) => {
    pen.fillStyle = chosen.has(id) ? colours.text : colours.accent;
    const [x, y] = [xOf(view, at), levelOf(view, velocity)];
    pen.fillRect(x, y, 2, view.height - y);
    pen.beginPath();
    pen.arc(x + 1, y + 1, 3.5, 0, Math.PI * 2);
    pen.fill();
  };
  // The chosen ones last, over others that start with them.
  for (const picked of [false, true]) {
    for (let i = notes.from(tickAt(view, KEYS)); i < notes.count && notes.at(i) <= end; i++) {
      const id = notes.id(i);
      if (chosen.has(id) === picked && !inHand.has(id)) stem(id, notes.at(i), notes.velocity(i));
    }
  }
  for (const n of moved) stem(n.id, n.at, n.velocity);
  // A clip left on would keep the next drawing off the notes.
  pen.restore();
}

/** `place` is where the song is within the clip, in ticks. Notes that sound are lit. */
export function drawPlayhead(
  canvas: HTMLCanvasElement,
  view: View,
  colours: Colours,
  notes: Notes,
  place: number,
  playing: boolean,
  /** Notes being recorded. */
  held: readonly Note[],
) {
  const pen = begin(canvas, view);
  const x = xOf(view, place);
  if (held.length) {
    pen.save();
    inside(pen, view);
    pen.fillStyle = colours.danger;
    for (const n of held) box(pen, view, n.at, n.length, n.note);
    pen.restore();
  }
  if (x < KEYS - 1 || x > view.width) return;
  if (playing) {
    pen.save();
    inside(pen, view);
    pen.fillStyle = colours.text;
    pen.globalAlpha = 0.6;
    for (let i = notes.from(place - notes.longest); i < notes.count; i++) {
      const at = notes.at(i);
      if (at > place) break;
      if (at + notes.length(i) > place) box(pen, view, at, notes.length(i), notes.note(i));
    }
    pen.restore();
  }
  pen.fillStyle = colours.text;
  pen.fillRect(x - 0.5, RULER - 8, 1.5, view.height);
  pen.beginPath();
  pen.moveTo(x - 5, RULER - 10);
  pen.lineTo(x + 5, RULER - 10);
  pen.lineTo(x, RULER - 2);
  pen.fill();
}
