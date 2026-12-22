//! Macro knobs: plain parameters that the matrix can use as sources.

use crate::{
    module::percent,
    registry::{Factory, ModuleDesc, ModuleKind},
};

pub const SLOTS: usize = 4;

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::ModSource,
    id: "macro",
    name: "Macro",
    slots: SLOTS,
    numbered: true,
    params: &[percent("value", "Value", 0.0)],
    first_slot_defaults: &[],
    factory: Factory::Control,
};
