//! Messages shared by the UI, the CLI and the plugin. Plain data only.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ParamInfo {
    pub id: String,
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: String,
    pub value: f32,
    /// Names of the values 0, 1, 2, ... Empty for numbers.
    pub choices: Vec<String>,
    /// Knob travel is `((value - min) / (max - min)) ^ skew`.
    pub skew: f32,
    /// The smallest change, or 0 for any.
    pub step: f32,
    /// Whether the modulation matrix can move it.
    pub modulatable: bool,
}

/// One change to a wavetable. Frames count from 0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum TableEdit {
    /// One cycle as a line through these values, -1 to 1.
    Draw {
        frame: u32,
        points: Vec<f32>,
    },
    /// One cycle as a sum of sines, the first level being the fundamental's.
    Harmonics {
        frame: u32,
        levels: Vec<f32>,
    },
    /// Puts a copy after the frame.
    Copy {
        frame: u32,
    },
    Remove {
        frame: u32,
    },
    /// Makes this many frames, going evenly through the ones there are.
    Morph {
        count: u32,
    },
}

/// Where modulation has a parameter just now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LiveValue {
    pub id: String,
    pub value: f32,
}

/// Where one voice's envelope or LFO has got to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PlayheadInfo {
    /// The modulation source, such as "env1".
    pub source: String,
    /// The voice's number, which stays the same for as long as its note sounds.
    pub voice: u8,
    /// Which part of the shape, from 0. An envelope's are delay, attack, hold, decay, sustain
    /// and release; an LFO has only one.
    pub stage: u8,
    /// How far through that part, 0 to 1.
    pub progress: f32,
    /// What it is putting out, 0 to 1.
    pub level: f32,
}

/// One row of the modulation matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RouteInfo {
    pub src: String,
    pub dst: String,
    /// -1 to 1 of the knob's travel.
    pub amount: f32,
    #[serde(default)]
    pub bipolar: bool,
    /// Another source that scales this route.
    #[serde(default)]
    pub via: Option<String>,
}

/// A drawn LFO shape. Each point is x, y and the curve towards the next point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LfoInfo {
    pub lfo: String,
    pub points: Vec<[f32; 3]>,
}

/// `seq` is echoed in the reply, so a client can match replies to requests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Request {
    #[serde(default)]
    pub seq: u32,
    #[serde(flatten)]
    pub command: Command,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum Command {
    #[serde(rename = "describe")]
    Describe,
    #[serde(rename = "get")]
    Get { id: String },
    #[serde(rename = "set")]
    Set { id: String, value: f32 },
    #[serde(rename = "gesture.begin")]
    GestureBegin { id: String },
    #[serde(rename = "gesture.end")]
    GestureEnd { id: String },
    #[serde(rename = "patch.rename")]
    Rename { name: String },
    #[serde(rename = "note.on")]
    NoteOn { note: u8, velocity: f32 },
    #[serde(rename = "note.off")]
    NoteOff { note: u8 },
    /// A keyboard's pitch wheel, -1 to 1, with 0 in the middle.
    #[serde(rename = "note.bend")]
    Bend { value: f32 },
    /// Its modulation wheel, 0 to 1.
    #[serde(rename = "note.wheel")]
    Wheel { value: f32 },
    /// Channel aftertouch, 0 to 1.
    #[serde(rename = "note.pressure")]
    Pressure { value: f32 },
    /// Gives an oscillator (`osc1`, `osc2`, ...) an imported wavetable, or with no data takes
    /// it away. `data` is in the form patches embed.
    #[serde(rename = "wavetable.load")]
    LoadWavetable {
        osc: String,
        name: String,
        data: Option<String>,
    },
    /// Replaces the whole modulation matrix.
    #[serde(rename = "mod.set")]
    SetRoutes { routes: Vec<RouteInfo> },
    /// Draws an LFO's custom shape, or with no points forgets it.
    #[serde(rename = "lfo.set")]
    SetLfo {
        lfo: String,
        points: Option<Vec<[f32; 3]>>,
    },
    /// The effects from first to last. Any left out go at the end.
    #[serde(rename = "fx.order")]
    SetFxOrder { order: Vec<String> },
    /// Reverses the last edit made through this protocol. Host automation is left alone.
    #[serde(rename = "undo")]
    Undo,
    #[serde(rename = "redo")]
    Redo,
    #[serde(rename = "preset.list")]
    ListPresets,
    #[serde(rename = "preset.load")]
    LoadPreset { name: String },
    /// Saves the sound as a preset and takes its name, replacing any preset of that name.
    #[serde(rename = "preset.save")]
    SavePreset {
        name: String,
        /// Left out, the preset keeps the tags it has.
        #[serde(default)]
        tags: Option<Vec<String>>,
    },
    #[serde(rename = "preset.delete")]
    DeletePreset { name: String },
    /// Changes an oscillator's wavetable. A built-in one is copied first, and the oscillator
    /// switched over to the copy.
    #[serde(rename = "wavetable.edit")]
    EditWavetable { osc: String, edit: TableEdit },
    /// Asks for one frame of an oscillator's wavetable.
    #[serde(rename = "wavetable.frame")]
    ViewFrame { osc: String, frame: u32 },
    /// Asks what an oscillator's wavetable looks like.
    #[serde(rename = "wavetable.view")]
    ViewTable { osc: String },
    /// Asks how much a filter lets through at each frequency.
    #[serde(rename = "filter.view")]
    ViewFilter { filter: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
// Messages are built one at a time and serialised at once, so their size does not matter.
#[allow(clippy::large_enum_variant)]
pub enum ServerMessage {
    #[serde(rename = "described")]
    Described {
        seq: u32,
        instance: InstanceInfo,
        params: Vec<ParamInfo>,
        patch: String,
        routes: Vec<RouteInfo>,
        lfos: Vec<LfoInfo>,
        /// Every effect's name, in the order they run.
        fx_order: Vec<String>,
        /// Every modulation source's name.
        sources: Vec<String>,
    },
    /// Sent to every client whenever the matrix, a drawn shape or the effect order changes.
    #[serde(rename = "modulation")]
    Modulation {
        routes: Vec<RouteInfo>,
        lfos: Vec<LfoInfo>,
        fx_order: Vec<String>,
    },
    /// Sent to a client whenever what `undo` or `redo` would do is another step. Each step has a
    /// number, later ones a higher one, and 0 is for none.
    #[serde(rename = "history")]
    History { undo: u32, redo: u32 },
    /// `Init` first, then the saved presets.
    #[serde(rename = "presets")]
    Presets {
        seq: u32,
        names: Vec<String>,
        /// By preset name, for those with any.
        tags: BTreeMap<String, Vec<String>>,
        /// The names that cannot be deleted.
        built_in: Vec<String>,
    },
    /// Frames from first to last, each one cycle of samples from -1 to 1.
    #[serde(rename = "table")]
    Table {
        seq: u32,
        osc: String,
        frames: Vec<Vec<f32>>,
    },
    /// Gains in dB, at frequencies spaced evenly by ear from 20 Hz to 20 kHz.
    #[serde(rename = "response")]
    Response {
        seq: u32,
        filter: String,
        db: Vec<f32>,
    },
    /// Sent as modulation moves parameters. One that is not listed is where it was set.
    #[serde(rename = "live")]
    Live { values: Vec<LiveValue> },
    /// Sent as envelopes and LFOs move, the newest voice's first. Empty once all have stopped.
    #[serde(rename = "playheads")]
    Playheads { heads: Vec<PlayheadInfo> },
    #[serde(rename = "frame")]
    Frame {
        seq: u32,
        osc: String,
        /// Which one this is, from 0, and how many there are.
        frame: u32,
        count: u32,
        samples: Vec<f32>,
        /// The first harmonics, the loudest being 1.
        harmonics: Vec<f32>,
    },
    #[serde(rename = "value")]
    Value { seq: u32, id: String, value: f32 },
    #[serde(rename = "ok")]
    Ok { seq: u32, note: Option<String> },
    #[serde(rename = "error")]
    Error { seq: u32, message: String },
    /// Sent to every client whenever a value changes, whoever changed it.
    #[serde(rename = "changed")]
    Changed { id: String, value: f32 },
    /// Sent to every client whenever the patch name changes.
    #[serde(rename = "patch")]
    Patch { name: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct InstanceInfo {
    pub id: String,
    pub product: String,
    pub version: String,
    pub branch: String,
    pub commit: String,
    pub worktree: String,
}

/// The same types for the UI. `cargo xtask gen` writes this to `ui/src/generated`.
pub fn typescript() -> String {
    let config = ts_rs::Config::default();
    let types = [
        ParamInfo::decl(&config),
        InstanceInfo::decl(&config),
        LiveValue::decl(&config),
        PlayheadInfo::decl(&config),
        TableEdit::decl(&config),
        RouteInfo::decl(&config),
        LfoInfo::decl(&config),
        Command::decl(&config),
        Request::decl(&config),
        ServerMessage::decl(&config),
    ];
    let mut out =
        "// Generated from crates/protocol by `cargo xtask gen`. Do not edit.\n".to_owned();
    for declaration in types {
        out += &format!("\nexport {declaration}\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_types_are_current() {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../ui/src/generated/protocol.ts"
        );
        let now = typescript();
        if std::env::var_os("TERN_WRITE_TYPES").is_some() {
            std::fs::create_dir_all(std::path::Path::new(file).parent().unwrap()).unwrap();
            std::fs::write(file, &now).unwrap();
        }
        let saved = std::fs::read_to_string(file).unwrap_or_default();
        assert!(
            saved.replace('\r', "") == now,
            "stale: run `cargo xtask gen`"
        );
    }

    #[test]
    fn requests_are_flat_json() {
        let text = r#"{"seq":3,"type":"set","id":"master.gain","value":-3.0}"#;
        let request: Request = serde_json::from_str(text).unwrap();
        assert_eq!(request.seq, 3);
        let expected = Command::Set {
            id: "master.gain".into(),
            value: -3.0,
        };
        assert_eq!(request.command, expected);
    }
}
