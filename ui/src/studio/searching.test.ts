import assert from "node:assert/strict";
import { test } from "node:test";
import { type Axis, Search } from "./searching.ts";

/** Chance that is the same each time. */
function chance(seed: number) {
  let state = seed;
  return () => {
    state = (Math.imul(state, 1_664_525) + 1_013_904_223) >>> 0;
    return state / 2 ** 32;
  };
}

const even: Axis = { values: 0, kinds: false };

function run(axes: Axis[], start: number[], score: (point: number[]) => number | null, tries: number, seed: number) {
  const search = new Search(axes, start, chance(seed));
  for (let i = 0; i < tries; i += 1) {
    const point = search.next(i / tries);
    assert.ok(point.every((value) => value >= 0 && value <= 1), String(point));
    search.tell(point, score(point));
  }
  return search.best!;
}

test("the first try is where it starts", () => {
  const search = new Search([even, { values: 3, kinds: true }], [0.2, 0.5]);
  assert.deepEqual(search.next(0), [0.2, 0.5]);
});

test("it finds a peak, and not only the hill beside it", () => {
  const peak = [0.8, 0.1, 0.45, 0.6];
  const score = (point: number[]) => {
    const far = Math.hypot(...point.map((value, i) => value - peak[i]!));
    const hill = Math.hypot(...point.map((value) => value - 0.2));
    return Math.max(100 - 100 * far, 80 - 60 * hill);
  };
  const scores = [1, 2, 3, 4, 5, 6, 7, 8].map((seed) => run([even, even, even, even], [0.2, 0.2, 0.2, 0.2], score, 1500, seed).score);
  assert.ok(scores.filter((s) => s > 98).length >= 7, String(scores));
});

test("kinds and whole numbers are only what they can be", () => {
  const axes: Axis[] = [{ values: 6, kinds: true }, { values: 9, kinds: false }, even];
  const seen = new Set<number>();
  const best = run(axes, [0, 0.5, 0.5], ([kind, octave, level]) => {
    assert.ok(Math.abs(kind! * 5 - Math.round(kind! * 5)) < 1e-9 && Math.abs(octave! * 8 - Math.round(octave! * 8)) < 1e-9);
    seen.add(Math.round(kind! * 5));
    return (Math.round(kind! * 5) === 3 ? 50 : 0) - 40 * Math.abs(octave! - 0.75) - 10 * Math.abs(level! - 0.3);
  }, 400, 5);
  assert.equal(seen.size, 6);
  assert.ok(best.score > 49.5, String(best.score));
});

test("a try that is no good is not gone on from", () => {
  const best = run([even], [0.9], ([at]) => (at! > 0.5 ? null : at!), 300, 9);
  assert.ok(best.score > 0.49);
  assert.equal(new Search([even], [0]).best, undefined);
});
