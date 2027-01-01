// Which link of a track's chain is open where its sound is shown: one of its effects, or its instrument.

import { useSyncExternalStore } from "react";
import type { TrackInfo } from "./generated/song";

/** An effect is open only while its track has it. */
let open: { track: number; link: number | undefined } | undefined;
const listeners = new Set<() => void>();

/** Without a link, its instrument. */
export function openLink(track: number, link?: number) {
  open = { track, link };
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

/** The ID of the effect that is open, or nothing for the instrument. */
export function useLink(track: TrackInfo | undefined): number | undefined {
  const now = useSyncExternalStore(subscribe, () => open);
  if (!track || now?.track !== track.id) return undefined;
  return track.effects.find((e) => e.id === now.link)?.id;
}
