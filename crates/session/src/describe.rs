//! What every host says about an engine parameter.

use tern_engine::Param;
use tern_protocol::ParamInfo;

pub fn param_info(param: &Param, value: f32) -> ParamInfo {
    let range = param.desc.range;
    ParamInfo {
        id: param.id.clone(),
        name: param.name.clone(),
        min: range.min(),
        max: range.max(),
        default: param.default,
        unit: param.desc.unit.symbol().to_owned(),
        value,
        modulatable: param.desc.modulatable,
        choices: range.choices().iter().map(|c| (*c).to_owned()).collect(),
        skew: range.skew(),
        step: if range.is_stepped() { 1.0 } else { 0.0 },
    }
}
