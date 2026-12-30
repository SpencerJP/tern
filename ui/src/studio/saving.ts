// Which songs there are, which of them is open, and saving that one as it changes.

import { type About, dropPatches, freshId, keepPatch, keepSong, type Patches } from "./files";
import { songFile, variantsNow } from "./song";

/** How long after an edit the song is saved. */
const QUIET_MS = 500;

/** `songs` has the open one only once it has been saved: a new song nobody touched is not kept. */
export type Library = { songs: readonly About[]; now: About };

export const fresh = (name: string): About => ({ id: freshId(), name, changed: 0 });

let state: Library = { songs: [], now: fresh("Song 1") };
const listeners = new Set<() => void>();

export const library = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => state,
  set(change: Partial<Library>) {
    state = { ...state, ...change };
    for (const listener of listeners) listener();
  },
};

/** The first of "name 2", "name 3", ... that no song has, or counting from another number. */
export function unused(name: string, first = 2) {
  const taken = new Set(state.songs.map((s) => s.name.toLowerCase()));
  const stem = name.replace(/ \d+$/, "") || "Song";
  for (let i = first; ; i += 1) if (!taken.has(`${stem} ${i}`.toLowerCase())) return `${stem} ${i}`;
}

let dirty = false;
let timer: ReturnType<typeof setTimeout> | undefined;
let writing: Promise<void> = Promise.resolve();

export const unsaved = () => dirty;

/** Call when the open song has changed. It is saved once it has been left alone for a moment. */
export function changed(fail: () => void) {
  dirty = true;
  clearTimeout(timer);
  timer = setTimeout(() => void save().catch(fail), QUIET_MS);
}

/** Its changes are not wanted. */
export function forgetChanges() {
  clearTimeout(timer);
  dirty = false;
}

/** Saves the open song now if it has changed. Settles once it is on disk, or has been refused. */
export function save(patches?: Patches): Promise<void> {
  if (!dirty) return writing;
  forgetChanges();
  const about = { ...state.now, changed: Date.now() };
  library.set({ now: about, songs: [about, ...state.songs.filter((s) => s.id !== about.id)] });
  writing = keepSong(about, songFile(), variantsNow(), patches);
  // It is asked about again, and then tried again.
  writing.catch(() => {
    dirty = true;
    writing = Promise.resolve();
  });
  return writing;
}

export const keepSound = (key: string, patch: string) => keepPatch(state.now.id, key, patch);

let release: (() => void) | undefined;

/** Says that a song is open here, and answers whether no other tab has it open. */
export async function claim(id: string): Promise<boolean> {
  release?.();
  release = undefined;
  // Old browsers cannot tell.
  if (!navigator.locks) return true;
  return new Promise((resolve) => {
    const held = navigator.locks.request(`tern-studio:${id}`, { ifAvailable: true }, (lock) => {
      resolve(lock !== null);
      return lock ? new Promise<void>((done) => (release = done)) : undefined;
    });
    held.catch(() => resolve(true));
  });
}

/** Deletes the open song's patches that nothing uses. Undo does not go back to before a song was
 * opened, so that is the time for it. */
export function tidy(patches: Patches, used: ReadonlySet<string>) {
  const spare = [...patches.keys()].filter((key) => !used.has(key));
  for (const key of spare) patches.delete(key);
  if (spare.length) void dropPatches(state.now.id, spare).catch(() => {});
}
