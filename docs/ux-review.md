# Tern Studio: UX review (U1)

2026-12-30, on `5f72eaf`. No code was changed. Layout C was chosen the same day, from those in
[studio-layout.html](prototypes/studio-layout.html).

**How:** five tasks (a first beat, a bass line, arranging, mixing, changing a sound) in Chromium at 1440 × 900
with a mouse, and at 820 × 1180 and 390 × 780 with emulated touch. Sideways tablet and phone were measured
but the tasks were not repeated there. By keyboard: the start, the tab order, and adding and editing a note.
**Not covered:** a real phone or tablet, Safari, a screen reader, and people. I am one reviewer who
also wrote much of this, so watching one person make a first beat would be worth more than another pass by me.

**In short:** all five tasks can be finished at every size, with no errors. What gets in the way is mostly
one thing: Studio wraps the synth's page in a second header, so controls are repeated, move between
views, and use up small screens. Effects would add a third layer to that.

## Must fix

| # | What happens | Where | Fix |
|---|---|---|---|
| 1 | **Undo ignores the tracks while Sound is open.** Drag a volume slider there, press Ctrl Z, and it stays; the only Undo on show is the synth's, and it is greyed out | Desktop, tablet | One Undo in the header. See "Undo" below |
| 2 | **Closing the preset panel by clicking outside it writes a note** into the piano roll beneath | Desktop; not tried by touch | The click only closes the panel |
| 3 | **The preset's name on Sound is 8 px wide**, so it cannot be read, and its arrows overlap the MIDI button | Tablet upright, phone sideways | One preset picker, in Studio's own bar |
| 4 | **Phone sideways, 66 px of 390 are left for notes** once the keys are open, as they are at first | Phone sideways | Keys closed at first there, and a header of one row |
| 5 | **There is no place for a track's effects**, and "FX" already means the synth's | All | The choice of layout |

## Should fix

| # | What happens | Where | Fix |
|---|---|---|---|
| 6 | A first beat plays for one bar and is then silent for three. A new drum clip loops four bars, and the steps show one | All | A new drum clip repeats one bar |
| 7 | A duplicated clip is not heard. The song's loop stays on bars 1 to 4 | All | The loop follows the end of the song until someone sets it |
| 8 | Things move between views. Presets and Undo change place, and on desktop the view buttons shift 80 px. On a tablet they change rows | Desktop, tablet | A header that is the same in every view |
| 9 | Toolbars end off screen with no sign of it. On Song: Automation, Tempo, Paste and Loop. On Notes: Duplicate, Copy, Paste and Velocities | Phone, tablet upright | Keep what is used most, put the rest under Edit |
| 10 | With the keys open, one track is in sight on Tracks, and Sound has about 230 of 780 px for its controls | Phone | Keys closed except on Notes, fewer rows |
| 11 | Drum steps are 15 px wide | Tablet upright | Only the tracks' names beside Notes and Sound, which makes them 31 px |
| 12 | Pictures without words (freeze, reference, loop the clips, velocities) explain themselves only by hovering, which a finger cannot | Phone, tablet | Words in the Edit and More menus. The synth's own tips already work by touch |
| 13 | The start cover hides the page but not from the keyboard. The first Tab goes to the song menu behind it, and "Tap to start" is the 44th stop | Desktop | Focus starts on it, and nothing behind it takes focus |
| 14 | Drums use sliders and lists where the synth uses knobs and buttons | All | The same knobs. It needs the change that effects need anyway |

## Could fix

- **Words.** "Several", "Light", "Keep" and "Match" say little by themselves. "Song" is both a view and the
  menu's "Song 1". I suggest Select, Low CPU, Keep only this, Match loudness, and leaving "Song" for the view.
- **Lit buttons.** Play, loop, the view, the tool and "Hide keys" can all glow at once. "Hide keys" does not need to.
- **Said twice.** Move up and Move down buttons beside dragging; the name of a track beside its preset of the same name.
- "Show keys" floats over the synth's panels. The reference's hint is cut off on a phone.
- A new song starts with a synth track, which stays silent beside the drums of someone who came for a beat.
- From the agents' trial: the wave drawing ignores the warp, and the LFO's drawing starts mid-rise at phase 75.

## What works, and should stay

- Few presses: 14 for a beat and 9 to 10 for a bass line, view changes included.
- Dragging draws a note of any length, and the next one gets the same length.
- The whole roll can be used by keyboard, and says what is chosen in words.
- Presets, song menu and track list hold up with long names and twelve tracks.
- Buttons on a phone are large enough, but for the black keys.

## Undo

Studio decided in S5 that the synth's editor keeps its own undo, because one shared history would undo knobs
that are not on show. Finding 1 is the other side of that. My suggestion keeps both histories: the one button
undoes whichever was changed last, by time, and says what it did if that is not on show. The synth would
still know nothing of songs. This changes how Undo behaves, so it is yours to decide.

## Layouts

All three share the same repairs: one header, one bar for the track with its preset and variations, short
toolbars with an Edit menu, keys closed at first, only names beside the work on a tablet, and Output as the
last row of the track list. They differ in where effects go.

| | C. Chain in Sound | B. Effects tab | A. Dock |
|---|---|---|---|
| Idea | Synth › Compressor › EQ › volume, and the chosen link opens below | A fourth view beside Sound | Song on top, the track's page under it, as in Live |
| Two kinds of effect | Clear: the synth's are inside the synth's link | An FX tab next to an Effects tab | The same as B |
| Phone | 4 tabs | 5 tabs | Has to be B |
| Drums and Output | The same chain | The same page | The same page |
| Song in sight while editing | No | No | Yes, but not with the synth, which needs about 730 px |
| Work | Middle | Least | Most |

**I recommend C.** It answers "which effects are these?" by showing the order the sound goes through,
adds no tab, and is the same for a synth, drums and Output. What it costs is a row on Sound, which removing the
synth's own preset row pays for. A could be added over C later for wide screens.

## Found on the way: a sidechain needs one pad

The plan has a compressor listen to a track. In Studio the kick is one pad of a drum track, so ducking
from the track would also duck on every hat. The key has to be able to name a pad. PLAN-FEATURES.md now says so.
