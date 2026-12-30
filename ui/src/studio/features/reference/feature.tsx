// A reference: a recording to hold a track's sound against, by ear and in numbers, and to look for
// settings that come nearer to it.

import { useEffect, useSyncExternalStore } from "react";
import { Press } from "../../controls";
import type { Feature, Part } from "../../feature";
import { matching, trimOf } from "../../matching";
import { complain } from "../../player";
import { saying } from "../../songs";
import { commands } from "./commands";
import { loudnessOfReference } from "./comparing";
import { guide } from "./guide";
import { followReference, hearing, playReference, stopReference } from "./hearing";
import { ReferenceFile, ReferencePanel } from "./ReferencePanel";
import { chosenReference, openReferences, prefs, references } from "./references";
import "./reference.css";

/** Hears it in place of the song, as if it were one of the variations. */
const Tab: Part["Part"] = ({ track }) => {
  const reference = useSyncExternalStore(references.subscribe, chosenReference);
  const heard = useSyncExternalStore(hearing.subscribe, hearing.get);
  useSyncExternalStore(matching.subscribe, matching.get);
  const db = trimOf("reference", track?.id);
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
  if (!reference) return null;
  return (
    <button
      type="button"
      className="tab"
      aria-pressed={instead}
      aria-label="The reference"
      title={`Hear the reference in place of the song: ${reference.name}`}
      onClick={() => {
        if (instead) stopReference();
        else playReference(reference, { loop: true, instead: true, db }).catch((e: unknown) => complain(saying(e)));
      }}
    >
      Ref
    </button>
  );
};

function Switch() {
  const { reference: on } = prefs.use();
  return (
    <Press
      shape="wave"
      says="Reference: a recording to compare a track with"
      on={on}
      onClick={() => prefs.set({ reference: !on })}
    />
  );
}

const Panel = () => (
  <>
    <ReferenceFile />
    {prefs.use().reference && <ReferencePanel />}
  </>
);

export const reference: Feature = {
  id: "reference",
  parts: [
    { place: "sound", order: 1, Part: Tab },
    { place: "header", Part: Switch },
    { place: "panel", Part: Panel },
  ],
  rival: {
    subscribe: references.subscribe,
    get: chosenReference,
    loudness: () => loudnessOfReference(chosenReference()!),
  },
  commands,
  guide,
};
