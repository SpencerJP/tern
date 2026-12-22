import { type PointerEvent as ReactPointerEvent, useState } from "react";
import { type Param, beginEdit, edit, editOnce, endEdit } from "./connection";
import { bend } from "./curve";
import { clamp, follow } from "./drag";

const W = 640;
const H = 150;
const PAD = 8;
/** The widest a timed stage can be, and the narrowest, so that handles never sit on each other. */
const WIDE = 110;
const NARROW = 16;
const SUSTAIN = 70;

/** An envelope drawn as its shape. Drag the dots for times and level, the small ones for curves. */
export function EnvEditor({ slot, params }: { slot: string; params: ReadonlyMap<string, Param> }) {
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
  const zoom = held ?? Math.max(1, fit);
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
    const scale = e.currentTarget.closest("svg")!.getBoundingClientRect().width / W;
    follow(
      e,
      (dx, dy) => {
        const next = clamp(from + dx / scale / zoom / (WIDE - NARROW));
        edit(`${slot}.${time}`, p.min + (p.max - p.min) * Math.pow(next, 1 / p.skew));
        if (level) {
          const moved = fromLevel - (dy / scale / (H - 2 * PAD)) * 100;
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

  const dot = (label: string, x: number, level: number, down: (e: ReactPointerEvent) => void) => (
    <circle className="dot" aria-label={label} cx={x} cy={y(level)} r={7} onPointerDown={down}>
      <title>{label}</title>
    </circle>
  );
  const middle = (name: string, x: number, a: number, b: number, up: number) => (
    <circle
      className="dot curve"
      aria-label={name.replace("_", " ")}
      cx={x}
      cy={y(a + (b - a) * bend(0.5, value(name) / 100))}
      r={5}
      onPointerDown={curved(name, up)}
      onDoubleClick={() => editOnce(`${slot}.${name}`, 0)}
    >
      <title>Drag up or down to bend; double-click for straight</title>
    </circle>
  );

  return (
    <svg className="editor" viewBox={`0 0 ${W} ${H}`} aria-label={`shape of ${slot}`}>
      <path className="shape" d={path} />
      {dot("delay", delay, 0, timed("delay"))}
      {dot("attack", attack, 1, timed("attack"))}
      {dot("hold", hold, 1, timed("hold"))}
      {dot("decay and sustain", decay, sustain, timed("decay", "sustain"))}
      {dot("release", release, 0, timed("release"))}
      {middle("attack_curve", (delay + attack) / 2, 0, 1, -1)}
      {middle("decay_curve", (hold + decay) / 2, 1, sustain, 1)}
      {middle("release_curve", (off + release) / 2, sustain, 0, 1)}
    </svg>
  );
}
