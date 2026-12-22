# Milestone 0 findings

Status on 2026-12-22: all seven questions pass as far as they can be tested without Live.
**All seven questions pass in Ableton, so no decision gate failed. M0 is finished.**

Tested with `cargo xtask test` (a minimal VST3 host, `crates/test-host`), Rust 1.100.1, nice-plug
0.4.2, wry 0.58.2, WebView2 159.

| # | Question | In the test host | In Live 12 |
|---|---|---|---|
| 1 | VST3 loads, plays, saves and restores state | Pass. Sound starts on the exact sample of the note; reports 0 latency | Pass (user): loads, plays, gain survives save and reopen, so does the patch name, drawn automation moves the knob |
| 2 | Web view attaches, resizes, survives 20 open/close cycles | Pass, while automation and CLI edits were running | Pass (user): resize and repeated open/close |
| 3 | Typing in a text field, and Space for transport | Partly: Space goes to the host only when no text field has focus | Pass (user): typing and Space |
| 4 | Page reaches the instance's WebSocket | Pass | Pass (user): shows "Connected" |
| 5 | CLI change notifies the host with the window closed | Yes after the window has been opened once; no before that | Pass (user) |
| 6 | Vite HMR inside the plugin window | Pass (`--hmr`, see README) | Pass (user, 2026-12-22) |
| 7 | Runtime-built parameter list with hundreds of entries | Pass with 601 | Pass: loads with no delay (user), Live logs "parameter count is 601". Configure adds a test parameter as a slider (user) |

## Question 5: the limit

nice-plug hands out the object that talks to the host (`GuiContext`) only when the plugin window
opens. Tern keeps it after the window closes. Before the first opening there is nothing to call, so
the value changes in the plugin, but Live does not know: its own display, undo and automation
recording miss the change. The CLI prints a note saying so. Fixing it needs a small change to
nice-plug (a fork), which is not worth doing unless it bites.

Also normal for VST3: while audio runs, an edit takes effect when the host passes it back through
the audio callback.

## Other things learned

- WebView2 159 did not open its remote debugging port, even with the flag on the browser's command
  line. So the test host reads the page through a small hook that exists only in debug builds of the
  plugin (`WM_COPYDATA` in `crates/shell/src/editor.rs`). Release builds do not have it.
- The web view has to be created after the host's `attached` call returns; see the comment at the
  top of `editor.rs`.
- pluginval has not been run.

## Checklist for Live

Build and install both plugins, with Live closed (README, "Put it in Ableton"). Then:

1. **Load.** Drag Tern onto a MIDI track and play notes. Change the gain, save the set, reopen it:
   is the gain kept?
2. **Window.** Open and close it about 20 times. Drag it larger and smaller. Does anything crash,
   stay black or keep the old size?
3. **Keyboard.** Click the patch name and type. Then click the background and press Space: does
   Live start and stop?
4. **Connection.** Does the window say "Connected"?
5. **CLI.** With the window open, run `cargo run -q -- set master.gain=-12`. Does Live's own
   parameter view follow, and does Ctrl+Z undo it? Close the window and try another value.
6. **Hot reload.** Run `cargo xtask ui`, open Tern Dev, and change a colour in
   `ui/src/style.css`.
7. **Automation.** Draw automation for Master Gain and play: does the knob move?

If 1, 2 or 7 in the table above fails and cannot be fixed, stop: PLAN.md's fallback is a JUCE shell
around the same engine.
