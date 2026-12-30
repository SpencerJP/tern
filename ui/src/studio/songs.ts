// What can be done with whole songs: opening, copying and deleting them, and files in and out.

import { bounce } from "./bouncing";
import {
  type About,
  copySong,
  dropSong,
  keepOpen,
  listSongs,
  type Patches,
  readSong,
} from "./files";
import { linkTo, songIn } from "./link";
import { complain, couldNotSave, flush, patchesOf, replaceSounds, stop, usedSounds, wholeSong } from "./player";
import { changed, claim, forgetChanges, fresh, library, save, tidy, unsaved, unused } from "./saving";
import { type Opening, openSong, song, songMidi } from "./song";

export const saying = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The largest file that is read, as in Rust. */
const LONGEST = 1 << 26;

/** Has all of the open song on disk, or throws. */
async function settle() {
  await flush();
  while (unsaved()) await save();
  await save();
}

/** Opens a song in place of the one there is, or throws and leaves that. Returns what is not as it
 * was in a file. */
function replace(about: About, opening: Opening, patches: Patches): string[] {
  const before = library.get().now;
  library.set({ now: about });
  try {
    return replaceSounds(patches, () => openSong(opening));
  } catch (error) {
    library.set({ now: before });
    throw error;
  }
}

/** Once a kept song is open: throws out sounds it no longer has, unless another tab may want them.
 * Returns what to be careful of, if anything. */
async function opened(id: string, patches: Patches): Promise<string> {
  if (!(await claim(id))) return "this song is open in another tab too, and each saves over the other";
  const tracks = song.get()?.info.tracks ?? [];
  // A track that this version cannot read may have a sound too.
  const used = tracks.map(patchesOf);
  if (library.get().now.id === id && used.every((keys) => keys)) {
    const variants = tracks.flatMap((t) => t.variants.map((v) => v.patch));
    tidy(patches, new Set([...used.flatMap((keys) => keys!), ...variants]));
  }
  return "";
}

async function openFresh(name = unused("Song", 1), opening: Opening = {}) {
  const about = fresh(name);
  replace(about, opening, new Map());
  await claim(about.id);
}

/** Opens the song of the last visit. Returns what went wrong, if anything. */
export async function openLast(): Promise<string> {
  let last: About | undefined;
  try {
    const kept = await listSongs();
    const songs = kept.songs.sort((a, b) => b.changed - a.changed);
    library.set({ songs });
    last = songs.find((s) => s.id === kept.last) ?? songs[0];
  } catch {
    replace(fresh("Song 1"), {}, new Map());
    return "this browser will not keep anything";
  }
  let wrong = "";
  if (last) {
    try {
      const { patches, ...file } = await readSong(last.id);
      replace(last, file, patches);
      return await opened(last.id, patches);
    } catch (error) {
      wrong = `“${last.name}” could not be opened, so this is a new song: ${saying(error)}`;
    }
  }
  await openFresh();
  return wrong;
}

/** With `discard`, what the open song has unsaved is lost. */
export async function openKept(about: About, discard = false) {
  if (about.id === library.get().now.id) return;
  const { patches, ...file } = await readSong(about.id);
  stop();
  await flush();
  if (discard) forgetChanges();
  else await settle();
  replace(about, file, patches);
  const [careful] = await Promise.all([opened(about.id, patches), keepOpen(about.id)]);
  if (careful) complain(careful);
}

/** `opening` is what is in it, if not what a new song has. */
export async function newSong(discard = false, name?: string, opening?: Opening) {
  stop();
  await flush();
  if (discard) forgetChanges();
  else await settle();
  await openFresh(name, opening);
}

/** Names the open song. */
export function rename(name: string) {
  const { now } = library.get();
  const clean = name.trim();
  if (!clean || clean === now.name) return;
  library.set({ now: { ...now, name: clean } });
  changed(couldNotSave);
}

export async function duplicate(from: About) {
  if (from.id === library.get().now.id) await settle();
  const about = { ...fresh(unused(from.name)), changed: Date.now() };
  await copySong(from.id, about);
  library.set({ songs: [about, ...library.get().songs] });
}

export async function remove(about: About) {
  if (about.id === library.get().now.id) {
    const next = library.get().songs.find((s) => s.id !== about.id);
    // Unsaved, or a full disk would keep it from being deleted.
    if (next) await openKept(next, true);
    else await newSong(true);
  }
  await dropSong(about.id);
  library.set({ songs: library.get().songs.filter((s) => s.id !== about.id) });
}

/** Opens a song or MIDI file as a new song. Returns what is not as it was in the file. */
export async function importFile(file: File): Promise<string[]> {
  if (file.size > LONGEST) throw new Error(`“${file.name}” is too large`);
  const bytes = new Uint8Array(await file.arrayBuffer());
  const midi = String.fromCharCode(...bytes.subarray(0, 4)) === "MThd";
  const patches: Patches = new Map();
  if (!midi) {
    try {
      type File = { patches?: Record<string, unknown> } | null;
      const read = JSON.parse(new TextDecoder().decode(bytes)) as File;
      for (const [key, patch] of Object.entries(read?.patches ?? {})) {
        patches.set(key, JSON.stringify(patch));
      }
    } catch {
      throw new Error(`“${file.name}” is not a song or a MIDI file`);
    }
  }
  stop();
  await settle();
  const name = file.name.replace(/\.[^.]*$/, "").slice(0, 60) || "Song";
  const taken = library.get().songs.some((s) => s.name.toLowerCase() === name.toLowerCase());
  const about = fresh(taken ? unused(name) : name);
  const warnings = replace(about, midi ? { midi: bytes } : { song: bytes }, patches);
  changed(couldNotSave);
  await Promise.all([save(patches), claim(about.id)]);
  return warnings;
}

/** A link that opens a copy of the song, for anyone. */
export async function shareSong(): Promise<string> {
  await flush();
  return linkTo(library.get().now.name, wholeSong());
}

/** Opens the song in the page's address, if there is one, as a new song. Returns what went wrong. */
export async function openLinked(): Promise<string> {
  const { hash } = location;
  try {
    const file = await songIn(hash);
    if (!file) return "";
    // Or opening the page again would make another.
    history.replaceState(null, "", location.pathname);
    return (await importFile(file))[0] ?? "";
  } catch (error) {
    return saying(error);
  }
}

/** Returns the name of the file. */
/** `called` is a name for the file, or it has the song's. */
function download(what: Blob, extension: string, called?: string) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(what);
  // Windows refuses these.
  const name = (called || library.get().now.name).replace(/[\\/:*?"<>|\p{Cc}]/gu, "-");
  link.download = `${name}.${extension}`;
  link.click();
  // The browser may still be reading it.
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
  return link.download;
}

export async function exportSong(called?: string) {
  await flush();
  return download(new Blob([wholeSong()], { type: "application/json" }), "json", called);
}

export const exportMidi = (called?: string) =>
  download(new Blob([songMidi()], { type: "audio/midi" }), "mid", called);

/** Makes a WAV file on a worker, faster than it plays. Returns its name, how loud it gets with 1 as
 * full scale, and what there is to say of it. */
export async function exportWav(progress: (part: number) => void, signal?: AbortSignal, called?: string) {
  await flush();
  const { wav, warnings, peak } = await bounce("wav", wholeSong(), { progress, signal });
  const file = download(wav, "wav", called);
  const says = warnings ? warnings.split("\n") : [];
  if (peak > 1) {
    const over = (20 * Math.log10(peak)).toFixed(1);
    says.push(`It goes ${over} dB over full scale, and will distort unless turned down by that.`);
  }
  return { file, peak, says };
}

/** The names of the wavetables and recordings in the song that did not come with Tern. */
export function carried(): string[] {
  const names = new Set<string>();
  for (const text of usedSounds()) {
    // Reading a patch of megabytes takes a while, and most have neither.
    if (!text.includes('"wavetables"') && !text.includes('"sample"')) continue;
    type Named = { name?: string };
    const patch = JSON.parse(text) as { wavetables?: Record<string, Named>; sample?: Named };
    for (const one of [...Object.values(patch.wavetables ?? {}), patch.sample]) {
      if (one) names.add(one.name || "unnamed");
    }
  }
  return [...names];
}
