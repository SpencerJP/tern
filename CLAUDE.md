# Instructions for working on Tern

Copied from PLAN.md Part D. PLAN.md Part B is the engineering spec and Part C the milestones;
README.md lists the commands.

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
1. Copy `modules/fx/compressor.rs` to `bitcrush.rs` and add its line in `modules/fx/mod.rs`
   (`cargo xtask new-module` does not exist yet).
2. Describe its parameters. Choose permanent IDs carefully.
3. Implement `prepare`, `reset` and `process`.
4. Add a test for what makes it distinctive. Shared tests run automatically.
5. `$env:TERN_RECORD_IDS=1; cargo test -p tern-engine` to write its ID list, then
   `cargo xtask test`, then try it: `tern render --patch tests/patches/saw.json --set fx.bitcrush.on=1 --notes "C3:0:1" -o out.wav`
6. Commit the new `param_ids/fx.bitcrush.txt`. Existing files must not change.

### Stop and ask the user when
- An M0 decision gate fails.
- A rule in this file seems to need breaking.
- A saved-file format or parameter ID must change incompatibly.
- The same problem has survived three different attempts. Report what you tried and measured.
