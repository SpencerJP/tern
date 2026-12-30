// Automation as the page shows and edits it. A value is how far along its control's travel it is,
// 0 to 1, as in the song.

import type { Param } from "../connection";
import type { Edit, LaneInfo, Point, Target, TrackInfo } from "./generated/song";

/** As `crates/song`: the ends of a volume lane in dB. The low one stands for silence. */
export const QUIETEST = -70;
export const LOUDEST = 12;
/** As `crates/song`. */
const LONGEST = 1 << 28;

const within = (value: number) => Math.max(0, Math.min(1, value));
/** As fine as the song keeps them, so that what comes back is what was sent. */
const tidy = (value: number) => Math.round(within(value) * 1e5) / 1e5;

export const volumeAt = (value: number) => QUIETEST + value * (LOUDEST - QUIETEST);
export const panAt = (value: number) => value * 2 - 1;

export function side(pan: number) {
  const by = Math.round(Math.abs(pan) * 50);
  return by ? `${by} ${pan < 0 ? "left" : "right"}` : "centre";
}

/** What a lane moves, as one word: "volume", "pan" or a parameter's ID. */
export const keyOf = (target: Target) => (target.kind === "param" ? target.param : target.kind);
export const targetOf = (key: string): Target =>
  key === "volume" || key === "pan" ? { kind: key } : { kind: "param", param: key };

/** How a control's values are said and rounded. */
type Scale = {
  name: string;
  /** Whether it holds each value until the next, with none in between. */
  stepped: boolean;
  /** One press of an arrow key. */
  step: number;
  say: (value: number) => string;
  round: (value: number) => number;
};

const every = (step: number) => (value: number) => tidy(Math.round(value / step) * step);
const HALF_DB = 0.5 / (LOUDEST - QUIETEST);

const VOLUME: Scale = {
  name: "Volume",
  stepped: false,
  step: HALF_DB,
  say: (value) => (value <= 0 ? "-inf dB" : `${volumeAt(value).toFixed(1)} dB`),
  round: every(HALF_DB),
};
const PAN: Scale = {
  name: "Pan",
  stepped: false,
  step: 0.01,
  say: (value) => side(panAt(value)),
  round: every(0.01),
};

export const travelOf = (p: Pick<Param, "min" | "max" | "skew">, value: number) =>
  within(((value - p.min) / (p.max - p.min)) ** p.skew);
export const realAt = (p: Pick<Param, "min" | "max" | "skew">, value: number) => p.min + (p.max - p.min) * value ** (1 / p.skew);

function scaleOf(key: string, params: ReadonlyMap<string, Param>): Scale {
  if (key === "volume") return VOLUME;
  if (key === "pan") return PAN;
  const param = params.get(key);
  if (!param) {
    const say = (value: number) => `${Math.round(value * 100)}%`;
    return { name: key, stepped: false, step: 0.01, say, round: tidy };
  }
  const { name, choices, unit } = param;
  const stepped = param.step > 0 || choices.length > 0;
  const whole = (value: number) => Math.round(realAt(param, value));
  return {
    name,
    stepped,
    step: stepped ? 1 / (param.max - param.min) : 0.01,
    say(value) {
      if (choices.length) return choices[whole(value) - param.min] ?? "";
      const real = realAt(param, value);
      const decimals = stepped || (unit === "Hz" && real >= 100) ? 0 : unit === "s" ? 3 : 1;
      return `${real.toFixed(decimals)} ${unit}`.trim();
    },
    round: stepped ? (value) => tidy(travelOf(param, whole(value))) : tidy,
  };
}

/** The lane that a track's row shows. There may be none yet, and then no points. */
export type Row = {
  track: TrackInfo;
  key: string;
  lane: LaneInfo | undefined;
  points: readonly Point[];
  scale: Scale;
  /** Where the control itself is, which counts while there are no points. */
  rest: number;
};

/** Which lane each track shows, by its key, once someone has said. */
let shown: ReadonlyMap<number, string> = new Map();
const listeners = new Set<() => void>();

export const shownLanes = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => shown,
};

function tell(now: typeof shown) {
  shown = now;
  for (const listener of listeners) listener();
}

/** Shows what moves a control. Touching the control does this too, as in Live. */
export function showLane(track: number, key: string) {
  if (shown.get(track) !== key) tell(new Map(shown).set(track, key));
}
export const forgetLanes = () => tell(new Map());

/** `params` are of the chosen track, so a control of another that has no lane is not shown. */
export function rowOf(track: TrackInfo, chosen: boolean, params: ReadonlyMap<string, Param>): Row {
  const find = (key: string | undefined) => track.lanes.find((l) => keyOf(l.target) === key);
  const wanted = shown.get(track.id);
  const lane = find(wanted) ?? (wanted && chosen ? undefined : track.lanes[0]);
  const key = lane ? keyOf(lane.target) : ((chosen && wanted) || "volume");
  const param = params.get(key);
  const rest =
    key === "volume"
      ? within((track.gain_db - QUIETEST) / (LOUDEST - QUIETEST))
      : key === "pan"
        ? (track.pan + 1) / 2
        : param
          ? travelOf(param, param.value)
          : 0;
  return { track, key, lane, points: lane?.points ?? [], scale: scaleOf(key, params), rest };
}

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

/** Puts point `index` somewhere else, or a new one in if there is none. Points it is taken past are
 * gone. Says where in the list it is then. */
export function put(points: readonly Point[], index: number | undefined, to: Point) {
  const at = Math.max(0, Math.min(LONGEST, Math.round(to.at)));
  const from = index ?? firstFrom(points, at + 1);
  const before = points.slice(0, from).filter((p) => p.at <= at);
  const after = points.slice(index === undefined ? from : from + 1).filter((p) => p.at >= at);
  // No more than two at one time, which are a jump.
  if (before.at(-2)?.at === at) before.pop();
  if (after[1]?.at === at) after.shift();
  if (before.at(-1)?.at === at && after[0]?.at === at) before.pop();
  return { points: [...before, { at, value: to.value }, ...after], index: before.length };
}

/** The edit that makes a lane's points these, or nothing if they are. */
export function redrawn({ track, key, lane, points: old }: Row, points: readonly Point[]): Edit | undefined {
  if (!lane) {
    return points.length
      ? { type: "lane.add", track: track.id, target: targetOf(key), points: [...points] }
      : undefined;
  }
  const same = (a?: Point, b?: Point) => a && b && a.at === b.at && a.value === b.value;
  let first = 0;
  while (same(old[first], points[first])) first += 1;
  let last = 0;
  const least = Math.min(old.length, points.length) - first;
  while (last < least && same(old.at(-1 - last), points.at(-1 - last))) last += 1;
  const changed = [...old.slice(first, old.length - last), ...points.slice(first, points.length - last)];
  if (!changed.length) return undefined;
  const start = Math.min(...changed.map((p) => p.at));
  const end = Math.max(...changed.map((p) => p.at));
  const within = points.filter((p) => p.at >= start && p.at <= end);
  return { type: "lane.draw", lane: lane.id, start, end, points: within };
}
