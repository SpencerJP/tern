import type { Commands, Doing } from "../../feature";
import type { TrackInfo } from "../../generated/song";
import { addVariant, inUse, keepVariant, useVariant, variantsOf } from "../../variants";

function said(track: TrackInfo) {
  const used = inUse(track);
  return variantsOf(track).map((v) => ({
    name: v.name,
    preset: v.preset || null,
    inUse: v.patch === used?.patch,
  }));
}

export const commands: Commands = {
  track: {
    /** Copies its sound, and has it play the copy from now on. */
    async variant({ track, now }: Doing, name?: string) {
      await addVariant(track.id, name);
      return said(now());
    },

    variants: ({ track }: Doing) => said(track),

    /** Has it play another of its variations. */
    async use({ track, now }: Doing, name: string) {
      await useVariant(track.id, name);
      return said(now());
    },

    /** Has it play one of its variations, and drops the others. */
    async keep({ track, now }: Doing, name: string) {
      await keepVariant(track.id, name);
      return said(now());
    },
  },
};
