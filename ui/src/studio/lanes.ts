// What the song's automation means: a value is how far along its control's travel it is, 0 to 1.

import type { Param } from "../connection";
import type { Point, Target } from "./generated/song";

/** As `crates/song`: the ends of a volume lane in dB. The low one stands for silence. */
export const QUIETEST = -70;
export const LOUDEST = 12;

export const within = (value: number) => Math.max(0, Math.min(1, value));
/** As fine as the song keeps them, so that what comes back is what was sent. */
export const tidy = (value: number) => Math.round(within(value) * 1e5) / 1e5;

export const volumeAt = (value: number) => QUIETEST + value * (LOUDEST - QUIETEST);
export const panAt = (value: number) => value * 2 - 1;

export function side(pan: number) {
  const by = Math.round(Math.abs(pan) * 50);
  return by ? `${by} ${pan < 0 ? "left" : "right"}` : "centre";
}

/** What a lane moves, as one word: "volume", "pan", a parameter's ID, or one of an effect of the track's,
 * such as "12/threshold". */
export const keyOf = (target: Target) =>
  target.kind === "param" ? target.param : target.kind === "effect" ? `${target.effect}/${target.param}` : target.kind;
export function targetOf(key: string): Target {
  if (key === "volume" || key === "pan") return { kind: key };
  const [, effect, param] = /^(\d+)\/(.+)$/.exec(key) ?? [];
  return effect && param ? { kind: "effect", effect: Number(effect), param } : { kind: "param", param: key };
}

export const travelOf = (p: Pick<Param, "min" | "max" | "skew">, value: number) =>
  within(((value - p.min) / (p.max - p.min)) ** p.skew);
export const realAt = (p: Pick<Param, "min" | "max" | "skew">, value: number) => p.min + (p.max - p.min) * value ** (1 / p.skew);

/** The first point at or after a time. */
export function firstFrom(points: readonly Point[], tick: number) {
  let [low, high] = [0, points.length];
  while (low < high) {
    const middle = (low + high) >> 1;
    if (points[middle]!.at < tick) low = middle + 1;
    else high = middle;
  }
  return low;
}

/** Where a lane is at a time, as the player works it out. */
export function valueAt(points: readonly Point[], tick: number, stepped = false): number | undefined {
  let next = firstFrom(points, tick);
  while (points[next]?.at === tick) next += 1;
  const [a, b] = [points[next - 1], points[next]];
  if (!a || !b || stepped) return (a ?? b)?.value;
  return a.value + ((b.value - a.value) * (tick - a.at)) / (b.at - a.at);
}
