import { type MouseEvent, type PointerEvent as ReactPointerEvent, useState } from "react";
import { type Param, type Point, beginEdit, edit, endEdit, setDrawing, setLfo } from "./connection";
import { bend } from "./curve";
import { clamp, follow } from "./drag";

const W = 640;
const H = 140;
const PAD = 8;
const CUSTOM = 5;
const MAX_POINTS = 64;
const GRID = 8;

/** Points close to each built-in shape, to start drawing from. In the order of the Shape list. */
const BUILT_IN: Point[][] = [
  [[0, 0, 0], [0.5, 1, 0], [1, 0, 0]],
  Array.from({ length: 17 }, (_, i): Point => [i / 16, 0.5 + 0.5 * Math.sin((i / 16) * 2 * Math.PI), 0]),
  [[0, 0, 0], [1, 1, 0]],
  [[0, 1, 0], [1, 0, 0]],
  [[0, 1, 0], [0.5, 1, 0], [0.5, 0, 0], [1, 0, 0]],
];

const px = (x: number) => PAD + x * (W - 2 * PAD);
const py = (y: number) => H - PAD - y * (H - 2 * PAD);
const snapped = (v: number, on: boolean) => (on ? Math.round(v * GRID) / GRID : v);

type Props = { slot: string; params: ReadonlyMap<string, Param>; drawn: Point[] | undefined };

/** The LFO's shape. Changing anything here draws your own copy and switches the LFO to Custom. */
export function LfoEditor({ slot, params, drawn }: Props) {
  const [snap, setSnap] = useState(true);
  const shapeId = `${slot}.shape`;
  const shape = params.get(shapeId)?.value ?? 0;
  const points = (shape === CUSTOM ? drawn : BUILT_IN[shape]) ?? BUILT_IN[0]!;

  // A gesture around it all makes one step to undo, whatever the number of changes.
  const begin = () => {
    setDrawing(slot);
    beginEdit(shapeId);
  };
  const draw = (next: Point[]) => {
    if (shape !== CUSTOM) edit(shapeId, CUSTOM);
    setLfo(slot, next);
  };
  const end = () => {
    endEdit(shapeId);
    setDrawing("");
  };

  const where = (e: MouseEvent) => {
    const box = e.currentTarget.closest("svg")!.getBoundingClientRect();
    const x = ((e.clientX - box.left) / box.width) * W;
    const y = ((e.clientY - box.top) / box.height) * H;
    return [clamp((x - PAD) / (W - 2 * PAD)), clamp((H - PAD - y) / (H - 2 * PAD))] as const;
  };

  const movePoint = (index: number) => (e: ReactPointerEvent) => {
    const svg = e.currentTarget.closest("svg")!;
    const box = svg.getBoundingClientRect();
    const [fromX, fromY] = points[index]!;
    // The ends stay at the ends; the others stay between their neighbours.
    const low = index === 0 ? 0 : index === points.length - 1 ? 1 : points[index - 1]![0];
    const high = index === 0 ? 0 : index === points.length - 1 ? 1 : points[index + 1]![0];
    begin();
    follow(
      e,
      (dx, dy) => {
        const x = clamp(snapped(fromX + dx / ((box.width * (W - 2 * PAD)) / W), snap), low, high);
        const y = clamp(snapped(fromY - dy / ((box.height * (H - 2 * PAD)) / H), snap));
        draw(points.map((p, i): Point => (i === index ? [x, y, p[2]] : p)));
      },
      end,
    );
  };
  const bendSegment = (index: number) => (e: ReactPointerEvent) => {
    const [, y0, from] = points[index]!;
    // Up should always lift the middle of the line, whichever way it runs.
    const up = points[index + 1]![1] >= y0 ? -1 : 1;
    begin();
    follow(
      e,
      (_, dy) => {
        const curve = clamp(from - (dy / 100) * up, -1, 1);
        draw(points.map((p, i): Point => (i === index ? [p[0], p[1], curve] : p)));
      },
      end,
    );
  };
  const whole = (next: Point[]) => {
    begin();
    draw(next);
    end();
  };
  const add = (e: MouseEvent) => {
    if (points.length >= MAX_POINTS) return;
    const [x, y] = where(e);
    const at = points.findIndex((p) => p[0] > x);
    if (at < 1) return;
    const point: Point = [snapped(x, snap), snapped(y, snap), 0];
    point[0] = clamp(point[0], points[at - 1]![0], points[at]![0]);
    whole([...points.slice(0, at), point, ...points.slice(at)]);
  };

  const path = points
    .map(([x, y, curve], i) => {
      const next = points[i + 1];
      const here = `${i ? "L" : "M"} ${px(x)} ${py(y)}`;
      if (!next) return here;
      const steps = Array.from({ length: 24 }, (_, s) => {
        const t = (s + 1) / 24;
        return `L ${px(x + (next[0] - x) * t)} ${py(y + (next[1] - y) * bend(t, curve))}`;
      });
      return `${here} ${steps.join(" ")}`;
    })
    .join(" ");

  return (
    <div className="lfo-editor">
      <svg className="editor" viewBox={`0 0 ${W} ${H}`} aria-label={`shape of ${slot}`}>
        <rect className="area" x={0} y={0} width={W} height={H} onDoubleClick={add} />
        {Array.from({ length: GRID + 1 }, (_, i) => (
          <line key={i} className="grid" x1={px(i / GRID)} x2={px(i / GRID)} y1={PAD} y2={H - PAD} />
        ))}
        <path className="shape" d={path} />
        {points.slice(0, -1).map(([x, y, curve], i) => {
          const next = points[i + 1]!;
          if (next[0] - x < 0.04 || next[1] === y) return null;
          return (
            <circle
              key={`c${i}`}
              className="dot curve"
              aria-label={`curve after point ${i + 1}`}
              cx={px((x + next[0]) / 2)}
              cy={py(y + (next[1] - y) * bend(0.5, curve))}
              r={5}
              onPointerDown={bendSegment(i)}
            >
              <title>Drag up or down to bend</title>
            </circle>
          );
        })}
        {points.map(([x, y], i) => (
          <circle
            key={i}
            className="dot"
            aria-label={`point ${i + 1}`}
            cx={px(x)}
            cy={py(y)}
            r={7}
            onPointerDown={movePoint(i)}
            onDoubleClick={() => {
              if (i > 0 && i < points.length - 1) whole(points.filter((_, p) => p !== i));
            }}
          />
        ))}
      </svg>
      <p>
        <button type="button" aria-pressed={snap} onClick={() => setSnap(!snap)}>
          Snap to grid
        </button>
        Double-click to add a point, or on a point to remove it.
      </p>
    </div>
  );
}
