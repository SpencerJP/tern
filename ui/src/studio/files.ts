// What the studio keeps between visits, in IndexedDB: the song, and beside it each patch, so that
// moving a note does not write every wavetable again. Presets are the synth's (../storage).

const STORE = "files";
/** Every site under one host shares its storage, so the name says whose this is. */
const DATABASE = "tern-studio";
const SONG = "song";
const PATCH = "patch:";

export type Files = {
  song: string | undefined;
  patches: Map<string, string>;
};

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
    return done(opening);
  })();
  return opened;
}

export async function readFiles(): Promise<Files> {
  const store = (await open()).transaction(STORE).objectStore(STORE);
  const [keys, values] = await Promise.all([done(store.getAllKeys()), done(store.getAll())]);
  const files: Files = { song: undefined, patches: new Map() };
  keys.forEach((key, i) => {
    const value: unknown = values[i];
    if (typeof key !== "string" || typeof value !== "string") return;
    if (key === SONG) files.song = value;
    else if (key.startsWith(PATCH)) files.patches.set(key.slice(PATCH.length), value);
  });
  return files;
}

/** Settles once it is on disk, or has been refused. */
async function write(key: string, text: string) {
  const transaction = (await open()).transaction(STORE, "readwrite");
  transaction.objectStore(STORE).put(text, key);
  return new Promise<void>((resolve, reject) => {
    transaction.oncomplete = () => resolve();
    transaction.onabort = () => reject(transaction.error);
  });
}

export const keepSong = (text: string) => write(SONG, text);
export const keepPatch = (key: string, text: string) => write(PATCH + key, text);
/** A song that cannot be read is put aside and not lost. */
export const setAside = (text: string) => write("unreadable song", text);
