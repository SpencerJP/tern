// The variations of a track's sound as tabs, which turn while it plays, and the reference beside them.

import { useEffect, useState, useSyncExternalStore } from "react";
import { Icon } from "../Icon";
import type { TrackInfo } from "./generated/song";
import { followReference, hearing, playReference, stopReference } from "./hearing";
import { match, matching, referenceTrim } from "./matching";
import { complain } from "./player";
import { openReferences, references } from "./references";
import { saying } from "./songs";
import { addVariant, inUse, keepVariant, MOST_VARIANTS, useVariant as turnTo, variantsOf } from "./variants";

const fail = (error: unknown) => complain(saying(error));

export function VariantTabs({ track }: { track: TrackInfo }) {
  const { all: kept, chosen } = useSyncExternalStore(references.subscribe, references.get);
  const heard = useSyncExternalStore(hearing.subscribe, hearing.get);
  const matched = useSyncExternalStore(matching.subscribe, matching.get).get(track.id);
  const [busy, setBusy] = useState(false);
  const reference = kept.find((r) => r.id === chosen);
  const db = referenceTrim(track.id);
  const all = variantsOf(track);
  const used = inUse(track);
  const several = all.length > 1;
  const instead = heard?.instead ?? false;
  useEffect(() => {
    // Without them there is only no tab for one.
    openReferences().catch(() => {});
  }, []);
  // The part and the level can change while it plays.
  useEffect(() => {
    if (reference && instead) followReference(reference, db);
  }, [reference, instead, db]);
  useEffect(() => () => void (hearing.get()?.instead && stopReference()), []);

  const act = (what: Promise<unknown>) => {
    setBusy(true);
    void what.catch(fail).finally(() => setBusy(false));
  };
  const loud = (name: string) => {
    const level = matched?.matched?.loudness.get(name);
    return level === undefined || level === null ? "" : `, ${level.toFixed(1)} LUFS`;
  };
  return (
    <div className="variants" role="toolbar" aria-label="Variations of this sound">
      {several &&
        all.map((v) => (
          <button
            key={v.patch}
            type="button"
            className="tab"
            aria-pressed={!instead && v.patch === used?.patch}
            aria-label={`Variation ${v.name}`}
            title={`${v.name}: ${v.preset}${loud(v.name)}`}
            onClick={() => {
              if (instead) stopReference();
              void turnTo(track.id, v.name).catch(fail);
            }}
          >
            {v.name}
          </button>
        ))}
      {reference && (
        <button
          type="button"
          className="tab"
          aria-pressed={instead}
          aria-label="The reference"
          title={`Hear the reference in place of the song: ${reference.name}`}
          onClick={() => {
            if (instead) stopReference();
            else playReference(reference, { loop: true, instead: true, db }).catch(fail);
          }}
        >
          Ref
        </button>
      )}
      <button
        type="button"
        className="quiet"
        aria-label="Add a variation"
        title="Add a variation: a copy of this sound to change, with this one a tap away"
        disabled={busy || all.length >= MOST_VARIANTS}
        onClick={() => act(addVariant(track.id))}
      >
        <Icon name="add" />
        {!several && <span>Variation</span>}
      </button>
      {several && (
        <button
          type="button"
          className="quiet"
          title={`Keep ${used?.name ?? "this one"} and drop the others`}
          disabled={!used}
          onClick={() => used && act(keepVariant(track.id, used.name))}
        >
          Keep
        </button>
      )}
      {(several || reference || matched) && (
        <button
          type="button"
          className="quiet match"
          aria-pressed={matched !== undefined}
          aria-busy={matched?.busy ?? false}
          title="Match: hear them all as loud as the quietest. The track's volume and exports stay as they are."
          onClick={() => void match(track.id, !matched).catch(fail)}
        >
          {matched?.busy ? "Matching…" : "Match"}
        </button>
      )}
    </div>
  );
}
