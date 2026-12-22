use std::{
    collections::{BTreeMap, HashMap},
    sync::{PoisonError, RwLock},
};

use nice_plug::prelude::*;
use tern_engine::PARAMS;

const DEFAULT_NAME: &str = "Init";
/// The name's key in the saved state. Changing it loses the names in existing Live sets.
const NAME_KEY: &str = "patch_name";

/// Host parameters, built at runtime from the engine's table instead of nice-plug's derive macro.
pub struct ShellParams {
    /// Boxed so the pointers given to nice-plug stay valid. Never changed after `new`.
    params: Vec<(String, Box<FloatParam>)>,
    index: HashMap<String, usize>,
    /// Saved with the Live set, but not automatable. The audio thread never touches it.
    patch_name: RwLock<String>,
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
        let patch_name = RwLock::new(DEFAULT_NAME.to_owned());
        Self {
            params,
            index,
            patch_name,
        }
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

    fn serialize_fields(&self) -> BTreeMap<String, String> {
        BTreeMap::from([(NAME_KEY.to_owned(), self.patch_name())])
    }

    fn deserialize_fields(&self, serialized: &BTreeMap<String, String>) {
        // State saved before names existed has none.
        let name = serialized
            .get(NAME_KEY)
            .map_or(DEFAULT_NAME, String::as_str);
        self.rename(name);
    }
}
