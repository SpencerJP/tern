// Which parts of the synth the current patch does anything with.

import type { Param, Point, Route } from "./connection";

/** "lfo1.rate" belongs to "lfo1", and "fx.delay.time" to "fx.delay". */
const partOf = (id: string) => id.split(".").slice(0, id.startsWith("fx.") ? 2 : 1).join(".");

/**
 * Every part, such as "osc2", "lfo1" or "fx.delay", that differs from a new patch: a control away
 * from its default, a drawn shape, or a modulation route from it or to it.
 */
export function changedParts(
  params: ReadonlyMap<string, Param>,
  routes: readonly Route[],
  lfos: ReadonlyMap<string, Point[]>,
): ReadonlySet<string> {
  const parts = new Set<string>(lfos.keys());
  for (const { id, value, default: usual, min, max } of params.values()) {
    // A little slack, for values that have been through a preset file.
    if (Math.abs(value - usual) > (max - min) * 1e-5) parts.add(partOf(id));
  }
  for (const { src, via, dst } of routes) {
    parts.add(src);
    if (via) parts.add(via);
    parts.add(partOf(dst));
  }
  return parts;
}
