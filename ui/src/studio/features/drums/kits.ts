// What a pad can be given: the kits that come with the studio, our own sounds and Tern's presets.

import brokenBox from "../../../../../crates/studio/songs/drums-broken-box.json";
import nightDrive from "../../../../../crates/studio/songs/drums-night-drive.json";
import sampleFloor from "../../../../../crates/studio/songs/drums-sample-floor.json";
import type { Pad } from "../../generated/song";

/** Our own sounds, by the keys that `crates/studio/src/drums/sounds.rs` has for them. */
export const SOUNDS: readonly (readonly [key: string, name: string])[] = [
  ["kick-deep", "Deep kick"],
  ["kick-punch", "Punch kick"],
  ["snare", "Snare"],
  ["clap", "Clap"],
  ["rim", "Rim"],
  ["hat-closed", "Closed hat"],
  ["hat-open", "Open hat"],
  ["shaker", "Shaker"],
  ["tom-low", "Low tom"],
  ["tom-high", "High tom"],
  ["cowbell", "Cowbell"],
  ["crash", "Crash"],
];

/** The names of the presets that come with Tern. Only the names of the files are read. */
export const PRESETS: readonly string[] = Object.keys(
  import.meta.glob("../../../../../presets/factory/*.json"),
)
  .map((path) => path.slice(path.lastIndexOf("/") + 1, -".json".length))
  .sort((a, b) => a.localeCompare(b));

/** The pads of the drum track in one of the example songs, which is how each kit is written. */
const padsOf = (file: { song: { tracks: { instrument: object }[] } }) => {
  const instruments = file.song.tracks.map((t) => t.instrument as { pads?: unknown });
  return instruments.find((i) => i.pads)!.pads as Pad[];
};

export const KITS: readonly { name: string; pads: readonly Pad[] }[] = [
  { name: "Night Drive", pads: padsOf(nightDrive) },
  { name: "Broken Box", pads: padsOf(brokenBox) },
  { name: "Sample Floor", pads: padsOf(sampleFloor) },
];
