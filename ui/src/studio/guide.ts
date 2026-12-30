// What `tern.help()` says, and `llms.txt`, for those who cannot run it yet. Kept short, as programs
// that read it pay by the word.
//
// tryGuide.ts runs every line here that starts with two spaces and `await` or `const`, one topic at a
// time, and compares the lists of commands with those there are. Keep each example on one line.

const START = `Tern Studio makes songs with wavetable synths. All of it can be done with \`tern\`, from this page's
console or by a program that drives the browser.

  await tern.newSong("Demo", { bpm: 124 })
  const bass = await tern.addTrack({ preset: "Reese Wall", gainDb: -6 })
  await bass.notes("C2:0:1 C2:1:0.5 Eb2:2:1.5", { length: 16 })   // NOTE:START:LENGTH, repeated for 16 beats
  await bass.set("filter1.cutoff", 400)
  await tern.analyze()                                            // what it sounds like, in numbers
  await tern.exportWav()                                          // downloads Demo.wav

- Everything except help() returns a promise. Calls run one at a time, in order.
- Times are in beats (quarter notes) from 0. C4 is middle C, MIDI note 60.
- No click is needed, except on "Tap to start" before tern.play().
- A song that you were given a link to is open once the page is. Otherwise start with newSong("Name",
  { bpm: 96, meter: "3/4" }): it keeps the song that was open. Songs are kept in this browser only,
  so export before closing it.
- A mistake throws an error that says what would be right.

Song:    song() songs() newSong(name, { bpm, meter }) openSong(name) importSong(json, name) rename(name)
         tempo(bpm, atBeat) loop(start, end) loop(false) undo() redo() play(fromBeat) stop()
Tracks:  addTrack({ preset, name, gainDb, pan }) track(nameOrId) presets(filter) turn(dB)
Match:   reference(bytes, { name, start, length }) reference(name) references()
Results: analyze() exportWav(name) exportMidi(name) exportSong(name) link()
Raw:     edit(change) help(topic)
A track: info() notes(text, { at, length, loop }) read() clear() mix({ gainDb, pan, mute, solo, name })
         preset(name) variant(name) variants() use(name) keep(name) matchLoudness(on) sound() params(filter) get(id) set(id, value) set({ id: value })
         modulate(source, id, amount) automate(id, points) savePreset(name) analyze({ notes }) compare(reference, { notes })
         match(reference, { notes, params, seconds, name }) response(filter)
         remove() ask(command)
A reference: info() analyze() remove()

More: tern.help("notes"), "sound", "automation", "analysis", "reference", "files", "playwright" or "raw", or "all"
for all of it at once, which is also at https://spencerjp.github.io/tern/llms.txt.`;

const TOPICS: Record<string, string> = {
  notes: `track.notes(text, { at, length, loop }) puts a clip on the track, in place of whatever is there.

- text: NOTE:START:LENGTH[:VELOCITY], with spaces between. Times are from the clip's start and may be
  fractions, such as 1/3 or 3+1/3. Velocity is 0.01 to 1, or 0.8 if left out. Notes joined by + are a chord.
- at: the beat the clip starts at, or 0.
- length: how long the clip is. If left out, whole bars, enough for the notes.
- loop: how many beats of notes repeat. If left out, whole bars, enough for the notes, as long as length is
  a whole number of those. If it is not, nothing repeats, and silence follows the notes.

A song is several clips on each track:

  const drums = await tern.addTrack({ preset: "Kick Round" })
  await drums.notes("C2:0:0.5 C2:1:0.5 C2:2:0.5 C2:3:0.5", { at: 0, length: 32 })
  await drums.notes("C2:0:0.5 C2:2:0.5", { at: 32, length: 16 })
  const keys = await tern.addTrack({ preset: "Tine Piano" })
  await keys.notes("C4+E4+G4:0:2 F#3:2:0.5:1 C4:3:1/3 D4:3+1/3:1/3", { length: 32 })
  await keys.notes([{ note: "C4", at: 0, length: 1, velocity: 0.8 }], { at: 32 })

track.read() gives every clip with its notes in the same form, and track.clear() removes them all.
Drums are presets as well, one to a track: Kick Round follows the note, so tune it (C2 or lower is deep),
while Snare Paper and Hat Tick sound much the same on any. A track plays any number of notes at once. A
note cuts off the same note if that still sounds.`,

  sound: `Each track is a synth with three oscillators, two filters, effects and modulation.

  await tern.presets("bass")                                      // by name or tag
  const lead = await tern.addTrack({ preset: "Init" })            // a plain start
  await lead.preset("Glass Choir")
  await lead.sound()                                              // how it differs from Init
  await lead.params("filter1")                                    // { id: { value, min, max, unit } or { value, choices } }
  await lead.set("filter1.cutoff", 800)
  await lead.set({ "filter1.on": true, "filter1.type": "Low 24", "env1.attack": 0.05 })
  await lead.modulate("lfo1", "filter1.cutoff", 0.4, { bipolar: true })

To try another way without losing this one, make a variation. A track has up to eight:

  await lead.variant("darker")                                    // a copy, which the track plays from now on
  await lead.set("filter1.cutoff", 300)
  await lead.use("A")                                             // back to the first, which is called A
  await lead.variants()                                           // [{ name, preset, inUse }]
  await lead.keep("darker")                                       // drops the others; tern.undo() brings them back

Everything that is done to the track is done to the one in use, and analyze() and compare() measure that
one. Notes, automation, volume and pan are the track's. This browser keeps the variations with the song:
an export or a link has only the one in use. matchLoudness() has people hear them as loud as each other,
and says how loud each is; it changes nothing that is exported or measured.

- Values are in the parameter's own unit, or the name of a choice.
- Groups: osc1 to osc3, sub, noise, filter1, filter2, env1 to env4, lfo1 to lfo8, macro1 to macro4,
  master, and effects such as fx.distortion, fx.chorus, fx.delay, fx.reverb and fx.compressor.
- presets() says only names and tags: Bass, Drum, FX, Keys, Lead, Pad and Pluck. To know how one sounds,
  play a note and see track.analyze(). Presets are loud by themselves, and chords add up, so begin
  tracks at a gainDb of about -8.
- A part whose "on" is false does nothing, whatever else is set or automated in it.
- env1 shapes the volume of every note.
- modulate moves a parameter by -1 to 1 of its range; 0 removes it. sound() lists the sources. For a
  parameter that goes evenly in its unit the amount can be { semitones }, { hz } or { db }:
  lead.modulate("lfo1", "osc1.pitch", { semitones: 0.2 }, { bipolar: true }) is a vibrato of 0.2 each way.
- response("filter1") says what the filter does as it is set: { points: [[hz, dB]], peak: [hz, dB] }.
- There is no sidechain. An LFO in time with the song can duck a track on every beat instead:

  const pad = await tern.addTrack({ preset: "Warm Room" })
  await pad.set({ "lfo1.sync": true, "lfo1.division": "1/4", "lfo1.shape": "Saw Up", "master.gain": -14 })
  await pad.modulate("lfo1", "master.gain", 0.25)                 // up to 16 dB, from each note's start`,

  automation: `track.automate(target, points) moves something along the song, in straight lines between points.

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
- A line is straight along the knob's travel. For a cutoff that is by pitch, so halfway from 200 to 8000
  is about 1300 Hz.
- track.analyze() has barsHz, the brightness of each bar, to see a sweep in.`,

  analysis: `tern.analyze() measures the song and then each track by itself: { song, tracks }. track.analyze() measures
one, even if it is muted.

  const low = await tern.addTrack({ preset: "Sub Floor" })
  await low.notes("C2:0:2 G1:2:2", { length: 16 })
  await low.analyze()
  await low.analyze({ notes: "C1:0:1" })                          // as if it played this, which the song does not get
  await tern.analyze()

- peakDb: above 0 it distorts. A finished song is often between -3 and -0.5.
- loudness: LUFS over the whole of it, as streaming services count it. They aim for about -14, and club
  music is often -10 to -6. loudest is its loudest 400 ms. The difference between two tracks is their
  balance as it is heard.
- bands: RMS level in dB of sub (below 60 Hz), low (to 250), mid (to 2000), high (to 6000) and air. Two
  tracks that are loud in the same band cover each other.
- brightnessHz: the average frequency, and barsHz the same for each bar. widthPercent: 0 is mono, and above 100 may vanish on one speaker.
- pitch: of the loudest moment that has a clear one, with cents. Chords and drums may have none, or the
  wrong one.
- barsDb: the RMS level of each bar, null for silence. It shows the shape of the song, and gaps.
- clicks: beats at which the wave jumps. A drum's sharp start can count as one.
- warnings: what is surely wrong.

To mix, first set the tracks against each other by their loudness, and then the whole of it by its peak:

  await low.mix({ gainDb: -8 })
  await tern.turn(-3)                                             // every track, in dB, automation too

In a common balance the kick is the loudest at about -16, the bass and the lead 2 to 5 below it, chords and
snare 4 to 8 below, and hats 10 to 14 below. Kick, bass and snare are near the middle. There is no master
volume or limiter: peaks of tracks add up, so the song's is above that of any of them.`,

  reference: `A reference is a recording that a track should sound like. This browser keeps it, and it is never in a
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
  await tern.references()

tern.reference(bytes, { name }) takes the bytes of a file as well.

- score: 100 is the same sound. Above 90 is close, and below 50 is another sound. Level does not count.
- differences: how the track differs from the reference, as "18% darker". The numbers are beside it, and
  are above 0 if the track has more. spectrumDb is how far apart the two are in tone, over time, and
  outlineDb in how they swell and fade.
- Choose a part with a single note of the sound by itself, from its start to where it has faded, and
  compare the same note. Drums or a voice in it swamp the score. A warning says if it may be a mix, and is
  sometimes wrong.
- Half a semitone or less can be the measuring, for a thick sound or a changed filter.
- First choose a preset or oscillators of the right kind, then change a thing at a time and compare again.
- A song's tempo and the track's automation count, as they are at the start of the song.

Once the sound is of the right kind, match() does the fine work. It tries settings, about a hundred a second for a
short sound, for up to 20 seconds or the seconds you give, and makes the best a new variation, which the
track then plays. The sound it began with stays, as another.

  await pluck.match(loop, { notes: "A4:0:0.5", params: ["filter1.cutoff", "env1.decay"], seconds: 2 })
      // { variant, before, after, changed: { id: { from, to } }, tries, seconds, comparison }

- params: up to about five that you suspect work best; ten at once need a second go, or more seconds. A part such
  as "filter1" stands for all of its that go evenly. Without params it takes the main ones of the parts that are on.
- Kinds, such as "filter1.type" or "osc1.wt.table", and whole numbers, such as "osc1.octave", are tried only if they are named in full.
- It does not switch parts on, add modulation or choose a preset: that is for you to do first.
- Voices that start by chance, as in thick sounds with much unison or noise, never start alike twice. For those
  80 to 90 can be as near as it gets, with every setting right.
- variant is null if nothing better was found. Then the sound is of the wrong kind, or other settings are wrong.
- { signal } takes an AbortSignal, which ends it early with the best so far, and { progress } a function that is
  given { done, tries, score } as it goes. Other commands wait until it is done.`,

  files: `Each of these but link() downloads a file named after the song, and returns { file }.

  const tune = await tern.addTrack({ preset: "Toy Organ" })
  await tune.notes("C4:0:1 E4:1:1 G4:2:2")
  await tern.exportWav()     // { file, peakDb, warnings }
  await tern.exportWav("take 2")    // called take 2.wav, and not after the song
  await tern.exportMidi()    // notes, tempo and meter only: no sounds, volumes or automation
  await tern.exportSong()    // all of it with its sounds, as JSON
  await tern.link()          // an address that opens a copy of the song, on any device

- The WAV is 48 kHz and 32-bit float, from the start to the end of the last clip and what rings on after
  it. It is made faster than it plays. Above a peakDb of 0 it will distort when played, so turn tracks
  down with mix({ gainDb }).
- link() is the best way to hand a song to a person. The song is in the address itself, so it is long, and
  a song with imported wavetables does not fit.
- tern.importSong(json, name) opens such a JSON file as a new song, or the bytes of a MIDI file.`,

  playwright: `With playwright-cli (github.com/microsoft/playwright-cli), write what you want to a file, song.js:

    async page => await page.evaluate(async () => {
      await tern.newSong("Demo", { bpm: 124 })
      const bass = await tern.addTrack({ preset: "Reese Wall" })
      await bass.notes("C2:0:1 Eb2:1:1")
      return await tern.exportWav()
    })

and then:

    playwright-cli open https://spencerjp.github.io/tern/studio/
    playwright-cli run-code --filename=song.js
    playwright-cli eval "() => tern.song()"

Exports are saved in the folder .playwright-cli, with a dash for each space in the name, and the reply says
where unless there is --raw. One of the same name takes the place of the last. The browser forgets its songs
when it is closed; exportSong() or link() keeps one that can be opened again.
Running a file again makes its song again beside the last, which does no harm. In \`eval\`, return what you want to see. A track can be had again with tern.track("Reese Wall").`,

  raw: `For what has no command of its own:

  const track = await tern.addTrack()
  await track.ask({ type: "lfo.set", lfo: "lfo1", points: [[0, 0, 0], [1, 1, 0]] })
  await track.notes("C4:0:1")
  const [{ clip }] = await track.read()
  await tern.edit({ type: "clips.move", clips: [{ clip, track: track.id, at: 960 }] })

- track.ask sends the synth a message. All of them are in crates/protocol/src/lib.rs.
- tern.edit changes the song, with times in ticks, 960 to a beat. All of its changes are in
  crates/song/src/edit.rs.
- The code is at github.com/SpencerJP/tern.`,
};

export function guide(topic?: string): string {
  if (topic === undefined) return START;
  if (topic === "all") return manual();
  return TOPICS[topic] ?? `There is no help on "${topic}". Try ${Object.keys(TOPICS).join(", ")}.`;
}

/** Every topic, the start under "". */
export const everything = (): [topic: string, text: string][] => [["", START], ...Object.entries(TOPICS)];

/** All of it as one file, for those who have not opened the page yet. */
export function manual(): string {
  const { playwright, ...others } = TOPICS;
  const parts = Object.entries({ playwright, ...others });
  return `# Tern Studio

> A web page for making songs with wavetable synths: tracks, clips, notes, automation, and WAV, MIDI and
> song files out. It runs wholly in the browser at https://spencerjp.github.io/tern/studio/ and has
> commands, \`window.tern\`, that do nearly all that its buttons do. It needs a browser that runs JavaScript.
> This is also what \`tern.help()\` says there.

## Start

${START}
${parts.map(([topic, text]) => `\n## ${topic[0]!.toUpperCase()}${topic.slice(1)}\n\n${text}\n`).join("")}`;
}
