/// Static description of one automatable parameter. `id` is permanent: it is stored in Live sets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamDesc {
    pub id: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
}

pub const PARAMS: &[ParamDesc] = &[ParamDesc {
    id: "master.gain",
    name: "Master Gain",
    min: -60.0,
    max: 6.0,
    default: -6.0,
    unit: "dB",
}];

/// M0 only: how many dummy parameters the plugin's `stress-params` feature adds, to prove the
/// framework copes with a full-size list. They never appear in a normal build.
pub const STRESS_PARAM_COUNT: usize = 600;

pub fn stress_param_id(index: usize) -> String {
    format!("test.p{index:03}")
}

pub fn param_index(id: &str) -> Option<usize> {
    PARAMS.iter().position(|p| p.id == id)
}
