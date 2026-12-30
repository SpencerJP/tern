# Tern Studio: a piano roll and arrangement view

Plan, 2026-12-26. "Studio" is a working name. It adds to PLAN.md and does not replace it: the rules in CLAUDE.md, and PLAN.md's B3 (threads) and B11 (tests), apply here too.

- **Part 1** is for you: what gets built, and the decisions that would be expensive to change later.
- **Part 2** is the engineering spec.
- **Part 3** is the milestones, S0 to S8. S2 is the proof of concept, and ends in a decision to go on or stop.

---

# Part 1: Decisions

## 1.1 Summary

| Question | Decision | Why |
|---|---|---|
| Where does it run? | Its own web page, at `studio/` under the synth's address | You choose by which page you open |
| Can Tern run on the web without it? | Always. The synth keeps its page and address, and downloads nothing of the studio's. This is permanent, not a stage | It is useful alone, starts faster, and proves the synth does not depend on the studio |
| What does Ableton load? | Only the synth. `cargo xtask check` fails if the plugin could load more | See 2.2 |
| Which way may code depend? | The studio uses Tern. Tern never knows the studio exists | Delete the studio's folders and Tern must still build (2.2) |
| Where is the code? | Two new crates, `song` and `studio`, and one UI folder, `ui/src/studio/` | The document and the sound have different jobs, and run on different threads |
| What is an instrument? | The existing synth, unchanged, one per track | Every preset and every later synth feature works at once |
| Where are notes timed? | In Rust, on the audio thread | JavaScript timers drift and stall |
| Where are songs edited? | In Rust, off the audio thread. The audio thread gets a finished list of notes | A big song must not be able to interrupt the sound |
| How is musical time stored? | Whole ticks, 960 to a quarter note | Whole numbers cannot drift; 960 divides into triplets and 128th notes |
| One track or many? | The format and the player hold a list from the first day. The proof of concept shows one | Adding tracks to a one-track design is the most expensive change on the list |

## 1.2 Can a browser carry it?

Measured on this PC (i7-12700KF) on 2026-12-26: the current web build run in Node, which has Chrome's JavaScript engine, at 48 kHz. One thread does all the work. 100% is the point where sound breaks up; real use needs a wide margin below it.

| Case | Share of real time |
|---|---|
| One built-in preset, silent | 0.1% to 0.8% |
| One built-in preset, 4 notes held | 0.3% to 6.5%, median about 1.7% |
| 8 instruments, 4 notes each | 15% |
| 16 instruments, 4 notes each | 32% |

| Memory | |
|---|---|
| First synth | 18 MB, mostly the built-in wavetables |
| Each further synth, if they share one WebAssembly memory | 3.7 MB |
| Each further synth, if each has its own | 20 MB |

So a PC like this one has room for a 16-track song of ordinary presets, and all the instruments should live in one WebAssembly instance. Not measured: a phone, a slow laptop, or a real audio callback, which also has to survive its worst block. Heavy imported presets will cost more than the built-in ones.

## 1.3 Left out on purpose

Audio clips, recording a microphone, other companies' plugins, video, working together online, and Live set import. The format leaves room for audio clips and other instruments (2.3). The rest is not planned for.

---

# Part 2: Engineering spec

## 2.1 Shape

```text
 page (main thread)                              audio thread (one worklet)
 +--------------------------------+              +------------------------------------+
 | ui/src/studio  React + canvas  |              | studio.wasm  (crates/studio)       |
 |      | edits       ^ news      |              |                                    |
 |      v             |           | track notes  |  Player: playhead, loop, cursors   |
 | song.wasm  (crates/song)       | -----------> |     | notes on and off             |
 |   document, undo, compile      | play, seek   |     v                              |
 |                                | -----------> |  Track 1: Session + Synth -> strip |
 |                                | playhead,    |  Track 2: Session + Synth -> strip |
 |                                | <-- meters   |     v                              |
 | ui/src  synth editor           | synth        |  Mix -> output                     |
 |   for the selected track       | <- messages->|                                    |
 +--------------------------------+              +------------------------------------+
```

```text
 dsp <- engine <- session <- { shell, web, cli }     Tern, complete by itself
                     ^
                     '------ studio -> song          added on top; nothing above points here
```

- **`crates/song`**: the document, edits, undo, saving, and turning the document into lists of notes. Plain data in, plain data out. It knows nothing of the engine, so it builds to a small WebAssembly file of its own and can move into a worker later without changing its interface.
- **`crates/studio`**: the player, tracks and mixer. Native code can use it as well as the browser, so songs are tested with `cargo test` and rendered by a small program of its own, `tern-studio`. The `tern` CLI does not gain a song command, because that would tie it to the studio. Rendering without a browser matters because Claude cannot hear.

## 2.2 Tern without the studio

There are three ways to start Tern, and only one includes the studio:

| Start | Gets | Loads |
|---|---|---|
| The plugin in Ableton | Synth | `tern-shell` and `ui/dist` |
| The web page, `/tern/` | Synth | `tern.wasm` and the synth's UI, as today |
| The studio page, `/tern/studio/` | Synth, piano roll and arrangement | `studio.wasm`, `song.wasm`, and the synth's UI as a part |

The two web pages are separate builds in separate folders. They share saved presets, so a sound made in one can be used in the other. Each keeps its own current work, so opening the studio never changes the sound you left in the synth. The studio reads and writes presets in the synth's storage format; the synth knows nothing of songs.

**The proof: `cargo xtask alone`.** It copies the repository without `crates/song`, `crates/studio` and `ui/src/studio`, then builds the plugin, the CLI and the synth's web page from the copy and runs their tests. If Tern has come to need the studio in any way, this fails. It is slow, so it runs at the end of each milestone and before publishing.

Quicker checks, in every `cargo xtask check`:

1. `dependency_rules` in `xtask/src/checks.rs` refuses `tern-song` or `tern-studio` as a dependency of any other crate.
2. Nothing in `ui/src` outside `ui/src/studio/` may import from it.
3. Shared code has no "is this the studio?" switch. Where the studio needs something different, it passes it in, as with the socket in 2.6.

**Publishing.** `cargo xtask studio` serves the studio to this computer. `cargo xtask web --pack` builds only the synth, and `cargo xtask studio --pack` adds the studio in its own folder, which leaves the synth's address the same and only adds pointers to the studio to its page (A2). Pushing to `main` publishes both, since 2026-12-26, so that S2 could be tried on a phone. A plain link between the two pages can come then.

## 2.3 The song document

```json
{
  "format": 2,
  "next_id": 8,
  "tempo": [{ "at": 0, "bpm": 120.0 }],
  "meter": [{ "at": 0, "beats": 4, "unit": 4 }],
  "loop": { "start": 0, "end": 15360, "on": true },
  "tracks": [{
    "id": 1, "name": "Bass", "gain_db": 0.0, "pan": 0.0, "mute": false, "solo": false,
    "instrument": { "kind": "tern", "patch": "<key of a stored patch>", "preset": "Rubber Band" },
    "clips": [{
      "id": 2, "at": 0, "length": 15360,
      "content": { "kind": "notes", "loop": 3840, "offset": 0,
        "notes": [{ "id": 3, "at": 0, "length": 480, "note": 36, "velocity": 0.8 }] }
    }],
    "lanes": [{
      "id": 7, "target": { "kind": "param", "param": "filter1.cutoff" },
      "points": [{ "at": 0, "value": 0.2 }, { "at": 30720, "value": 0.9 }]
    }]
  }]
}
```

Rules that later work depends on:

- **Everything has an ID that is never used again.** Edits, selection and undo name things by ID, never by position in a list.
- **Tempo and meter are lists.** Each tempo holds until the next. The meter still has one entry.
- **`kind` marks the places that will grow.** An unknown instrument, clip kind or automation target is kept when the song is saved, does nothing, and gives a warning.
- **Automation is a list of lanes on the track**, one for each thing that moves: `volume`, `pan`, or a parameter by its permanent ID. A point's value is how far along the knob's travel it is, 0 to 1, as in Live, and lines are straight there. Two points at one time are a jump. Points have no IDs: an edit replaces a stretch of the lane.
- **Format 2** came with lanes and tempo changes. Songs of format 1 open as before. A version from before S7 refuses a song of format 2, where it would otherwise have dropped its automation without a word.
- **Two notes of one pitch in one clip never overlap.** The engine ends notes by pitch, so an overlap would cut off the wrong one. An edit that would cause one shortens the earlier note.
- **A clip owns its notes**, as in Live. Copies are independent. Linked copies can be added later as a new content kind.
- **A track without a name goes by its preset's**, with a number if another track has that already. `preset` is there for this, as the document does not have the patch. Naming the track ends it, and clearing the name brings it back.
- **Patches are stored beside the song, not inside it.** Imported patches run to megabytes, and moving one note must not write them all again. An exported file bundles them: `{ "song": …, "patches": { "<key>": … } }`. The key `factory/<name>` means a preset that comes with Tern.
- Values from a file are checked and limited on loading. A bad file gives an error, never a crash.

**Edits** are small operations (`notes.add`, `notes.move`, `clip.split`, and so on), each of which returns its exact opposite. Undo is a list of those, so its cost depends on the edit and not on the size of the song. A drag is drawn by the page alone and sent as one edit when it ends.

The song and each synth keep the undo they have, and one Undo button takes back whichever was changed last. The synth numbers its steps and says only the number of the next one, so it still knows nothing of songs. What is taken back out of sight is said in words. S5 had decided against this, with Undo acting on the view you were in; the U1 review found that it ignored a volume dragged beside the synth's editor (2026-12-31).

**Clips in one track never overlap.** One put on top of others cuts away what is under it, as in Live. What is left keeps its notes where they were in the song. Moving and resizing leave the notes alone, so undo keeps only the clip's place, length, loop and offset.

## 2.4 From document to audio thread

`song` compiles each track to a flat, sorted list, with clips cut, looped and laid end to end:

```rust
#[repr(C)]
struct Played { at: u32, end: u32, velocity: f32, note: u32 }
```

- Only changed tracks are compiled and sent.
- The bytes are copied into a spare buffer and swapped in between blocks. No JSON is read on the audio thread for this. Natively, the swap uses a ring and a trash ring, as wavetables do now.
- The list never lives in the UI's state, and the UI never sees the player's.

## 2.5 The player

- The playhead is a sample count. The sample for a tick is always worked out from the tempo map, never by adding up, so an hour in is as exact as the first bar.
- For each track it renders up to the next note, applies it, and goes on, as the plugin does in `crates/shell/src/lib.rs`. Nothing is queued, so nothing can overflow.
- At one tick, note-offs come before note-ons. The loop point can fall anywhere inside a block.
- **It remembers which notes it has started, per track.** Stop, seek, loop and a swapped list each end exactly those that should no longer sound. Keys you are holding yourself are left alone. A muted track is faded out. A second later it stops playing along, so that its synth falls asleep; when it is unmuted, the notes that should be sounding by then are started, so it comes back in the right place.
- Playing from the middle of a held note does not start that note, at first.
- Tracks render into buffers of their own and share nothing they can change. That is what lets S8 skip, freeze or spread them over threads.

- **Automation is worked out from the song's position**, never from where the knob was, so it is the same from any starting point. Each track looks at its lanes every 32 samples, in step with the synth's own 32, and has each value reach its place by the end of the step. A jump takes 5 ms, so that it does not click.
- What someone moves by hand is theirs until playing starts again or they give it back. The audio thread decides, and tells the page.

## 2.6 Changes to existing code

All small, all landing on `main` by themselves before the studio needs them, and none changing how the plugin or the synth page sounds.

| Where | Change | Why |
|---|---|---|
| `session/src/synth.rs` | Split `Audio::fill_with` into begin, render and end steps, with notes and a `Transport` allowed between them | It passes no note times and no tempo today |
| `session/src/synth.rs` | `synth::new` takes a random seed | Two tracks with one patch would otherwise have identical random phases |
| `engine` `Transport` | An optional song position. Free-running LFOs use it when it is there | They follow a clock that starts at reset, so bar 9 would sound different depending on where you pressed play. The plugin leaves it out, so Live sets do not change |
| `engine` | `Engine::asleep()` | Lets silent tracks be skipped |
| `web/src/kept.rs`, `edits()` in `app.rs` | Move to `session` | Both pages need them |
| `ui/src/connection.ts` | The page's entry point supplies the socket | It connects as soon as it is imported, which would start a second synth |

**The synth editor needs no rewrite.** Its messages do not change; the studio wraps each with a track ID. Choosing a track reconnects the editor to that track's session, which already replies with everything to draw. A MIDI keyboard plays the chosen track by the same path. Only the chosen track is asked for changes.

## 2.7 The page

- The roll and the arrangement are drawn on canvas in three layers: grid, notes, playhead. Moving the playhead redraws only its own layer.
- Only what is on screen is drawn, found by binary search in lists sorted by time.
- The audio thread reports its position about every 16 ms. The page estimates between reports, allowing for the output delay, so what you see matches what you hear.
- React draws the toolbars and panels, and does not re-render for the playhead or during a drag.
- Both views share one module for zoom, scroll, snap and selection. Mouse, touch and keyboard all go through it from the start.
- Every action also works from the keyboard, and the selected note is described in text, since a canvas says nothing to a screen reader.

## 2.8 Known limits, accepted for now

| Limit | Plan |
|---|---|
| All instruments share one thread | Not made in S8. Threads in a browser need two HTTP headers that GitHub Pages cannot send, so it would mean another host or a workaround |
| Loading a preset happens on the audio thread, and can click while a song plays | Fixed 2026-12-26. Imported wavetables and recordings are unpacked by a worker (`builder.js`), and the old sound plays on until all of the new one is there. The worst presets cost 2.4 to 3.4 s of sound before, and now none that can be measured. Reading the text of a preset is still done on the audio thread: under a block for 97 of 100, and about 10 ms for one of over 2 MB |
| A wavetable of 256 frames takes 53 MB once unpacked, for each track that has one | Halved in S8 to 27 MB in the studio, whose builder makes them with 16 bits. The plugin and files still use 32 |
| Saving a patch happens there too: 0.1 ms for a small one and 1.6 ms for one of 3 MB, of the 2.7 ms in a block | Left as it is |
| Sounds of removed tracks stay in the browser's storage, since undo may want them | They are deleted when the song is next opened |
| A phone will run out of room early | S8 has tracks freeze, a Light mode, and a load meter to see it coming. Not yet measured on a phone |

## 2.9 Tests

| Test | Checks |
|---|---|
| **Exact start** | A note at tick T sounds at the sample the tempo map gives, at 44.1, 48 and 96 kHz |
| **Block size** | One song rendered in blocks of 1, 17, 128 and 2048 matches |
| **No drift** | The last note of a one-hour song is on its exact sample |
| **No stuck notes** | Random edits, seeks, loops, tempo changes and stops during playback, then stop: every voice is released |
| **Same from anywhere** | After a seek, the note events match those of playing through |
| **No allocation** | Play, seek, loop and swap neither allocate nor free, tested natively |
| **Undo** | Any random series of edits, all undone, gives back the same document; redone, the same result |
| **Files** | Round trip; unknown kinds kept; damaged files refused without a crash |
| **Tern alone** | `cargo xtask alone`, and the checks in 2.2 |

**Budgets**, on this PC: player and mixer under 1% with 16 tracks and 10,000 notes; an edit in a 10,000-note song compiled and sent within 5 ms; the roll scrolls at 60 frames a second with 2,000 notes in view. These are targets, to be adjusted with evidence.

---

# Part 3: Milestones

One at a time. Each ends in something you can run, with `check`, `test` and `alone` passing. Work happens in a `feat/studio` worktree, except the changes in 2.6.

### S0. Groundwork
The changes in 2.6, the two empty crates, the checks in 2.2 and `cargo xtask alone`.

**Done when:** every existing test still passes, rendered presets are identical to before, `alone` passes, and making the plugin or the synth page use the studio on purpose makes the checks fail.

**Status:** done 2026-12-26, all on `main`, because every part of it guards or changes existing code. `alone` takes about five minutes the first time.

### S1. A song without a screen
The document, notes and clips, compile, the player, and `tern-studio render song.json -o out.wav`.

**Done when:** the tests in 2.9 for timing, stuck notes, allocation and files pass, and you have listened to a rendered loop.

**Status:** built 2026-12-26 in `feat/studio`; you listened, and it sounded fine. Player and mixer take 0.08% of real time with 16 tracks of 10,000 notes.

### S2. Proof of concept
`cargo xtask studio` opens a page with play, stop, tempo, a four-bar loop and a plain piano roll: add, move, resize and delete notes with mouse or touch, while it plays. One track, with any preset. Undo. It remembers the song on reload.

**Decision gate, needs the user.** Use it on your PC and your phone, then decide whether to go on, change course or stop:
1. Does it stay in time, with no clicks, while you edit?
2. Is the delay between editing a note and hearing it acceptable?
3. Does drawing notes by touch feel workable, or should phones only play and tweak?
4. Is it fun enough to be worth S3 to S8?

**Status:** built 2026-12-26 in `feat/studio`; the decision is yours to make. Measured in the page on the PC: over 21 seconds of playing while notes were moved, added, resized and undone, every note began on its beat to the millisecond. That is the sound as made; a dropout on its way to the speakers would not show, so listen for clicks. An edit in a song of 10,000 notes takes 1 ms (3.5 at worst). The browser reports 42 ms between making sound and hearing it. Not measured: a real phone, and real fingers.

### S3. A real piano roll
Box selection, copy and paste, velocity, snap and triplets, quantise, zoom, and keyboard shortcuts. Recording from the on-screen or MIDI keyboard with a metronome and count-in, corrected for output delay.

**Done when:** you can write a bassline without missing something you would use in Live.

**Status:** built 2026-12-26 in `feat/studio`; whether a bassline can be written without missing something is yours to judge. The clip stays four bars long until S5. Played keys go where the song was heard to be, using the browser's own figure for its delay (58 ms on the PC); in the page, keys pressed by a script on the beat were written within 10 ticks (7 ms) of it. Not measured: whether that figure is right for a given phone or for Bluetooth headphones.

### S4. Several tracks
Add, remove, reorder and name tracks; the synth editor for the chosen one; volume, pan, mute, solo and level meters.

**Done when:** eight tracks play together within budget, and changing track never interrupts the sound. Measure preset loading during playback here.

**Status:** built 2026-12-26 in `feat/studio`. Measured on the PC: eight busy tracks with different built-in presets take 30% of one core, and the slowest of 6,000 blocks 2.6 ms of its 2.7. In a browser, 80 changes of track while they played lost no sound, where a slow preset on purpose showed as 371 ms lost. Reading the preset list took 33 ms with 497 presets, so the page keeps it. The synth's editor is shown as it is, on a link of its own for each track, and none of the synth's code changed. Undo acts on the song in the notes and on the synth in its editor. Not measured: a phone.

### S5. Arrangement view
Clips on a timeline: move, resize, split, duplicate and loop. Opening one shows it in the roll. Decide on shared undo.

**Done when:** a full song with an intro, a drop and an outro can be built with the mouse only.

**Status:** built 2026-12-26 in `feat/studio`; whether a full song comes together well is yours to judge. Every operation was done by a script with a mouse, and again with one finger at phone size. Dragging a clip's end repeats it; how much of it repeats is set in the roll. Recording where there is no clip makes one. In a song of 16 tracks, 873 clips and 56,000 notes on the PC, the page works 6 ms on moving a clip and 4 ms on a frame of scrolling with the whole song on show. Saving that song was thought to take the page about 0.2 seconds after each pause in editing; S6 found that most of that was the page's work when idle. Not measured: a phone, and real fingers.

### S6. Songs as files
A song list, a song file with its patches, WAV export (faster than real time, on another thread, with the same player), and MIDI file import and export.

**Done when:** an exported WAV matches `tern-studio render`, and an exported MIDI file opens in Live with the notes in place.

Imported Serum presets carry other people's wavetables and samples. A song file using them carries those too, so the export says so.

**Status:** built 2026-12-26 in `feat/studio`. Still yours to check: that the MIDI file opens in Live with its notes in place.
- **Songs.** Each has its own document and patches in IndexedDB. The one song of before becomes "Song 1". A song that is open in two tabs says so, and then nothing is cleaned up.
- **WAV.** 48 kHz, 32-bit float. A worker makes it with the player that the page plays with, in blocks of 512, as `tern-studio render` does. The demo, 35 seconds long, took 3.4 seconds in Edge on the PC with nothing else running, and up to 12 with other tests beside it.
- **Whether the WAV matches.** The length and the header are the same, but not every bit. A browser and Windows round `sin`, `exp` and the like differently in the last bit, so the phase of an oscillator drifts apart by under a thousandth of a radian in a long note. In the demo the largest difference is -54.5 dB, on the slow pad; no other track differs by more than -81 dB. Natively, the worker's code and the command line's give the same samples, which a test makes sure of.
- **MIDI.** Read by a separate parser, the demo's file had all 322 notes at the ticks, lengths and velocities they have in the song. Importing makes a new song, with a track for each channel that is used. Only the first tempo and time signature are taken (since S7, every tempo), and the pedal is left out; the page says so.
- **Saving.** With 56,000 notes the page is held up for at most 19 ms, against 7 ms when idle.

Not measured: a phone, and whether a slow machine can play while it makes a WAV.

### S7. Automation
Lanes for any synth parameter, by its permanent ID, and for volume and pan. Automation is applied in steps of at most 32 samples and smoothed. Turning a knob that is automated takes over until you press play again or choose to go back, as in Live. Tempo changes come here too.

**Done when:** a filter sweep over eight bars is smooth, and sounds the same from any starting point.

**Status:** built 2026-12-26 in `feat/studio`. How it feels to draw is yours to judge.
- **Smooth.** With a filter swept over eight bars through a steady tone, whatever the 32-sample steps add is at -165 dB, the same as with no sweep. Going up and down on every beat, it is at -138 dB.
- **The same from anywhere.** Started in the middle, the sweep is within a thousandth of the loudest sample of the same place in the whole song, once the notes from before have died away. Any block size gives the same samples. A song without automation gives the same samples as before S7.
- **Cost.** Eight moving lanes on each of the demo's six tracks take its render from 2.1 to 2.5 seconds, of 35.
- **Drawing.** Automation in the timeline's toolbar shows a lane over each track's clips. Touching a knob or a slider shows its lane, as in Live. Every operation was done by a script with a mouse, and again with one finger at phone size.
- **Tempo.** Tempo in the same toolbar changes it from the playhead on. MIDI files carry every change, both ways.
- **In the synth**, `Synth::Audio` has `automate` and `release`, which only the studio calls.

Not made: recording the movements of a knob, curved lines, gradual tempo changes, and automation that moves along with clips. Not measured: a phone, and real fingers.

### S8. Slow machines
Measure on a phone and a slow laptop first, then do what the numbers favour, cheapest first:
1. Skip silent tracks.
2. Fewer voices and lower quality while playing, full quality for export.
3. Freeze a track: render it to audio once and play that.
4. Read the text of presets off the audio thread too, if the largest still click on slow machines. Use less memory for wavetables.
5. Spread tracks over threads.

**Status:** 1 to 3 and half of 4 built 2026-12-28 in `feat/studio`. **It was not measured on a phone or a slow laptop**, only on this PC, so the order was chosen by what costs most here. The load beside the output meter is there to get those numbers. Percentages below are of real time, with the page's code run in Node.

| | Before | After |
|---|---|---|
| Demo, six tracks playing | 6.8% | 6.5% |
| The same, all muted | 6.7% | 1.0%, in which the second before they rest counts |
| Six silent tracks | 1.07% | 0.1% |
| Demo with its chords frozen | | 2.2% |
| Demo, all frozen | | 0.5% |
| Four of the heaviest presets with six-note chords | 78% | 26% with Light |
| The demo with Light | | 6.0% |
| A wavetable of 256 frames | 53 MB | 26.5 MB |

- **Silent and muted tracks** cost next to nothing. All 32 presets and the demo render to the same samples as before.
- **Freeze** is for the chosen track, is saved with the song and can be undone. A worker plays the track into a 16-bit recording: within a thousandth of the live sound in the tests, and 0.1 to 1.6 s of work for each track of the demo. Volume, pan, mute, the loop and keys played by hand still work. Changing anything else plays the notes again at once, and it is recorded again when the change is over. Recordings take up to 11 MB a minute, are not saved, and stop at 200 MB in all.
- **Light** has each synth use at most 8 voices and 3 unison copies. It is kept by the browser and not the song, and WAV files and frozen tracks are always made in full. It helps thick sounds and does little for plain ones.
- **In the synth**: `Engine::set_lean`, sleep for an engine at rest, `TableData` with 16 or 32 bits, and parameters sent only when one has changed. None changes the sound of the plugin.

Not made, until a phone's numbers ask for it: reading the text of presets off the audio thread (about 10 ms for the few over 2 MB), and threads, which need HTTP headers that GitHub Pages cannot send.

## Agents

The page can be used from the browser's console, by people and by programs that drive a browser, so that an agent can be told "go to this address and make me such a song" and come back with a WAV or MIDI file. `playwright-cli` is what it is built and tested for: it saves downloads to disk, and shows whole results.

### A1. The studio as commands
`window.tern`, for songs, tracks, notes, sounds, automation and files, with a short `tern.help()`.

**Done when:** a script in a fresh browser makes a song and exports it without a click, and what it does shows in the page.

**Status:** built 2026-12-30 in `feat/studio`.
- **One way in.** The commands use the same functions as the buttons, so their changes show at once, are saved, and undo. `tern.ts` has the commands, `guide.ts` the help and `notation.ts` the notes as text, such as `C4+E4:0:1`.
- **Without sound.** A browser gives a page no sound until a click. Until then `silent.ts` has a second copy of `studio.wasm` answer for the synths, on the page's own thread and one track at a time. After the click the audio thread answers, by the messages that knobs send. A script did everything both ways, and the two WAV files were the same to the byte.
- **In turn.** Commands run one after another even if nobody waits for them, and wait for the page to have loaded.

Known: an imported wavetable is unpacked on the page's thread while there is no sound, which holds the page up. A sound changed after the click is on disk a second later, as with a knob.

### A2. Finding the guide
A title that tells headless browsers of `tern.help()`, a link that people can see, a line in the console, text in the page's HTML and `llms.txt`. The guide's examples run as tests.

**Done when:** a program that is given only the address is told of the commands by the first thing it is shown.

**Status:** built 2026-12-30 in `feat/studio`.
- **Who is told, and how.** `playwright-cli open` prints the title, which in a headless browser says to run `tern.help()`. Whatever reads the HTML without running it finds a few sentences and a link. People have the same link on the start screen and in the list of songs, and a line in the console. Nothing is hidden, since agents are right to distrust text that only they can see. A browser with a window, driven by a program, is not told apart from a person's.
- **One text.** `guide.ts` holds the guide. The build writes `llms.txt` from it, beside the synth's page.
- **The synth's page** gets the same pointers to the studio, added by the studio's build to the packed copy (`beside.html`). Its source and `cargo xtask web` know nothing of them.
- **Tested.** `cargo xtask studio --test` runs every example in the guide in a headless Edge or Chrome, and compares its lists of commands with those there are. It is run by hand at the end of a milestone, not by `check`, as it builds the page first.

### A3. Hearing without ears
`tern.analyze()`: loudness, pitch, brightness and clicks, for the song and each track. Links with a song in them.

**Done when:** the loudness of a song is what another program says it is, and a link opens the same song in another browser.

**Status: done.** Decisions made on the way:

- **One place for measuring.** `crates/measure` has what `tern analyze` measures, moved from the CLI without a change to its output, and `Meter`, which measures a mix as it is made. The CLI and the studio both use it, and it knows of neither.
- **No file.** The worker that makes WAV files measures what it renders and keeps none of it, so a long song takes no more memory than a short one. Tracks are measured by themselves, up to four at a time.
- **Checked against others.** For the demo song, loudness (LUFS) and peak are those that ffmpeg gives, and width and the level of each band are within 0.3 dB of NumPy's over the whole file.
- **A link has the song in the part after the #**, which browsers do not send to the server. It opens as a new song. Those over 30,000 characters are refused, which rules out songs with imported wavetables or recordings.
- **Options that there are not are refused**, as a misspelt one did nothing and said nothing.

### A4. Fresh agents
Give agents only the address and a task, and mend what they trip over.

**Status: done.** Three agents that knew nothing of Tern wrote a 16-bar song, put a spoilt mix right, and made a waltz with a filter sweep as MIDI. Each took about ten calls, and no command failed. What they had to guess or work around was mended:

- **`tern.turn(dB)`** turns every track, automation too. Two of the three had turned each track down by hand, for want of a master volume.
- **Notes repeat only if the clip is a whole number of loops long.** Otherwise silence follows them. A part that ended a bar early had started again in the last one.
- **`automate(target)` gives the points back**, and analysis has the brightness of each bar (`barsHz`), so that a sweep can be checked without a WAV.
- **Setting or automating something in a part that is off says so**, as it does nothing.
- **Exports take a file name**, as one of the same name takes the place of the last.
- **The guide** now says what they looked for in vain: common levels for a mix, how drums are tuned, that volume automation replaces the track's volume, that a cutoff's line is straight by pitch, what MIDI leaves out, and how to duck without a sidechain.

## Matching a sound

An agent that can hear rebuilt a synth from a recording in five passes, and then said what it had lacked: a reference to hold its sound against, numbers for how the two differ, and variations to switch between. Rebuilding its result without its files needed the same things, written by hand: a comparison, and a search over the settings that were not known. These milestones make them part of the studio, for people and for agents.

What is there already, and is built on:

- `tern compare` in the CLI scores two sounds from 0 to 100, lined up at their starts and with levels matched, and says how they differ in level, pitch, brightness, attack, length and width. Tried on one note of Afterglow: 99 for a cutoff 4% higher, 87 for one twice as high, 92 for a decay twice as long, and 12 for Tine Piano.
- `track.analyze()` renders and measures without a file. In the page one note takes 160 ms, nearly all of it starting a worker. The CLI manages about 70 notes a second.
- A page may decode audio files before anyone has clicked.

Rules for all of them:

- **None of this reaches the plugin.** The comparison goes to `crates/measure`, which the CLI and the studio share. The rest is the studio's, and `cargo xtask alone` must go on passing. The synth's sound does not change.
- **A reference is not part of a song.** It is likely someone else's recording, so it is kept by this browser only, and is never in a song file, a link, a WAV or a MIDI file. Tern does not fetch audio from addresses: a person or an agent gives it a file they have.
- **The song's format stays as it is** until a milestone here cannot do without a change, which is then asked about first.

### M1. A reference, and how far off it is
- `tern.reference(bytes, { name, start, length })` takes the bytes of any audio file the browser can decode, and which part of it counts, 30 seconds at most. `tern.references()` lists them, and `.remove()` forgets one. `start` and `length` are in **seconds**, as a recording has no beats: the one place in `tern` where times are not beats, so the names in the guide say so.
- `reference.analyze()` measures it as a track is measured.
- `track.compare(reference, { notes })` renders the track, or only the notes given without putting them in the song, and returns the score and the differences, worded so that their direction is plain: `{ score, brightness: "18% darker than the reference", ... }` beside the plain numbers.
- `tern compare` moves to `crates/measure`, tests and all, with its output as before.
- **It says when it cannot be trusted.** A reference with drums and a voice in it swamps the score. If the reference seems to be a mix (no clear pitch, sound in every band, several starts that the notes do not explain), a warning says so. What decides that is to be tried on real mixes and single sounds before it is relied on.
- In the page: a Reference panel where a file is dropped or picked, with its waveform, a region to drag, Play and Loop, and the comparison with the chosen track. Playing it goes past the mixer, so it can be in no export.
- References are kept in a database of their own, so that an older page still opens the songs.
- playwright-cli has to get a file into the page. The guide shows how, and the example is run by `cargo xtask studio --test`.

**Done when:** `track.compare` gives the CLI's numbers for the same two sounds, exports with a reference loaded are the same to the byte as without, and the reference is there after a reload.

**Status:** built 2026-12-30 in `feat/studio`. Decisions made on the way:

- **The whole file is kept, as it came,** and which part counts, so that the part can be moved later. Files may be ten minutes long at most.
- **Both sounds are trimmed to where they start,** and the track to as long as the reference lasts. Silence before a sound had made the same sound seem 19% brighter, as brightness is measured at steps from the file's start. The CLI does no such trimming, so its numbers are the page's only for files that begin with the sound.
- **A mix is told by four things at once:** it has lows and highs, its bands come and go by themselves, and it has a pitch but not a plain one. On sounds that the rule was not made from, it found 40 of 40 full mixes and 93 of 99 stretches of songs. It was wrong about 11 of 198 single sounds. All of these were made with Tern, so how it does on released music is not known.
- **Files are handed over through an input in the page,** `#reference-file`, which playwright-cli fills. The guide's example is run by `cargo xtask studio --test`.
- **`analyze` takes notes too,** as `compare` does: `track.analyze({ notes: "C2:0:1" })` measures a note that the song does not get.

Known: the measured pitch of a thick sound moves by up to half a semitone when its filter does, and the score counts that.

### M2. Variations, by ear
- A track can hold up to eight variations of its sound: `track.variant(name)` copies the present one and turns to the copy, `track.variants()` lists them, `track.use(name)` turns to one, `track.keep(name)` drops the rest. Notes, automation, volume and pan are the track's and stay.
- They are kept by the browser beside the song. An exported song or link has the one in use, so the format does not change. The guide says so.
- In the page: tabs A, B, C beside the preset's name, which turn while it plays, and a tab for the reference if there is one.
- **Matched by loudness.** With Match on, each variation and the reference is played as loud as the quietest of them, by LUFS, since the louder of two sounds seems the better one. It changes what is heard and not the track's volume, and it is off in exports.
- Turning to another goes through the builder worker, as presets do. Notes that sound are to end without a click.

**Done when:** turning between variations as they play makes no click that `analyze` finds and no gap over 20 ms, matched sounds are within 0.5 LU, and each turn is one step to undo.

**Status:** built 2026-12-30 in `feat/studio`. Decisions made on the way:

- **A turn is a change to the song,** `track.variants`, so undo and redo work as for any other. Each variation is a patch under a key of its own, and the song's file says only which one the track plays, as it always has. The list of the others is kept in the song's editor and saved beside the song. An edit to a sound stays with the sound it was made to, also when the turn is undone.
- **The same synth takes the new sound.** Making another synth would take 3 to 5 ms and 4 MB on the audio thread for each turn; this takes about 0.3 ms. It plays the old sound until the builder is done, then starts afresh, and the notes that should be sounding start again.
- **The synth's own undo begins again at a turn.** What it had was about the other sound. With nothing left of its own to undo, Ctrl Z in the Sound view takes back the turn.
- **`keep` can be undone too,** for as long as the song is open.
- **Match goes by the first 64 beats of the track,** or by one C3 if it has no notes, and measures again when something changes. `track.matchLoudness()` does it from the console, and says what it found.
- **The reference's tab silences the whole song** while it plays, which goes on unheard, so that turning back is as quick.

Measured: no click in 31 turns through every built-in sound, nor in 24 in the page, where the same turns as plain cuts have some. The longest quiet in the page was 5 ms. Four sounds that were 9 dB apart were heard within 0.3 LU of each other, and the reference within 0.5.

Known: a held note starts again at a turn, so a sound with a slow attack swells in again. A sound that beats, such as Reese Wall, is up to 4 dB louder in one pass of two bars than in the next, and is matched only on the whole.

### M3. Let it search
- `track.match(reference, { notes, params, seconds })` tries small changes to the parameters named, keeps what scores better, and returns the best with its score and what it changed, as a new variation. Nothing is overwritten. An agent or a person chooses the kind of sound, and this does the fine work.
- Workers that stay, one for each spare core up to four, each with a synth that is set again for every try. Aim: 40 tries a second on this PC for a one-second note. If it is under 10, it is not worth having as it is, and that is to be said.
- The method is a plain one (random changes around the best few, by ever smaller steps), which found a match of 0.97 for the start of the recording by hand. No library.
- It works along each parameter's travel, so a cutoff moves by pitch. Choices, such as the type of filter, are tried only if they are named.
- It tells of its progress, stops when asked, and always ends within `seconds`, or 20.
- Small mends that go with it:
  - `modulate(source, "osc1.pitch", { semitones: 1 })`, and likewise `{ hz }` or `{ db }` where the parameter's travel is even, as the share of 96 semitones is hard to think in.
  - `track.response("filter1")`, the filter's curve that the page draws, thinned to a dozen points.

**Done when:** for ten of the built-in presets, each with four parameters moved at random, it comes back to a score of 95 or more within 20 seconds for at least eight.

**Status:** built 2026-12-30 in `feat/studio`. Decisions made on the way:

- **A try is a new synth each time,** made from the changed patch. That costs a few milliseconds, and the score of a try is to the last digit what `compare` says, whatever was tried before.
- **Up to six settings are searched by three groups** that know nothing of each other until 60% of the time is over, so that not all of them end on the same second-best answer. With more settings there is time for one group only.
- **Without `params` it takes the main settings** of the parts that are on: envelopes in use, filters, levels, tables, detune, drive and the mix of effects. The panel's button, Get closer, does so. Automated settings are left out.
- **It makes one variation, in one step to undo,** and none if nothing was nearer.
- **`compare` no longer renders on through silence.** A synth with distortion takes up to 30 seconds to fall asleep, and all of that was made and thrown away.

Measured in the page, with a one-second note: 130 to 250 tries a second with four workers. All ten presets came back to 97 or more within 20 seconds. Two earlier runs came to eight and seven, and one of the live site to eight, at 30 to 95 tries a second. In such spells the work was seen on the four slow cores of the PC (an i7-12700KF) while the fast ones idled. That may be because these tests use a browser without a window; one with a window was not measured. The same search outside the page did 16 of 20 in five seconds. With ten settings moved it got to 83 to 97 in 20.

Known: voices that start by chance never start alike twice. If the reference comes from another synth, or this one on another track, five of the ten presets score only 80 to 93 with every setting right, and the search gets as far as that and no further. The score would have to be made deaf to it, which is for M4 to show the need of.

### M4. Does it help?
Give fresh agents a single sound to copy, some with these commands and some with A4's only, and the same number of passes. Compare their results by the score, and by ear with the agent that can hear. Mend what they trip over.

**Done when:** it is known whether the tools give a closer sound in as many passes. If they do not, that is the finding, and what does not earn its place is taken out.

**Status:** done 2026-12-30 in `feat/studio`, but for the listening. Six fresh agents copied three sounds in five passes each, one for each sound with M1 to M3 and one with the build before M1. The sounds came from a small synth written in NumPy, so that none was Tern's own. The brief was the same for all, and did not say that there were others. Any scripts of their own were allowed, but no search that renders. Beside the score, which `match` works towards, each pass was measured by a distance that Tern does not have: the mean difference over 64 mel bands and time.

| | Best preset by score, untouched | Without the tools | With them |
|---|---|---|---|
| Pluck | 70, 2.4 dB | 93.6, 0.36 dB | 93.4, 0.37 dB |
| Bell | 25, 7.0 dB | 99.9, 0.00 dB | 99.9, 0.00 dB |
| Bass | 45, 11.9 dB | 93.7, 1.21 dB | 96.4, 0.69 dB |

- **For an agent that can write its own measurements, the tools made little difference.** Two sounds were ties, and the bass was nearer with them. With one agent for each, that may be chance.
- **`match` added 0.7 to 2.3 points a go,** after the agent had the sound at 88 or more by hand. On the bass it gave up resonance for a brighter filter, which scored better and was further from what had been measured, and nobody was told.
- **What cost the most passes was the guide.** All six said so. It did not say that envelopes are straight lines unless curved, which way the curves go, what FM and the warps do or how far modulation reaches.
- **All six measured with scripts of their own,** and four of them, for the pluck and the bass, how far off the sound was in each band or harmonic as time goes by.

Mended:

- **`help("settings")`** says what the numbers mean. Its claims were checked against the code, or measured.
- **`compare(…, { detail: true })`** has that table: 16 moments by 6 bands.
- **`modulate(…, { to: 5000 })`** says how far to go in the parameter's own unit, and the reply says what each modulation reaches.
- **`match` can change how far something is modulated,** as `"env2>filter1.cutoff"`.
- The guide had halfway from 200 to 8000 Hz as 1300. It is 1800.

Nothing was taken out. `compare` was used in every pass by those who had it, and `match` is the only way for a person who does not write scripts. If a larger trial shows no more than this one, `match` is what to look at first.

Not done: by ear, since no agent that hears was at hand. Whether the mends save passes was not tried with fresh agents either. Left alone: a delay has one level for both sides, an oscillator cannot be turned upside down, and the pitch of a sound with an octave below was read 24 cents off.

### Left for later
- **Settings for single notes** (cutoff, resonance or decay on one note). Worth having, but it changes the song's format, the piano roll and how notes reach the synth, so it gets a plan of its own.
- **Samples in the main oscillators.** The noise oscillator plays imported recordings already, which covers laying a real attack over a synth.
- **Envelopes with more stages.** A drawn LFO set to One Shot is one, up to its limits. To be looked at again if M4 shows that agents or people run into those.

### Then: publish, or not
Decide whether the studio goes on the web beside the synth, and whether the pages link to each other. Tern by itself stays available on the web and in Ableton in every case.
