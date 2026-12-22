//! Every sound module, described once. Parameters, the UI, automation, patches and the CLI are
//! all generated from these descriptions.
//!
//! Adding a module: its own file in `modules/`, then one line in `MODULES`.

use crate::{
    module::{ModSource, Oscillator},
    modules,
    params::ParamDesc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleKind {
    /// Settings of the whole synth.
    Global,
    Osc,
    ModSource,
}

/// How to build one instance of the module. Effects, filters and warps get their own kinds.
#[derive(Debug, Clone, Copy)]
pub enum Factory {
    None,
    Osc(fn() -> Box<dyn Oscillator>),
    ModSource(fn() -> Box<dyn ModSource>),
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

/// Order matters: it is the order of the parameter list.
pub static MODULES: &[&ModuleDesc] = &[
    &modules::master::DESC,
    &modules::osc::DESC,
    &modules::sub::DESC,
    &modules::noise::DESC,
    &modules::envelope::DESC,
];

pub fn module(id: &str) -> Option<&'static ModuleDesc> {
    MODULES.iter().find(|m| m.id == id).copied()
}
