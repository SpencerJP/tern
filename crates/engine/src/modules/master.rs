use crate::{
    module::{percent, stepped},
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

pub const GAIN: usize = 0;
pub const MODE: usize = 1;
pub const GLIDE: usize = 2;
pub const ROUTING: usize = 3;
pub const BEND_UP: usize = 4;
pub const BEND_DOWN: usize = 5;
pub const VELOCITY: usize = 6;

/// Only add at the end.
pub const MODES: &[&str] = &["Poly", "Mono", "Legato"];
/// Series sends the first filter's output through the second.
pub const ROUTINGS: &[&str] = &["Parallel", "Series"];

/// Where the two ends of the pitch wheel take a note, in semitones.
const RANGE: Range = Range::Steps { min: -48, max: 48 };

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Global,
    id: "master",
    name: "Master",
    slots: 1,
    numbered: false,
    params: &[
        ParamDesc {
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
        },
        stepped("mode", "Voice Mode", Range::Choice(MODES), 0.0),
        ParamDesc {
            id: "glide",
            name: "Glide",
            range: Range::Skewed {
                min: 0.0,
                max: 5.0,
                factor: 0.3,
            },
            default: 0.0,
            unit: Unit::Seconds,
            smoothing_ms: 0.0,
            modulatable: true,
        },
        stepped("routing", "Filter Routing", Range::Choice(ROUTINGS), 0.0),
        stepped("bend_up", "Bend Up", RANGE, 2.0),
        stepped("bend_down", "Bend Down", RANGE, -2.0),
        // How far a soft note is turned down.
        percent("velocity", "Velocity", 100.0),
    ],
    first_slot_defaults: &[],
    factory: Factory::None,
};
