# Tern

A wavetable synth VST3 for Ableton Live: a Rust engine with a TypeScript UI. "Tern" is a codename.

**State: milestone 0.** It plays a polyphonic sine with one gain control. It exists to prove that
the plugin, its web UI and command-line control work before the synth is built. See
[PLAN.md](PLAN.md) for what comes next and [docs/m0-findings.md](docs/m0-findings.md) for what has
been tested.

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

## Work on the UI with hot reload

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

Developing without Ableton (`cargo xtask dev`: real audio, UI in a browser) is milestone 2.

## Control a running synth from the command line

With Tern loaded in Live:

```powershell
cargo run -q -- ls
```

```powershell
cargo run -q -- describe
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

Add `-i <instance>` when several are running, and `--json` to `ls` or `describe` for structured
output. Exit codes: 0 worked, 1 failed, 2 wrong usage. To have a `tern` command everywhere, run
`cargo install --path crates/cli`.

If Tern's window has not been opened since the set was loaded, a change is heard but Live is not
told about it, and the command says so.

## All commands

| Command | Does |
|---|---|
| `cargo xtask setup` | Checks prerequisites, installs UI packages, builds the UI |
| `cargo xtask ui` | Starts the UI dev server on this checkout's port |
| `cargo xtask check` | Formatting, clippy, TypeScript types, dependency rules |
| `cargo xtask test` | Unit tests, then the plugin in a test host (with 1 and with 601 parameters) |
| `cargo xtask bundle [--dev]` | Builds the plugin into `dist/vst3/` |
| `cargo xtask install [--dev]` | Bundles, then copies to the install folder |
| `cargo xtask vst3-dir [folder]` | Shows or sets the install folder |
| `cargo xtask validate` | Runs [pluginval](https://github.com/Tracktion/pluginval) (put `pluginval.exe` in `tools/`) |

The commands in PLAN.md that are not listed here (`dev`, `bench`, `wt`, `new-module`) arrive with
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

## Layout

```text
crates/dsp        DSP maths
crates/engine     voices and parameters; no I/O
crates/protocol   messages shared by the UI, CLI and plugin
crates/control    WebSocket server and client, instance discovery
crates/cli        the `tern` command
crates/shell      the VST3 plugin; the only crate using nice-plug or wry
crates/test-host  loads the plugin without a DAW
crates/host-dev   standalone audio (milestone 2)
xtask/            the commands above
ui/               React + Vite + TypeScript
```

## Where Tern puts files

All under `%USERPROFILE%\.tern`: `vst3` (installed plugins, unless you chose another folder),
`config.json` (your install folder), `instances` (one small file per running
synth, with the token needed to control it) and `webview2` (browser data for the plugin window).
