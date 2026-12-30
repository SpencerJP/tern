# Tern Studio: a drum machine

Plan, 2026-12-27, written against `main` at `7029e59`. It adds to PLAN-STUDIO.md and does not
replace it: its rules, the ones in CLAUDE.md, and "Tern without the studio" (2.2 there) all apply.

The prototype is `docs/prototypes/drum-machine.html` in the `drum-proto` worktree. You have played
it and like how it looks and sounds. **It is the design to copy, not code to merge.** It is a page
of its own, in plain JavaScript, with its own copy of the engine. The real one is Rust in the song
and studio crates, and React in `ui/src/studio/`.

## 1. Decisions

### 1.1 The main ones

You decided on 2026-12-27 that patterns are clips. The rest are proposals that you can still change.

| Question | Choice | Why, and what you give up |
|---|---|---|
| What is a drum machine in a song? | One **drum track**, with a list of pads | It sits in the arrangement like any other track. The other way, a track for each sound, needs no new sound code but splits one beat over eight clips |
| What is a pattern? | An ordinary **clip** of notes. The pad is the note number, from 36 | Copy, loop, split, arrange, undo, files and MIDI work already. **The A to D buttons go**: you make patterns as clips in the arrangement, and cannot queue the next one while playing |
| Where is the step grid? | The **Notes** view of a drum track, in place of the piano roll. Pads sit with it | One place to edit notes. The roll is still a click away for off-grid work |
| Swing | On the clip, 50 to 75%. Notes stay drawn on the grid | Each pattern can have its own. Synth tracks can use it too |
| Chance | Decided from the note and its place in the song | Playback, export and a later export are the same. **A looped stretch makes the same choices every pass.** The alternative, new choices each pass, is decided on the audio thread and makes exports differ |
| Drum sounds | Our own 12, made by Rust code when the studio starts | No files to license, and `tern-studio` renders them natively. No downloads |
| Tern pads | A built-in or stored patch for each pad, as tracks have now | Each is a whole synth, so it costs about what a track does (3.7 MB, and CPU only while it sounds) |
| Gate knob | Dropped. A note's length is its gate, as in the roll | A step is one step long unless you stretch it in the roll |

### 1.2 Left out of the first version

Automating one pad's knobs (a drum track's volume and pan can be automated), separate effects for
each pad beyond its patch, reversing or slicing loops, and drums in the plugin.

## 2. Engineering

### 2.1 The document (`crates/song`)

- `Instrument::Drums { pads: Vec<Pad> }`. A pad has a note (36 to 99, unique), a name, gain, pan,
  mute, solo, a choke group, and a source:
  - `sample`: a sound's key, with tune, start, decay, tone, drive.
  - `tern`: `patch`, `preset`, the note it plays and a tune.
- `Note` gains `pitch` (semitones, -24 to 24) and `chance` (above 0, up to 1).
- A clip's `Pattern` gains `swing`.
- All new fields are left out of the file at their defaults.
- `FORMAT` becomes 3. An older build then refuses the song, where it would otherwise drop these
  without a word. Songs of format 1 and 2 open as before.
- New edits, each with its opposite: `pad.set`, `pad.add`, `pad.remove`, `drums.kit`, `clip.swing`.
  `track.add` takes what kind of track. `track.patch` and `track.preset` take a pad.
- `compile` applies swing and chance. `Played` gains the pitch offset, so it grows from 16 bytes.
- MIDI: a drum track is written on channel 10. Channel 10 is read as a drum track.
- `titles()`: an unnamed drum track is "Drums".

### 2.2 The sound (`crates/studio`)

- `drums/`: the sounds, a voice with a fixed pool, and `Drums`, which is a `Source`. It holds a
  synth for each Tern pad, sends each note to its pad, chokes, and mixes the pads into the track.
- `Source` gains a way to start a note with a pitch offset. By default it ignores the offset.
- The player, clock, lanes, metronome, count-in, loop and bounce are used as they are.
- Sounds are made once, in `studio_start`, before anything plays. Measure it. If it takes more
  than about 50 ms in the browser, move it to the builder worker.
- Kit changes while playing build on the audio thread as adding a track does. Measure that for
  clicks, as S4 did, with Tern pads in the kit.

### 2.3 The page (`ui/src/studio`)

- New: `Steps.tsx` (grid and the value bar), `Pads.tsx`, `DrumSound.tsx` (the chosen pad).
- Reuse the synth UI's knob, tooltip, preset panel and second-finger handling. Kit and sound
  browsers are the preset panel with other lists. If one of these needs a change in `ui/src`, it
  lands on `main` by itself first.
- Playing a pad, the computer keyboard and MIDI all go by the path that plays notes now, so
  Record works without new code in `record.ts` (check this early).
- The prototype's phone layouts (portrait and landscape) are the reference.

### 2.4 Risks

| Risk | What to do |
|---|---|
| **A pad's stored patch is deleted as unused.** `tidy` in `saving.ts` counts only each track's patch | Count pad patches too, with a test, before pads can have stored patches. The same for song files and `carried()` |
| One synth editor assumes one synth for each track (`Desk` in `page.rs`) | Key desks by track and pad (D4) |
| Several drum tracks of Tern pads overload a phone | Measure in D2. Limit Tern pads for each track if needed |
| The synthwave branch is still changing factory presets | Start D2 after it lands. Its drum presets can then make a fourth kit |
| Other studio work in `feat/studio` touches the same files | Agree on one writer at a time for `Studio.tsx`, `page.rs` and `edit.rs` |

## 3. Milestones

One at a time, in a `feat/drums` worktree cut from `main`. Each passes `cargo xtask check`,
`cargo xtask test` and `cargo xtask alone` before it goes to `main`. **Pushing `main` publishes the
studio, so each push waits for your yes.**

### D1. Drums in the song
Section 2.1, tests first. No sound and nothing on screen.

**Built** (not on `main`). Choices made while building:

- Swing stretches the first sixteenth of every two and squeezes the second, so notes between the
  lines move with them and none overlap. A swung note on an odd step is that much shorter.
- Chance comes from the note's number and its place in the song, so splitting a clip changes
  nothing.
- Undo of a pad edit leaves the pad's patch as the synth has it, unless that edit chose the sound.
- MIDI carries no sounds or pitch: hits come back on our sounds, by their General MIDI note.
- D1 does not go to `main` without D2, or a MIDI file's drum part would be silent.

**Done when:** every new edit undoes and redoes exactly; old songs open and render the same
samples as before; a damaged file is refused without a crash; swing and chance give the same notes
from any starting point; a drum track survives a round trip through MIDI.

### D2. Drums you can render
Section 2.2. `tern-studio render` plays a song with a drum track.

**Done when:** hits land on their exact sample at 44.1, 48 and 96 kHz and any block size; choke
works; no stuck notes through seeks and loops; playing allocates nothing; CPU for two drum tracks
is measured; **you have listened** to the three kits from the prototype, rendered.

**Built** (not on `main`; the listening is still to do). The kits are
`crates/studio/songs/drums-*.json`. Choices made while building:

- One of our sounds plays to its own end, whatever the note's length. The length is the gate of a
  Tern pad only.
- A pad plays one hit at a time. A choke cuts our sounds off in 4 ms. It only lets go of a Tern
  pad, so a patch with a long release rings on.
- Each pad is mixed at 0.6 of full, as in the prototype, but with no limiter after it. Night Drive
  peaks at -0.4 dB, so more on top of it can distort.

Measured in the WebAssembly build on the PC, not on a phone:

- Making the sounds: 27 ms. A phone could be past the 50 ms at which they move to the worker.
- One kit with four Tern pads: 3.6% of real time (99th percentile 6.7%). Two kits: 5.7% (9.5%).
  Each synth of a Tern pad takes a few MB.
- **Adding such a kit while the song plays takes 11 to 56 ms on the audio thread**, where a block
  is 2.7 ms: an audible gap. A synth track takes under 3 ms.

Left for D3, which is the first to need them: the page does not yet send changed pads to the
player, keys do not play a drum track, and adding a kit while playing has to stop making a gap.

### D3. The step grid and pads
Section 2.3, with factory presets and our sounds only. "Add drum track" appears here.

**Done when:** you can make the prototype's Night Drive beat on the PC with mouse and keyboard, and
on your phone by touch; recording from pads and MIDI works; WAV export matches the render. **You
decide whether it goes on the web.**

**Built.** A "Drums" button, the step grid with its value bars, pads, the chosen pad's sound and a
kit box. The page now sends changed pads to the player (`studio_pads`), keys reach a drum track
through `studio_receive`, and a kit that arrives while the song plays gets its synths one at a time
(`studio_build`), about 16 ms apart, a pad being silent until its own is made. Where it differs:

- Kits and sounds are plain lists, not the preset panel, and the sliders are not the synth's knobs:
  both would need a change in `ui/src` to land on `main` first.
- The pads are on the computer keys as a piano has them, A W S E D F T G, not A to K.
- There is no editor for one step on a long press. The value bars set velocity, pitch and chance.

Tried in the desktop app's browser at desktop and phone sizes, with a mouse and keys. Not tried:
touch (painting, scrolling, two fingers), MIDI, full screen, downloading a WAV, or listening.

### D4. Editing a Tern pad
"Open in synth" opens the synth's editor on one pad. Patches are stored, tidied, exported and
imported for each pad.

**Done when:** an edited pad sounds the same after reload, and after export and import; editing one
pad leaves the others and the synth page alone; changing pad while playing loses no sound.

### D5. Kits and your own WAVs
Saved kits, and WAV files as pad sounds, stored beside the song and carried in song files, with the
warning the export already gives about other people's material.

**Done when:** a kit saved in one song loads in another, and a song with your own WAV opens on
another device.

## 4. What becomes of the prototype

| Prototype | In the studio |
|---|---|
| Lanes of Tern patches and samples | Pads of a drum track |
| Patterns A to D, queued switching | Clips |
| 16, 32 or 64 steps | The clip's loop length |
| Velocity, pitch, chance on a step | Fields of a note |
| Swing for the whole beat | Swing for each clip |
| Metronome, count-in, record, undo, export | The studio's own |
| Kits | D3 built in, D5 saved |

Its built HTML is 2.1 MB of engine and should not be committed. Commit its sources only if you want
it kept for reference.
