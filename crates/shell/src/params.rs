use std::collections::HashMap;

use nice_plug::prelude::*;
use tern_engine::PARAMS;

/// Host parameters, built at runtime from the engine's table instead of nice-plug's derive macro.
pub struct ShellParams {
    /// Boxed so the pointers given to nice-plug stay valid. Never changed after `new`.
    params: Vec<(String, Box<FloatParam>)>,
    index: HashMap<String, usize>,
}

impl ShellParams {
    pub fn new() -> Self {
        let mut params: Vec<(String, Box<FloatParam>)> = PARAMS
            .iter()
            .map(|p| {
                let (min, max) = (p.min, p.max);
                let param = FloatParam::new(p.name, p.default, FloatRange::Linear { min, max })
                    .with_unit(p.unit);
                (p.id.to_owned(), Box::new(param))
            })
            .collect();
        if cfg!(feature = "stress-params") {
            params.extend((0..tern_engine::STRESS_PARAM_COUNT).map(|i| {
                let range = FloatRange::Linear { min: 0.0, max: 1.0 };
                let param = FloatParam::new(format!("Test {i}"), 0.5, range);
                (tern_engine::stress_param_id(i), Box::new(param))
            }));
        }
        let index = params
            .iter()
            .enumerate()
            .map(|(i, (id, _))| (id.clone(), i))
            .collect();
        Self { params, index }
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn get(&self, index: usize) -> &FloatParam {
        &self.params[index].1
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &FloatParam)> {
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
}
