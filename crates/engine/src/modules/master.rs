use crate::{
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

pub const GAIN: usize = 0;

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Global,
    id: "master",
    name: "Master",
    slots: 1,
    numbered: false,
    params: &[ParamDesc {
        id: "gain",
        name: "Gain",
        range: Range::Linear {
            min: -60.0,
            max: 6.0,
        },
        default: -6.0,
        unit: Unit::Db,
        smoothing_ms: 10.0,
        modulatable: true,
    }],
    first_slot_defaults: &[],
    factory: Factory::None,
};
