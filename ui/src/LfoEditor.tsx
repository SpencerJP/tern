import { type MouseEvent, type PointerEvent as ReactPointerEvent, useRef, useState } from "react";
import { type Handle, Handles, nearest } from "./Handles";
import { type Param, type Point, beginEdit, edit, endEdit, setDrawing, setLfo } from "./connection";
import { bend } from "./curve";
import { clamp, follow } from "./drag";
import { useHeads } from "./heads";
import { useSize } from "./size";

const PAD = 12;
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

const snapped = (v: number, on: boolean) => (on ? Math.round(v * GRID) / GRID : v);

type Props = { slot: string; params: ReadonlyMap<string, Param>; drawn: Point[] | undefined };

/** The LFO's shape. Changing anything here draws your own copy and switches the LFO to Custom. */
export function LfoEditor({ slot, params, drawn }: Props) {
  const [snap, setSnap] = useState(true);
  const svg = useRef<SVGSVGElement>(null);
  const { width: W, height: H } = useSize(svg, 640, 180);
  const px = (x: number) => PAD + x * (W - 2 * PAD);
  const py = (y: number) => H - PAD - y * (H - 2 * PAD);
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

  // Where the newest note has got to in the shape.
  const line = useRef<SVGLineElement>(null);
  const dot = useRef<SVGCircleElement>(null);
  useHeads(slot, ([head]) => {
    for (const element of [line.current, dot.current]) element?.classList.toggle("gone", !head);
    if (!head) return;
    const x = String(px(head.progress));
    line.current?.setAttribute("x1", x);
    line.current?.setAttribute("x2", x);
    dot.current?.setAttribute("cx", x);
    dot.current?.setAttribute("cy", String(py(head.level)));
  });

  const where = (e: MouseEvent) => {
    const box = e.currentTarget.getBoundingClientRect();
    const [x, y] = [e.clientX - box.left, e.clientY - box.top];
    return [clamp((x - PAD) / (W - 2 * PAD)), clamp((H - PAD - y) / (H - 2 * PAD))] as const;
  };

  const movePoint = (index: number) => (e: ReactPointerEvent) => {
    const [fromX, fromY] = points[index]!;
    // The ends stay at the ends; the others stay between their neighbours.
    const low = index === 0 ? 0 : index === points.length - 1 ? 1 : points[index - 1]![0];
    const high = index === 0 ? 0 : index === points.length - 1 ? 1 : points[index + 1]![0];
    begin();
    follow(
      e,
      (dx, dy) => {
        const x = clamp(snapped(fromX + dx / (W - 2 * PAD), snap), low, high);
        const y = clamp(snapped(fromY - dy / (H - 2 * PAD), snap));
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

  const bends = points.slice(0, -1).flatMap(([x, y, curve], i): Handle[] => {
    const next = points[i + 1]!;
    if (next[0] - x < 0.04 || next[1] === y) return [];
    return [
      {
        key: `c${i}`,
        label: `curve after point ${i + 1}`,
        hint: "Drag up or down to bend",
        curve: true,
        x: px((x + next[0]) / 2),
        y: py(y + (next[1] - y) * bend(0.5, curve)),
        down: bendSegment(i),
      },
    ];
  });
  const corners = points.map(([x, y], i): Handle => ({
    key: `p${i}`,
    label: `point ${i + 1}`,
    x: px(x),
    y: py(y),
    down: movePoint(i),
    double: () => {
      if (i > 0 && i < points.length - 1) whole(points.filter((_, p) => p !== i));
    },
  }));
  const handles = [...bends, ...corners];

  return (
    <div className="lfo-editor">
      <svg
        ref={svg}
        className="editor"
        aria-label={`shape of ${slot}`}
        onPointerDown={(e) => nearest(handles, e, e.pointerType === "touch")?.down(e)}
        onDoubleClick={(e) => {
          const handle = nearest(handles, e);
          if (handle) handle.double?.();
          else add(e);
        }}
      >
        {Array.from({ length: GRID + 1 }, (_, i) => (
          <line key={i} className="grid" x1={px(i / GRID)} x2={px(i / GRID)} y1={PAD} y2={H - PAD} />
        ))}
        <path className="under" d={`${path} L ${px(1)} ${py(0)} L ${px(0)} ${py(0)} Z`} />
        <path className="shape" d={path} />
        <Handles handles={handles} />
        <line ref={line} className="sweep gone" y1={PAD} y2={H - PAD} />
        <circle ref={dot} className="head gone" r={6} />
      </svg>
      <p>
        <span>Double click to add or remove a point</span>
        <button
          type="button"
          role="switch"
          className="switch"
          aria-checked={snap}
          onClick={() => setSnap(!snap)}
        >
          Snap to grid
        </button>
      </p>
    </div>
  );
}
