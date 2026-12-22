# Tern: a wavetable synth for Ableton Live

Implementation plan, 2026-12-22. "Tern" is a codename; keep it in one constant (`PRODUCT` in `crates/shell/src/product.rs`) so it is easy to rename.

- **Part A** is for you: the decisions, the trade-offs and what the workflow looks like.
- **Part B** is the engineering spec.
- **Part C** is the milestone list, with acceptance checks.
- **Part D** is instructions for the implementing model. It should read D first.

---

# Part A: Decisions

## A1. Summary

| Question | Decision |
|---|---|
| Audio language | Rust |
| UI language | **TypeScript: yes, this is possible.** React + Vite in a WebView2 inside the plugin window |
| Plugin format | VST3. Live does not appear to support CLAP |
| Plugin framework | `nice-plug` 0.4.2, pinned, confined to one crate so it can be replaced |
| Dev without Ableton | `cargo xtask dev`: real engine, real audio, UI in a normal browser with HMR |
| Claude/scripting access | `tern` CLI: offline render, audio analysis, and control of live instances, including one inside Ableton |
| Extensibility | One registry of oscillators, warps, filters, modulators and effects. UI panels, CLI and automation come from it |
| Added latency | 0 samples, enforced by a test |
| Scope for v1 | Serum 1 feature set (the installed version here appears to be Serum 1), plus a second filter |

## A2. Why Rust, and the main risk

The alternative is C++ with JUCE. It is the more proven route and officially supports web UIs.

| | Rust + nice-plug | C++ + JUCE |
|---|---|---|
| CLI build | One tool, `cargo` | CMake + MSVC + JUCE |
| Safety with a weaker implementer | The compiler rejects most memory and threading bugs | Those bugs become crashes in Ableton |
| Plugin/host maturity | Smaller community | Industry standard |
| Web UI | We write a small adapter over `wry` | Built in |
| Licence | ISC, with MIT/Apache VST3 bindings | AGPLv3 or commercial |

Rust wins on requirements 1 and 2, and on having a less capable model write the code.

**The risk:** on 2026-12-18 nice-plug's README announced it is looking for a new maintainer, and that no issues or PRs will be handled until it has one. The original, NIH-plug, is in maintenance mode too. Mitigations:

1. Only `crates/shell` may depend on nice-plug. The engine, CLI, dev server and UI do not know it exists.
2. The version is pinned exactly. If we need a fix, we fork it.
3. Milestone 0 tests the risky parts in Ableton before anything else is built.
4. The fallback is a thin JUCE shell calling the same Rust engine through a C interface. We would lose the shell, not the synth.

## A3. What the workflow feels like

| You change | What happens | Ableton needed? |
|---|---|---|
| UI (`.tsx`, `.css`) | Vite HMR, instantly, sound keeps playing | No |
| DSP (`.rs`) | Auto rebuild, engine restarts with the same patch. Target: under 5 s | No |
| A patch | Applied live | No |
| UI, inside Ableton | A dev build of the plugin loads the Vite server, so HMR works there too | Yes |
| DSP, inside Ableton | Milestone 9 adds engine hot-swap. Before that, close Live, install, reopen | Yes |

Windows locks a loaded plugin file, which is why the last row needs special work.

**Parallel features:** each feature can have its own git worktree, with its own dev server and engine running at the same time (see B12). Ableton is the exception: it tests one worktree's dev plugin at a time.

## A4. Latency: what we control

"Latency" is four separate things:

1. **Plugin latency.** We control it: 0 samples. No look-ahead and no internal buffering.
2. **Audio buffer.** Set by Live and your audio driver, not the plugin.
3. **CPU overload.** Heavy plugins force bigger buffers. We set CPU budgets and measure them.
4. **UI to sound.** A knob move should be heard by the next audio block or two.

On your machine, I saw onboard audio and several virtual devices (including SteelSeries Sonar), but no dedicated audio interface. If playing feels laggy, check that route first: use an ASIO driver in Live and bypass Sonar.

## A5. How Claude uses it

Text only, no screenshots:

```text
$ tern render --patch bass.json --notes "C2:0:1" -o out.wav
ok out.wav 2.00s peak=-6.1dB rms=-14.8dB

$ tern analyze out.wav
f0=65.4Hz centroid=812Hz attack=4ms ...

$ tern compare out.wav reference.wav
score=0.81 brightness=-14% attack=+3ms ...

$ tern set filter1.cutoff=800Hz filter1.res=35%     # a live instance, even in Ableton
```

`compare` is also the route for cloning sounds: export a note from Serum, then let Claude adjust a patch until the score is good. That costs far fewer tokens than computer use.

## A6. Serum files

- **Wavetables (.wav):** practical. Included in v1.
- **Serum 2 presets (.SerumPreset):** the container is publicly documented by the community (a JSON header, then Zstandard-compressed CBOR). The meaning of the individual values is not, so mapping them is the real work.
- **Serum 1 presets (.fxp):** I found no public description of the contents. A likely shortcut is to load the preset *in Serum itself*, using a small offline VST3 host, and read the parameter values Serum exposes. This is untested and would miss things not exposed as parameters, such as custom LFO shapes.

Either way, imports would be approximate, since our filters and effects will not be identical. This is Milestone 10 and optional.

## A7. Boundaries

- Vital's source is GPL-3.0. Do not copy or port it unless you are happy for Tern to be GPL. Work from published DSP literature.
- Use our own name, visual design, wavetables and presets. Do not commit Xfer content to the repo.

## A8. Your machine today

| Tool | Status |
|---|---|
| Node 24, pnpm, git | Installed |
| MSVC C++ build tools (VS 2022) | Installed |
| WebView2 runtime | Installed |
| Ableton Live 11 and 12 Suite | Folders found |
| **Rust** | **Missing. The only required install** |

```powershell
winget install Rustlang.Rustup
```

---

# Part B: Engineering spec

## B1. Repository layout

```text
tern/
  PLAN.md  README.md  CLAUDE.md
  Cargo.toml                 workspace, exact version pins
  rust-toolchain.toml        pinned Rust version
  .cargo/config.toml         alias xtask; target-cpu=x86-64-v3
  crates/
    dsp/        pure DSP maths: FFT, filters, oversampling, smoothing
    engine/     voices, modulation, registry, modules, patch types
    protocol/   command/event types, exported to TypeScript
    control/    WebSocket server, instance discovery, undo, presets
    host-dev/   standalone audio + MIDI (cpal, midir)
    cli/        the `tern` binary
    shell/      the VST3 plugin. ONLY crate that may use nice-plug or wry
  xtask/        build, dev, test and install commands
  ui/           React + Vite + TypeScript
    src/generated/           from Rust; never edit by hand
    src/modules/             optional custom panels, by module id
  presets/  wavetables/  tests/golden/  tests/patches/
```

Dependencies point one way: `dsp <- engine <- control <- {cli, host-dev, shell}`. `protocol` holds plain data only and may be used by any crate above `dsp`. `cargo xtask check` fails if `engine` or `dsp` gains a dependency on audio I/O, networking, nice-plug or wry.

## B2. Commands

`cargo xtask` is an alias for a Rust program in the repo, so no other task runner is needed. The README documents every command.

| Command | Does |
|---|---|
| `cargo xtask setup` | Checks prerequisites, runs `pnpm install`, prints exact fixes for anything missing |
| `cargo xtask dev` | Engine + audio + UI with hot reload; opens the browser |
| `cargo xtask check` | Formatting, clippy, TypeScript types, dependency rules, generated files current |
| `cargo xtask test` | All automated tests |
| `cargo xtask bench` | CPU benchmarks against the budgets |
| `cargo xtask bundle [--dev]` | Builds the plugin into this checkout's `dist/vst3/` |
| `cargo xtask install [--dev]` | Bundles, then copies it to the folder Live scans |
| `cargo xtask wt new / ls / rm <name>` | Creates, lists or removes a feature worktree |
| `cargo xtask validate` | Runs a plugin validator (pluginval) on the bundle |
| `cargo xtask new-module <kind> <id>` | Scaffolds a module, its test and its registry line |

**Installing in Live:** in Live's plug-in settings, set the VST3 custom folder once to `%USERPROFILE%\.tern\vst3`. `cargo xtask install` copies builds there from any worktree, with no admin rights needed. If Live has the plugin loaded, `install` must say "Close Live, then run again" rather than show a raw file-lock error.

`Tern.vst3` and `Tern Dev.vst3` have different plugin IDs, so both can be installed without a dev build breaking saved Live sets.

## B3. Threads

| Thread | Does | Must never |
|---|---|---|
| Audio | `Engine::process` | Allocate, free, lock, do I/O, log or panic |
| Host main | Plugin window, host parameter notifications | Block |
| Control | WebSocket server, patch edits, file loading, building modules | Touch engine internals directly |

Communication:

- **Control to audio:** a lock-free single-producer ring (`rtrb`) of `EngineMsg`. Large objects (wavetables, new modules) are built on the control thread and sent as an owned `Box`.
- **Audio to control:** a "trash" ring that returns old boxes to be freed off the audio thread, plus a telemetry ring for meters, LFO positions and scope data. If telemetry is full, drop data.
- One producer per ring. The host's parameter changes arrive in the audio callback already, so they do not use the control ring.

## B4. Engine API

```rust
pub struct Engine { /* ... */ }

impl Engine {
    pub fn new(cfg: EngineConfig) -> (Engine, EngineHandle);
    /// Not real-time. Allocates everything.
    pub fn prepare(&mut self, sample_rate: f32, max_block: usize);
    /// Real-time. Any length up to max_block. Events sorted by sample offset.
    pub fn process(&mut self, out: [&mut [f32]; 2], events: &[TimedEvent], transport: &Transport);
}
```

The CLI, dev host and plugin all call this same function. That is why results from the CLI can be trusted in Ableton.

### Block splitting: where latency bugs come from

Modulation is computed in chunks of at most 32 samples. Take the host buffer and split it at every event offset and at every multiple of 32 on the absolute sample clock (not relative to the buffer start, or results would depend on buffer size). Process each chunk immediately, even if it is 1 sample long.

**Never** collect samples until 32 are available. That adds latency and is the most likely mistake here.

## B5. Registry

Every sound component is a module with a static description:

```rust
pub struct ModuleDesc {
    pub kind: ModuleKind,              // Osc, Warp, Filter, ModSource, Effect
    pub id: &'static str,              // "distortion": permanent
    pub name: &'static str,            // "Distortion": can change
    pub params: &'static [ParamDesc],
    pub factory: Factory,              // enum with one constructor type per kind
}

pub struct ParamDesc {
    pub id: &'static str,              // "drive": permanent
    pub name: &'static str,
    pub range: Range,                  // Linear, Log, Skewed, Choice(&[..]), Bool
    pub default: f32,                  // in real units
    pub unit: Unit,                    // Hz, Db, Percent, Seconds, Semitones, None
    pub smoothing_ms: f32,
    pub modulatable: bool,
}

pub trait Effect: Send {
    fn prepare(&mut self, sample_rate: f32, max_block: usize); // may allocate
    fn reset(&mut self);
    fn process(&mut self, audio: &mut StereoBlock, p: &ParamBlock, cx: &BlockCtx);
    fn tail_seconds(&self) -> f32 { 0.0 }
}
```

`Oscillator`, `Warp`, `Filter` and `ModSource` get equivalent traits. The first three have per-voice state. Virtual calls happen once per chunk per voice, never per sample.

Registration is one explicit line in `crates/engine/src/registry.rs`. Do not use link-time auto-registration: it fails silently and is hard to debug.

**Adding an effect means:** its own code file, the scaffolded test and ID list, and the registry line. In return it gets a UI panel, automation in Live, modulation, preset storage and CLI access. A custom React panel in `ui/src/modules/<id>.tsx` is optional.

### Parameters are a fixed list

Hosts expect a stable parameter list, so nothing is added at runtime:

- Slot counts are constants: 3 oscillators, 2 filters, 4 envelopes, 8 LFOs, 4 macros.
- Each registered effect exists exactly once in the FX rack. Users reorder and bypass it.
- Oscillator and filter slots have a `type` choice. All filter types share cutoff, resonance, drive, mix, pan and one "character" control. Oscillator-specific parameters are namespaced by type.
- Full IDs look like `osc1.wt.position`, `filter1.cutoff`, `fx.distortion.drive`. The host's numeric ID is derived from this string.

**IDs are permanent.** Changing one breaks saved Live sets. `tests/golden/param_ids/<module>.txt` lists every ID, one file per module; a test fails if one disappears or if two numeric IDs collide. Adding is fine. Choice options may only be appended.

## B6. Patch format

Readable JSON, one format for presets, Live sets and the CLI:

```json
{
  "format": 1,
  "name": "Init Bass",
  "params": { "osc1.wt.position": 0.25, "filter1.cutoff": 800.0 },
  "mod": [ { "src": "env2", "dst": "filter1.cutoff", "amount": 0.4, "bipolar": false, "via": null } ],
  "lfos": { "lfo1": { "points": [[0, 0, 0], [0.5, 1, 0], [1, 0, 0]] } },
  "wavetables": { "osc1": { "ref": "factory/basic-shapes" } },
  "fx_order": ["distortion", "chorus", "delay", "reverb"]
}
```

- `params` uses real units and omits defaults.
- Loading unknown params or modules warns and continues. Loading never panics.
- Each `format` increase needs a migration function and a test with an old file.
- User wavetables are embedded in Live sets (compressed), so a set never depends on an external file.

**Who owns what in the plugin:** automatable values live in the host parameters. Everything else (`mod`, `lfos`, `wavetables`, `fx_order`) lives in a persisted JSON field. Saving a preset combines them. Do not store a parameter value in both places.

## B7. DSP requirements

| Part | Requirement |
|---|---|
| Wavetable | 2048 samples per frame, up to 256 frames. Band-limited copies per octave, built by FFT off the audio thread. Interpolate between samples, frames and octave levels |
| Unison | Up to 16 per oscillator: detune, blend, stereo width, phase and random phase. Process 8 at a time with SIMD (`wide` crate) |
| Warps | Sync, bend +/-, PWM, asym, mirror, FM from another oscillator, AM, RM |
| Sub / noise | Sub: basic shapes, octave. Noise: sample player with pitch tracking and one-shot |
| Filters | State-variable (LP/BP/HP/notch, 12 and 24 dB), ladder, comb, formant, phaser-style. Must stay stable under fast cutoff modulation: use topology-preserving designs, not a biquad with swapped coefficients |
| Envelopes | Delay, attack, hold, decay, sustain, release, with curves. Retrigger from the current level so there is no click |
| LFOs | Drawable points with curves. Free, tempo-synced, one-shot and retrigger modes. Rate up to audio range is out of scope for v1 |
| Voices | Up to 32, stealing with a short fade, mono, legato, glide |
| Effects | Hyper/dimension, distortion, flanger, phaser, chorus, delay, compressor, reverb, EQ, filter |
| Oversampling | Off, 2x, 4x around oscillators, warps and distortion. Use minimum-phase IIR half-band filters; linear-phase filters add latency |

**Modulation maths**, in 0..1 normalised parameter space:

```text
value = clamp(base + sum(source * amount * via), 0, 1)
```

Then convert to real units, and interpolate linearly across the chunk. Per-voice sources (envelopes, velocity) aimed at a global target (effects) use the most recently played voice.

**Denormals:** enable flush-to-zero in `Engine::process`, and restore the previous CPU state on exit, because the thread belongs to the host.

## B8. Control protocol

One protocol serves the UI, CLI and plugin window: JSON messages over a WebSocket on `127.0.0.1`. The plugin window uses it too, so there is one code path to build and test. Audio never travels over it.

Commands: `describe`, `get`, `set`, `gesture.begin`, `gesture.end`, `mod.add`, `mod.remove`, `lfo.set`, `fx.order`, `wavetable.load`, `patch.get`, `patch.load`, `note.on`, `note.off`, `undo`, `redo`, `subscribe`.

- Types are Rust structs in `protocol`, exported to TypeScript with `ts-rs`. `cargo xtask check` fails if the generated files are stale.
- `describe` returns the whole registry. The UI builds itself from this.
- Edits broadcast to every client, so a CLI change moves the knob on screen.
- Telemetry is a separate opt-in subscription, capped at 60 per second.
- Use a small synchronous WebSocket crate (`tungstenite`) on a plain thread. No async runtime inside the plugin.

**Discovery:** each instance picks a free port and writes `%USERPROFILE%\.tern\instances\<id>.json` with its port, process ID, worktree path, branch and a random token. Remove it on exit; ignore files whose process is gone.

**Security:** any website can try to connect to localhost. Bind to `127.0.0.1` only, require the token, and reject unknown `Origin` headers. Paths are only accepted from authenticated clients.

**Host notification:** when the UI or CLI changes a parameter, Live must be told (begin, change, end) on the host's main thread, or automation recording and undo will not work. This is easy with the window open. With it closed, it is an open question, tested in M0.

## B9. UI

- React, Vite and strict TypeScript. State from the WebSocket goes in one small store; components subscribe to individual parameters.
- Meters, scopes, wavetable and LFO displays draw to `<canvas>` with `requestAnimationFrame`, outside React rendering.
- `ModulePanel` renders any `ModuleDesc` generically. Custom panels are found by file name with Vite's `import.meta.glob`, so there is no shared index file to edit.
- Knobs: drag, Shift for fine, double-click to reset, wheel, type a value. Modulation shows as a ring; drag a source onto a knob to connect it.
- Look: dark, flat, high contrast, one accent colour per source type. An original design, not a copy of Serum or Vital.

**In the plugin window (`wry` child window):**

- Production: UI files are embedded in the plugin binary. Dev build: loads the Vite port of the worktree it was built from (B12), with a readable error page if Vite is not running.
- Set WebView2's data folder explicitly to a user-writable location. The default is beside the host program, which fails under Program Files.
- Space must still start and stop Live unless a text field has focus.
- Closing the window destroys the web view. Sound and state must be unaffected.
- Test at 100%, 150% and 200% display scaling.

## B10. CLI

| Command | Purpose |
|---|---|
| `tern describe [id]` | List modules and parameters, with ranges |
| `tern render --patch P --notes N -o F` | Offline render. `--set id=value` overrides parameters; `--seed`, `--rate` and `--block` are optional |
| `tern analyze F` | Pitch, loudness, brightness, envelope, stereo width, DC, clicks |
| `tern compare A B` | Similarity score and the main differences |
| `tern plot F --spectrogram -o x.png` | Image, when numbers are not enough |
| `tern serve` | Standalone engine and control server |
| `tern ls` | Running instances, with their branch |
| `tern get / set / mod / patch / play` | Control an instance. Defaults to the one from the current worktree; if that is ambiguous, fail and list the choices for `-i <id>` |
| `tern preset validate F` | Check a patch file |

Output contract:

- Default output is short, plain text. `--json` gives structured output. `describe` with no argument prints an index, not everything.
- Exit codes: 0 success, 1 failed, 2 bad usage.
- Errors say how to fix them: `unknown param "filter1.cutof"; did you mean "filter1.cutoff"?`
- Renders are deterministic: random phase comes from a `--seed`, default 0.
- Notes syntax: `NOTE:START:LENGTH[:VELOCITY]` in seconds, comma-separated.

## B11. Tests

| Test | Checks |
|---|---|
| **Zero latency** | Note at sample N, attack 0, fixed phase starting at a non-zero sample: output is non-zero at N. Repeat for N = 0, 1, 31, 32, 33, 500 |
| **Block-size independence** | The same notes rendered with buffers of 1, 17, 64, 512 and 2048 match within a small tolerance. Use fixed parameters; keep the LFO/chunk timing tied to absolute sample position |
| **No allocation** | Audio thread aborts the test on any allocation or free, including during patch changes and module swaps |
| **Aliasing** | High notes: non-harmonic energy below a set limit, e.g. -80 dB for an unwarped saw |
| **Stability** | Every module with random parameters and fast modulation: no NaN, no infinity, bounded output |
| **Clicks** | Voice stealing, retriggers and bypass toggles cause no large jumps |
| **Golden audio** | About 20 patches compared by spectral features, not exact bytes |
| **Parameter IDs** | None removed, no collisions |
| **Patches** | Save/load round trip, old formats, malformed files |
| **Registry** | Every module: valid defaults, processes silence, UI panel renders |
| **UI** | Playwright against `tern serve` |

Registry-wide tests loop over all modules, so new ones are covered automatically.

**CPU budgets**, release build at 48 kHz on this PC (i7-12700KF), as a share of real time on one core:

| Scenario | Target |
|---|---|
| Idle, no notes | < 0.5% |
| 8 voices, 1 oscillator, filter, no FX | < 3% |
| 8 voices, 2 oscillators x 7 unison, filter, all FX | < 15% |
| Any 64-sample block, worst case | < 50% of the block's duration |

These are starting targets, not measurements. Adjust them with evidence once M4 works.

## B12. Worktrees and parallel features

`cargo xtask wt new bitcrush` creates branch `feat/bitcrush` in `../tern-worktrees/bitcrush` and runs `setup` there. Plain `git worktree add` and worktrees made by Claude Code must also work: nothing may depend on the folder's location. Ignore `.claude/worktrees/` in git and in file watchers.

### Keeping worktrees apart

| Shared thing | Rule |
|---|---|
| Vite and engine ports | Never hard-coded. `dev` picks free ports on first run and saves them in the gitignored `.tern-dev.json`, so they stay stable per worktree. If a saved port is taken, pick and save another |
| Build output | Each worktree keeps its own `target/`. Do not share `CARGO_TARGET_DIR`: builds would block each other and overwrite binaries. The cost is disk space and one slow first build |
| UI packages | pnpm's shared store makes extra installs cheap |
| CLI target | Defaults to the current worktree's instance, so agents do not change each other's sound |
| Audio output | All dev engines can play at once in WASAPI shared mode. `dev --mute` runs one silently; use it for agents |
| Live | One `Tern Dev` slot, last `install` wins. The window shows branch and commit. Do not create a plugin ID per worktree: it would clutter Live and break sets |
| Benchmarks | Run one at a time, with other builds idle, or the numbers mean nothing. `bench` takes a machine-wide lock |

`wt rm` stops only that worktree's own dev processes, and refuses if there are uncommitted or unmerged changes.

### Keeping merges easy

A new module should add files, not edit shared ones:

- Module, its test, its ID list and its UI panel are each separate files.
- `registry.rs` is the one shared edit. It contains only the list, one module per line, alphabetical. Git may still report a small conflict there; keep both lines.
- Nothing may depend on registry order. Effects missing from a patch's `fx_order` go at the end, bypassed.
- Generated TypeScript describes the protocol, not individual modules, so new modules do not change it. If it conflicts, regenerate it; never merge by hand.

### What can run in parallel

| Work | Parallel? |
|---|---|
| M0 to M2 | No. They define the interfaces everything else uses |
| M3 warps, M4 filter types, M5 effects | Yes, one per worktree, once the first of its kind is merged |
| M6 UI panels | Yes, after the layout and shared controls are merged |
| Changes to the engine core, traits, protocol or patch format | No. Do these alone on `main`, then update the other branches |

Start with two or three worktrees. Rust builds use every core, so more may slow each other down.

**Merging:** one branch at a time. Update it from `main`, run `check` and `test`, merge, then move to the next. Two branches that pass alone can still fail together.

---

# Part C: Milestones

Each one ends in something you can run. Do them in order. "Done" means every check passes and the README is current.

### M0. Skeleton and risk tests
Create the git repository (`main` branch, `.gitignore`, `.gitattributes`), the workspace, `xtask`, and a plugin that plays a sine with one gain parameter.

Answer these in `docs/m0-findings.md`, tested in the real Live 12:
1. Does the VST3 load, play and save/restore its state?
2. Does a `wry` web view attach to the plugin window, resize, and survive 20 open/close cycles?
3. Do typing in a text field and Space for transport both work?
4. Can the web page reach the instance's WebSocket?
5. Can a CLI parameter change notify Live with the window **closed**? If not, document the limit: the sound still changes, but Live may not record it.
6. Does Vite HMR work inside Live?
7. Can nice-plug take a runtime-built parameter list (a manual `Params` implementation) with a few hundred entries?

**Decision gate, needs the user:** if 1, 2 or 7 fails after a focused attempt, stop and present the JUCE-shell fallback.

### M1. Engine core and offline render
Registry, parameters, patch format, voices, block splitting, a basic oscillator, one envelope, and `tern render`, `analyze`, `describe`.
**Done when:** the latency, block-size, no-allocation and parameter-ID tests pass.

### M2. Dev loop
`tern serve`, the control protocol, generated types, `cargo xtask dev`, generic UI panels, computer-keyboard and MIDI input.
**Done when:** editing a `.tsx` file updates without stopping the sound; editing a `.rs` file restarts with the same patch; `tern set` moves the on-screen knob; and two worktrees run `cargo xtask dev` at once, where `tern set` in one does not affect the other.

*From here on, sound design work does not need Ableton. Check in Live at the end of each milestone.*

### M3. Wavetable oscillators
Band-limited tables, position, unison, warps, sub, noise, wavetable import from `.wav`, factory tables generated by script.
**Done when:** aliasing and CPU checks pass.

### M4. Filters and modulation
All filters, envelopes, LFOs, macros, velocity, note, mod wheel, aftertouch and the mod matrix. Glide, mono, legato.
**Done when:** any source can modulate any modulatable parameter, and stability and click tests pass.

### M5. Effects
Build the FX rack (reordering, bypass) and one effect on `main` first. The other nine can then be built in parallel worktrees, one effect per branch.
**Done when:** no effect required a change outside its own files (code, test, ID list, optional panel) and the registry line. If one did, fix the architecture first.

### M6. Real UI
Layout, 3D-style wavetable view, LFO editor, envelope editor, drag-to-modulate, FX rack, preset browser, undo.
**Done when:** a patch can be built from scratch in Live with the mouse only.

### M7. Presets and wavetable editing
Preset library with tags, 30+ original presets, wavetable frame editor (draw, harmonics, morph), `tern compare`.
**Done when:** Claude can match a supplied WAV using only the CLI, improving the score over several rounds.

### M8. Performance and hardening
Profile, meet the CPU budgets, plugin validator at a strict level, long random-input runs.
**Done when:** budgets are met and 10 instances run cleanly in one Live set at a 128-sample buffer.

### M9. Engine hot-swap in Ableton (optional)
The dev plugin loads the engine from a separately copied DLL. On rebuild it loads the new copy, transfers the patch and swaps between blocks with a short fade. Dev builds only. Adding or removing parameters still needs a Live restart.

### M10. Serum import (optional)
Start with `.SerumPreset` to JSON, map the obvious parameters, and report everything not mapped. Then test the "read values from Serum itself" idea for `.fxp`.

---

# Part D: Instructions for the implementing model

In M0, copy this section into `CLAUDE.md`.

### How to work
1. Do one milestone at a time, in small commits. Do not start the next until the current checks pass.
2. Write the test first for anything in B11.
3. After every change run `cargo xtask check` and `cargo xtask test`. Never weaken, skip or delete a failing test to make it pass.
4. Check library APIs in the docs or source for the **pinned version**. nice-plug, wry and WebView2 change often, and your memory is probably of NIH-plug or an older wry. If you cannot find a function, it does not exist; do not invent it.
5. The code blocks in this plan show intent. You may adjust signatures, but not the rules around them.
6. You cannot hear. Judge sound with `tern render` and `tern analyze`, and say what you measured. Ask the user to listen at the end of M3, M4 and M5.
7. In a feature worktree, stay inside your module's files plus its registry line. If you need a change to shared code, stop and report it, so it can land on `main` first. Never touch another worktree.
8. Report honestly. "Compiles" is not "works", and "works in the dev server" is not "works in Live".

### Never do this
| Rule | Why |
|---|---|
| No `Vec::push`, `Box::new`, `format!`, `clone` of heap data, `Mutex`, file access or logging in audio code | Causes dropouts. Dropping a `Box` or `Arc` counts too: send it to the trash ring |
| No `unwrap`, `expect` or unchecked indexing from outside input in audio code | A panic can crash Live and lose the user's work |
| Never buffer input to reach a fixed block size | Adds latency |
| Never rename or remove a parameter ID, or reorder choices | Breaks saved Live sets |
| No nice-plug or wry outside `crates/shell` | Keeps the fallback possible |
| No special case for one module in the engine, protocol or CLI | Put it in the module or extend the trait |
| No editing `ui/src/generated` | It is overwritten |
| No code from Vital, or any GPL source | Licence |
| No new dependency without a one-line reason in the commit | Keeps builds simple |

### Common mistakes
- **Zipper noise:** a parameter applied once per block. Smooth or interpolate it.
- **Filter blow-ups:** cutoff above about 0.45 x sample rate, or NaN stuck in state. Clamp, and reset on non-finite state.
- **Wrong pitch at 44.1 kHz:** a hard-coded 48000. Tests run at 44.1, 48 and 96 kHz.
- **Clicks:** changing phase, voice or effect order abruptly. Fade over a few milliseconds.
- **Judging speed in debug builds:** Rust debug audio code can be many times slower. `dev` must use an optimised profile (`opt-level = 3` for `dsp` and `engine`).
- **Feedback loops in the UI:** a knob sends `set`, gets the broadcast and sends again. Tag edits with a client ID and ignore your own echo during a drag.
- **Several instances:** no global mutable state. Live loads many copies in one process.

### Recipe: add an effect
1. `cargo xtask new-module effect bitcrush`
2. Describe its parameters. Choose permanent IDs carefully.
3. Implement `prepare`, `reset` and `process`.
4. Add a test for what makes it distinctive. Shared tests run automatically.
5. `cargo xtask test`, then try it: `tern render --patch tests/patches/saw.json --set fx.bitcrush.on=1 --notes "C3:0:1" -o out.wav`
6. Commit the new `param_ids/bitcrush.txt`. Existing files must not change.

### Stop and ask the user when
- An M0 decision gate fails.
- A rule in this file seems to need breaking.
- A saved-file format or parameter ID must change incompatibly.
- The same problem has survived three different attempts. Report what you tried and measured.

---

# Sources

- [nice-plug](https://codeberg.org/RustAudio/nice-plug): features, licence, maintainer notice
- [NIH-plug](https://github.com/robbert-vdh/nih-plug): maintenance status
- [vst3-rs](https://github.com/coupler-rs/vst3-rs): VST3 bindings, MIT or Apache-2.0
- [VST 3 licence](https://steinbergmedia.github.io/vst3_dev_portal/pages/VST+3+Licensing/VST3+License): MIT since 3.8
- [JUCE licence](https://github.com/juce-framework/JUCE/blob/master/LICENSE.md)
- [nih-plug-webview](https://github.com/maxjvh/nih-plug-webview): earlier wry-based editor; useful reference, described as not production-ready
- [wry](https://github.com/tauri-apps/wry)
- [serum-preset-packager](https://github.com/KennethWussmann/serum-preset-packager): Serum 2 container format
- [Vital source](https://github.com/mtytel/vital): GPL-3.0
- [Live 12 release notes](https://www.ableton.com/en/release-notes/live-12/): no mention of CLAP in the parts checked
