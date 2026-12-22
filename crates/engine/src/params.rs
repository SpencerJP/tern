//! Parameter descriptions, and the full list built from the registry.
//!
//! IDs are permanent: they are stored in Live sets and presets.

use std::sync::OnceLock;

use crate::registry::{self, ModuleDesc};

/// How a knob's travel maps to values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Range {
    Linear {
        min: f32,
        max: f32,
    },
    /// A factor below 1 gives the low values more of the travel. For times.
    Skewed {
        min: f32,
        max: f32,
        factor: f32,
    },
    /// Whole numbers.
    Steps {
        min: i32,
        max: i32,
    },
    /// Named options. New ones may only be added at the end.
    Choice(&'static [&'static str]),
    Bool,
}

impl Range {
    pub fn min(&self) -> f32 {
        match *self {
            Range::Linear { min, .. } | Range::Skewed { min, .. } => min,
            Range::Steps { min, .. } => min as f32,
            Range::Choice(_) | Range::Bool => 0.0,
        }
    }

    pub fn max(&self) -> f32 {
        match *self {
            Range::Linear { max, .. } | Range::Skewed { max, .. } => max,
            Range::Steps { max, .. } => max as f32,
            Range::Choice(names) => names.len().saturating_sub(1) as f32,
            Range::Bool => 1.0,
        }
    }

    pub fn is_stepped(&self) -> bool {
        matches!(self, Range::Steps { .. } | Range::Choice(_) | Range::Bool)
    }

    /// The names of the values 0, 1, 2, ... or nothing for numbers.
    pub fn choices(&self) -> &'static [&'static str] {
        match *self {
            Range::Choice(names) => names,
            Range::Bool => &["Off", "On"],
            _ => &[],
        }
    }

    pub fn skew(&self) -> f32 {
        match *self {
            Range::Skewed { factor, .. } => factor,
            _ => 1.0,
        }
    }

    /// Where a knob showing `value` points, from 0 to 1.
    pub fn to_position(&self, value: f32) -> f32 {
        let span = self.max() - self.min();
        let linear = ((value - self.min()) / span.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
        match *self {
            Range::Skewed { factor, .. } => linear.powf(factor),
            _ => linear,
        }
    }

    /// The reverse of `to_position`.
    pub fn from_position(&self, position: f32) -> f32 {
        let position = position.clamp(0.0, 1.0);
        let linear = match *self {
            Range::Skewed { factor, .. } => position.powf(1.0 / factor),
            _ => position,
        };
        self.clamp(self.min() + linear * (self.max() - self.min()))
    }

    /// The nearest allowed value.
    pub fn clamp(&self, value: f32) -> f32 {
        let value = value.clamp(self.min(), self.max());
        if self.is_stepped() {
            value.round()
        } else {
            value
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    None,
    Db,
    Percent,
    Seconds,
    Semitones,
    Cents,
    Hz,
}

impl Unit {
    pub fn symbol(self) -> &'static str {
        match self {
            Unit::None => "",
            Unit::Db => "dB",
            Unit::Percent => "%",
            Unit::Seconds => "s",
            Unit::Semitones => "st",
            Unit::Cents => "ct",
            Unit::Hz => "Hz",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamDesc {
    /// Unique within its module. Permanent.
    pub id: &'static str,
    pub name: &'static str,
    pub range: Range,
    /// In real units.
    pub default: f32,
    pub unit: Unit,
    /// Time taken to reach a new value. 0 for stepped parameters and times.
    pub smoothing_ms: f32,
    pub modulatable: bool,
}

/// One parameter of one module slot.
#[derive(Debug)]
pub struct Param {
    /// The full ID, such as `osc1.basic.shape`.
    pub id: String,
    /// Such as `Osc 1 Shape`.
    pub name: String,
    pub default: f32,
    pub desc: &'static ParamDesc,
}

/// One copy of a module, and where its parameters are in the list.
#[derive(Debug)]
pub struct Slot {
    /// Such as `osc1`.
    pub prefix: String,
    pub module: &'static ModuleDesc,
    pub first: usize,
}

#[derive(Debug)]
pub struct Layout {
    pub params: Vec<Param>,
    pub slots: Vec<Slot>,
}

impl Layout {
    fn build() -> Self {
        let (mut params, mut slots) = (Vec::new(), Vec::new());
        for module in registry::all() {
            for number in 1..=module.slots {
                let (prefix, title) = if module.numbered {
                    (
                        format!("{}{number}", module.id),
                        format!("{} {number}", module.name),
                    )
                } else {
                    (module.id.to_owned(), module.name.to_owned())
                };
                slots.push(Slot {
                    prefix: prefix.clone(),
                    module,
                    first: params.len(),
                });
                params.extend(module.params.iter().map(|desc| {
                    let special = module.first_slot_defaults.iter();
                    let default = special
                        .filter(|(id, _)| number == 1 && *id == desc.id)
                        .map(|(_, value)| *value)
                        .next();
                    Param {
                        id: format!("{prefix}.{}", desc.id),
                        name: format!("{title} {}", desc.name),
                        default: default.unwrap_or(desc.default),
                        desc,
                    }
                }));
            }
        }
        Self { params, slots }
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.params.iter().position(|p| p.id == id)
    }

    /// Every parameter at its default, in list order.
    pub fn defaults(&self) -> Vec<f32> {
        self.params.iter().map(|p| p.default).collect()
    }
}

/// Built once from the registry, then never changed.
pub fn layout() -> &'static Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    LAYOUT.get_or_init(Layout::build)
}

/// M0 only: how many dummy parameters the plugin's `stress-params` feature adds, to prove the
/// framework copes with a full-size list. They never appear in a normal build.
pub const STRESS_PARAM_COUNT: usize = 600;

pub fn stress_param_id(index: usize) -> String {
    format!("test.p{index:03}")
}
