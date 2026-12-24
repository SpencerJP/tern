//! Host parameters, built at runtime from the engine's registry instead of nice-plug's derive
//! macro.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, PoisonError, RwLock},
};

use nice_plug::prelude::*;
use nice_plug_core::params::InternalParamMut;
use tern_control::{Extras, ExtrasReceiver};
use tern_engine::{Param as EngineParam, Range, Unit, layout, params};

const DEFAULT_NAME: &str = "Init";
/// The name's key in the saved state. Changing it loses the names in existing Live sets.
const NAME_KEY: &str = "patch_name";
/// Likewise for imported wavetables.
const TABLES_KEY: &str = "wavetables";
const SAMPLE_KEY: &str = "sample";
const MODS_KEY: &str = "mod";
const LFOS_KEY: &str = "lfos";
const FX_ORDER_KEY: &str = "fx_order";

/// Stepped values are integers to the host, so Live shows names and whole steps.
pub enum HostParam {
    Float(FloatParam),
    Int(IntParam),
}

impl HostParam {
    fn from_engine(param: &'static EngineParam) -> Self {
        let desc = param.desc;
        let name = param.name.clone();
        if desc.range.is_stepped() {
            let range = IntRange::Linear {
                min: desc.range.min() as i32,
                max: desc.range.max() as i32,
            };
            let mut int = IntParam::new(name, param.default as i32, range);
            let choices = desc.range.choices();
            if !choices.is_empty() {
                int = int
                    .with_value_to_string(Arc::new(move |v| {
                        choices.get(v as usize).copied().unwrap_or("?").to_owned()
                    }))
                    .with_string_to_value(Arc::new(move |s| {
                        let found = choices
                            .iter()
                            .position(|c| c.eq_ignore_ascii_case(s.trim()));
                        found.map(|i| i as i32)
                    }));
            }
            return Self::Int(int);
        }
        let (min, max) = (desc.range.min(), desc.range.max());
        let range = match desc.range {
            Range::Skewed { factor, .. } => FloatRange::Skewed { min, max, factor },
            _ => FloatRange::Linear { min, max },
        };
        let (decimals, unit) = match desc.unit {
            Unit::Seconds => (3, " s"),
            Unit::Db => (2, " dB"),
            Unit::Percent => (1, " %"),
            Unit::Cents => (1, " ct"),
            Unit::Semitones => (1, " st"),
            Unit::Hz => (1, " Hz"),
            Unit::None => (2, ""),
        };
        Self::Float(
            FloatParam::new(name, param.default, range)
                .with_value_to_string(formatters::v2s_f32_rounded(decimals))
                .with_unit(unit),
        )
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Float(p) => p.name(),
            Self::Int(p) => p.name(),
        }
    }

    pub fn as_ptr(&self) -> ParamPtr {
        match self {
            Self::Float(p) => p.as_ptr(),
            Self::Int(p) => p.as_ptr(),
        }
    }

    /// In real units, without host modulation.
    pub fn value(&self) -> f32 {
        match self {
            Self::Float(p) => p.unmodulated_plain_value(),
            Self::Int(p) => p.unmodulated_plain_value() as f32,
        }
    }

    pub fn default_value(&self) -> f32 {
        match self {
            Self::Float(p) => p.default_plain_value(),
            Self::Int(p) => p.default_plain_value() as f32,
        }
    }

    pub fn plain(&self, normalized: f32) -> f32 {
        match self {
            Self::Float(p) => p.preview_plain(normalized),
            Self::Int(p) => p.preview_plain(normalized) as f32,
        }
    }

    pub fn normalized(&self, plain: f32) -> f32 {
        match self {
            Self::Float(p) => p.preview_normalized(plain),
            Self::Int(p) => p.preview_normalized(plain.round() as i32),
        }
    }

    /// Changes the value without telling the host.
    ///
    /// # Safety
    /// Only for the main thread, when there is no way to reach the host.
    pub unsafe fn set_unseen(&self, normalized: f32) {
        // SAFETY: passed on to the caller.
        unsafe {
            match self {
                Self::Float(p) => {
                    p._internal_set_normalized_value(normalized);
                }
                Self::Int(p) => {
                    p._internal_set_normalized_value(normalized);
                }
            }
        }
    }
}

pub struct ShellParams {
    /// Boxed so the pointers given to nice-plug stay valid. Never changed after `new`.
    params: Vec<(String, Box<HostParam>)>,
    index: HashMap<String, usize>,
    /// Saved with the Live set, but not automatable. The audio thread never touches it.
    patch_name: RwLock<String>,
    /// Also saved with the Live set.
    pub extras: Extras,
}

impl ShellParams {
    /// The engine's parameters come first, in the same order, so positions match.
    pub fn new() -> (Self, ExtrasReceiver) {
        let (extras, receiver) = tern_control::extras();
        let mut all: Vec<(String, Box<HostParam>)> = layout()
            .params
            .iter()
            .map(|p| (p.id.clone(), Box::new(HostParam::from_engine(p))))
            .collect();
        if cfg!(feature = "stress-params") {
            all.extend((0..params::STRESS_PARAM_COUNT).map(|i| {
                let range = FloatRange::Linear { min: 0.0, max: 1.0 };
                let param = FloatParam::new(format!("Test {i}"), 0.5, range);
                let param = Box::new(HostParam::Float(param));
                (params::stress_param_id(i), param)
            }));
        }
        let index = all
            .iter()
            .enumerate()
            .map(|(i, (id, _))| (id.clone(), i))
            .collect();
        let params = Self {
            params: all,
            index,
            patch_name: RwLock::new(DEFAULT_NAME.to_owned()),
            extras,
        };
        (params, receiver)
    }

    pub fn patch_name(&self) -> String {
        let name = self.patch_name.read();
        name.unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn rename(&self, name: &str) {
        let held = self.patch_name.write();
        *held.unwrap_or_else(PoisonError::into_inner) = name.to_owned();
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn get(&self, index: usize) -> &HostParam {
        &self.params[index].1
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &HostParam)> {
        self.params.iter().map(|(id, p)| (id.as_str(), &**p))
    }
}

// SAFETY: every pointer targets a `Box` owned by `self`, and the list never changes, so the
// pointers live as long as the `Arc<ShellParams>` nice-plug holds.
unsafe impl Params for ShellParams {
    fn param_map(&self) -> Vec<(String, ParamPtr, String)> {
        self.params
            .iter()
            .map(|(id, param)| (id.clone(), param.as_ptr(), String::new()))
            .collect()
    }

    fn serialize_fields(&self) -> BTreeMap<String, String> {
        let [tables, mods, lfos, fx_order, sample] = self.extras.to_json();
        BTreeMap::from([
            (NAME_KEY.to_owned(), self.patch_name()),
            (TABLES_KEY.to_owned(), tables),
            (SAMPLE_KEY.to_owned(), sample),
            (MODS_KEY.to_owned(), mods),
            (LFOS_KEY.to_owned(), lfos),
            (FX_ORDER_KEY.to_owned(), fx_order),
        ])
    }

    fn deserialize_fields(&self, serialized: &BTreeMap<String, String>) {
        // State saved before names existed has none.
        let name = serialized
            .get(NAME_KEY)
            .map_or(DEFAULT_NAME, String::as_str);
        self.rename(name);
        let saved = |key| serialized.get(key).map_or("", String::as_str);
        // The plugin has nowhere to show a warning; anything damaged just stays unloaded.
        self.extras.restore([
            saved(TABLES_KEY),
            saved(MODS_KEY),
            saved(LFOS_KEY),
            saved(FX_ORDER_KEY),
            saved(SAMPLE_KEY),
        ]);
    }
}
