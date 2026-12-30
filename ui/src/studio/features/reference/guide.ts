import type { Guide } from "../../guide.ts";

export const guide: Guide = {
  page: "Match:   reference(bytes, { name, start, length }) reference(name) references()",
  track: "compare(reference, { notes }) match(reference, { notes, params, seconds, name })",
  brings: "A reference: info() analyze() remove()",
  topics: [
    {
      name: "reference",
      after: "analysis",
      text: `A reference is a recording that a track should sound like. This browser keeps it, and it is never in a
song, a link or an export. A page cannot open a file by its path, so it has to be handed over. The page
has an input for that, which playwright-cli can fill:

    async page => {
      await page.setInputFiles("#reference-file", "loop.wav")
      return await page.evaluate(async () => {
        const loop = await tern.reference("loop.wav", { start: 0, length: 1 })
        return await loop.analyze()
      })
    }

After that it is known by the file's name:

  const loop = await tern.reference("loop.wav", { start: 0, length: 1 })   // the part that counts, in SECONDS
  await loop.analyze()                                                     // its pitch says which note to play
  const pluck = await tern.addTrack({ preset: "Afterglow" })
  await pluck.compare(loop, { notes: "A4:0:0.5" })                         // these notes, which the song does not get
  await pluck.notes("A4:0:0.5")
  await pluck.compare("loop.wav")                                          // or what the track plays, from its first note
  await pluck.compare(loop, { detail: true })                              // and when and where they differ
  await tern.references()

tern.reference(bytes, { name }) takes the bytes of a file as well.

- score: 100 is the same sound. Above 90 is close, and below 50 is another sound. Level does not count.
- differences: how the track differs from the reference, as "18% darker". The numbers are beside it, and
  are above 0 if the track has more. spectrumDb is how far apart the two are in tone, over time, and
  outlineDb in how they swell and fade.
- detail: { upToHz: [87, ...], db: [[seconds, dB, ...], ...] }, 16 moments with a number for each of 6 bands.
  Above 0 the track has more there than the reference, and null is near silence in both. A good score can
  hide a filter that closes too far, or highs that are missing, and this shows it. It is also how to choose
  what to change next: a band that is off all along is a matter of tone, and one that drifts, of an envelope.
- Choose a part with a single note of the sound by itself, from its start to where it has faded, and
  compare the same note. Drums or a voice in it swamp the score. A warning says if it may be a mix, and is
  sometimes wrong.
- Half a semitone or less can be the measuring, for a thick sound or a changed filter.
- First choose a preset or oscillators of the right kind, then change a thing at a time and compare again.
- A song's tempo and the track's automation count, as they are at the start of the song.

Once the sound is of the right kind, match() does the fine work. It tries settings, 30 to 200 a second for a
short sound, for up to 20 seconds or the seconds you give, and makes the best a new variation, which the
track then plays. The sound it began with stays, as another.

  await pluck.match(loop, { notes: "A4:0:0.5", params: ["filter1.cutoff", "env1.decay"], seconds: 2 })
      // { variant, before, after, changed: { id: { from, to } }, tries, seconds, comparison }

- "env2>filter1.cutoff" is how much env2 moves the cutoff, if modulate() has it do so. For a sound whose
  filter moves this matters as much as the cutoff.
- It fits what is loud first, and can settle on a wrong answer there. Look at compare() with detail after it.
- params: up to about five that you suspect work best; ten at once need a second go, or more seconds. A part such
  as "filter1" stands for all of its that go evenly. Without params it takes the main ones of the parts that are on.
- Kinds, such as "filter1.type" or "osc1.wt.table", and whole numbers, such as "osc1.octave", are tried only if they are named in full.
- It does not switch parts on, add modulation or choose a preset: that is for you to do first.
- Voices that start by chance, as in thick sounds with much unison or noise, never start alike twice. For those
  80 to 90 can be as near as it gets, with every setting right.
- variant is null if nothing better was found. Then the sound is of the wrong kind, or other settings are wrong.
- { signal } takes an AbortSignal, which ends it early with the best so far, and { progress } a function that is
  given { done, tries, score } as it goes. Other commands wait until it is done.`,
    },
  ],
};
