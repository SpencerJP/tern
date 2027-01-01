# Tern

A wavetable synth VST3 for Ableton Live: a Rust engine with a TypeScript UI. "Tern" is a codename.

**State: milestone 6.** Three wavetable oscillators, a sub oscillator, noise, two filters, four
envelopes, eight LFOs, four macros, a modulation matrix, ten effects and 32 voices, playable in Live, in a
browser without Live, and renderable from the command line. [PLAN.md](PLAN.md) has what comes
next.
[docs/m0-findings.md](docs/m0-findings.md) records what was tested in Live for milestone 0.

## Oscillators

Each of the three has a **Type**:

| Type | Plays |
|---|---|
| Basic (default) | Sine, saw, square or triangle, chosen by **Shape** |
| Wavetable | The factory table chosen by **Table**, at **Position** |
| Imported | Your own wavetable, at **Position** |

They all have up to 16-voice unison (detune, blend, stereo width) and one **Warp**: Sync, Bend +,
Bend -, PWM, Asym, Mirror, FM, AM or RM. FM, AM and RM are driven by the source picked under **From**: the
next oscillator (1 by 2, 2 by 3), the previous one (2 by 1), the noise or the sub. That source has
to be on, though its level may be zero. Where two oscillators drive each other, one of them hears
the other a moment late. Sync and FM can alias at high settings, because there is no oversampling
yet.

To import a `.wav` into a running synth:

```powershell
cargo run -q -- wavetable osc1 "C:\path\to\table.wav"
```

The file is cut into 2048-sample frames (at most 256), which suits wavetables made for Serum. A
shorter file is stretched to one cycle. The table is saved inside the Live set or patch, so the
`.wav` is not needed afterwards. `none` instead of a file removes it. There is no import button in
the window yet. Live does not mark the set as changed by an import alone, so save it yourself.

## Filters, modulation and voices

The window has six pages: **Osc**, **Filter**, **Env**, **LFO**, **Matrix** and **FX**.

**Filters.** Two, each off until you turn it on: low, band, high and notch (12 or 24 dB), ladder,
comb, formant and phaser. Each oscillator's **Route** sends it to filter 1, filter 2, both, or
past them. **Filter Routing** on the Osc page puts the filters side by side or in series.

**Envelopes.** Envelope 1 is the volume. Envelopes 2 to 4 do nothing until a route uses them.

**LFOs.** Eight, at a rate in Hz or synced to the tempo. **Mode** is Retrigger (restarts with each
note), Free or One Shot. Shapes are drawn on the LFO page, or set from the command
line.

**Matrix.** A route lets a source move a control: velocity, note, mod wheel, aftertouch, an
envelope, an LFO or a macro. The amount is a share of the knob's travel. **Both ways** swings
around the knob, and **via** scales the route by a second source. Switches and lists cannot be
modulated, nor can Phase and Random Phase, which only act when a note starts.

**Voice Mode** is Poly, Mono or Legato, and **Glide** slides between notes.

With a synth running:

```powershell
cargo run -q -- mod add env2 filter1.cutoff 40
```

```powershell
cargo run -q -- mod ls
```

```powershell
cargo run -q -- lfo lfo1 "0,0;0.5,1;1,0"
```

`mod add` takes `--bipolar` and `--via <source>`; `mod rm 1` or `mod rm all` removes. Each LFO
point is `x,y` from 0 to 1, with an optional curve from -1 to 1 towards the next point. Routes and
shapes are saved inside the Live set or patch, but Live does not mark the set as changed by them
alone, so save it yourself. There is no pitch bend yet.

## Using the window

- **Pages:** each has its own colour, which modulation from it wears everywhere. A module that is
  switched off turns grey, but can still be set up. Controls that would do nothing are hidden: an
  oscillator shows **Shape** for a basic wave and **Table** and **Position** for a wavetable, and
  **Sync** swaps a rate or time for note lengths.
- **Knobs:** drag up or down, or use the wheel. Shift is fine control, double-click resets, and
  double-clicking the number lets you type one.
- **Modulation:** drag a source (the coloured row at the top) onto a knob. The knob shows a ring
  and a small amount label: drag the label to change the amount, double-click it to remove the
  route. Clicking a source opens its page.
- **Wavetable:** each oscillator draws its table. Drag it up or down to change Position.
- **Effects:** drag a name up or down the list to reorder, or use the arrows beside the effect's
  title. The switch turns it on.
- **Filters:** each filter draws what it lets through, low notes on the left. It follows the knobs,
  not modulation.
- **Presets:** 32 come built in, with tags such as Bass or Pad. The browser can be searched
  and can show one tag, or your own, at a time. Yours are saved in `~/.tern/presets`.
- **Wavetables:** Edit, on the wave picture, draws one cycle at a time, sets its harmonics and
  morphs between frames. From the command line it is `tern wavetable osc1 ...`.
- **Matching a sound:** `tern compare mine.wav theirs.wav` scores two files out of 100 and says
  how the first differs.
- **Moving knobs:** while a note plays, a modulated knob follows the newest note. A mark shows
  where it is set.
- **Envelopes:** drag the large dots for times and sustain, the small ones to bend a stage.
- **LFOs:** drag points and curves. Double-click adds or removes a point. Drawing on a built-in
  shape makes your own copy and sets Shape to Custom.
- **Presets:** the arrows beside the patch name step through them, the name opens the browser and the
  disk button saves. `Init` resets everything. They are patch files in `%USERPROFILE%\.tern\presets`.
- **Undo** and **Redo** (the curved arrows) reverse edits made in the window or from the command
  line, not Live's automation. In a browser Ctrl+Z and Ctrl+Y work too; inside Live those keys stay
  Live's.
- **Small screens:** the page also fits a phone, with the pages along the bottom. By touch, turn a
  knob by its dial, tap a number to type one, swipe the source row sideways or drag a source down
  out of it, and reorder effects by the dots at the right. Only the layout is ready: the synth still
  accepts connections from this computer only.

```powershell
cargo run -q -- preset ls
```

`preset load <name>`, `preset save <name>`, `preset rm <name>`, `undo` and `redo` work the same way.

## Import Serum presets

`tern import` turns Serum 1 `.fxp` presets into Tern presets. It needs Serum installed, because it
loads each preset into Serum to read the knob positions. Serum 2 and `.SerumPreset` files are not
supported.

```powershell
cargo run -q --release -p tern-cli -- import "$HOME\Documents\Xfer\Serum Presets\Presets\Bass"
```

Give it files or folders. The presets go to `%USERPROFILE%\.tern\presets`, and an existing preset is
never overwritten. One file prints everything that was left out or approximated; a folder prints a
tally. Options: `-o` for another file or folder, `--serum` for Serum's DLL, `--tables` for its
wavetable folder.

Expect a starting point, not a copy. Tern has fewer modules than Serum,
and some filter slopes are swapped for the nearest one. A preset's noise sample is stored in the
patch and played by the noise source (**Type: Sample**). Noise that Serum sends straight out skips Tern's
effects too (**Route: No Effects**). Imported presets ignore how hard a note is played
unless the preset routes velocity, as in Serum (**Velocity** on the Master page). Imported presets embed their
wavetables and noise samples, which are Xfer's or the preset author's, so keep them to yourself.

## Effects

The **FX** page lists the effects in the order they run: hyper, distortion, flanger, phaser,
chorus, delay, compressor, reverb, EQ and filter. All are off in a new patch. The switch turns one
on, the arrows move it, and its name shows its controls. Each has **Mix**, and every control can
be automated and modulated; an envelope or velocity follows the newest note. The delay follows the
song's tempo when **Sync** is on. Distortion runs at 2x the sample rate by default, or 4x.

The compressor has a **Multiband** switch. It splits the sound at 90 Hz and 2.5 kHz and works on
each part by itself, turning quiet sounds up as well as loud ones down, with a level for each band.
The lower the threshold, the less it lifts and the more it cuts. In this mode the attack is fixed
and very fast, as in Serum, so the Attack knob is hidden.

Each LFO has a **Smooth** control, which rounds off its corners and fades it in on each new note.

The EQ's low and high bands are each a shelf or a peak. The low band can also be a high-pass, and
the high band a low-pass.

The delay has a **Split** switch, which gives the right side its own time or division.

The distortion has a filter of its own, placed before or after the shaping, that slides from
low-pass through band-pass to high-pass.

The pitch wheel bends notes by **Bend Up** and **Bend Down** in the master controls: two semitones
each way to start with, up to 48.

```powershell
cargo run -q -- set fx.reverb.on=1 fx.reverb.decay=4
```

```powershell
cargo run -q -- fx order reverb distortion
```

`cargo run -q -- fx` shows the order. `render` takes `--fx-order reverb,distortion`, and patches
keep it as `"fx_order"`. The order is saved inside the Live set, but as with routes, Live does not
mark the set as changed by it alone.

## First-time setup

You need Windows 11 with:

| Tool | Install |
|---|---|
| Rust | `winget install Rustlang.Rustup`, then open a new terminal |
| MSVC C++ build tools | Visual Studio 2022 with "Desktop development with C++" |
| Node and pnpm | https://nodejs.org, then `npm install -g pnpm` |
| git | `winget install Git.Git` |
| WebView2 runtime | Already part of Windows 11 |

Then, in this folder:

```powershell
cargo xtask setup
```

The Rust version is pinned in `rust-toolchain.toml`; rustup downloads it on first use.

## Put it in Ableton

`cargo xtask install` needs to copy into a folder Live scans for VST3 plugins.

**If you already use a VST3 custom folder** (Live: Settings, Plug-Ins), keep it, and give Tern its
own subfolder. If it is under Program Files, create the subfolder once, in PowerShell **run as
administrator**. This lets your account write to that one subfolder:

```powershell
New-Item -ItemType Directory -Force "C:\Program Files\VSTPlugIns\Tern"; icacls "C:\Program Files\VSTPlugIns\Tern" /grant "${env:USERNAME}:(OI)(CI)M"
```

Then, in a normal terminal, tell Tern to use it (remembered for every checkout):

```powershell
cargo xtask vst3-dir "C:\Program Files\VSTPlugIns\Tern"
```

**Otherwise**, turn on **Use VST3 Plug-In Custom Folder** in Live and choose
`%USERPROFILE%\.tern\vst3`, which is where `install` copies by default.

Either way, build and copy the plugin:

```powershell
cargo xtask install
```

3. In Live, rescan plug-ins and drag **Tern** onto a MIDI track.

If `install` says the file is in use, close Live and run it again.

## Develop without Ableton

```powershell
cargo xtask dev
```

This plays the synth through your default sound output and opens its UI in the browser. Play with
the computer keyboard (A to K, black keys on the row above, Z and X change octave) or any MIDI
keyboard that no other program is holding.

- Editing `ui/src` updates the page at once, without interrupting the sound.
- Editing Rust rebuilds and restarts the synth with the same settings. If the build fails, the old
  one keeps playing.
- `tern set` moves the knobs on screen.
- `--mute` runs silently, and `--no-open` only prints the address.
- Install UI packages with `cargo xtask setup`, not bare `pnpm install` (see `xtask/src/util.rs`).

**Speed in a browser:** `cargo xtask speed --lan` builds the engine as WebAssembly and prints a
QR code for a page that times it on a phone. It needs
`rustup target add wasm32-unknown-unknown` once. The page also plays live, but only over https or
on this computer.

**Wholly in a browser:** `cargo xtask web` builds the real UI with the synth inside the page and
serves it to this computer. `cargo xtask web --pack` only writes `target/web`, a folder for any https
host, which a phone needs. Saved presets and the current sound are kept in the browser's own
storage, so they stay on that device, and clearing the site's data removes them. Editing a wavetable with
many frames drops out, because the table is rebuilt on the audio thread.

To play it from a MIDI keyboard, press **MIDI** in the header and allow access. Keys, velocity, the
pitch and modulation wheels, aftertouch and the sustain pedal work, and a keyboard plugged in later is
picked up without reloading. It needs a browser with Web MIDI, which Safari lacks.

Pushing to `main` publishes it to GitHub Pages (`.github/workflows/pages.yml`):
<https://spencerjp.github.io/tern/>

**On a phone or tablet:** `cargo xtask dev --lan` also serves your local network and prints a QR code
to scan, with the link under it. The sound comes out of the computer; the phone has an on-screen keyboard and the
controls. It is off unless you pass `--lan`. Anyone on the network with the link can play and change
the synth, so use it only on a network you trust. If Windows asks about the firewall, allow private
networks only.

Each worktree gets its own ports, settings (`.tern-dev/`) and synth.

Ctrl+C stops it. `cargo run -q -- serve` runs just the synth and control server.

The first plain `git worktree add` build takes a few minutes, because each worktree has its own
`target` folder.

## Work on the plugin UI with hot reload

Once, install the development plugin. It is a separate plugin, **Tern Dev**, so it never breaks
saved sets that use Tern.

```powershell
cargo xtask install --dev
```

Then start the UI server and leave it running:

```powershell
cargo xtask ui
```

Open Tern Dev in Live. Edits to `ui/src` show up in its window at once. Changes to Rust code still
need `install --dev` with Live closed.

## Hear changes without Ableton

These need no running synth. `render` uses the same engine code as the plugin.

```powershell
cargo run -q --release -p tern-cli -- render --notes "C3:0:1,G3:0.5:1" -o out.wav
```

```powershell
cargo run -q --release -p tern-cli -- analyze out.wav
```

```powershell
cargo run -q -- describe osc1
```

`render` uses a patch's routes and shapes, and takes more with `--mod env2:filter1.cutoff:40` and
`--lfo lfo1=0,0;1,1` (quote the latter in PowerShell).

To render with an imported wavetable, add `--wavetable osc1=table.wav --set osc1.type=imported`.

`--notes` is `NOTE:START:LENGTH[:VELOCITY]`, comma-separated, in seconds. **C4 is middle C (MIDI
60); Ableton calls the same key C3.** `render` also takes `--patch file.json`, `--set id=value`
(repeatable, such as `--set osc1.basic.shape=square`), `--seed`, `--rate` and `--block`. See
`tests/patches/` for a patch file. `analyze` reads any WAV and reports pitch, loudness,
brightness, attack, length, stereo width, DC and clicks.

## Control a running synth from the command line

With `cargo xtask dev` running, or Tern loaded in Live:

```powershell
cargo run -q -- ls
```

```powershell
cargo run -q -- set master.gain=-12
```

```powershell
cargo run -q -- get master.gain
```

```powershell
cargo run -q -- name "Fat Bass"
```

Inside a checkout or worktree, commands go to the synth belonging to it. Add `-i <instance>` when
it has more than one (say Live and `dev` together), and `--json` to `ls`, `describe` or `analyze` for structured
output. Exit codes: 0 worked, 1 failed, 2 wrong usage. To have a `tern` command everywhere, run
`cargo install --path crates/cli`.

If Tern's window has not been opened since the set was loaded, a change is heard but Live is not
told about it, and the command says so.

## All commands

| Command | Does |
|---|---|
| `cargo xtask setup` | Checks prerequisites, installs UI packages, builds the UI |
| `cargo xtask dev [--mute] [--no-open]` | Synth and UI without Ableton, reloading as you edit |
| `cargo xtask ui` | Starts only the UI dev server, for Tern Dev |
| `cargo xtask gen` | Rewrites the UI's types from the Rust protocol |
| `cargo xtask check` | Formatting, clippy, TypeScript types, dependency rules |
| `cargo xtask test` | Unit tests, then the plugin in a test host (with 1 and with 601 parameters) |
| `cargo xtask studio` | The synth and the studio in a browser, served to this computer |
| `cargo xtask studio --test` | Builds that page, then runs the examples in its guide for scripts in headless Edge or Chrome |
| `cargo xtask studio --without <feature>` | Builds that page from a copy with one of `ui/src/studio/features` taken out, proving that nothing else needs it |
| `cargo xtask alone` | Builds and tests Tern from a copy without the studio's code, proving it does not need it. Slow |
| `cargo xtask bench` | CPU cost of the engine against the budgets in PLAN.md B11 |
| `cargo xtask soak [minutes]` | Random settings, notes and swaps at the engine, with allocation forbidden (default 10 minutes) |
| `cargo xtask bundle [--dev]` | Builds the plugin into `dist/vst3/` |
| `cargo xtask install [--dev]` | Bundles, then copies to the install folder |
| `cargo xtask vst3-dir [folder]` | Shows or sets the install folder |
| `cargo xtask validate` | Runs [pluginval](https://github.com/Tracktion/pluginval) (put `pluginval.exe` in `tools/`) |

The commands in PLAN.md that are not listed here (such as `new-module`) arrive with
later milestones.

### The test host

`cargo xtask test` loads the debug plugin into `crates/test-host`, a minimal VST3 host, with its
window kept off screen. To also check hot reload, start `cargo xtask ui` and then:

```powershell
cargo build -p tern-shell --features dev --target-dir target/devtest
```

```powershell
cargo run -q -p tern-test-host -- target/devtest/debug/tern.dll --hmr ui/src/style.css
```

It edits that CSS file for a moment and puts it back.

## Songs

The studio, a piano roll and arrangement view built on top of Tern, is being made in steps
([PLAN-STUDIO.md](PLAN-STUDIO.md)). `cargo xtask studio` builds a page with a
timeline of clips and a piano roll, which edits several tracks while they play, each with a synth
of its own, records what you play, and has automation and tempo changes. It serves that to this computer at
<http://127.0.0.1:5182/studio/>. It is also published, at
<https://spencerjp.github.io/tern/studio/>. The song's name in its header opens the list of songs,
and imports and exports them as files. Link there copies an address with the whole song in it, which opens a copy
of it on any device. On a slow device, freeze tracks or turn on Low CPU, under the three dots above the tracks and at the top right;
the percentage beside Output says how busy the sound is.

Undo takes back whatever was done last, in the song or in the sound of any track, and says what that was if it is out of
sight. Sound shows what a track goes through: its instrument, its effects, then its volume.

Effect, in that row, adds one of Tern's eleven effects to the track, be it a synth or drums. Click it to see its knobs,
drag it to move it. These belong to the song, while those under FX are the synth's own and part of its preset. Their
knobs can be automated like any other, and a frozen track still goes through them.

Reference, under the three dots at the top right, opens a panel that holds a track against a recording: drop a sound file on
it, mark the part with the sound by itself, and Compare gives a score out of 100 and says how the track differs.
Get closer tries other settings of the same sound for up to 20 seconds, and makes the nearest a variation.
The recording stays in the browser and is never part of a song or an export.

Variation, beside the preset's name, copies the track's sound so that you can change one and turn between up to eight
of them as the song plays. Match plays them, and the recording, equally loud. Keep drops all but the one in use, which
is also the only one in an exported song or a link.

Everything in the studio can also be done from the browser's console, or by a program that drives a browser:
type `tern.help()`. For example, with [playwright-cli](https://github.com/microsoft/playwright-cli):

```powershell
playwright-cli open https://spencerjp.github.io/tern/studio/
playwright-cli eval "() => tern.help()"
```

The same guide is at <https://spencerjp.github.io/tern/llms.txt>. `cargo xtask studio --test` runs its examples in
a headless browser.

The studio can also play a song file into a WAV:

```powershell
cargo run -q --release -p tern-studio -- render crates/studio/songs/demo.json -o demo.wav
```

## Layout

```text
crates/dsp        DSP maths
crates/measure    loudness, pitch, brightness and how alike two sounds are, for `tern` and the studio
crates/engine     voices, parameters and patches; no I/O. One file per module in src/modules
crates/protocol   messages shared by the UI, CLI and plugin
crates/control    WebSocket server and client, instance discovery
crates/cli        the `tern` command
crates/serum      reads Serum 1 presets for `tern import`
crates/song       a song as a document: tracks, clips and notes (PLAN-STUDIO.md)
crates/studio     plays songs, on top of Tern; nothing may depend on it
crates/shell      the VST3 plugin; the only crate using nice-plug or wry
crates/test-host  loads the plugin without a DAW
crates/host-dev   standalone audio and MIDI
xtask/            the commands above
ui/               React + Vite + TypeScript
```

## Add a parameter or module

A module is one file in `crates/engine/src/modules` plus one line in `registry.rs`. The CLI, the
plugin's parameters and the UI all follow from it. Parameter IDs are permanent: after adding one,
add the line the failing `param_ids` test prints to `tests/golden/param_ids/`. For a whole new
module, `$env:TERN_RECORD_IDS=1; cargo test -p tern-engine` writes its file.

An effect is a file in `crates/engine/src/modules/fx` plus its line in that folder's `mod.rs`.
Copy a small one such as `compressor.rs`. Put a test of what makes it distinctive in the same
file; the shared tests (stability, silence, reset) cover it without being edited. Shared DSP
parts such as delay lines live in `crates/dsp`.

## Add a feature to the studio

A feature of the studio's page is a folder in `ui/src/studio/features` plus its two lines in that folder's `index.ts`.
[`feature.ts`](ui/src/studio/feature.ts) says what one can add: buttons and panels in named places (`chain` is between a
track's instrument and its volume, and `link` what opens from there), an instrument,
commands on `tern` and their help. It may use the rest of the studio, which must not name it, and no other feature;
`cargo xtask check` refuses both, and `cargo xtask studio --without <feature>` proves it. The reasons are in
[PLAN-FEATURES.md](PLAN-FEATURES.md), part 2.

## Where Tern puts files

All under `%USERPROFILE%\.tern`: `presets` (your saved presets), `vst3` (installed plugins, unless you chose another folder),
`config.json` (your install folder), `instances` (one small file per running
synth, with the token needed to control it) and `webview2` (browser data for the plugin window).

## Licence

[MIT](LICENSE).
