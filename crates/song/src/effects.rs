//! The effects a track's sound goes through, as a song has them. What an effect is called and what its
//! parameters mean is for the engine to say, so nothing here is checked against that.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use ts_rs::TS;

use crate::document::Id;

/// More than anyone would put one after another.
pub const MOST_EFFECTS: usize = 16;
/// The only kind there is so far: one of the synth's own effects.
pub const FX: &str = "fx";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Effect {
    pub id: Id,
    /// `FX`, or one from a later version, which lets the sound through as it is.
    pub kind: String,
    /// Which of its kind, such as `compressor`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effect: String,
    #[serde(default = "yes")]
    pub on: bool,
    /// By their permanent IDs, such as `threshold`, in their own units. All of them, so that a song
    /// stays as it was if what they are at first is ever changed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(type = "{ [param: string]: number }")]
    pub params: BTreeMap<String, f32>,
    /// What a later version has written, saved again as it was.
    #[serde(flatten)]
    #[ts(skip)]
    pub rest: Map<String, Value>,
}

fn yes() -> bool {
    true
}

/// The effects of one track, or of the whole mix. Their IDs are the song's to check.
pub(crate) fn settle_effects(
    effects: &mut [Effect],
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    if effects.len() > MOST_EFFECTS {
        return Err(format!("more than {MOST_EFFECTS} effects in a row"));
    }
    for effect in effects {
        effect.params.retain(|_, value| value.is_finite());
        if effect.kind != FX {
            warnings.push(format!(
                "effect \"{}\" needs a newer version of Tern and does nothing",
                effect.kind
            ));
        } else if effect.effect.is_empty() {
            return Err("an effect does not say which it is".into());
        } else if let Some(what) = effect.rest.keys().next() {
            warnings.push(format!(
                "\"{what}\" of an effect needs a newer version of Tern and does nothing"
            ));
        }
    }
    Ok(())
}
