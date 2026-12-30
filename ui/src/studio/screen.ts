// How much room the page has.

import { useSyncExternalStore } from "react";

function screen(query: string) {
  const media = window.matchMedia(query);
  const subscribe = (listener: () => void) => {
    media.addEventListener("change", listener);
    return () => media.removeEventListener("change", listener);
  };
  const get = () => media.matches;
  return { get, use: () => useSyncExternalStore(subscribe, get) };
}

/** The tracks fit beside what is on show, if only by their names. */
export const roomy = screen("(min-width: 720px)");
/** So does all of a track, and every tool has a place of its own. */
export const broad = screen("(min-width: 1100px)");
export const tall = screen("(min-height: 700px)");
export const touched = screen("(pointer: coarse)");
