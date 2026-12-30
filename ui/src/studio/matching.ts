// Has the variations of a track, and the reference, heard as loud as the quietest of them, because the
// louder of two sounds seems the better one. A worker measures each. Only what is heard is turned down:
// not the track's volume, nor anything that is exported.

import { loudnessOf, loudnessOfReference, together } from "./analysis";
import type { TrackInfo } from "./generated/song";
import { flush, hearSounds, setTrims, wholeTrack } from "./player";
import { references } from "./references";
import { follow, song } from "./song";
import { variantsOf } from "./variants";

/** How long a track is left alone before it is measured again, in ms. */
const SETTLE = 600;

export type Matched = {
  /** In LUFS by the names of the variations, and null for one that is silent. */
  loudness: ReadonlyMap<string, number | null>;
  reference: number | null;
  /** The quietest of all. */
  level: number | null;
};

type One = { busy: boolean; matched: Matched | undefined; trims: ReadonlyMap<string, number> };

/** The tracks that are matched. */
let ones: ReadonlyMap<number, One> = new Map();
const listeners = new Set<() => void>();
const timers = new Map<number, ReturnType<typeof setTimeout>>();
/** What was measured last, by the key of its patch: a track with that sound, as a file, and how loud. */
const known = new Map<string, { file: string; loudness: number | null }>();
const decoder = new TextDecoder();

export const matching = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => ones,
};

function put(track: number, one: One | undefined) {
  const next = new Map(ones);
  if (one) next.set(track, one);
  else next.delete(track);
  ones = next;
  setTrims(new Map([...ones.values()].flatMap((o) => [...o.trims])));
  for (const listener of listeners) listener();
}

const find = (id: number) => song.get()?.info.tracks.find((t) => t.id === id);

/** The reference that is chosen, if there is one. */
const chosen = () => {
  const { all, chosen } = references.get();
  return all.find((r) => r.id === chosen);
};

/** By how much the reference is turned down while a track is on show, in dB. */
export function referenceTrim(track: number | undefined): number {
  const matched = ones.get(track ?? -1)?.matched;
  return matched && matched.reference !== null ? matched.level! - matched.reference : 0;
}

async function loudness(track: TrackInfo, key: string) {
  const file = decoder.decode(wholeTrack(track, key));
  const last = known.get(key);
  if (last?.file === file) return last.loudness;
  const found = await loudnessOf(file);
  known.set(key, { file, loudness: found });
  return found;
}

const measuring = new Map<number, Promise<void>>();

/** Measures a track's sounds until they are as they were when it began. */
async function measure(id: number) {
  const { opened } = song.get()!;
  const gone = () => !ones.has(id) || song.get()!.opened !== opened;
  for (;;) {
    await flush();
    const track = find(id);
    if (gone() || !track?.patch) return;
    clearTimeout(timers.get(id));
    timers.delete(id);
    put(id, { ...ones.get(id)!, busy: true });
    const all = variantsOf(track);
    const reference = chosen();
    const [loud, other] = await Promise.all([
      together(all, (v) => loudness(track, v.patch)),
      reference ? loudnessOfReference(reference) : null,
    ]);
    if (gone()) return;
    // Something has changed meanwhile.
    if (timers.has(id)) continue;
    const heard = [...loud, other].filter((l) => l !== null);
    const level = heard.length ? Math.min(...heard) : null;
    const trims = all.map((v, i) => [v.patch, loud[i] === null ? 0 : level! - loud[i]!] as const);
    const matched = {
      loudness: new Map(all.map((v, i) => [v.name, loud[i]!])),
      reference: other,
      level,
    };
    return put(id, { busy: false, matched, trims: new Map(trims) });
  }
}

/** Measures one now, or waits for that to be over if it has begun. */
function begin(id: number): Promise<void> {
  const under = measuring.get(id);
  if (under) return under;
  const begun = measure(id).finally(() => measuring.delete(id));
  measuring.set(id, begun);
  return begun;
}

/** Starts or stops matching a track. Settles once it is matched, and gives what was found. */
export async function match(id: number, on: boolean): Promise<Matched | undefined> {
  if (!on) {
    clearTimeout(timers.get(id));
    timers.delete(id);
    put(id, undefined);
    return undefined;
  }
  if (!ones.has(id)) put(id, { busy: true, matched: undefined, trims: new Map() });
  try {
    await begin(id);
  } catch (error) {
    put(id, undefined);
    throw error;
  }
  return ones.get(id)?.matched;
}

/** Has a track measured once it has been left alone. */
function changed(id: number, fail: (error: unknown) => void) {
  if (!ones.has(id)) return;
  clearTimeout(timers.get(id));
  const again = () => match(id, true).catch(fail);
  timers.set(id, setTimeout(again, SETTLE));
}

/** What of a track counts for how loud it is, but for its notes and its sound. */
const levels = ({ gain_db, pan, lanes, variants }: TrackInfo) =>
  JSON.stringify([gain_db, pan, lanes, variants.map((v) => v.patch)]);

/** Keeps up with what changes. Call after `followSong`. */
export function followMatched(fail: (error: unknown) => void) {
  let sent = new Map<number, string>();
  let tempo = "";
  follow(({ info, tracks, fresh }) => {
    if (fresh) {
      for (const timer of timers.values()) clearTimeout(timer);
      timers.clear();
      known.clear();
      for (const id of ones.keys()) put(id, undefined);
    }
    const now = new Map(info.tracks.map((t) => [t.id, levels(t)]));
    const other = tempo !== JSON.stringify(info.tempo);
    tempo = JSON.stringify(info.tempo);
    for (const id of ones.keys()) {
      if (!now.has(id)) put(id, undefined);
      else if (other || tracks.includes(id) || now.get(id) !== sent.get(id)) changed(id, fail);
    }
    sent = now;
  });
  hearSounds((id) => changed(id, fail));
  let reference = chosen();
  references.subscribe(() => {
    if (chosen() === reference) return;
    reference = chosen();
    for (const id of ones.keys()) changed(id, fail);
  });
}
