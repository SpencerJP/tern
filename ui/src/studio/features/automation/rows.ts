// The lane that each track's row shows, and what is done to it.

import type { Param } from "../../../connection";
import { knobsAlong, paramAt } from "../../effects";
import { instrumentOf } from "../../feature";
import type { Edit, LaneInfo, Point, TrackInfo } from "../../generated/song";
import {
  firstFrom,
  keyOf,
  LOUDEST,
  panAt,
  QUIETEST,
  realAt,
  side,
  targetOf,
  tidy,
  travelOf,
  volumeAt,
  within,
} from "../../lanes";
import { kept } from "../../settings";
import { song } from "../../song";

export const prefs = kept("automation", {
  /** Whether the timeline shows automation, to draw it, in place of the clips. */
  automation: false,
});

/** As `crates/song`. */
const LONGEST = 1 << 28;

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

function scaleOf(key: string, param: Param | undefined): Scale {
  if (key === "volume") return VOLUME;
  if (key === "pan") return PAN;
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
  const param = params.get(key) ?? paramAt(track.effects, key);
  const rest =
    key === "volume"
      ? within((track.gain_db - QUIETEST) / (LOUDEST - QUIETEST))
      : key === "pan"
        ? (track.pan + 1) / 2
        : param
          ? travelOf(param, param.value)
          : 0;
  return { track, key, lane, points: lane?.points ?? [], scale: scaleOf(key, param), rest };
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

/** A point that is chosen, by its place in its lane. */
type Dot = { track: number; key: string; index: number };
let dot: Dot | null = null;
const watching = new Set<() => void>();

export const dots = {
  subscribe(listener: () => void) {
    watching.add(listener);
    return () => void watching.delete(listener);
  },
  get: () => dot,
  set(to: Dot | null) {
    dot = to;
    for (const listener of watching) listener();
  },
};

/** Which of a row's points is chosen, if one is. */
export const dotOf = ({ track, key, points }: Row): number | undefined =>
  dot && dot.track === track.id && dot.key === key && dot.index < points.length ? dot.index : undefined;

/** A choice of point is for the track being worked on. */
export function followChoice() {
  let last = "";
  song.subscribe(() => {
    const state = song.get();
    const now = `${state?.opened} ${state?.track?.id}`;
    if (now === last) return;
    last = now;
    if (dot) dots.set(null);
  });
}

/** A track's knobs: the synth's, if it has one, and its effects'. The synth last on show may have left its own. */
export const knobsOf = (track: TrackInfo | undefined, params: ReadonlyMap<string, Param>): ReadonlyMap<string, Param> =>
  new Map([...(instrumentOf(track) ? [] : params), ...knobsAlong(track?.effects ?? [])]);
