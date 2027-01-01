// For what follows the song along but not at every frame, such as a slider that a lane moves.

import { useSyncExternalStore } from "react";
import { here } from "./player";

const EVERY_MS = 100;

/** Where the song was at the last look, in ticks. */
let tick = 0;
let timer: ReturnType<typeof setInterval> | undefined;
const listeners = new Set<() => void>();

/** Hears when the song is somewhere else. */
export function subscribe(listener: () => void) {
  listeners.add(listener);
  timer ??= setInterval(() => {
    const now = here();
    if (now === tick) return;
    tick = now;
    for (const listener of listeners) listener();
  }, EVERY_MS);
  return () => {
    listeners.delete(listener);
    if (listeners.size) return;
    clearInterval(timer);
    timer = undefined;
  };
}

/** Where it was when that was last said. */
export const placeNow = () => tick;

/** Something about the place in the song. Draws again only when that is different. */
export const useAt = <T extends number | string | null>(read: (tick: number) => T): T =>
  useSyncExternalStore(subscribe, () => read(tick));
