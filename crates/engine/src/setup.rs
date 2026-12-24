//! Loading a whole sound into an engine, the same way for every host that has no live session.

use std::collections::BTreeMap;

use crate::{
    Engine, FxOrder, LfoShape, ModTable, Point, Route, UserSample, UserTable, patch::lfo_source,
};

pub struct Setup<'a> {
    /// One per parameter, in `layout()` order.
    pub values: &'a [f32],
    /// Imported wavetables, by oscillator from 0.
    pub tables: Vec<(usize, &'a UserTable)>,
    pub sample: Option<&'a UserSample>,
    pub routes: &'a [Route],
    pub lfos: &'a BTreeMap<String, Vec<Point>>,
    /// Effect names, first to last. Empty means the usual order.
    pub fx_order: &'a [String],
}

impl Engine {
    /// Prepares the engine at `sample_rate` with this sound, silent. Allocates, so it is not for
    /// an audio thread. Returns what had to be left out.
    pub fn set_up(&mut self, setup: &Setup, sample_rate: f32) -> Vec<String> {
        for (index, value) in setup.values.iter().enumerate() {
            self.set_param(index, *value);
        }
        self.prepare(sample_rate);
        self.set_fx_order(FxOrder::from_names(setup.fx_order).0);
        // Applies the order at once, before anything sounds.
        self.reset();
        let mut warnings = Vec::new();
        for (osc, table) in &setup.tables {
            match table.build() {
                Ok(built) => drop(self.swap_table(*osc, Some(built))),
                Err(e) => warnings.push(e),
            }
        }
        match setup.sample.map(UserSample::build) {
            Some(Ok(built)) => drop(self.swap_sample(Some(built))),
            Some(Err(e)) => warnings.push(e),
            None => {}
        }
        let (mods, refused) = ModTable::build(setup.routes);
        warnings.extend(refused);
        drop(self.swap_mods(mods));
        for (name, points) in setup.lfos {
            match (lfo_source(name), LfoShape::from_points(points)) {
                (Some(source), Ok(shape)) => drop(self.swap_shape(source, Some(shape))),
                (_, Err(e)) => warnings.push(format!("{name}: {e}")),
                (None, _) => warnings.push(format!("there is no {name}")),
            }
        }
        warnings
    }
}
