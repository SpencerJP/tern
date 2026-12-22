//! Every sound module, described once. Parameters, the UI, automation, patches and the CLI are
//! all generated from these descriptions.
//!
//! Adding a module: its own file in `modules/`, then one line in `MODULES`. An effect instead
//! takes one line in `modules/fx/mod.rs`.

use crate::{
    module::{Effect, ModSource, Oscillator, VoiceFilter},
    modules::{self, fx::EFFECTS},
    params::ParamDesc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleKind {
    /// Settings of the whole synth.
    Global,
    Osc,
    ModSource,
    Filter,
    Effect,
}

/// How to build one instance of the module.
#[derive(Debug, Clone, Copy)]
pub enum Factory {
    None,
    Osc(fn() -> Box<dyn Oscillator>),
    ModSource(fn() -> Box<dyn ModSource>),
    Filter(fn() -> Box<dyn VoiceFilter>),
    /// Its first parameter is itself a modulation source.
    Control,
    /// The number is its place in a new patch's effect order, lowest first.
    Effect(fn() -> Box<dyn Effect>, u8),
}

#[derive(Debug)]
pub struct ModuleDesc {
    pub kind: ModuleKind,
    /// Permanent: it is part of every parameter ID.
    pub id: &'static str,
    /// Can change.
    pub name: &'static str,
    /// How many copies exist. With more than one, or `numbered`, IDs read `osc1`, `osc2`, ...
    pub slots: usize,
    pub numbered: bool,
    pub params: &'static [ParamDesc],
    /// Defaults that differ in the first slot, such as oscillator 1 being on.
    pub first_slot_defaults: &'static [(&'static str, f32)],
    pub factory: Factory,
}

/// Every module: the synth's own, then the effects.
pub fn all() -> impl Iterator<Item = &'static ModuleDesc> {
    MODULES.iter().chain(EFFECTS).copied()
}

/// Order matters: it is the order of the parameter list.
pub static MODULES: &[&ModuleDesc] = &[
    &modules::master::DESC,
    &modules::osc::DESC,
    &modules::sub::DESC,
    &modules::noise::DESC,
    &modules::envelope::DESC,
    &modules::filter::DESC,
    &modules::lfo::DESC,
    &modules::macros::DESC,
];

pub fn module(id: &str) -> Option<&'static ModuleDesc> {
    all().find(|m| m.id == id)
}
