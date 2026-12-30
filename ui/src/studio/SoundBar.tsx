// The bar beside the preset: what can be heard of a track in place of its sound, to choose between by
// ear, and hearing them all as loud as each other.

import { useSyncExternalStore } from "react";
import { partsOf } from "./feature";
import type { TrackInfo } from "./generated/song";
import { beside, match, matching } from "./matching";
import { Place } from "./Place";
import { complain } from "./player";
import { saying } from "./songs";
import { variantsOf } from "./variants";

export function SoundBar({ track }: { track: TrackInfo }) {
  const other = useSyncExternalStore(beside.subscribe, beside.get);
  const matched = useSyncExternalStore(matching.subscribe, matching.get).get(track.id);
  if (!partsOf("sound").length) return null;
  return (
    <div className="variants" role="toolbar" aria-label="Variations of this sound">
      <Place name="sound" track={track} />
      {(variantsOf(track).length > 1 || other || matched) && (
        <button
          type="button"
          className="quiet match"
          aria-pressed={matched !== undefined}
          aria-busy={matched?.busy ?? false}
          title="Match: hear them all as loud as the quietest. The track's volume and exports stay as they are."
          onClick={() => void match(track.id, !matched).catch((error: unknown) => complain(saying(error)))}
        >
          {matched?.busy ? "Matching…" : "Match"}
        </button>
      )}
    </div>
  );
}
