// What the web build keeps between visits, in IndexedDB: a patch with wavetables can be too big
// for localStorage.

const STORE = "files";
/** Every site under one host shares its storage, so the name says whose this is. */
const DATABASE = "tern";
const SOUND = "sound";
const PRESET = "preset:";

export type Saved = { sound: string | undefined; presets: [string, string][] };

export type Storage = {
  read(): Promise<Saved>;
  keepSound(patch: string): Promise<void>;
  /** A patch of null deletes. */
  keepPresets(changes: [string, string | null][]): Promise<void>;
};

const done = <T>(request: IDBRequest<T>) =>
  new Promise<T>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });

export async function openStorage(): Promise<Storage> {
  const opening = indexedDB.open(DATABASE, 1);
  opening.onupgradeneeded = () => opening.result.createObjectStore(STORE);
  const database = await done(opening);

  /** Settles once the change is on disk, or has been refused. */
  const write = (edit: (store: IDBObjectStore) => void) =>
    new Promise<void>((resolve, reject) => {
      const transaction = database.transaction(STORE, "readwrite");
      transaction.oncomplete = () => resolve();
      transaction.onabort = () => reject(transaction.error);
      edit(transaction.objectStore(STORE));
    });

  return {
    async read() {
      const store = database.transaction(STORE).objectStore(STORE);
      const [keys, values] = await Promise.all([done(store.getAllKeys()), done(store.getAll())]);
      const saved: Saved = { sound: undefined, presets: [] };
      keys.forEach((key, i) => {
        const value: unknown = values[i];
        if (typeof key !== "string" || typeof value !== "string") return;
        if (key === SOUND) saved.sound = value;
        else if (key.startsWith(PRESET)) saved.presets.push([key.slice(PRESET.length), value]);
      });
      return saved;
    },
    keepSound: (patch) => write((store) => void store.put(patch, SOUND)),
    keepPresets: (changes) =>
      write((store) => {
        for (const [name, patch] of changes) {
          if (patch === null) store.delete(PRESET + name);
          else store.put(patch, PRESET + name);
        }
      }),
  };
}
