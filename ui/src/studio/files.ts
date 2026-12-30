// What the studio keeps between visits, in IndexedDB. A song has its document, and beside it each
// patch, so that moving a note does not write every wavetable again, and which of those are variations. What the list shows of it is
// apart too, so that songs need not be read for that. Presets are the synth's (../storage).

const STORE = "files";
/** Every site under one host shares its storage, so the name says whose this is. */
const DATABASE = "tern-studio";
/** The ID of the song that was open last. */
const OPEN = "open";
const ABOUT = "about:";
const SONG = "song:";
const PATCH = "patch:";
const VARIANTS = "variants:";

export type About = {
  id: string;
  name: string;
  /** When it was last saved, as `Date.now()`. */
  changed: number;
};

/** Patches by the keys a song knows them by. */
export type Patches = Map<string, string>;

const done = <T>(request: IDBRequest<T>) =>
  new Promise<T>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });

let opened: Promise<IDBDatabase> | undefined;

function open() {
  opened ??= (async () => {
    const opening = indexedDB.open(DATABASE, 1);
    opening.onupgradeneeded = () => opening.result.createObjectStore(STORE);
    const database = await done(opening);
    await write(database, moveOld);
    return database;
  })();
  return opened;
}

/** Settles once all of it is on disk, or none. `act` may wait for the store and nothing else. */
function write(database: IDBDatabase, act: (store: IDBObjectStore) => void | Promise<void>) {
  return new Promise<void>((resolve, reject) => {
    const transaction = database.transaction(STORE, "readwrite");
    transaction.oncomplete = () => resolve();
    transaction.onabort = () => reject(transaction.error);
    Promise.resolve(act(transaction.objectStore(STORE))).catch((error: unknown) => {
      reject(error);
      try {
        transaction.abort();
      } catch {
        // It was over already.
      }
    });
  });
}

const all = (prefix: string) => IDBKeyRange.bound(prefix, `${prefix}\uffff`);
const patchesOf = (id: string) => `${PATCH}${id}:`;

/** What is under every key with a prefix, by the rest of the key. */
async function entries(store: IDBObjectStore, prefix: string): Promise<[string, unknown][]> {
  const [keys, values] = await Promise.all([
    done(store.getAllKeys(all(prefix))),
    done(store.getAll(all(prefix)) as IDBRequest<unknown[]>),
  ]);
  return keys.map((key, i) => [String(key).slice(prefix.length), values[i]]);
}

export const freshId = () => Date.now().toString(36) + Math.random().toString(36).slice(2, 8);

/** There was once a single song, under "song", with its patches under "patch:<key>". */
async function moveOld(store: IDBObjectStore) {
  const song: unknown = await done(store.get("song"));
  if (typeof song !== "string") return;
  const id = freshId();
  for (const [key, patch] of await entries(store, PATCH)) {
    // Its keys had no colon. Those of songs with an ID do.
    if (key.includes(":")) continue;
    store.put(patch, patchesOf(id) + key);
    store.delete(PATCH + key);
  }
  store.put(song, SONG + id);
  store.put({ id, name: "Song 1", changed: Date.now() } satisfies About, ABOUT + id);
  store.put(id, OPEN);
  store.delete("song");
}

/** Every song, and the ID of the one that was open last. */
export async function listSongs() {
  const store = (await open()).transaction(STORE).objectStore(STORE);
  const [last, found] = await Promise.all([
    done(store.get(OPEN) as IDBRequest<unknown>),
    entries(store, ABOUT),
  ]);
  return { last, songs: found.map(([, about]) => about as About) };
}

/** The variations whose patches are there. A page from before there were any deletes them as unused. */
function there(variants: Uint8Array, patches: Patches): Uint8Array {
  const all = JSON.parse(new TextDecoder().decode(variants)) as Record<string, { patch: string }[]>;
  const kept = Object.entries(all).map(([track, some]) => [track, some.filter((v) => patches.has(v.patch))]);
  return new TextEncoder().encode(JSON.stringify(Object.fromEntries(kept)));
}

export async function readSong(id: string) {
  const store = (await open()).transaction(STORE).objectStore(STORE);
  const [song, variants, found] = await Promise.all([
    done(store.get(SONG + id) as IDBRequest<unknown>),
    done(store.get(VARIANTS + id) as IDBRequest<unknown>),
    entries(store, patchesOf(id)),
  ]);
  const patches: Patches = new Map();
  for (const [key, patch] of found) if (typeof patch === "string") patches.set(key, patch);
  const beside = variants instanceof Uint8Array ? there(variants, patches) : undefined;
  if (song instanceof Uint8Array) return { song: new Uint8Array(song), beside, patches };
  if (typeof song === "string") {
    return { song: new TextEncoder().encode(song), beside, patches };
  }
  throw new Error("it is missing");
}

/** Keeps a song and the variations beside it, and with it any patches that are new. The document is
 * bytes, which are quicker to store than text. */
export const keepSong = async (about: About, song: Uint8Array, beside?: Uint8Array, patches?: Patches) =>
  write(await open(), (store) => {
    store.put(song, SONG + about.id);
    if (beside) store.put(beside, VARIANTS + about.id);
    else store.delete(VARIANTS + about.id);
    store.put(about, ABOUT + about.id);
    store.put(about.id, OPEN);
    for (const [key, patch] of patches ?? []) store.put(patch, patchesOf(about.id) + key);
  });

export const keepPatch = async (id: string, key: string, patch: string) =>
  write(await open(), (store) => void store.put(patch, patchesOf(id) + key));

/** Notes which song to open next time. */
export const keepOpen = async (id: string) =>
  write(await open(), (store) => void store.put(id, OPEN));

export const copySong = async (from: string, about: About) =>
  write(await open(), async (store) => {
    store.put(await done(store.get(SONG + from) as IDBRequest<unknown>), SONG + about.id);
    store.put(about, ABOUT + about.id);
    const variants = await done(store.get(VARIANTS + from) as IDBRequest<unknown>);
    if (variants) store.put(variants, VARIANTS + about.id);
    for (const [key, patch] of await entries(store, patchesOf(from))) {
      store.put(patch, patchesOf(about.id) + key);
    }
  });

export const dropSong = async (id: string) =>
  write(await open(), (store) => {
    store.delete(SONG + id);
    store.delete(ABOUT + id);
    store.delete(VARIANTS + id);
    store.delete(all(patchesOf(id)));
  });

/** Deletes some of a song's patches. */
export const dropPatches = async (id: string, keys: readonly string[]) =>
  write(await open(), (store) => {
    for (const key of keys) store.delete(patchesOf(id) + key);
  });
