// What to try next when settings are searched for that bring a sound near to another. It knows nothing of
// sound: it is told how good each try was. Changes are made to the best few so far, large ones at first
// and ever smaller ones. A few groups do so without knowing of each other, so that not all of them end on
// the same hill beside the mountain, and then become one.

/** One setting. A place along it is 0 to 1, as far as its knob has travelled. */
export type Axis = {
  /** How many values it has, or 0 if it goes evenly. */
  values: number;
  /** Whether those are kinds, of which none is nearer to one than another. */
  kinds: boolean;
};

type Tried = { point: number[]; score: number };

const GROUPS = 3;
/** With more settings than this there is time for one group only. */
const FEW = 6;
/** When they become one, as a share of the time. */
const TOGETHER = 0.6;
/** How many of the best each keeps to go on from. */
const BEST = 8;
/** How far a change goes at first, and at the end, as a share of the travel. */
const FIRST = 0.3;
const LAST = 0.004;

/** How far apart those have to be, as a share of how far a change goes. */
const APART = 0.5;

const within = (value: number) => Math.max(0, Math.min(1, value));

export class Search {
  /** Of each group, the best first. */
  #groups: Tried[][];
  /** The group that each point asked for belongs to. */
  readonly #of = new WeakMap<readonly number[], Tried[]>();
  readonly #axes: readonly Axis[];
  readonly #start: readonly number[];
  readonly #random: () => number;
  #asked = 0;
  #reach = FIRST;

  constructor(axes: readonly Axis[], start: readonly number[], random: () => number = Math.random) {
    this.#axes = axes;
    this.#start = start.map((value, i) => this.#fit(i, value));
    this.#random = random;
    this.#groups = Array.from({ length: axes.length > FEW ? 1 : GROUPS }, () => []);
  }

  /** `value` or the nearest to it that there is. */
  #fit(axis: number, value: number) {
    const { values } = this.#axes[axis]!;
    return values > 1 ? Math.round(within(value) * (values - 1)) / (values - 1) : within(value);
  }

  /** By a bell curve about 0. */
  #bell() {
    return Math.sqrt(-2 * Math.log(1 - this.#random())) * Math.cos(2 * Math.PI * this.#random());
  }

  #below(count: number) {
    return Math.min(count - 1, Math.floor(this.#random() * count));
  }

  /** The best so far. */
  get best(): Tried | undefined {
    return this.#groups.flatMap((g) => g.slice(0, 1)).sort((a, b) => b.score - a.score)[0];
  }

  /** The next point to try. `progress` is how much of the time is used up, 0 to 1. */
  next(progress: number): number[] {
    if (progress >= TOGETHER && this.#groups.length > 1) {
      const all = this.#groups.flat().sort((a, b) => b.score - a.score);
      this.#groups = [all.slice(0, BEST)];
    }
    const asked = this.#asked++;
    const group = this.#groups[asked % this.#groups.length]!;
    const point = asked ? this.#from(group, progress) : [...this.#start];
    this.#of.set(point, group);
    return point;
  }

  #from(best: readonly Tried[], progress: number): number[] {
    const count = this.#axes.length;
    const [first] = best;
    // Nothing is known yet.
    if (!first) return this.#start.map((_, i) => this.#fit(i, this.#random()));
    const reach = (this.#reach = FIRST * (LAST / FIRST) ** within(progress));

    // Better ones more often.
    const from = best[Math.min(this.#below(best.length), this.#below(best.length))]!.point;
    const point = [...from];
    // Where two good ones differ is a way worth going.
    if (best.length > 3 && this.#random() < 0.35) {
      const [a, b] = [best[this.#below(best.length)]!.point, best[this.#below(best.length)]!.point];
      const by = 0.4 + 0.8 * this.#random();
      point.forEach((value, i) => {
        if (!this.#axes[i]!.kinds) point[i] = value + by * (a[i]! - b[i]!) + this.#bell() * reach * 0.1;
      });
      return point.map((value, i) => this.#fit(i, value));
    }
    const must = this.#below(count);
    const others = Math.min(0.5, 1.5 / count);
    for (let i = 0; i < count; i += 1) {
      if (i !== must && this.#random() > others) continue;
      const { values, kinds } = this.#axes[i]!;
      if (kinds) point[i] = this.#below(values) / Math.max(1, values - 1);
      else if (this.#random() < 0.15 * (1 - progress)) point[i] = this.#random();
      else {
        const by = this.#bell() * reach;
        // A change too small to reach the next value would be none.
        const least = values > 1 ? 1 / (values - 1) : 0;
        point[i] = point[i]! + (Math.abs(by) < least ? Math.sign(by) * least : by);
      }
    }
    return point.map((value, i) => this.#fit(i, value));
  }

  /** `score` is how good a point that `next` gave was, or null if it was no good at all. */
  tell(point: readonly number[], score: number | null) {
    if (score === null || Number.isNaN(score)) return;
    // One that has become part of another is no longer looked at.
    const its = this.#of.get(point);
    const best = its && this.#groups.includes(its) ? its : this.#groups[0]!;
    // Of those that are near each other only one is kept, or soon all would be about the first good one,
    // when a better one may be elsewhere.
    const near = (b: Tried) => b.point.every((value, i) => Math.abs(value - point[i]!) <= this.#reach * APART);
    if (best.some((b) => b.score >= score && near(b))) return;
    const kept = best.filter((b) => b.score >= score || !near(b));
    const at = kept.findIndex((b) => b.score < score);
    kept.splice(at < 0 ? kept.length : at, 0, { point: [...point], score });
    best.splice(0, best.length, ...kept.slice(0, BEST));
  }
}
