// What this page has asked the synth to play, from any keyboard, so that the keys on screen can
// show it.

export type Sounding = { note: number; velocity: number; on: number; off: number | null };

/** Seconds, on the clock the times above are read from. */
export const clock = () => performance.now() / 1000;

/** The notes down now, and the latest ones played, oldest first. */
export const held = new Map<number, Sounding>();
export const history: Sounding[] = [];

const listeners = new Set<(struck: Sounding | null) => void>();

/** `struck` is the note that started, or null when one ended. */
export function onNotes(listener: (struck: Sounding | null) => void) {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

export function heard(note: number, velocity: number) {
  const before = held.get(note);
  if (before) before.off = clock();
  const sounding = { note, velocity, on: clock(), off: null };
  held.set(note, sounding);
  history.push(sounding);
  if (history.length > 200) history.shift();
  for (const listener of listeners) listener(sounding);
}

export function ended(note: number) {
  const sounding = held.get(note);
  if (!sounding) return;
  sounding.off = clock();
  held.delete(note);
  for (const listener of listeners) listener(null);
}
