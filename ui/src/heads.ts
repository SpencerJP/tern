// Drawing where envelopes and LFOs have got to. These move many times a second, so what shows
// them changes the page itself rather than having React draw it all again.

import { useLayoutEffect, useRef } from "react";
import { playing } from "./connection";
import type { PlayheadInfo } from "./generated/protocol";

export type Head = PlayheadInfo;

/** Calls `draw` with where `source` is in each voice, the newest first: now, whenever it moves, and
 * after every render, since what it is drawn on may have changed. */
export function useHeads(source: string, draw: (heads: readonly Head[]) => void) {
  const latest = useRef(draw);
  latest.current = draw;
  const update = () => latest.current(playing.get().filter((h) => h.source === source));
  useLayoutEffect(update);
  useLayoutEffect(() => {
    update();
    return playing.subscribe(update);
  }, [source]);
}
