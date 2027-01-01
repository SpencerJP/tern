import type { Guide } from "../../guide.ts";

export const guide: Guide = {
  track: "automate(id, points)",
  topics: [
    {
      name: "automation",
      after: "settings",
      text: `track.automate(target, points) moves something along the song, in straight lines between points.

  const pad = await tern.addTrack({ preset: "Warm Room" })
  await pad.notes("C4+E4+G4:0:4", { length: 32 })
  await pad.automate("filter1.cutoff", [[0, 200], [32, 8000]])    // [beat, value]
  await pad.automate("volume", [[0, -70], [8, 0]])                // dB, and -70 is silence
  await pad.automate("pan", [[0, -1], [4, 1]])                    // -1 is left, 1 is right
  await pad.automate("pan", [])                                   // removes it
  await pad.automate("volume")                                    // only says the points it has
  await tern.tempo(140, 16)                                       // from beat 16 on

Beats are the song's, not the clip's. It replaces what the target had. Two points on one beat are a jump.

- Volume and pan take the place of the track's gainDb and pan, and are not added to them.
- A track's own effects are named without fx: "compressor.threshold", or "compressor 2.threshold" for a second.
- A line is straight along the knob's travel. For a cutoff that is nearly by pitch, so halfway from 200 to 8000
  is about 1800 Hz.
- track.analyze() has barsHz, the brightness of each bar, to see a sweep in.`,
    },
  ],
};
