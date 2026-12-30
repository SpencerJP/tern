// Paints the timeline: a row for each track, with its clips. As in the roll, the playhead has a
// canvas of its own, because it moves in every frame.

import { begin, type Colours } from "./draw";
import type { ClipInfo, LoopInfo, SongInfo } from "./generated/song";
import { notesOf } from "./song";

/** The ruler: the loop's brace above, and the bars below it. */
export const TOP = 32;
export const BRACE = 14;
/** Under it, where the tempo changes are, if there are any. */
const TEMPOS = 18;
/** All that is above the rows. */
export const roofOf = (info: SongInfo) => (info.tempo.length > 1 ? TOP + TEMPOS : TOP);
/** How wide a tempo is to press. */
export const FLAG = 34;
/** All but `perTick` are in pixels. `head` is the width of the tracks' names, or 0. */
export type Lanes = {
  width: number;
  height: number;
  left: number;
  top: number;
  row: number;
  perTick: number;
  head: number;
  /** The height of what is above the rows. */
  roof: number;
};

export const xOf = (view: Lanes, tick: number) => view.head + tick * view.perTick - view.left;
export const tickAt = (view: Lanes, x: number) => (x - view.head + view.left) / view.perTick;
export const yOf = (view: Lanes, row: number) => view.roof + row * view.row - view.top;
export const rowAt = (view: Lanes, y: number) => Math.floor((y - view.roof + view.top) / view.row);

/** One for each track by its place, and then from the start again. */
const HUES = ["osc", "env", "lfo", "macro", "filter", "fx", "played"] as const;
export const hueOf = (row: number) => HUES[row % HUES.length]!;

/** A clip and the row it is in. */
export type Laid = { clip: ClipInfo; row: number };

/** Below this many pixels to a loop, its notes are only a haze. */
const HAZE = 4;

function drawClip(
  pen: CanvasRenderingContext2D,
  view: Lanes,
  colours: Colours,
  { clip, row }: Laid,
  picked: boolean,
  quiet: boolean,
) {
  const [x, end] = [xOf(view, clip.at), xOf(view, clip.at + clip.length)];
  const y = yOf(view, row) + 1;
  const tall = view.row - 4;
  if (end < view.head || x > view.width || y > view.height || y + tall < view.roof) return;
  const hue = colours[hueOf(row)];
  const wide = Math.max(2, end - x - 1);
  pen.beginPath();
  pen.roundRect(x, y, wide, tall, Math.min(4, wide / 2));
  // Whatever it is over is hidden by it, as it will be when it is let go.
  pen.fillStyle = colours.card;
  pen.fill();
  pen.fillStyle = hue;
  pen.globalAlpha = quiet ? 0.12 : picked ? 0.45 : 0.25;
  pen.fill();
  pen.globalAlpha = 1;
  if (picked) {
    pen.strokeStyle = colours.text;
    pen.lineWidth = 1.5;
    pen.stroke();
  }
  if (!clip.loop) return;

  const notes = notesOf(clip.id);
  const pass = clip.loop * view.perTick;
  if (pass < HAZE) {
    if (!notes.count) return;
    pen.globalAlpha = 0.3;
    pen.fillRect(x, y + tall / 4, wide, tall / 2);
    pen.globalAlpha = 1;
    return;
  }
  // At least an octave, so that a clip of one note does not fill the row with it.
  const spare = Math.max(0, 12 - (notes.high - notes.low));
  const high = notes.high + spare / 2;
  const step = (tall - 8) / (notes.high - notes.low + spare + 1);
  const thick = Math.max(1.5, Math.min(4, step - 0.5));
  const from = clip.at - clip.offset;
  const over = clip.at + clip.length;
  const [first, last] = [tickAt(view, view.head), Math.min(over, tickAt(view, view.width))];
  let start = from + Math.max(0, Math.floor((first - from) / clip.loop)) * clip.loop;
  for (; start < last; start += clip.loop) {
    if (start > clip.at) {
      pen.fillStyle = colours.ground;
      pen.fillRect(Math.round(xOf(view, start)), y, 1, tall);
    }
    pen.fillStyle = quiet ? colours.quiet : hue;
    for (let i = notes.from(first - start - notes.longest); i < notes.count; i++) {
      const at = start + notes.at(i);
      if (at >= last) break;
      if (at < clip.at) continue;
      const long = Math.min(notes.length(i), over - at) * view.perTick;
      const top = y + 4 + (high - notes.note(i)) * step;
      pen.fillRect(xOf(view, at), top, Math.max(1, long - 0.5), thick);
    }
  }
}

export type Scene = {
  info: SongInfo;
  /** What clips snap to, in ticks, or 0. */
  grid: number;
  /** The track being worked on. */
  row: number;
  picked: ReadonlySet<number>;
  /** Clips in the hand, and whether those are copies. */
  hand: readonly Laid[];
  copies: boolean;
  loop: LoopInfo | null;
  /** Draws what is on show over the clips. */
  layer: ((pen: CanvasRenderingContext2D) => void) | undefined;
  /** A tempo change in the hand, and where it is now. */
  flag: { from: number; to: number } | null;
};

export function drawSong(canvas: HTMLCanvasElement, view: Lanes, colours: Colours, scene: Scene) {
  const pen = begin(canvas, view);
  const { width, height, head, roof } = view;
  const { info, picked, hand, loop } = scene;
  pen.font = "11px 'IBM Plex Sans', system-ui, sans-serif";
  pen.textBaseline = "middle";
  const { tracks } = info;
  const beat = (4 * 960) / info.unit;
  const bar = beat * info.beats;

  pen.save();
  pen.beginPath();
  pen.rect(head, roof, width - head, height - roof);
  pen.clip();
  tracks.forEach((_, row) => {
    pen.fillStyle = row === scene.row ? colours.card : colours.well;
    pen.fillRect(head, yOf(view, row), width - head, view.row - 2);
  });
  // The lines that clips snap to, unless they would run together.
  let step = scene.grid && scene.grid < bar ? scene.grid : bar;
  if (step * view.perTick < 8) step = bar;
  while (step * view.perTick < 8) step *= 2;
  const from = Math.max(0, Math.floor(tickAt(view, head) / step) * step);
  const floor = Math.min(height, yOf(view, tracks.length));
  for (let tick = from; xOf(view, tick) < width; tick += step) {
    pen.globalAlpha = tick % bar === 0 ? 0.8 : 0.3;
    pen.fillStyle = colours.lifted;
    pen.fillRect(Math.round(xOf(view, tick)), roof, 1, floor - roof);
  }
  pen.globalAlpha = 1;
  const quiet = tracks.map((t) => t.mute || (!t.solo && tracks.some((other) => other.solo)));
  const held = new Set(scene.copies ? [] : hand.map((h) => h.clip.id));
  tracks.forEach((track, row) => {
    for (const clip of track.clips) {
      if (!held.has(clip.id)) {
        drawClip(pen, view, colours, { clip, row }, picked.has(clip.id), quiet[row]!);
      }
    }
  });
  for (const laid of hand) drawClip(pen, view, colours, laid, true, quiet[laid.row]!);
  scene.layer?.(pen);
  pen.restore();

  // The ruler, with a number wherever one fits.
  pen.save();
  pen.beginPath();
  pen.rect(head, 0, width - head, TOP);
  pen.clip();
  let every = bar;
  while (every * view.perTick < 36) every *= 2;
  for (let tick = Math.floor(tickAt(view, head) / every) * every; xOf(view, tick) < width; tick += every) {
    if (tick < 0) continue;
    pen.fillStyle = colours.lifted;
    pen.fillRect(Math.round(xOf(view, tick)), BRACE + 4, 1, TOP - BRACE - 4);
    pen.fillStyle = colours.quiet;
    pen.fillText(String(tick / bar + 1), xOf(view, tick) + 5, (BRACE + TOP) / 2 + 1);
  }
  pen.fillStyle = colours.well;
  pen.fillRect(head, 0, width - head, BRACE - 2);
  if (loop) {
    const [x, end] = [xOf(view, loop.start), xOf(view, loop.end)];
    pen.fillStyle = loop.on ? colours.accent : colours.lifted;
    pen.beginPath();
    pen.roundRect(x, 2, Math.max(4, end - x), BRACE - 6, 3);
    pen.fill();
  }
  pen.restore();

  if (roof > TOP) {
    pen.save();
    pen.beginPath();
    pen.rect(head, TOP, width - head, roof - TOP);
    pen.clip();
    pen.fillStyle = colours.well;
    pen.fillRect(head, TOP, width - head, roof - TOP - 2);
    for (const { at, bpm } of info.tempo) {
      const x = xOf(view, scene.flag?.from === at ? scene.flag.to : at);
      // Hides the one before it, where they are too close for both.
      pen.fillStyle = colours.raised;
      pen.fillRect(x, TOP, FLAG, roof - TOP - 2);
      pen.fillStyle = colours.accent;
      pen.fillRect(x, TOP, 2, roof - TOP - 2);
      pen.fillStyle = colours.text;
      pen.fillText(String(Math.round(bpm * 10) / 10), x + 5, (TOP + roof) / 2 - 1);
    }
    pen.restore();
  }

  if (!head) return;
  pen.fillStyle = colours.ground;
  pen.fillRect(0, 0, head, height);
  pen.save();
  pen.beginPath();
  pen.rect(0, roof, head - 2, height - roof);
  pen.clip();
  tracks.forEach((track, row) => {
    const y = yOf(view, row);
    pen.fillStyle = row === scene.row ? colours.raised : colours.card;
    pen.fillRect(0, y, head, view.row - 2);
    pen.fillStyle = colours[hueOf(row)];
    pen.fillRect(0, y, 3, view.row - 2);
    pen.fillStyle = quiet[row] ? colours.quiet : colours.text;
    pen.fillText(track.title, 8, y + view.row / 2, 200);
  });
  pen.restore();
}

export function drawLine(canvas: HTMLCanvasElement, view: Lanes, colours: Colours, tick: number) {
  const pen = begin(canvas, view);
  const x = xOf(view, tick);
  if (x < view.head - 1 || x > view.width) return;
  pen.fillStyle = colours.text;
  pen.fillRect(x - 0.5, BRACE + 8, 1.5, view.height);
  pen.beginPath();
  pen.moveTo(x - 5, BRACE + 4);
  pen.lineTo(x + 5, BRACE + 4);
  pen.lineTo(x, BRACE + 12);
  pen.fill();
}
