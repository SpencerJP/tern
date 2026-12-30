import { alone, finite, inTurn, noOther, type Notes, short } from "../../asking";
import type { Commands, Doing } from "../../feature";
import { analyzeReference, compare } from "./comparing";
import {
  addReference,
  findReference,
  openReferences,
  type Part,
  type Reference as Kept,
  removeReference,
  setPart,
} from "./references";
import { type Progress, seek } from "./seeking";

const said = ({ name, seconds, start, length }: Kept) => ({
  name,
  seconds: short(seconds),
  start: short(start),
  length: short(length),
});

/** A recording that this browser keeps, to compare with. Its times are in seconds. */
class Reference {
  readonly name: string;

  constructor(name: string) {
    this.name = name;
  }

  info() {
    return inTurn(async () => said(await findReference(this.name)));
  }

  /** Measures the part of it that counts. */
  analyze() {
    return inTurn(async () => analyzeReference(await findReference(this.name)));
  }

  /** Has the browser forget it. */
  remove() {
    return inTurn(async () => removeReference((await findReference(this.name)).id));
  }
}

type Match = {
  notes?: Notes;
  params?: string | readonly string[];
  seconds?: number;
  name?: string;
  progress?: (now: Progress) => void;
  signal?: AbortSignal;
};

function keptAs(reference: Reference | string, asker: string) {
  const name = reference instanceof Reference ? reference.name : reference;
  if (typeof name !== "string") throw new Error(`${asker}() takes a reference, or the name of one`);
  return findReference(name);
}

export const commands: Commands = {
  page: {
    /** Keeps the bytes of an audio file to compare with, or finds one that is kept by its name. `start`
     * and `length` say which part of it counts, in seconds. */
    async reference(
      what: string | ArrayBuffer | ArrayBufferView | Blob,
      { name, start, length, ...rest }: Part & { name?: string } = {},
    ) {
      noOther(rest, "name, start, length");
      if (typeof what === "string") {
        const found = await findReference(what);
        if (start !== undefined || length !== undefined) await setPart(found.id, { start, length });
        return new Reference(found.name);
      }
      if (!(what instanceof ArrayBuffer || ArrayBuffer.isView(what) || what instanceof Blob)) {
        throw new Error("reference() takes the bytes of an audio file, or the name of one that is kept");
      }
      const called = name ?? (what instanceof File ? what.name : "Reference");
      const added = await addReference(new Blob([what as BlobPart]), String(called), { start, length });
      return new Reference(added.name);
    },

    /** The references that this browser keeps. */
    references: async () => (await openReferences()).map(said),
  },

  track: {
    /** How near it is to a reference, from its first note, or with these notes instead of its own. With
     * `detail`, also where in time and pitch the two differ. */
    async compare(
      { track }: Doing,
      reference: Reference | string,
      { notes, detail = false, ...rest }: { notes?: Notes; detail?: boolean } = {},
    ) {
      noOther(rest, "notes, detail");
      return compare(await alone(track, notes), await keptAs(reference, "compare"), detail);
    },

    /** Looks for settings of these parameters that bring it nearer to a reference, and makes the best a
     * variation. */
    async match(
      { track, now }: Doing,
      reference: Reference | string,
      { notes, params, seconds, name, progress, signal, ...rest }: Match = {},
    ) {
      noOther(rest, "notes, params, seconds, name, progress, signal");
      const kept = await keptAs(reference, "match");
      return seek(track.id, kept, {
        params: typeof params === "string" ? [params] : params,
        seconds: seconds === undefined ? undefined : finite(seconds, "seconds", 1, 600),
        name,
        progress,
        signal,
        file: () => alone(now(), notes),
      });
    },
  },
};
