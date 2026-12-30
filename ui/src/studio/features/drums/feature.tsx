// The drum machine: tracks whose instrument is a set of pads, with steps to write their notes on.

import type { ReactNode } from "react";
import { Icon } from "../../../Icon";
import { attempt } from "../../actions";
import { barOf } from "../../clips";
import { Field, Press } from "../../controls";
import type { Feature, View } from "../../feature";
import type { ClipInfo, Pad, TrackInfo } from "../../generated/song";
import { Rest } from "../../Menu";
import { wholeTrack } from "../../player";
import { byNote, choose, notesOf, type SongState } from "../../song";
import { Loop } from "../../tools";
import { prefs, usePad } from "./drums";
import { DrumSound } from "./DrumSound";
import { KITS } from "./kits";
import { Pads } from "./Pads";
import { STEP, Steps } from "./Steps";
import "./drums.css";

/** The pads of a drum track as one of the kits, or as it has been made its own. */
function Kit({ track, pads }: { track: number; pads: readonly Pad[] }) {
  const sounds = (all: readonly Pad[]) => JSON.stringify(byNote(all).map((p) => [p.note, p.source.kind === "tern" ? p.source.patch : p.source.kind === "sample" ? p.source.sound : ""]));
  const now = sounds(pads);
  const found = KITS.find((kit) => sounds(kit.pads) === now)?.name ?? "";
  return (
    <div className="kit">
      <select
        aria-label="Kit"
        title="The sounds of the pads. Choosing a kit keeps the steps."
        value={found}
        onChange={(e) => {
          const kit = KITS.find((k) => k.name === e.target.value);
          if (kit) attempt({ type: "drums.kit", track, pads: [...kit.pads] });
          e.target.blur();
        }}
      >
        {!found && <option value="">Your own kit</option>}
        {KITS.map((kit) => (
          <option key={kit.name} value={kit.name}>
            {kit.name}
          </option>
        ))}
      </select>
    </div>
  );
}

/** For a drum track's steps: the clip's loop and swing, and the piano roll. */
function StepTools({ clip, bar, pads }: { clip: ClipInfo; bar: number; pads: readonly Pad[] }) {
  const chosen = usePad(pads);
  const clear = () => {
    const notes = notesOf(clip.id);
    const ids = Array.from({ length: notes.count }, (_, i) => i).filter((i) => notes.note(i) === chosen?.note).map(notes.id);
    if (ids.length) attempt({ type: "notes.remove", clip: clip.id, ids });
  };
  const quantise = () => {
    const notes = notesOf(clip.id);
    const off = Array.from({ length: notes.count }, (_, i) => notes.whole(i)).filter((n) => n.at % STEP);
    const moved = off.map((n) => {
      // Played just before the loop came round, it was meant for the start.
      const at = (Math.round(n.at / STEP) * STEP) % clip.loop;
      return { ...n, at, length: Math.min(n.length, clip.loop - at) };
    });
    if (moved.length) attempt({ type: "notes.change", clip: clip.id, notes: moved });
  };
  return (
    <div className="tools" role="toolbar" aria-label="Steps">
      <Loop clip={clip} bar={bar} />
      {/* Not a span, which a narrow screen takes for a button's word and hides. */}
      <div title="Holds back every second sixteenth. 50 is straight and 67 a triplet shuffle.">
        <Field
          says="Swing of this clip, 50 to 75"
          unit="% swing"
          className="bars"
          value={clip.swing}
          onChange={(swing) => attempt({ type: "clip.swing", clip: clip.id, swing: Math.round(Math.min(75, Math.max(50, swing))) })}
        />
      </div>
      <Rest>
        <Press shape="clear" word="Clear pad" says={`Clear every step of ${chosen?.name ?? "the pad"}`} onClick={clear} />
        <Press
          shape="quantise"
          word="Quantise"
          says="Quantise: move the hits between steps onto the nearest"
          onClick={quantise}
        />
        <Press
          shape="draw"
          word="Piano roll"
          says="Piano roll, to place hits between the steps"
          onClick={() => prefs.set({ roll: true })}
        />
      </Rest>
    </div>
  );
}

function Notes({ state, clip, roll }: { state: SongState; clip: ClipInfo; roll: (before: ReactNode) => ReactNode }) {
  const pads = state.track!.pads!;
  if (prefs.use().roll) {
    return roll(
      <button type="button" className="quiet" title="Back to the steps" onClick={() => prefs.set({ roll: false })}>
        Steps
      </button>,
    );
  }
  return (
    <>
      <StepTools clip={clip} bar={barOf(state.info)} pads={pads} />
      <div className="desk">
        <Steps key={`${state.opened} ${clip.id}`} state={state} clip={clip} pads={pads} />
      </div>
    </>
  );
}

function Hint({ view }: { view: View }) {
  const { roll } = prefs.use();
  return view === "notes" && !roll
    ? "Pads are on A W S E D F T G. Arrows move in the steps, Enter toggles one. Wheel changes velocity."
    : "Pads are on A W S E D F T G.";
}

function add(after: number | null) {
  const [made] = attempt({ type: "track.add", after, pads: [...KITS[0]!.pads] });
  if (made !== undefined) choose(made);
}

/** The same pads in another order sound the same. */
const kitOf = ({ pads }: TrackInfo) => JSON.stringify(pads && byNote(pads));

export const drums: Feature = {
  id: "drums",
  changed: (now, was) =>
    kitOf(now) === kitOf(was) ? undefined : { what: "instrument", bytes: wholeTrack(now), sound: true },
  parts: [
    {
      place: "tracks",
      Part: ({ track }) => (
        <button type="button" className="quiet" title="Add a drum track under this one" onClick={() => add(track?.id ?? null)}>
          <Icon name="add" />
          Drums
        </button>
      ),
    },
  ],
  instrument: {
    shows: ({ pads }) => Boolean(pads),
    name: "Drums",
    // As the song gives a new track, and as many as its steps show.
    repeats: 1,
    // The A of the computer's keys is the first pad.
    octave: 1,
    Picker: ({ track }) => <Kit track={track.id} pads={track.pads!} />,
    Keys: ({ track, open, onOpen }) => <Pads pads={track.pads!} open={open} onOpen={onOpen} />,
    Sound: ({ track }) => <DrumSound track={track.id} pads={track.pads!} />,
    Notes,
    Hint,
  },
};
