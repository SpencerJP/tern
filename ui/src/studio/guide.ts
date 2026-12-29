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
  await tern.exportWav()                                          // downloads Demo.wav, says how loud it is

- Everything except help() returns a promise. Calls run one at a time, in order.
- Times are in beats (quarter notes) from 0. C4 is middle C, MIDI note 60.
- No click is needed, except on "Tap to start" before tern.play().
- Start with newSong: it keeps the song that was open. Songs are kept in this browser only, so export
  before closing it.
- A mistake throws an error that says what would be right.

Song:    song() songs() newSong(name, { bpm, meter }) openSong(name) importSong(json, name) rename(name)
         tempo(bpm, atBeat) loop(start, end) loop(false) undo() redo() play(fromBeat) stop()
Tracks:  addTrack({ preset, name, gainDb, pan }) track(nameOrId) presets(filter)
Files:   exportWav() exportMidi() exportSong()
Raw:     edit(change) help(topic)
A track: info() notes(text, { at, length, loop }) read() clear() mix({ gainDb, pan, mute, solo, name })
         preset(name) sound() params(filter) get(id) set(id, value) set({ id: value })
         modulate(source, id, amount) automate(id, points) savePreset(name) remove() ask(command)

More: tern.help("notes"), "sound", "automation", "files", "playwright" or "raw".`;

const TOPICS: Record<string, string> = {
  notes: `track.notes(text, { at, length, loop }) puts a clip on the track, in place of whatever is there.

- text: NOTE:START:LENGTH[:VELOCITY], with spaces between. Times are from the clip's start and may be
  fractions, such as 1/3 or 3+1/3. Velocity is 0.01 to 1, or 0.8 if left out. Notes joined by + are a chord.
- at: the beat the clip starts at, or 0.
- loop: how many beats of notes repeat. If left out, whole bars, enough for the notes.
- length: how long the clip is. If left out, one time through. Longer repeats the notes.

A song is several clips on each track:

  const drums = await tern.addTrack({ preset: "Kick Round" })
  await drums.notes("C2:0:0.5 C2:1:0.5 C2:2:0.5 C2:3:0.5", { at: 0, length: 32 })
  await drums.notes("C2:0:0.5 C2:2:0.5", { at: 32, length: 16 })
  const keys = await tern.addTrack({ preset: "Tine Piano" })
  await keys.notes("C4+E4+G4:0:2 F#3:2:0.5:1 C4:3:1/3 D4:3+1/3:1/3", { length: 32 })
  await keys.notes([{ note: "C4", at: 0, length: 1, velocity: 0.8 }], { at: 32 })

track.read() gives every clip with its notes in the same form, and track.clear() removes them all.
A track plays any number of notes at once. A note cuts off the same note if that still sounds.`,

  sound: `Each track is a synth with three oscillators, two filters, effects and modulation.

  await tern.presets("bass")                                      // by name or tag
  const lead = await tern.addTrack({ preset: "Init" })            // a plain start
  await lead.preset("Glass Choir")
  await lead.sound()                                              // how it differs from Init
  await lead.params("filter1")                                    // with values and ranges
  await lead.set("filter1.cutoff", 800)
  await lead.set({ "filter1.on": true, "filter1.type": "Low 24", "env1.attack": 0.05 })
  await lead.modulate("lfo1", "filter1.cutoff", 0.4, { bipolar: true })

- Values are in the parameter's own unit, or the name of a choice.
- Groups: osc1 to osc3, sub, noise, filter1, filter2, env1 to env4, lfo1 to lfo8, macro1 to macro4,
  master, and effects such as fx.distortion, fx.chorus, fx.delay, fx.reverb and fx.compressor.
- env1 shapes the volume of every note.
- modulate moves a parameter by -1 to 1 of its range; 0 removes it. sound() lists the sources.`,

  automation: `track.automate(target, points) moves something along the song, in straight lines between points.

  const pad = await tern.addTrack({ preset: "Warm Room" })
  await pad.notes("C4+E4+G4:0:4", { length: 32 })
  await pad.automate("filter1.cutoff", [[0, 200], [32, 8000]])    // [beat, value]
  await pad.automate("volume", [[0, -70], [8, 0]])                // dB, and -70 is silence
  await pad.automate("pan", [[0, -1], [4, 1]])                    // -1 is left, 1 is right
  await pad.automate("pan", [])                                   // removes it
  await tern.tempo(140, 16)                                       // from beat 16 on

Beats are the song's, not the clip's. It replaces what the target had. Two points on one beat are a jump.`,

  files: `Each of these downloads a file named after the song, and returns { file }.

  const tune = await tern.addTrack({ preset: "Toy Organ" })
  await tune.notes("C4:0:1 E4:1:1 G4:2:2")
  await tern.exportWav()     // { file, peakDb, warnings }
  await tern.exportMidi()    // the notes and tempo, without sounds
  await tern.exportSong()    // all of it with its sounds, as JSON

- The WAV is 48 kHz and 32-bit float, from the start to the end of the last clip and what rings on after
  it. It is made faster than it plays. Above a peakDb of 0 it will distort when played, so turn tracks
  down with mix({ gainDb }).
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

Exports are saved in the folder .playwright-cli, and the reply says where. The browser forgets its songs
when it is closed; exportSong() keeps one that can be imported again.
In \`eval\`, return what you want to see. A track can be had again with tern.track("Reese Wall").`,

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
> commands, \`window.tern\`, that do everything its buttons do. It needs a browser that runs JavaScript.
> This is also what \`tern.help()\` says there.

## Start

${START}
${parts.map(([topic, text]) => `\n## ${topic[0]!.toUpperCase()}${topic.slice(1)}\n\n${text}\n`).join("")}`;
}
