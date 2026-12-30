//! Tries settings of a track's sound and says how near each comes to a recording. A page does this on
//! workers, each with its own copy of this module, and chooses what to try next
//! (ui/src/studio/features/reference/searching.ts).
//! It writes a song file of one track into `bounce_input` and the recording into `bounce_reference`, calls
//! `trial_open`, and then `trial_score` for each try.

use std::{cell::RefCell, collections::BTreeMap};

use serde_json::Value;
use tern_measure::{Heard, compare_heard, from_start};
use tern_song::{File, Instrument};

use crate::{
    bounce::{BLOCK, Bounce, REFERENCE_RATE, apart, handed_over},
    load::patch,
};

/// Between a source of modulation and what it moves.
const ROUTE: char = '>';

pub struct Trial {
    file: File,
    /// The key of the track's patch, which each try changes a copy of.
    key: String,
    reference: Heard,
    /// How long that is, in frames.
    length: usize,
    samples: Vec<f32>,
}

impl Trial {
    /// `text` is a song file of one track. `reference` is at 48 kHz, left and right by turns.
    pub fn new(text: &str, reference: &[f32]) -> Result<Self, String> {
        let (mut file, _) = File::parse(text)?;
        // A sound that comes with Tern is not in the file, and is looked for by its name.
        let own = "trial".to_owned();
        let key = match file.song.tracks.first_mut().map(|t| &mut t.instrument) {
            Some(Instrument::Tern { patch, .. }) => std::mem::replace(patch, own.clone()),
            Some(Instrument::Drums { .. }) => {
                return Err("a drum track has no one sound to try".into());
            }
            Some(Instrument::Unknown(_)) => {
                return Err("this version cannot play that track".into());
            }
            None => return Err("there is no track to try".into()),
        };
        let text = patch(&file, &key).ok_or("the track's sound is missing")?;
        let sound = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        file.patches = BTreeMap::from([(own.clone(), sound)]);
        let reference = from_start(apart(reference));
        Ok(Self {
            length: reference.left.len(),
            reference: Heard::new(&reference),
            file,
            key: own,
            samples: Vec::new(),
        })
    }

    /// The score of `tern_measure::Comparison` with these parameters, by ID, in place of the patch's own.
    /// `env2>filter1.cutoff` is the amount by which that envelope moves that parameter, if it does.
    /// As `bounce_compare` has it, but for a sound that is still swelling when the recording ends, and it
    /// goes on below 0 (`Comparison::nearness`). None if it is silent.
    pub fn score(&mut self, params: &BTreeMap<String, f32>) -> Option<f64> {
        let mut file = self.file.clone();
        let sound = file.patches.get_mut(&self.key)?.as_object_mut()?;
        let (moved, params): (Vec<_>, Vec<_>) =
            params.iter().partition(|(id, _)| id.contains(ROUTE));
        for (id, amount) in moved {
            let (src, dst) = id.split_once(ROUTE)?;
            let routes = sound.get_mut("mod")?.as_array_mut()?;
            let is = |r: &&mut Value| r["src"] == src && r["dst"] == dst;
            routes.iter_mut().find(is)?["amount"] = Value::from(*amount);
        }
        let own = sound
            .entry("params")
            .or_insert_with(|| Value::Object(Default::default()));
        let own = own.as_object_mut()?;
        own.extend(
            params
                .iter()
                .map(|(id, value)| ((*id).clone(), Value::from(**value))),
        );

        // A synth of its own each time, so that a try does not hang on those before it.
        let mut bounce = Bounce::alone(file, REFERENCE_RATE as f32);
        self.samples.clear();
        let mut wanted = self.length;
        let mut sound = loop {
            let more = bounce.step(BLOCK, &mut self.samples);
            // Some sounds are over long before their synth falls asleep.
            if more && bounce.played() < wanted {
                continue;
            }
            let sound = from_start(apart(&self.samples));
            let late = self.samples.len() / 2 - sound.left.len();
            if !more || bounce.played() >= late + self.length {
                break sound;
            }
            wanted = late + self.length;
        };
        if bounce.peak == 0.0 {
            return None;
        }
        sound.left.truncate(self.length);
        sound.right.truncate(self.length);
        Some(compare_heard(&Heard::new(&sound), &self.reference).nearness())
    }
}

thread_local! {
    static TRIAL: RefCell<Option<Trial>> = const { RefCell::new(None) };
    static SAYS: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Opens the song in `bounce_input` to be tried against `bounce_reference`. Returns 0, or the length of
/// what is wrong, which is at `trial_text`.
#[unsafe(no_mangle)]
pub extern "C" fn trial_open() -> usize {
    let (input, reference) = handed_over();
    let opened = Trial::new(&String::from_utf8_lossy(&input), &reference);
    let (trial, says) = match opened {
        Ok(trial) => (Some(trial), String::new()),
        Err(error) => (None, error),
    };
    TRIAL.set(trial);
    SAYS.set(says);
    SAYS.with_borrow(String::len)
}

#[unsafe(no_mangle)]
pub extern "C" fn trial_text() -> *const u8 {
    SAYS.with_borrow(|says| says.as_ptr())
}

/// How near the sound is with the parameters in `bounce_input`, `{ id: value }`: see `Trial::score`. Not a
/// number if it is silent, or cannot be made.
#[unsafe(no_mangle)]
pub extern "C" fn trial_score() -> f64 {
    let (input, _) = handed_over();
    TRIAL.with_borrow_mut(|trial| {
        let params = serde_json::from_slice(&input).ok();
        let score = trial
            .as_mut()
            .zip(params)
            .and_then(|(trial, params)| trial.score(&params));
        score.unwrap_or(f64::NAN)
    })
}
