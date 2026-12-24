//! The whole synth for the web page's audio thread: the same session the PC serves, with one
//! client. JavaScript writes a message into `app_input` and calls `app_receive`, calls
//! `app_changes` now and then, and reads what either has to say from `app_output`, one message to
//! a line. `app_render` makes the next block of sound.
//!
//! What the page keeps between visits comes in through `app_restore` and `app_keep`, and goes out
//! through `app_saves` (presets saved or deleted) and `app_autosave` (the sound as it is now).
//!
//! Messages are handled between blocks on the audio thread, so a slow one, such as loading a
//! preset with new wavetables, can click.

use std::{cell::RefCell, sync::Arc, time::Duration};

use tern_protocol::{Command, InstanceInfo, Request, ServerMessage};
use tern_session::{
    Connection, Session,
    synth::{self, Audio, Synth},
};

use crate::{BLOCK, kept::Kept};

/// How long after the last edit the sound is saved: writing it out costs time on the audio
/// thread, so not in the middle of a drag.
const QUIET: Duration = Duration::from_secs(1);
/// Longest message: a patch with large wavetables runs to megabytes.
const LONGEST: usize = 1 << 24;

struct App {
    synth: Arc<Synth>,
    kept: Kept,
    /// When the sound was last edited, if it has not been saved since.
    edited: Option<Duration>,
    session: Session,
    client: Connection,
    audio: Audio,
    input: Vec<u8>,
    output: Vec<u8>,
    frames: [f32; BLOCK * 2],
    left: [f32; BLOCK],
    right: [f32; BLOCK],
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn new(sample_rate: f32) -> App {
    let (synth, mut audio) = synth::new();
    audio.prepare(sample_rate);
    let info = InstanceInfo {
        id: "web".into(),
        product: "Tern".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        branch: String::new(),
        commit: String::new(),
        worktree: String::new(),
    };
    let kept = Kept::default();
    let presets = Box::new(kept.clone());
    let session = Session::new(info, Arc::clone(&synth) as _, Some(presets));
    let client = session.connect();
    App {
        synth,
        kept,
        edited: None,
        session,
        client,
        audio,
        input: Vec::new(),
        output: Vec::new(),
        frames: [0.0; BLOCK * 2],
        left: [0.0; BLOCK],
        right: [0.0; BLOCK],
    }
}

/// `None` before `app_start`.
fn with<T>(act: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with_borrow_mut(|app| app.as_mut().map(act))
}

/// Whether a command can leave the sound different.
fn edits(command: &Command) -> bool {
    use Command::*;
    !matches!(
        command,
        Describe
            | Get { .. }
            | GestureBegin { .. }
            | GestureEnd { .. }
            | NoteOn { .. }
            | NoteOff { .. }
            | Bend { .. }
            | Wheel { .. }
            | Pressure { .. }
            | ListPresets
            | DeletePreset { .. }
            | ViewFrame { .. }
            | ViewTable { .. }
            | ViewFilter { .. }
    )
}

impl App {
    fn hand_over(&mut self, text: &str) -> usize {
        self.output.clear();
        self.output.extend_from_slice(text.as_bytes());
        self.output.len()
    }

    /// The sound to keep, if it has been edited.
    fn save_sound(&mut self) -> usize {
        if self.edited.take().is_none() {
            return 0;
        }
        let text = self.synth.patch_json();
        self.hand_over(&text)
    }

    fn say(&mut self, messages: &[ServerMessage]) -> usize {
        self.output.clear();
        for message in messages {
            // Compact JSON has no line breaks of its own.
            if serde_json::to_writer(&mut self.output, message).is_ok() {
                self.output.push(b'\n');
            }
        }
        self.output.len()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn app_start(sample_rate: f32) {
    APP.set(Some(new(sample_rate)));
}

/// Makes room for a message of `len` bytes and says where to write it.
#[unsafe(no_mangle)]
pub extern "C" fn app_input(len: usize) -> *mut u8 {
    with(|app| {
        app.input.clear();
        app.input.resize(len.min(LONGEST), 0);
        app.input.as_mut_ptr()
    })
    .unwrap_or(std::ptr::null_mut())
}

/// Does what the message in `app_input` asks. Returns the length of the reply.
#[unsafe(no_mangle)]
pub extern "C" fn app_receive(now_ms: f64) -> usize {
    with(|app| {
        let text = String::from_utf8_lossy(&app.input);
        let now = Duration::from_millis(now_ms.max(0.0) as u64);
        let reply = app.session.receive(&mut app.client, &text, now);
        let edit = serde_json::from_str::<Request>(&text).is_ok_and(|r| edits(&r.command));
        if edit && !matches!(reply, ServerMessage::Error { .. }) {
            app.edited = Some(now);
        }
        app.say(&[reply])
    })
    .unwrap_or(0)
}

/// Returns the length of what there is to tell, often nothing.
#[unsafe(no_mangle)]
pub extern "C" fn app_changes() -> usize {
    with(|app| {
        let news = app.session.changes(&mut app.client);
        app.say(&news)
    })
    .unwrap_or(0)
}

/// Puts back the sound saved last time, from the patch in `app_input`. Call before any message.
#[unsafe(no_mangle)]
pub extern "C" fn app_restore() {
    with(|app| {
        // A patch that cannot be read leaves the synth as it starts.
        let _ = app.synth.load(&String::from_utf8_lossy(&app.input));
        app.client = app.session.connect();
    });
}

/// Takes a preset saved on an earlier visit: `app_input` holds its name, `name` bytes of it, and
/// then its patch.
#[unsafe(no_mangle)]
pub extern "C" fn app_keep(name: usize) {
    with(|app| {
        if let Some((name, text)) = app.input.split_at_checked(name) {
            let name = String::from_utf8_lossy(name);
            app.kept.seed(&name, &String::from_utf8_lossy(text));
        }
    });
}

/// Returns the length of the presets to save or delete, often nothing: `[[name, patch or null]]`.
#[unsafe(no_mangle)]
pub extern "C" fn app_saves() -> usize {
    with(|app| {
        let changes = app.kept.changes();
        if changes.is_empty() {
            return 0;
        }
        serde_json::to_string(&changes).map_or(0, |text| app.hand_over(&text))
    })
    .unwrap_or(0)
}

/// Returns the length of the patch to save, or nothing if there is no edit that has settled.
#[unsafe(no_mangle)]
pub extern "C" fn app_autosave(now_ms: f64) -> usize {
    with(|app| {
        let now = Duration::from_millis(now_ms.max(0.0) as u64);
        match app.edited {
            Some(at) if now.saturating_sub(at) >= QUIET => app.save_sound(),
            _ => 0,
        }
    })
    .unwrap_or(0)
}

/// As `app_autosave` without the wait, for when the page is being left.
#[unsafe(no_mangle)]
pub extern "C" fn app_flush() -> usize {
    with(App::save_sound).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn app_output() -> *const u8 {
    with(|app| app.output.as_ptr()).unwrap_or(std::ptr::null())
}

#[unsafe(no_mangle)]
pub extern "C" fn app_render() {
    with(|app| {
        app.audio.fill_with(&mut app.frames, 2, |sample| sample);
        let (pairs, _) = app.frames.as_chunks::<2>();
        for ((left, right), pair) in app.left.iter_mut().zip(&mut app.right).zip(pairs) {
            [*left, *right] = *pair;
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn app_left() -> *const f32 {
    with(|app| app.left.as_ptr()).unwrap_or(std::ptr::null())
}

#[unsafe(no_mangle)]
pub extern "C" fn app_right() -> *const f32 {
    with(|app| app.right.as_ptr()).unwrap_or(std::ptr::null())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(text: &str) -> String {
        app_input(text.len());
        with(|app| app.input.copy_from_slice(text.as_bytes()));
        app_receive(1000.0);
        with(|app| String::from_utf8_lossy(&app.output).into_owned()).unwrap()
    }

    fn loudest() -> f32 {
        (0..200)
            .map(|_| {
                app_render();
                with(|app| app.left.iter().fold(0.0_f32, |a, s| a.max(s.abs()))).unwrap()
            })
            .fold(0.0, f32::max)
    }

    #[test]
    fn a_page_describes_plays_and_loads_a_built_in_preset() {
        app_start(48_000.0);
        assert!(ask(r#"{"seq":1,"type":"describe"}"#).contains(r#""type":"described""#));
        assert!(ask(r#"{"seq":2,"type":"preset.list"}"#).contains("Glass Choir"));
        assert!(!ask(r#"{"seq":3,"type":"preset.load","name":"Glass Choir"}"#).contains("error"));
        assert!(app_changes() > 0);
        assert_eq!(app_changes(), 0);
        ask(r#"{"seq":4,"type":"note.on","note":60,"velocity":0.8}"#);
        assert!(loudest() > 0.01);
    }

    #[test]
    fn a_keyboards_wheels_reach_the_synth() {
        app_start(48_000.0);
        for (seq, kind) in ["note.bend", "note.wheel", "note.pressure"]
            .iter()
            .enumerate()
        {
            let taken = ask(&format!(r#"{{"seq":{seq},"type":"{kind}","value":0.5}}"#));
            assert!(taken.contains(r#""type":"ok""#), "{kind}: {taken}");
            let refused = ask(&format!(r#"{{"seq":{seq},"type":"{kind}","value":2.0}}"#));
            assert!(refused.contains(r#""type":"error""#), "{kind}: {refused}");
        }
        assert_eq!(app_flush(), 0, "playing is not an edit");
    }

    fn put(text: &str) {
        app_input(text.len());
        with(|app| app.input.copy_from_slice(text.as_bytes()));
    }

    fn out(len: usize) -> String {
        with(|app| String::from_utf8_lossy(&app.output[..len]).into_owned()).unwrap()
    }

    #[test]
    fn presets_and_the_sound_outlast_a_reload() {
        app_start(48_000.0);
        ask(r#"{"seq":1,"type":"note.on","note":60,"velocity":0.8}"#);
        assert_eq!(app_flush(), 0, "playing is not an edit");
        ask(r#"{"seq":2,"type":"set","id":"master.gain","value":-6}"#);
        ask(r#"{"seq":3,"type":"preset.save","name":"Mine"}"#);
        let saves: Vec<(String, Option<String>)> = serde_json::from_str(&out(app_saves())).unwrap();
        assert_eq!(app_saves(), 0);
        let [(name, Some(preset))] = &saves[..] else {
            panic!("{saves:?}");
        };
        assert_eq!(name, "Mine");
        // Asked at 1000 ms, so not quiet for long enough yet.
        assert_eq!(app_autosave(1500.0), 0);
        let sound = out(app_autosave(2100.0));
        assert_eq!(app_autosave(9000.0), 0);

        app_start(48_000.0);
        put(&format!("{name}{preset}"));
        app_keep(name.len());
        put(&sound);
        app_restore();
        assert_eq!(app_saves(), 0, "what the page gave is not sent back");
        assert!(ask(r#"{"seq":1,"type":"get","id":"master.gain"}"#).contains("-6"));
        assert!(ask(r#"{"seq":2,"type":"describe"}"#).contains(r#""patch":"Mine""#));
        assert!(ask(r#"{"seq":3,"type":"preset.list"}"#).contains("Mine"));
        ask(r#"{"seq":4,"type":"preset.load","name":"Init"}"#);
        ask(r#"{"seq":5,"type":"preset.load","name":"mine"}"#);
        assert!(ask(r#"{"seq":6,"type":"get","id":"master.gain"}"#).contains("-6"));
        ask(r#"{"seq":7,"type":"preset.delete","name":"mine"}"#);
        assert_eq!(out(app_saves()), r#"[["Mine",null]]"#);
    }

    #[test]
    fn the_filter_picture_follows_modulation() {
        app_start(48_000.0);
        let view = r#"{"seq":2,"type":"filter.view","filter":"filter1"}"#;
        let still = ask(view);
        let routes = r#"[{"src":"velocity","dst":"filter1.cutoff","amount":-0.5}]"#;
        ask(&format!(
            r#"{{"seq":1,"type":"mod.set","routes":{routes}}}"#
        ));
        assert_eq!(ask(view), still, "no note, so nothing moves");
        ask(r#"{"seq":3,"type":"note.on","note":60,"velocity":1.0}"#);
        loudest();
        assert_ne!(ask(view), still);
    }
}
