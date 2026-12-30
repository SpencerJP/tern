// Variations of a track's sound, to choose between by ear. Each is a patch of its own, and the song says
// which one the track plays, so to turn to another is an edit like any other and can be undone. What a
// file has is only that one: the others are kept beside the song (crates/song/src/edit.rs, `Variant`).

import type { TrackInfo, Variant } from "./generated/song";
import { addSound, soundOf, turned } from "./player";
import { edit, song } from "./song";

/** As `crates/song`. */
export const MOST_VARIANTS = 8;

const quoted = (all: readonly Variant[]) => all.map((v) => `"${v.name}"`).join(", ");

/** The variations of a track, which has one if nobody has made any. */
export const variantsOf = ({ variants, patch, preset }: TrackInfo): readonly Variant[] =>
  variants.length ? variants : [{ name: "A", patch: patch ?? "", preset }];

export const inUse = (track: TrackInfo) => variantsOf(track).find((v) => v.patch === track.patch);

function find(id: number): TrackInfo {
  const track = song.get()?.info.tracks.find((t) => t.id === id);
  if (track?.patch) return track;
  throw new Error("that track is gone, or this version cannot play it");
}

function named(track: TrackInfo, name: string): Variant {
  const all = variantsOf(track);
  const found = all.find((v) => v.name.toLowerCase() === String(name).trim().toLowerCase());
  if (found) return found;
  throw new Error(`there is no variation ${JSON.stringify(name)}; there are: ${quoted(all)}`);
}

/** The first letter that is free. */
function letter(all: readonly Variant[]) {
  const taken = new Set(all.map((v) => v.name.toUpperCase()));
  return [..."ABCDEFGHIJKLMNOPQ"].find((l) => !taken.has(l))!;
}

/** What another variation would be called, or throws if there cannot be one. */
export function checkRoom(id: number, name?: string): string {
  const all = variantsOf(find(id));
  const called = name === undefined ? letter(all) : String(name).trim();
  if (!called) throw new Error("a variation needs a name");
  if (all.length >= MOST_VARIANTS) {
    throw new Error(`a track has at most ${MOST_VARIANTS} variations: keep("${all[0]!.name}") drops the others`);
  }
  if (all.some((v) => v.name.toLowerCase() === called.toLowerCase())) {
    throw new Error(`there already is a variation "${called}": use("${called}") turns to it`);
  }
  return called;
}

/** Copies the sound that a track has now, or takes this patch, and turns to that. Returns its name. */
export async function addVariant(id: number, name?: string, text?: string): Promise<string> {
  checkRoom(id, name);
  const patch = await addSound(id, text ?? (await soundOf(id)));
  // As it is by now.
  const called = checkRoom(id, name);
  const track = find(id);
  const variants = [...variantsOf(track), { name: called, patch, preset: track.preset }];
  edit({ type: "track.variants", track: id, patch, variants });
  await turned();
  return called;
}

export async function useVariant(id: number, name: string) {
  const track = find(id);
  const { patch } = named(track, name);
  if (patch === track.patch) return;
  edit({ type: "track.variants", track: id, patch, variants: [...variantsOf(track)] });
  await turned();
}

/** Drops all but one, which the track then plays. */
export async function keepVariant(id: number, name: string) {
  const track = find(id);
  const one = named(track, name);
  if (!track.variants.length) return;
  edit({ type: "track.variants", track: id, patch: one.patch, variants: [one] });
  await turned();
}
