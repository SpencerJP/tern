//! The modulation matrix and the shapes drawn for LFOs. Both are built off the audio thread and
//! swapped in whole.
//!
//! A route adds `source x amount x via` to a parameter's knob position (0 to 1), and the result
//! is turned back into the parameter's units.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::{params::layout, registry::Factory};

/// The most routes a patch can have.
pub const MAX_ROUTES: usize = 64;

/// Sources that come from playing, ahead of the ones modules provide.
pub const VELOCITY: usize = 0;
pub const NOTE: usize = 1;
pub const MODWHEEL: usize = 2;
pub const AFTERTOUCH: usize = 3;
const PLAYED: [&str; 4] = ["velocity", "note", "modwheel", "aftertouch"];

/// Every source's name, in the order of the values voices keep: the played ones, then each
/// envelope, LFO and macro slot.
pub fn sources() -> &'static [String] {
    static SOURCES: OnceLock<Vec<String>> = OnceLock::new();
    SOURCES.get_or_init(|| {
        let modules = layout().slots.iter().filter(|slot| {
            matches!(
                slot.module.factory,
                Factory::ModSource(_) | Factory::Control
            )
        });
        PLAYED
            .iter()
            .map(|name| (*name).to_owned())
            .chain(modules.map(|slot| slot.prefix.clone()))
            .collect()
    })
}

/// One row of the matrix, as patches write it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub src: String,
    pub dst: String,
    /// -1 to 1 of the knob's travel.
    pub amount: f32,
    /// Swing both ways around the knob, instead of only towards `amount`.
    #[serde(default)]
    pub bipolar: bool,
    /// Another source that scales this route.
    #[serde(default)]
    pub via: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Compiled {
    pub src: usize,
    pub dst: usize,
    pub amount: f32,
    pub bipolar: bool,
    pub via: Option<usize>,
}

/// Routes ready for the audio thread.
#[derive(Debug, Default)]
pub struct ModTable {
    /// Sorted by destination.
    pub(crate) routes: Vec<Compiled>,
    /// Bit `n` is set if source `n` is read.
    pub(crate) used: u64,
}

impl ModTable {
    /// Routes that cannot work are left out, each with a reason.
    pub fn build(routes: &[Route]) -> (Box<Self>, Vec<String>) {
        let (mut table, mut warnings) = (Self::default(), Vec::new());
        let find = |name: &str| sources().iter().position(|s| s == name);
        for route in routes {
            let mut refuse = |why: String| {
                warnings.push(format!("{} to {}: {why}", route.src, route.dst));
            };
            if table.routes.len() == MAX_ROUTES {
                refuse(format!("there are already {MAX_ROUTES} routes"));
                continue;
            }
            let Some(src) = find(&route.src) else {
                refuse(format!("no source \"{}\"", route.src));
                continue;
            };
            let Some(dst) = layout().index_of(&route.dst) else {
                refuse(format!("no parameter \"{}\"", route.dst));
                continue;
            };
            if !layout().params[dst].desc.modulatable {
                refuse("it cannot be modulated".into());
                continue;
            }
            let via = match &route.via {
                Some(name) => match find(name) {
                    Some(via) => Some(via),
                    None => {
                        refuse(format!("no source \"{name}\""));
                        continue;
                    }
                },
                None => None,
            };
            let amount = if route.amount.is_finite() {
                route.amount.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            table.used |= 1 << src;
            if let Some(via) = via {
                table.used |= 1 << via;
            }
            table.routes.push(Compiled {
                src,
                dst,
                amount,
                bipolar: route.bipolar,
                via,
            });
        }
        table.routes.sort_by_key(|r| r.dst);
        (Box::new(table), warnings)
    }

    /// Writes each modulated parameter's value into `out`, from its unmodulated one in `base`.
    /// Real-time safe.
    pub(crate) fn apply(&self, sources: &[f32], base: &[f32], out: &mut [f32]) {
        for group in self.routes.chunk_by(|a, b| a.dst == b.dst) {
            let dst = group[0].dst;
            let range = layout().params[dst].desc.range;
            let mut position = range.to_position(base[dst]);
            for route in group {
                let value = sources[route.src];
                let value = if route.bipolar {
                    2.0 * value - 1.0
                } else {
                    value
                };
                let via = route.via.map_or(1.0, |via| sources[via]);
                position += value * route.amount * via;
            }
            out[dst] = range.from_position(position.clamp(0.0, 1.0));
        }
    }

    pub(crate) fn destinations(&self) -> impl Iterator<Item = usize> + '_ {
        let groups = self.routes.chunk_by(|a, b| a.dst == b.dst);
        groups.map(|group| group[0].dst)
    }
}

/// Samples in one stored LFO cycle.
const SHAPE_SIZE: usize = 512;

/// A drawn LFO cycle.
#[derive(Debug, Clone)]
pub struct LfoShape {
    values: [f32; SHAPE_SIZE + 1],
}

/// A point of a drawn shape: where in the cycle, how high, and how the line to the next point
/// bends. All are 0 to 1 except the bend, which is -1 to 1.
pub type Point = [f32; 3];

/// Bends 0..1 progress. Positive values start slowly, negative ones quickly.
pub(crate) fn bend(t: f32, amount: f32) -> f32 {
    let k = amount * 6.0;
    if k.abs() < 0.01 {
        t
    } else {
        (k * t).exp_m1() / k.exp_m1()
    }
}

impl LfoShape {
    pub fn from_points(points: &[Point]) -> Result<Box<Self>, String> {
        if points.len() < 2 || points.len() > 64 {
            return Err("an LFO shape has 2 to 64 points".into());
        }
        let inside = |v: f32| (0.0..=1.0).contains(&v);
        let ordered = points.windows(2).all(|pair| pair[0][0] <= pair[1][0]);
        if !ordered || !points.iter().all(|p| inside(p[0]) && inside(p[1])) {
            return Err("points need x from 0 to 1 in order, and y from 0 to 1".into());
        }
        let values = std::array::from_fn(|i| {
            let x = i as f32 / SHAPE_SIZE as f32;
            let next = points.iter().position(|p| p[0] > x);
            match next {
                Some(0) => points[0][1],
                None => points[points.len() - 1][1],
                Some(n) => {
                    let ([x0, y0, curve], [x1, y1, _]) = (points[n - 1], points[n]);
                    let curve = if curve.is_finite() { curve } else { 0.0 };
                    let t = (x - x0) / (x1 - x0);
                    y0 + (y1 - y0) * bend(t, curve.clamp(-1.0, 1.0))
                }
            }
        });
        Ok(Box::new(Self { values }))
    }

    /// `phase` is 0 to 1.
    pub(crate) fn sample(&self, phase: f32) -> f32 {
        let at = phase.clamp(0.0, 1.0) * SHAPE_SIZE as f32;
        let index = (at as usize).min(SHAPE_SIZE - 1);
        let t = at - index as f32;
        self.values[index] + (self.values[index + 1] - self.values[index]) * t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(src: &str, dst: &str) -> Route {
        Route {
            src: src.into(),
            dst: dst.into(),
            amount: 0.5,
            bipolar: false,
            via: None,
        }
    }

    #[test]
    fn any_source_can_reach_any_modulatable_parameter() {
        let modulatable: Vec<_> = layout()
            .params
            .iter()
            .filter(|p| p.desc.modulatable)
            .collect();
        for src in sources() {
            for part in modulatable.chunks(MAX_ROUTES) {
                let routes: Vec<_> = part.iter().map(|p| route(src, &p.id)).collect();
                let (table, warnings) = ModTable::build(&routes);
                assert!(warnings.is_empty(), "{warnings:?}");
                assert_eq!(table.routes.len(), part.len());
            }
        }
    }

    #[test]
    fn bad_routes_are_refused_with_a_reason() {
        let mut routes = vec![
            route("nothing", "master.gain"),
            route("lfo1", "nothing"),
            route("lfo1", "osc1.type"),
        ];
        routes.extend((0..=MAX_ROUTES).map(|_| route("lfo1", "master.gain")));
        let (table, warnings) = ModTable::build(&routes);
        assert_eq!(table.routes.len(), MAX_ROUTES);
        assert_eq!(warnings.len(), 4);
    }

    #[test]
    fn a_route_moves_the_knob_and_stops_at_the_ends() {
        let gain = layout().index_of("master.gain").unwrap();
        let base = layout().defaults();
        let mut values = vec![0.0; sources().len()];
        values[VELOCITY] = 1.0;
        let apply = |route: Route, values: &[f32]| {
            let (table, _) = ModTable::build(&[route]);
            let mut out = base.clone();
            table.apply(values, &base, &mut out);
            out[gain]
        };
        // The gain's range is 66 dB wide, so half of it is 33 dB, stopped at the top.
        assert_eq!(apply(route("velocity", "master.gain"), &values), 6.0);
        let down = Route {
            amount: -0.5,
            ..route("velocity", "master.gain")
        };
        assert!((apply(down, &values) + 39.0).abs() < 0.01);
        let via_silent = Route {
            via: Some("modwheel".into()),
            ..route("velocity", "master.gain")
        };
        assert!((apply(via_silent, &values) + 6.0).abs() < 0.01);
    }

    #[test]
    fn drawn_shapes_follow_their_points() {
        let shape =
            LfoShape::from_points(&[[0.0, 0.0, 0.0], [0.5, 1.0, 0.0], [1.0, 0.0, 0.0]]).unwrap();
        for (phase, value) in [(0.0, 0.0), (0.25, 0.5), (0.5, 1.0), (1.0, 0.0)] {
            assert!((shape.sample(phase) - value).abs() < 0.01, "{phase}");
        }
        for bad in [
            &[[0.0, 0.0, 0.0]][..],
            &[[1.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
            &[[0.0, f32::NAN, 0.0], [1.0, 0.0, 0.0]],
        ] {
            assert!(LfoShape::from_points(bad).is_err());
        }
    }
}
