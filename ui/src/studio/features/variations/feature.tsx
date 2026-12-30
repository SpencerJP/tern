// Variations of a track's sound as tabs, which turn while it plays. The song has them (../../variants.ts),
// and this is how they are used.

import { useState, useSyncExternalStore } from "react";
import { Icon } from "../../../Icon";
import type { Feature, Part } from "../../feature";
import { matching } from "../../matching";
import { complain, inPlace } from "../../player";
import { saying } from "../../songs";
import { addVariant, inUse, keepVariant, MOST_VARIANTS, useVariant as turnTo, variantsOf } from "../../variants";
import { commands } from "./commands";
import { guide } from "./guide";

const fail = (error: unknown) => complain(saying(error));

const Tabs: Part["Part"] = ({ track }) => {
  const matched = useSyncExternalStore(matching.subscribe, matching.get).get(track?.id ?? 0);
  const stopOther = useSyncExternalStore(inPlace.subscribe, inPlace.get);
  if (!track) return null;
  const all = variantsOf(track);
  const used = inUse(track);
  const loud = (name: string) => {
    const level = matched?.matched?.loudness.get(name);
    return level === undefined || level === null ? "" : `, ${level.toFixed(1)} LUFS`;
  };
  if (all.length < 2) return null;
  return all.map((v) => (
    <button
      key={v.patch}
      type="button"
      className="tab"
      aria-pressed={!stopOther && v.patch === used?.patch}
      aria-label={`Variation ${v.name}`}
      title={`${v.name}: ${v.preset}${loud(v.name)}`}
      onClick={() => {
        stopOther?.();
        void turnTo(track.id, v.name).catch(fail);
      }}
    >
      {v.name}
    </button>
  ));
};

const Tools: Part["Part"] = ({ track }) => {
  const [busy, setBusy] = useState(false);
  if (!track) return null;
  const all = variantsOf(track);
  const used = inUse(track);
  const several = all.length > 1;
  const act = (what: Promise<unknown>) => {
    setBusy(true);
    void what.catch(fail).finally(() => setBusy(false));
  };
  return (
    <>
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
    </>
  );
};

export const variations: Feature = {
  id: "variations",
  // What else can be heard goes between them.
  parts: [
    { place: "sound", order: 0, Part: Tabs },
    { place: "sound", order: 2, Part: Tools },
  ],
  commands,
  guide,
};
