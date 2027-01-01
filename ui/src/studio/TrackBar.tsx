// What is above the notes and the sound of a track: which it is, what it plays, and, for its sound,
// what that goes through on its way to the mix.

import { useSyncExternalStore } from "react";
import { store } from "../connection";
import { Presets } from "../Presets";
import { instrumentOf } from "./feature";
import type { TrackInfo } from "./generated/song";
import { openLink, useLink } from "./links";
import { Place } from "./Place";
import { SoundBar } from "./SoundBar";
import { Volume } from "./Tracks";

export function TrackBar({ track, opened, hue }: { track: TrackInfo; opened: number; hue: string }) {
  const { connected, presets, patch } = useSyncExternalStore(store.subscribe, store.get);
  const other = instrumentOf(track);
  const synth = !other && track.patch !== null;
  return (
    <div className="trackbar" style={{ borderLeftColor: `var(--${hue})` }}>
      {/* A track goes by its preset's name until it has another. */}
      {!(synth && track.title === patch) && <h2 title={track.title}>{track.title}</h2>}
      {other && <other.Picker track={track} />}
      {synth && (
        <>
          <Presets key={`${opened} ${track.id}`} presets={presets} patch={patch} connected={connected} />
          <SoundBar key={`variants ${opened} ${track.id}`} track={track} />
        </>
      )}
    </div>
  );
}

/** The instrument, what features put after it, and the volume, in the order the sound goes through. */
export function Chain({ track }: { track: TrackInfo }) {
  return (
    <div className="chain" role="group" aria-label={`The sound of ${track.title}, in order`}>
      <button
        type="button"
        className="link"
        aria-pressed={useLink(track) === undefined}
        onClick={() => openLink(track.id)}
      >
        {instrumentOf(track)?.name ?? "Synth"}
      </button>
      <Place name="chain" track={track} />
      <span className="arrow" aria-hidden>
        ›
      </span>
      <div className="level">
        Volume
        <Volume track={track} />
      </div>
    </div>
  );
}
