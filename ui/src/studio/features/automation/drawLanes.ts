// Paints the lanes over the clips, which are still to be seen beneath them.

import type { Colours } from "../../draw";
import { hueOf, type Lanes, tickAt, xOf, yOf } from "../../drawSong";
import type { Point } from "../../generated/song";
import { firstFrom, valueAt } from "../../lanes";
import type { Row } from "./rows";

/** Left free above and below a lane, so that its ends can be seen and taken hold of. */
const PAD = 7;

/** Pixels from the bottom of a lane to its top. */
export const travelIn = (view: Lanes) => view.row - 4 - 2 * PAD;
/** Where a lane's value is in its row. */
export const heightOf = (view: Lanes, row: number, value: number) =>
  yOf(view, row) + 1 + PAD + (1 - value) * travelIn(view);

/** A lane as it is on show, with the point that is chosen in it. */
export type Drawn = Row & { dot: number | undefined; off: boolean };

function drawLane(pen: CanvasRenderingContext2D, view: Lanes, colours: Colours, lane: Drawn, row: number) {
  const { points, scale, rest, off, dot } = lane;
  const y = (value: number) => heightOf(view, row, value);
  const [from, to] = [tickAt(view, view.head), tickAt(view, view.width)];
  pen.strokeStyle = pen.fillStyle = off ? colours.quiet : colours[hueOf(row)];
  pen.lineWidth = 2;
  pen.setLineDash(points.length ? [] : [3, 5]);
  const first = firstFrom(points, from);
  let last = first;
  let value = valueAt(points, from, scale.stepped) ?? rest;
  pen.beginPath();
  pen.moveTo(view.head, y(value));
  for (; points[last] && points[last]!.at <= to; last++) {
    const point = points[last]!;
    const x = xOf(view, point.at);
    // The first of all has only its own value before it.
    if (scale.stepped) pen.lineTo(x, y(last ? value : point.value));
    pen.lineTo(x, y(point.value));
    value = point.value;
  }
  pen.lineTo(view.width, y(valueAt(points, to, scale.stepped) ?? rest));
  pen.stroke();
  pen.setLineDash([]);
  // Closer together than this they are a line of their own.
  if ((last - first) * 4 < view.width) {
    for (let i = first; i < last; i++) {
      const { at, value } = points[i]!;
      pen.beginPath();
      pen.arc(xOf(view, at), y(value), i === dot ? 5.5 : 3.5, 0, 7);
      pen.fill();
      if (i !== dot) continue;
      pen.strokeStyle = colours.text;
      pen.stroke();
    }
  }
}

/** A few words on a card of their own, kept on the screen. */
function drawWords(pen: CanvasRenderingContext2D, view: Lanes, colours: Colours, words: string, x: number, y: number) {
  const wide = pen.measureText(words).width + 10;
  const left = Math.max(view.head + 2, Math.min(view.width - wide - 2, x));
  pen.fillStyle = colours.ground;
  pen.globalAlpha = 0.8;
  pen.beginPath();
  pen.roundRect(left, y - 8, wide, 16, 4);
  pen.fill();
  pen.globalAlpha = 1;
  pen.fillStyle = colours.text;
  pen.fillText(words, left + 5, y + 1);
}

/** `held` is a point in the hand. */
export function drawLanes(
  pen: CanvasRenderingContext2D,
  view: Lanes,
  colours: Colours,
  lanes: readonly Drawn[],
  mine: number,
  held: { row: number; point: Point } | undefined,
) {
  const { width, height, head, roof } = view;
  lanes.forEach((lane, row) => {
    const y = yOf(view, row);
    if (y > height || y + view.row < roof) return;
    // The clips are still to be seen, but not to be taken hold of.
    pen.globalAlpha = 0.55;
    pen.fillStyle = row === mine ? colours.card : colours.well;
    pen.fillRect(head, y, width - head, view.row - 2);
    pen.globalAlpha = 1;
    drawLane(pen, view, colours, lane, row);
    const more = lane.track.lanes.filter((l) => l.id !== lane.lane?.id).length;
    const words = lane.scale.name + (more ? ` +${more}` : "");
    drawWords(pen, view, colours, words, head + 4, y + 11);
  });
  if (held) {
    const { row, point } = held;
    const [x, y] = [xOf(view, point.at), heightOf(view, row, point.value)];
    // Above a finger, unless there is no room.
    const above = y - 22 > roof + 8 ? y - 22 : y + 22;
    drawWords(pen, view, colours, lanes[row]!.scale.say(point.value), x + 8, above);
  }
}
