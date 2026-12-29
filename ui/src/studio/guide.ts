// What `tern.help()` says. Kept short, as programs that read it pay by the word.

const START = `Tern Studio makes songs with wavetable synths. Everything can be done from here with \`tern\`.

  await tern.newSong("Demo", { bpm: 124 })
  const bass = await tern.addTrack({ preset: "Reese Wall", gainDb: -6 })
  await bass.notes("C2:0:1 C2:1:0.5 Eb2:2:1.5", { length: 16 })   // NOTE:START:LENGTH, repeats to 16 beats
  await bass.set("filter1.cutoff", 400)
  await tern.exportWav()                                          // downloads Demo.wav, says how loud it is

- Everything except help() returns a promise. Calls run one at a time, in order.
- Times are in beats (quarter notes) from 0. C4 is middle C, MIDI note 60.
- No click is needed, except on "Tap to start" before tern.play().
- Start with newSong: it keeps the song that was open. Songs live in this browser only, so export
  before closing it.
- What is wrong throws an error that says what would be right.

Song:    song() songs() newSong(name, { bpm, meter }) openSong(name) importSong(json) rename(name)
         tempo(bpm, atBeat) loop(start, end) loop(false) undo() redo() play(fromBeat) stop()
Tracks:  addTrack({ preset, name, gainDb, pan }) track(nameOrId) presets(filter)
Files:   exportWav() exportMidi() exportSong()
A track: info() notes(text, { at, length, loop }) read() clear() mix({ gainDb, pan, mute, solo, name })
         preset(name) sound() params(filter) get(id) set(id, value) set({ id: value })
         modulate(source, id, amount) automate(id, points) savePreset(name) remove()

More: tern.help("notes"), "sound", "automation", "files" or "raw".`;

const TOPICS: Record<string, string> = {
  notes: `track.notes(text, { at, length, loop }) puts a clip on the track, in place of whatever is there.

- text: NOTE:START:LENGTH[:VELOCITY], with spaces between. Times are from the clip's start.
  "C4:0:1" "F#3:1.5:0.5:1" "C4+E4+G4:0:4" (a chord) "C4:1/3:1/3" (a triplet). Velocity is 0.01 to 1, or 0.8.
  A list also works: [{ note: "C4", at: 0, length: 1, velocity: 0.8 }].
- at: the beat the clip starts at, or 0.
- loop: how many beats of notes repeat. If left out, whole bars, enough for the notes.
- length: how long the clip is. If left out, one time through. Longer repeats the notes.

A song is several clips:
  await drums.notes("C2:0:0.5 C2:1:0.5 C2:2:0.5 C2:3:0.5", { at: 0, length: 32 })
  await drums.notes("C2:0:0.5 C2:2:0.5", { at: 32, length: 16 })

track.read() gives every clip with its notes in the same form. track.clear() removes them all.
A track plays any number of notes at once. A note that starts while the same one sounds cuts it off.`,

  sound: `Each track is a synth with three oscillators, two filters, effects and modulation.

- tern.presets("bass") finds presets by name or tag, and track.preset("Reese Wall") loads one. "Init" is
  a plain start.
- track.sound() says what differs from a new synth. track.params("filter1") lists parameters with their
  values and ranges.
- Groups: osc1 osc2 osc3 sub noise filter1 filter2 env1 to env4, lfo1 to lfo8, macro1 to macro4, master,
  and effects: fx.distortion fx.chorus fx.delay fx.reverb fx.compressor fx.eq and more.
- track.set("filter1.cutoff", 800), or several: track.set({ "filter1.on": true, "filter1.type": "Low 24" }).
  Values are in the parameter's own unit, or the name of a choice.
- track.modulate("lfo1", "filter1.cutoff", 0.4, { bipolar: true }) has a source move a parameter by -1 to 1
  of its range. 0 removes it. track.sound() lists the sources.
- env1 shapes the volume of every note.`,

  automation: `track.automate(target, points) moves something along the song, in straight lines between points.

  await pad.automate("filter1.cutoff", [[0, 200], [32, 8000]])   // [beat, value]
  await pad.automate("volume", [[0, -70], [8, 0]])               // dB, -70 is silence
  await pad.automate("pan", [[0, -1], [4, 1]])                   // -1 left, 1 right
  await pad.automate("volume", [])                               // removes it

Beats are the song's. It replaces what the target had. Two points on one beat are a jump. Tempo changes are
tern.tempo(140, 64), from beat 64 on.`,

  files: `Each of these downloads a file named after the song, and returns { file }.

- tern.exportWav(): 48 kHz, 32-bit float, from the start to the last note's end and its tail, made faster
  than it plays. Also returns peakDb: above 0 it will distort, so turn tracks down with mix({ gainDb }).
- tern.exportMidi(): the notes and tempo, without sounds.
- tern.exportSong(): all of it with its sounds, as JSON. tern.importSong(json, name) opens one, or the
  bytes of a MIDI file.`,

  raw: `What has no command of its own:

- track.ask(command) sends the synth a message, such as { type: "lfo.set", lfo: "lfo1", points: [[0,0,0],[1,1,0]] }
  or { type: "fx.order", order: [...] }. All: github.com/SpencerJP/tern, crates/protocol/src/lib.rs
- tern.edit(edit) changes the song, with times in ticks, 960 to a beat, such as
  { type: "clips.move", clips: [{ clip, track, at }] }. All: crates/song/src/edit.rs`,
};

export function guide(topic?: string): string {
  if (topic === undefined) return START;
  return TOPICS[topic] ?? `There is no help on "${topic}". Try ${Object.keys(TOPICS).join(", ")}.`;
}
