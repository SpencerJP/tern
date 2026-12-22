import { type PointerEvent as ReactPointerEvent, useRef, useState } from "react";
import { type Handle, Handles, nearest } from "./Handles";
import { type Param, beginEdit, edit, editOnce, endEdit } from "./connection";
import { bend } from "./curve";
import { clamp, follow } from "./drag";
import { useSize } from "./size";

const PAD = 12;
/** The widest a timed stage can be, and the narrowest, so that handles never sit on each other. */
const WIDE = 110;
const NARROW = 16;
const SUSTAIN = 70;

/** An envelope drawn as its shape. Drag the dots for times and level, the small ones for curves. */
export function EnvEditor({ slot, params }: { slot: string; params: ReadonlyMap<string, Param> }) {
  const svg = useRef<SVGSVGElement>(null);
  const { width: W, height: H } = useSize(svg, 640, 180);
  const [held, setHeld] = useState<number | null>(null);
  const get = (name: string) => params.get(`${slot}.${name}`);
  const value = (name: string) => get(name)?.value ?? 0;
  const travel = (name: string) => {
    const p = get(name);
    return p ? Math.pow((p.value - p.min) / (p.max - p.min), p.skew) : 0;
  };
  const width = (name: string) => NARROW + travel(name) * (WIDE - NARROW);
  const sustain = value("sustain") / 100;
  const y = (level: number) => H - PAD - level * (H - 2 * PAD);

  const stages = ["delay", "attack", "hold", "decay", "release"].map(width);
  // Short envelopes are stretched, with room left to drag them longer.
  const fit = (0.85 * (W - 2 * PAD)) / (stages.reduce((a, b) => a + b, SUSTAIN) || 1);
  // Even the longest envelope fits, however narrow the screen.
  const longest = (W - 2 * PAD) / (5 * WIDE + SUSTAIN);
  const zoom = held ?? Math.max(longest, fit);
  const [wDelay = 0, wAttack = 0, wHold = 0, wDecay = 0, wRelease = 0] = stages.map((w) => w * zoom);
  const delay = PAD + wDelay;
  const attack = delay + wAttack;
  const hold = attack + wHold;
  const decay = hold + wDecay;
  const off = decay + SUSTAIN * zoom;
  const release = off + wRelease;

  const stage = (x0: number, x1: number, a: number, b: number, curve: string) =>
    Array.from({ length: 24 }, (_, i) => {
      const t = (i + 1) / 24;
      return `L ${x0 + (x1 - x0) * t} ${y(a + (b - a) * bend(t, value(curve) / 100))}`;
    }).join(" ");
  const path = [
    `M ${PAD} ${y(0)} L ${delay} ${y(0)}`,
    stage(delay, attack, 0, 1, "attack_curve"),
    `L ${hold} ${y(1)}`,
    stage(hold, decay, 1, sustain, "decay_curve"),
    `L ${off} ${y(sustain)}`,
    stage(off, release, sustain, 0, "release_curve"),
  ].join(" ");

  /** A drag along moves the time; up and down, if the dot has one, the level. */
  const timed = (time: string, level?: string) => (e: ReactPointerEvent) => {
    const p = get(time);
    if (!p) return;
    const from = travel(time);
    const fromLevel = level ? value(level) : 0;
    const ids = [time, ...(level ? [level] : [])].map((n) => `${slot}.${n}`);
    ids.forEach(beginEdit);
    setHeld(zoom);
    follow(
      e,
      (dx, dy) => {
        const next = clamp(from + dx / zoom / (WIDE - NARROW));
        edit(`${slot}.${time}`, p.min + (p.max - p.min) * Math.pow(next, 1 / p.skew));
        if (level) {
          const moved = fromLevel - (dy / (H - 2 * PAD)) * 100;
          edit(`${slot}.${level}`, clamp(moved, 0, 100));
        }
      },
      () => {
        ids.forEach(endEdit);
        setHeld(null);
      },
    );
  };
  const curved = (name: string, up: number) => (e: ReactPointerEvent) => {
    const id = `${slot}.${name}`;
    const from = value(name);
    beginEdit(id);
    follow(
      e,
      (_, dy) => edit(id, clamp(from - dy * up, -100, 100)),
      () => endEdit(id),
    );
  };

  const dot = (label: string, x: number, level: number, down: Handle["down"]): Handle => ({
    key: label,
    label,
    x,
    y: y(level),
    down,
  });
  const middle = (name: string, x: number, a: number, b: number, up: number): Handle => ({
    key: name,
    label: name.replace("_", " "),
    hint: "Drag up or down to bend. Double click for straight.",
    curve: true,
    x,
    y: y(a + (b - a) * bend(0.5, value(name) / 100)),
    down: curved(name, up),
    double: () => editOnce(`${slot}.${name}`, 0),
  });
  const handles = [
    middle("attack_curve", (delay + attack) / 2, 0, 1, -1),
    middle("decay_curve", (hold + decay) / 2, 1, sustain, 1),
    middle("release_curve", (off + release) / 2, sustain, 0, 1),
    dot("delay", delay, 0, timed("delay")),
    dot("attack", attack, 1, timed("attack")),
    dot("hold", hold, 1, timed("hold")),
    dot("decay and sustain", decay, sustain, timed("decay", "sustain")),
    dot("release", release, 0, timed("release")),
  ];

  return (
    <svg
      ref={svg}
      className="editor"
      aria-label={`shape of ${slot}`}
      onPointerDown={(e) => nearest(handles, e, e.pointerType === "touch")?.down(e)}
      onDoubleClick={(e) => nearest(handles, e)?.double?.()}
    >
      <path className="under" d={`${path} Z`} />
      <path className="shape" d={path} />
      <Handles handles={handles} />
    </svg>
  );
}
