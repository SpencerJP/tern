// Recordings to hold a sound against. They are likely someone else's, so they are no part of a song and
// can be in nothing that is exported: this browser keeps them, in a database of their own. A whole file
// is kept as it came, and which part of it counts.

import { kept } from "../../settings";

/** Samples a second: what `bounce_reference` takes. */
const RATE = 48_000;
/** In seconds. The most of a file that counts, the least, and the longest file there can be. */
export const LONGEST_PART = 30;
const SHORTEST_PART = 0.05;
const LONGEST_FILE = 600;
const LARGEST_FILE = 1 << 27;

const DATABASE = "tern-studio-references";
/** What the list shows of each, by ID, and apart from that the files. */
const ABOUT = "about";
const FILES = "files";

export type Reference = {
  id: string;
  name: string;
  /** How long the file is. */
  seconds: number;
  /** The part that counts, in seconds. */
  start: number;
  length: number;
};

export type Part = { start?: number; length?: number };

/** One that was read, and how far its wave goes in each `BLOCK` of samples: least, most, least... */
export type Heard = { audio: AudioBuffer; peaks: Float32Array };
export const BLOCK = 64;

export const prefs = kept("reference", {
  /** Whether the panel to compare with a recording is open. */
  reference: false,
});

type State = { all: readonly Reference[]; chosen: string | undefined };
let state: State = { all: [], chosen: undefined };
const listeners = new Set<() => void>();
export const references = {
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  },
  get: () => state,
};

/** The one that is compared with, if there is one. */
export const chosenReference = () => state.all.find((r) => r.id === state.chosen);

function tell(change: Partial<State>) {
  state = { ...state, ...change };
  for (const listener of listeners) listener();
}

const done = <T>(request: IDBRequest<T>) =>
  new Promise<T>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });

let opened: Promise<IDBDatabase> | undefined;

function open() {
  opened ??= (async () => {
    const opening = indexedDB.open(DATABASE, 1);
    opening.onupgradeneeded = () => {
      for (const store of [ABOUT, FILES]) opening.result.createObjectStore(store);
    };
    const database = await done(opening);
    const all = await done(
      database.transaction(ABOUT).objectStore(ABOUT).getAll() as IDBRequest<Reference[]>,
    );
    tell({ all, chosen: all.at(-1)?.id });
    return database;
  })();
  return opened;
}

/** Settles once it is on disk. */
async function write(act: (store: (name: string) => IDBObjectStore) => void) {
  const transaction = (await open()).transaction([ABOUT, FILES], "readwrite");
  await new Promise<void>((resolve, reject) => {
    transaction.oncomplete = () => resolve();
    transaction.onabort = () => reject(transaction.error);
    act((name) => transaction.objectStore(name));
  });
}

let last: Promise<unknown> = Promise.resolve();

/** One after another, so that what is asked of a file that is still being read waits for it. */
function inTurn<T>(act: () => Promise<T>): Promise<T> {
  const next = last.then(async () => {
    await open();
    return act();
  });
  last = next.catch(() => {});
  return next;
}

/** Has the kept ones listed. */
export const openReferences = () => inTurn(async () => state.all);

/** What a file says of its length, before all of it is unpacked. Some do not say. */
function lasts(bytes: ArrayBuffer): Promise<number | undefined> {
  const address = URL.createObjectURL(new Blob([bytes]));
  return new Promise<number | undefined>((resolve) => {
    const file = new Audio();
    file.preload = "metadata";
    file.onloadedmetadata = () => resolve(file.duration);
    file.onerror = () => resolve(undefined);
    setTimeout(() => resolve(undefined), 5000);
    file.src = address;
  }).finally(() => URL.revokeObjectURL(address));
}

async function read(bytes: ArrayBuffer): Promise<Heard> {
  let audio: AudioBuffer;
  try {
    // Unlike one that plays, it needs no click. It takes the bytes away.
    audio = await new OfflineAudioContext(2, 1, RATE).decodeAudioData(bytes.slice(0));
  } catch {
    throw new Error("this browser cannot read that as audio: WAV and MP3 files are the surest");
  }
  const [left, right] = sides(audio);
  const peaks = new Float32Array(2 * Math.ceil(audio.length / BLOCK));
  for (let i = 0; i < audio.length; i += 1) {
    const at = 2 * Math.floor(i / BLOCK);
    const sample = (left[i]! + right[i]!) / 2;
    if (sample < peaks[at]!) peaks[at] = sample;
    if (sample > peaks[at + 1]!) peaks[at + 1] = sample;
  }
  return { audio, peaks };
}

/** Both are the same if there is one channel. */
function sides(audio: AudioBuffer) {
  return [audio.getChannelData(0), audio.getChannelData(Math.min(1, audio.numberOfChannels - 1))] as const;
}

/** The one that was asked for last. A song of five minutes takes 115 MB. */
let held: { id: string; heard: Promise<Heard> } | undefined;

export function hear(id: string): Promise<Heard> {
  if (held?.id !== id) {
    const heard = (async () => {
      const files = (await open()).transaction(FILES).objectStore(FILES);
      const bytes = await done(files.get(id) as IDBRequest<unknown>);
      if (!(bytes instanceof ArrayBuffer)) throw new Error("the reference's file is missing");
      return read(bytes);
    })();
    held = { id, heard };
    heard.catch(() => {
      if (held?.heard === heard) held = undefined;
    });
  }
  return held!.heard;
}

/** The part that counts, left and right by turns. */
export async function partOf({ id, start, length }: Reference): Promise<Float32Array<ArrayBuffer>> {
  const { audio } = await hear(id);
  const [left, right] = sides(audio);
  const from = Math.min(audio.length - 1, Math.round(start * RATE));
  const frames = Math.min(audio.length - from, Math.round(length * RATE));
  const part = new Float32Array(2 * frames);
  for (let i = 0; i < frames; i += 1) {
    part[2 * i] = left[from + i]!;
    part[2 * i + 1] = right[from + i]!;
  }
  return part;
}

/** Throws if there is no such part. */
function placed(seconds: number, { start = 0, length }: Part) {
  const says = (value: unknown) => JSON.stringify(value);
  const latest = seconds - SHORTEST_PART;
  if (typeof start !== "number" || !(start >= 0 && start <= latest)) {
    const range = `${Math.floor(latest * 100) / 100}`;
    throw new Error(`start must be a number of seconds from 0 to ${range}, not ${says(start)}`);
  }
  const most = Math.min(LONGEST_PART, seconds - start);
  if (length === undefined) return { start, length: most };
  if (typeof length !== "number" || !(length >= SHORTEST_PART && length <= LONGEST_PART)) {
    const range = `${SHORTEST_PART} to ${LONGEST_PART}`;
    throw new Error(`length must be a number of seconds from ${range}, not ${says(length)}`);
  }
  return { start, length: Math.min(length, most) };
}

/** Keeps a file, in place of any that has the name. */
export const addReference = (file: Blob, name: string, part: Part = {}) =>
  inTurn(async () => {
    if (file.size > LARGEST_FILE) throw new Error("that file is too large: cut the part you need out of it");
    const bytes = await file.arrayBuffer();
    const said = await lasts(bytes);
    if (said !== undefined && said > LONGEST_FILE) {
      throw new Error("that file is longer than ten minutes: cut the part you need out of it");
    }
    const heard = await read(bytes);
    const seconds = heard.audio.duration;
    if (seconds < SHORTEST_PART) throw new Error("that file has next to no sound in it");
    const before = state.all.find((r) => r.name === name);
    // Its place in the list goes by the ID.
    const id = before?.id ?? Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
    const added: Reference = { id, name, seconds, ...placed(seconds, part) };
    await write((store) => {
      store(FILES).put(bytes, id);
      store(ABOUT).put(added, id);
    });
    held = { id, heard: Promise.resolve(heard) };
    tell({ all: [...state.all.filter((r) => r !== before), added], chosen: id });
    return added;
  });

/** One by its name. The ending can be left out. */
export const findReference = (name: string) =>
  inTurn(async () => {
    const wanted = name.toLowerCase();
    const { all } = state;
    const found =
      all.find((r) => r.name.toLowerCase() === wanted) ??
      all.find((r) => r.name.toLowerCase().replace(/\.\w+$/, "") === wanted);
    if (found) return found;
    const there = all.map((r) => `"${r.name}"`).join(", ") || "none";
    throw new Error(
      `there is no reference "${name}"; there are: ${there}. A page cannot open a file by its name: tern.help("reference") says how to hand it one`,
    );
  });

/** Has another part of it count. */
export const setPart = (id: string, part: Part) =>
  inTurn(async () => {
    const before = state.all.find((r) => r.id === id);
    if (!before) throw new Error("that reference is gone");
    const changed = { ...before, ...placed(before.seconds, part) };
    await write((store) => void store(ABOUT).put(changed, id));
    tell({ all: state.all.map((r) => (r.id === id ? changed : r)) });
    return changed;
  });

export const removeReference = (id: string) =>
  inTurn(async () => {
    await write((store) => {
      store(ABOUT).delete(id);
      store(FILES).delete(id);
    });
    if (held?.id === id) held = undefined;
    const all = state.all.filter((r) => r.id !== id);
    tell({ all, chosen: state.chosen === id ? all.at(-1)?.id : state.chosen });
  });

export const chooseReference = (id: string) => tell({ chosen: id });
