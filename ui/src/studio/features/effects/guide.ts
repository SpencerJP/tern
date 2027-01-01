import type { Guide } from "../../guide.ts";

export const guide: Guide = {
  track: "effects(order) effect(name, { id: value }) removeEffect(name)",
  topics: [
    {
      name: "effects",
      after: "settings",
      text: `A track has effects of its own, after its synth or drums and before its volume. They are the same ones
as the synth's, but belong to the song and not to the sound: a preset or a variation leaves them alone.
Drum tracks have them too.

  const bass = await tern.addTrack({ preset: "Reese Wall", gainDb: -8 })
  await bass.notes("C2:0:2 Eb2:2:2", { length: 16 })
  await bass.effect("compressor", { threshold: -30, ratio: 6 })   // adds it, or sets these if it is there
  await bass.effect("eq", { "low.gain": 4, "high.type": "Shelf" })
  await bass.effect("eq 2", { "mid.gain": -3 })                   // a second one
  await bass.effect("eq 2", { on: false })                        // keeps it, and lets the sound past
  await bass.effects()                                            // all of them, with every setting
  await bass.effects(["eq", "compressor", "eq 2"])                // puts them in this order
  await bass.automate("compressor.threshold", [[0, -10], [16, -40]])
  await bass.removeEffect("eq 2")

- There is hyper, distortion, filter, bitcrush, chorus, flanger, phaser, compressor, eq, delay and reverb.
  effect(name) without settings adds one as it is at first, and says what it can be set to.
- A new eq changes nothing until a gain is set.
- set("fx.compressor.threshold", -30) is the synth's own compressor instead, which is part of the preset.
- analyze() and the exports have them in, with what rings on after the last note.`,
    },
  ],
};
