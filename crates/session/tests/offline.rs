//! A whole session with no network, files or clock of its own, as a web page would run it.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use tern_protocol::{InstanceInfo, ParamInfo, ServerMessage};
use tern_session::{Session, Target, presets::Store};

const GAIN: &str = "master.gain";

#[derive(Default)]
struct Synth(Mutex<f32>, Mutex<String>);

impl Target for Synth {
    fn params(&self) -> Vec<ParamInfo> {
        vec![ParamInfo {
            id: GAIN.into(),
            name: "Gain".into(),
            min: -60.0,
            max: 6.0,
            default: 0.0,
            unit: "dB".into(),
            value: *self.0.lock().unwrap(),
            choices: Vec::new(),
            skew: 1.0,
            step: 0.0,
            modulatable: true,
        }]
    }
    fn value(&self, id: &str) -> Option<f32> {
        (id == GAIN).then(|| *self.0.lock().unwrap())
    }
    fn set(&self, _: &str, value: f32) -> Result<Option<String>, String> {
        *self.0.lock().unwrap() = value;
        Ok(None)
    }
    fn gesture(&self, _: &str, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn patch_name(&self) -> String {
        self.1.lock().unwrap().clone()
    }
    fn rename(&self, name: &str) {
        *self.1.lock().unwrap() = name.into();
    }
}

#[derive(Default)]
struct Memory(Mutex<BTreeMap<String, String>>);

impl Store for Memory {
    fn names(&self) -> Vec<String> {
        self.0.lock().unwrap().keys().cloned().collect()
    }
    fn read(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().unwrap().get(name).cloned())
    }
    fn write(&self, name: &str, text: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(name.into(), text.into());
        Ok(())
    }
    fn remove(&self, name: &str) -> Result<bool, String> {
        Ok(self.0.lock().unwrap().remove(name).is_some())
    }
}

fn session() -> Session {
    let info = InstanceInfo {
        id: "page".into(),
        product: "Test".into(),
        version: "0".into(),
        branch: String::new(),
        commit: String::new(),
        worktree: String::new(),
    };
    Session::new(
        info,
        Arc::new(Synth::default()),
        Some(Box::new(Memory::default())),
    )
}

#[test]
fn edits_undo_and_presets_work_and_every_client_hears_of_them() {
    let session = session();
    let mut writer = session.connect();
    let mut listener = session.connect();
    let at = Duration::from_secs;
    let mut ask = |text: &str, second| match session.receive(&mut writer, text, at(second)) {
        ServerMessage::Error { message, .. } => panic!("{text}: {message}"),
        reply => reply,
    };
    let gain = |value| ServerMessage::Changed {
        id: GAIN.into(),
        value,
    };
    let history = |undo, redo| ServerMessage::History { undo, redo };

    ask(r#"{"seq":1,"type":"set","id":"master.gain","value":-6}"#, 1);
    assert_eq!(
        session.changes(&mut listener),
        [gain(-6.0), history(true, false)]
    );
    assert_eq!(session.changes(&mut listener), []);
    ask(r#"{"seq":2,"type":"preset.save","name":"Soft"}"#, 2);
    // A second edit, long enough after the first to be its own step.
    ask(
        r#"{"seq":3,"type":"set","id":"master.gain","value":-20}"#,
        5,
    );
    ask(r#"{"seq":4,"type":"undo"}"#, 6);
    assert_eq!(
        session.changes(&mut listener),
        [
            ServerMessage::Patch {
                name: "Soft".into()
            },
            history(true, true)
        ]
    );
    ask(
        r#"{"seq":5,"type":"set","id":"master.gain","value":-30}"#,
        9,
    );
    ask(r#"{"seq":6,"type":"preset.load","name":"Soft"}"#, 10);
    assert_eq!(session.changes(&mut listener), [history(true, false)]);
    let get = ask(r#"{"seq":7,"type":"get","id":"master.gain"}"#, 11);
    assert!(matches!(get, ServerMessage::Value { value, .. } if value == -6.0));
}
