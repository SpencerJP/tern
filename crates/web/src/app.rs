//! The whole synth for the web page's audio thread: the same session the PC serves, with one
//! client. JavaScript writes a message into `app_input` and calls `app_receive`, calls
//! `app_changes` now and then, and reads what either has to say from `app_output`, one message to
//! a line. `app_render` makes the next block of sound.
//!
//! Messages are handled between blocks on the audio thread, so a slow one, such as loading a
//! preset with new wavetables, can click.

use std::{cell::RefCell, sync::Arc, time::Duration};

use tern_protocol::{InstanceInfo, ServerMessage};
use tern_session::{
    Connection, Session,
    presets::Store,
    synth::{self, Audio},
};

use crate::BLOCK;

/// Presets are the built-in ones until the page can keep its own.
struct BuiltInOnly;

const NOT_YET: &str = "the web version cannot save presets yet";

impl Store for BuiltInOnly {
    fn names(&self) -> Vec<String> {
        Vec::new()
    }
    fn read(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn write(&self, _: &str, _: &str) -> Result<(), String> {
        Err(NOT_YET.into())
    }
    fn remove(&self, _: &str) -> Result<bool, String> {
        Ok(false)
    }
}

struct App {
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
    let session = Session::new(info, Arc::clone(&synth) as _, Some(Box::new(BuiltInOnly)));
    let client = session.connect();
    App {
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

impl App {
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
        app.input.resize(len.min(1 << 20), 0);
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
        assert!(ask(r#"{"seq":5,"type":"preset.save","name":"Mine"}"#).contains(NOT_YET));
    }
}
