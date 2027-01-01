# Tern Studio: review, seams, then effects

Plan, 2026-12-30. It adds to PLAN-STUDIO.md. The rules there, in CLAUDE.md and in PLAN.md's B3 and B11 still apply.

- **Part 1**: decisions, and those that are open.
- **Part 2**: the seams.
- **Part 3**: effects and sidechains.
- **Part 4**: milestones.

---

# Part 1: Decisions

## 1.1 The problem, measured

New files are not what a feature costs. Edits to files that already existed are (tests and generated types left out):

| Feature | Existing files edited | Lines added in them | New files | Lines in those |
|---|---|---|---|---|
| Drum machine | 23 | 1,554 | 11 | 2,407 |
| Automation | 23 | 1,951 | 4 | 533 |
| Variations | 20 | 951 | 4 | 434 |
| Reference | 11 | 524 | 3 | 724 |
| Search | 10 | 207 | 5 | 599 |

The same files take most of it: `studio.css` (1,514 lines), `player.ts` (848), `tern.ts` (821) and `Studio.tsx` (805, with 32 imports). `Studio.tsx` asks "is this a drum track?" in about ten places, and `Source`, the audio trait for any instrument, has three methods that only drums need. Effects would add another round of the same.

## 1.2 Summary

| Question | Decision | Why |
|---|---|---|
| Plugins? | Yes, as **features compiled in**: a folder each, and one line in a list | The synth's effects already work this way (`effects!` in `modules/fx/mod.rs`), and adding one is a file and a line |
| Loaded at run time, or from other people? | No | It needs a stable public interface, versions and a sandbox. None of that helps tidiness, and it can be added over these seams later |
| Is everything a feature? | No. The song, its edits and undo, the transport and the player stay a plain core | See 2.1 |
| How are seams found? | Only from code with two users today. No seam for a guess | A seam with one user is usually the wrong shape |
| How do we know it holds? | Studio must build with any feature left out, checked by a command | The same proof as `cargo xtask alone`, one level down |
| Review or seams first? | **Review first**, then seams, then the new layout | Seams fix where things can go. Cutting them along today's layout would cement what the review may change |
| Which effects? | The synth's eleven, on any track, in any order, more than once | They are written, tested and allocation-free |
| How does a sidechain listen? | To another track **before its effects and volume** | No loops are possible and the order of tracks does not matter. See 3.3 |
| Plugin in Ableton | Untouched. `alone` must pass, and the synth must sound the same bit for bit | As ever |

## 1.3 Open, for you to decide

1. **Sends and return tracks.** I left them for later (F5). Per-track effects, a sidechain and effects on the output cover pumping bass and a limiter. One reverb shared by many tracks is what needs sends.

Decided on 2026-12-31, with F1: **the song format goes to 4**. Songs of formats 1 to 3 open as before, and an older Studio refuses a song of format 4 instead of dropping its effects silently. **"FX" is the synth's own**, saved in the preset, and **"Effects" are a track's**, saved in the song.

Decided on 2026-12-31: **one Undo**, which undoes whatever changed last, in the song or in a sound.

Decided on 2026-12-30: **layout C**, with a track's chain in Sound: Synth › its effects › volume, and the chosen link opens below.

---

# Part 2: Seams

## 2.1 What is core

A feature may depend on the core. The core never names a feature. Features do not import one another.

| Core | Why it is not a feature |
|---|---|
| `crates/song`: document, edits, undo | Rust makes every `match` on a track's instrument complete, so the compiler lists what a new kind must handle. A registry would trade that for errors at run time. It keeps `kind` and `Unknown` for growth |
| Player, tracks, clock | One audio path, whose order matters |
| Transport, song list, saving, track list | Studio is not usable without them |
| Arrangement and piano roll | Every instrument needs them |

So a feature that saves something new still edits `crates/song`. That is deliberate: a change of format should be seen, not hidden in a folder.

## 2.2 A feature on the page

```text
ui/src/studio/      the core: song, player, settings, transport, shell
  feature.ts        what a feature is, and the list as the core sees it
  features/
    index.ts        the list, two lines each. Only main.tsx reads it
    drums/          feature.tsx  Steps.tsx  Pads.tsx  DrumSound.tsx  kits.ts  drums.css
    reference/  variations/  automation/  effects/
```

`Feature` in [feature.ts](ui/src/studio/feature.ts) is an ID and, each optional: `parts` in named places, an `instrument`, a `layer` on the timeline, a `rival` to match loudness with, `changed`, `commands`, a `guide`, and a `start`. A feature's settings are its own, by `kept(id, defaults)`.

| Seam | Used today by | Replaces |
|---|---|---|
| **Instrument**: notes view, sound view, keys, preset picker, hint | Synth, drums | The drum checks in `Studio.tsx` |
| **Places**: header, panel, track row, toolbar of a view | Reference, variations, automation, MIDI | Buttons written into `Studio.tsx` and `Tracks.tsx` |
| **Changes** | Drum pads, variations, lanes, strips | The long comparison in `followSong` |
| **Commands and guide** | Reference, variations, search | The two long lists in `tern.ts` and `guide.ts`. The guide has no drums topic today, and this would show that |
| **Settings, keys, styles** | All | One type, one key handler and one style sheet |

`Place` is a fixed list of names, which U1 settles. Parts say where they go and in what order, never how the page is laid out. If a feature needs a place that is not there, the core gains it in a commit of its own.

**Left out:** an event bus (it hides who calls whom), dependency injection, and features that change each other.

## 2.3 A feature on the audio thread

- **`Source` loses its drum methods.** `set_pads`, `pending` and `build_next` become one general pair: take new settings, and build the next piece of what is outstanding. Drums and the effects chain both use it.
- **Messages to the worklet carry their feature's name.** The worklet passes the bytes on, so `worklet.js` and the chain of `if`s in it stop growing.
- **Effects are looked up by ID** in the engine's registry, which exists.
- No trait objects per sample and no lookups by name while rendering. Everything is resolved when it is built.

## 2.4 Proof

1. `cargo xtask check` refuses a core file that imports a feature, and a feature that imports another.
2. `cargo xtask studio --without <feature>` type-checks and builds the page with that line and folder left out. It covers the page, not the Rust crates. Run for each feature with `alone`, at the end of a milestone.
3. **The figure to beat:** the next feature after F1 edits at most 5 existing files outside `crates/song`. If it needs more, the seams are wrong and get fixed before the one after.

---

# Part 3: Effects and sidechains

## 3.1 In the song

```json
"tracks": [{
  "effects": [
    { "id": 12, "kind": "fx", "effect": "compressor", "on": true,
      "params": { "threshold": -30.0, "ratio": 6.0 },
      "key": { "track": 1, "pad": 36 } }
  ]
}],
"effects": []
```

- The list under `tracks` is the track's. The one beside it is for the whole mix.
- An effect has an ID like everything else, so automation can name it: `{ "kind": "effect", "effect": 12, "param": "threshold" }`.
- Every parameter is written, by its permanent ID, so a changed default never changes an old song.
- `crates/song` knows no ranges, as it knows no engine. Values are clamped where the chain is built, as lanes are.
- An unknown effect is kept, passes sound through, and gives a warning.
- `pad` is the note of one pad, for a drum track, and is left out for the whole track. Without it a kick could not duck the bass alone, as the hats share its track (found in U1).
- If the track or pad in `key` is removed, the ID stays and the key counts as silence: no ducking, and the panel says why. IDs are never used again, so undo restores it with no extra work.

## 3.2 In the player

```text
 instrument or frozen recording -> [tap] -> effects -> volume, pan, mute -> mix -> effects of the mix -> out
```

- **`Track::render` splits in two.** First every track makes its sound up to the tap. Then every track runs its effects and its volume. Volume automation is worked out in the first half, so its gains are kept in a buffer for the second. With no effects the output must match today's bit for bit; the demo song's checksums test that.
- **The engine's rack gives up its middle.** What it does around one effect (on and off without a click, mix, catching a broken value) becomes a small public type, which the rack and the studio's chain both use. This is a change to shared code that lands on `main` first, with the synth's output unchanged.
- **Changing the list while it plays.** Moving a knob never rebuilds anything. Adding or reordering dips for 4 ms, as the synth's rack does. Reverbs and delays allocate, so they are built between blocks, one at a time, like drum synths. How long that takes gets measured.
- **Frozen tracks** are recorded at the tap, so effects still run live on them. Turning an effect's knob then never makes a recording stale, and a frozen kick can still drive a sidechain. The cost is that freezing does not save the effects' work.
- **Tails.** A track is asleep only when its effects are quiet too, or a bounced file would lose the end of a reverb.

## 3.3 Sidechain

- `FxCtx` gains an optional second signal, `key`. The compressor follows that if it is there, and its own input if not. The synth always passes none.
- A drum track that is listened to by pad keeps that pad's sound in a buffer of its own as it mixes. A frozen one has only the recording of all its pads, so it plays its notes again while a pad of it is listened to.
- No parameter IDs change. In the compressor the key replaces the level it listens to; multiband is off while there is one.
- **A muted track still drives a sidechain.** The usual trick is a silent kick that only ducks the bass. Today a muted track stops playing after a second, so it has to stay awake while another listens to it. Its test comes first.
- **Comparing and matching one track alone** render a file with only that track in it. They must bring the key's track along, unheard, or the ducking disappears from the comparison.
- Later, if wanted: listening after effects (needs an order of tracks and a check for loops), and a filter on the key.

## 3.4 On the page

- The panel uses the synth's knobs. Those talk straight to the synth's connection now, so they get a small context that says whom to talk to, with the synth as the default. The drum sound page can then have knobs too, where it has sliders now.
- Each effect shows on, name, its main knobs, and a menu for its key. A compressor also draws how much it turns down.
- A preset for the common case: **Duck from…**, which adds a compressor with the right settings and asks only which track.
- Commands from the start: `track.effects()`, `track.effect("compressor", { threshold: -30, key: "Kick" })`, and a guide topic.

---

# Part 4: Milestones

One at a time, each with `check`, `test`, `alone` and the page tests passing.

### U1. Review
**Status, 2026-12-30:** done, in [docs/ux-review.md](docs/ux-review.md), with three layouts to choose from in [docs/prototypes/studio-layout.html](docs/prototypes/studio-layout.html). Layout C was chosen.

Output: a list of findings by severity, and mock-ups of a new layout for you to choose from. No code changes. I look at desktop, tablet and phone, by mouse, finger and keyboard, through five tasks: a first beat, a bass line, arranging, mixing, and changing a sound.

What a first look at 1440, 820 and 390 pixels wide already shows:

| Seen | Where |
|---|---|
| The preset picker, undo and redo change place on Sound, and the view buttons shift about 80 px as you press them | Desktop |
| **There is no room for a track's effects.** Sound is full, and its FX tab is the synth's | All |
| The header takes 200 of 780 px on Tracks and 152 on Sound, before the synth's own bars. On Tracks, the reference panel takes about 80 more | Phone |
| Toolbars run off the edge without a sign: automation, tempo and the way to the piano roll are out of sight | Phone |
| 128 drum steps are under 24 px wide, beside a track list that keeps its full width, over a half-empty screen | Tablet |
| Drum sounds have sliders and lists where the synth has knobs and buttons; most of that page is empty | Desktop |
| "Show keys" lies over the synth's panels | Desktop, phone |
| The reference's hint is cut off before "stays in this browser", and its button has no word | Phone |

Known from earlier, to be judged with these: a click outside the preset panel also draws a note; the wave drawing ignores the warp; the "Tap to start" cover blocks everything beneath it. Your own list goes in too.

### P1. Seams on the page
Move drums, reference, variations and automation into features. **Nothing looks or behaves differently**: screenshots before and after match at three sizes, all page tests pass unchanged, and saved settings carry over. One feature per commit, drums first, as it tests the most seams.
**Done when** Studio builds with each of the four left out.

**Status, 2026-12-30:** done. What differs from the plan above:

- **There is no `core/` folder.** All that is outside `features/` is core, which moves 30 files fewer. `check` enforces it either way.
- **The `changed` seam came with P2.** It says what the audio thread is told, which P2 gave named messages.
- **There is no `keys` seam,** as no feature has a shortcut that needs one.
- **What the song and the player know stays core:** variations of a sound (`variants.ts`), matching loudness (`matching.ts`) and what a lane means (`lanes.ts`). The features are how they are shown and used.
- **Two seams have one user:** the `layer` (automation) and the `rival` (reference). Without them the core would have to name those two. Effects may change their shape.
- **`tern.help()` lists the features' commands together at the end,** by feature. Nothing else in the guide changed.

### P2. Seams in the sound
The general pair in `Source`, named messages, and `Track::render` in two halves.
**Done when** the demo's checksums are the same natively and on the web, and the 16-track load has not risen measurably.

**Status, 2026-12-31:** done. The sound is the same bit for bit: the demo and the three drum songs natively at 44.1, 48 and 96 kHz, and on the web a song of 16 tracks through 34 steps at each rate (muting, solo, lanes, pads, freezing, turning to another sound, tempo, loop, count-in). 16 tracks take 19.3% of real time before and after, in Node on this PC. The second pass over the tracks costs about 0.03 points of that.

- **`Source::change(file, instrument)`** takes the place of `set_pads`, and `build_next` makes what is outstanding. Only `drums/` and the place that makes instruments (`load.rs`) name drums now.
- **`Track::render` stops before the volume, and `Track::finish` applies it,** from a gain kept for each sample. The player runs the first for every track, then the second. Effects go between the two.
- **Messages name what they change, not their feature:** `{ to: "change", what, track, bytes }` calls `studio_<what>`. Notes, lanes, tempo and an instrument's settings go this way, so four branches of the worklet became one, and effects need none.
- **`changed(now, was)` on a feature** says what the sound has to hear. Only drums have one. Lanes stay with the player, as a song with automation plays it whether or not the page can show it.
- **For F1:** matching turns a sound down (`trim`) before the effects would hear it, which would change what a compressor does. It has to move after them.

### U2. The new layout
What you chose in U1, now a matter of moving places around. Includes the empty place for effects.
**Done when** the five tasks from U1 go better than before, step by step.

**Status, 2026-12-31:** built. The five tasks at the same three sizes, old and new pages side by side:

| | Before | After |
|---|---|---|
| Things to press that were off screen | Automation, on tablet and phone | None |
| Drum step on an upright tablet | 15 px wide | 29 px |
| Piano roll on an upright tablet | 470 px wide | 656 px |
| Piano roll on a phone on its side | 66 px high | 266 px |
| Duplicated clips are heard | No, the loop stayed on 4 bars | Yes, the loop follows |
| Presses, desktop (beat, bass, arrange, mix, sound) | 14, 9, 6, 7, 6 | 14, 9, 6, 7, 7 |
| Presses, tablet | 14, 9, 7, 7, 6 | 15, 10, 7, 7, 7 |
| Presses, phone | 16, 10, 7, 8, 6 | 16, 10, 7, 8, 7 |

So the gain is in what can be seen and hit, not in fewer presses. The one more in Sound opens the reference, now under
the three dots. On a tablet, adding a track beside Notes or Sound takes one more, as only the names are there. The
roll on an upright phone is 352 px high, 32 less than before, since the preset now has a row there.

- **The empty place is `chain`,** between a track's instrument and its volume, on Sound. Output has its row in the track list but nothing to open yet: that comes with its effects in F3.
- **One Undo** orders the steps of the song and of each synth by when they were made. A synth's history now says the number of its next step in place of yes or no; the synth's own page shows the same as before.
- **Left for later:** knobs for drums (finding 14, with F1), a new song's silent synth track, and the two drawings from the agents' trial.

### F1. Effects on a track
Song format 4, the chain, the panel, automation of effects, commands. Tests first for: nothing changes without effects, no allocation, no clicks when adding, removing and reordering, tails in bounced files, undo.
**Done when** each of the eleven works on a synth track and a drum track, and a chain survives saving, exporting and a link.

**Status, 2027-01-01:** built. All of that is tested: in `crates/studio/tests/effects.rs` by what comes out, and in a
browser at four sizes of screen.

- **The sound of everything else is the same to the last bit:** all 33 presets and the 4 songs at 44.1, 48 and 96 kHz.
- **On the page** the chain is what is open in Sound: a link opens its effect in place of the synth, and not below it, as
  neither had room on a phone. Dragging a link, or two buttons, moves it. The place for that is called `link`.
- **Automation** names an effect's knob as `12/threshold` inside the page, and as `compressor.threshold` in commands.
- **What it costs,** for 8 tracks of chords in WebAssembly on the desktop: 16.8% of real time without effects, and
  20.6 to 21.9% with two each. One alone adds 0.1 to 0.7% per track; distortion and the phaser are the dearest. Not
  measured on a phone.
- **Making one while it plays** took under 0.2 ms of the 2.7 ms a block has, reverb and delay included.
- **The page knows the effects without a synth,** from `generated/effects.ts`, as a drum track has none to ask.
- **Knobs take whom they talk to from a context** (`ui/src/hands.ts`). The drum sound page still has its sliders.

### F2. Sidechain
The key, muted tracks that still drive it, Duck from…, and the drawing of gain reduction.
**Done when** a kick, as a track and as one pad beside hats, turns a held bass down by the amount set, measured, at 44.1, 48 and 96 kHz; also with the kick muted, frozen, and below or above the bass in the list.

### F3. Effects on the output
The same chain on the mix, and a limiter, which would be a new effect. In the studio only, so the plugin gains no parameters. Without look-ahead at first, so it adds no delay.

### F4. Kept chains
Save a chain under a name and put it on another track. A few ready-made ones.

### F5. Later, each with its own decision
Sends and returns, a filter on the key, a drawn volume shaper, separate effects for one drum pad, own samples on pads, the Ableton set importer. The importer gains from waiting: today it would have nowhere to put effects and sends.

## Risks

| Risk | What we do |
|---|---|
| The seams become a framework that is worse than the clutter | Only seams with two users, plain functions and types, no new dependency. If P1 makes `Studio.tsx` harder to follow, we stop after drums and say so |
| Refactoring collides with other sessions, which also push to `main` | P1 and P2 move many files. Best done while nothing else is open in `ui/src/studio`, one short branch each |
| Effects overload a phone | Two on each of 8 tracks add a third to the load, measured on a desktop. Silent chains sleep |
| The shared change to the rack alters the synth | Bit-for-bit comparison over all built-in presets before it lands |
| Ducking sounds wrong though it measures right | I cannot hear. You listen at the end of F2 |
