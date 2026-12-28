//! The effects, in the user's order. The rack does what every effect needs the same way: on and
//! off without a click, dry/wet mix, and a short dip while the order changes.

use crate::{
    module::{CHUNK, Effect, FX_MIX, FX_ON, FxCtx, ParamBlock},
    params::layout,
    registry::Factory,
};

pub const MAX_EFFECTS: usize = 16;
/// How long the dip around a change of order takes, each way.
const FADE_SECONDS: f32 = 0.004;
/// Below this, -120 dB, the effects' output counts as silence.
const SILENT: f32 = 1e-6;
/// How long there must be silence, in and out, before the effects stop running. Longer than the
/// longest wait between a delay's echoes.
const SLEEP_AFTER_SECONDS: f32 = 5.0;

struct Info {
    /// Such as `distortion`.
    name: &'static str,
    first: usize,
    len: usize,
    make: fn() -> Box<dyn Effect>,
}

/// Every effect, in the order a new patch runs them.
fn effects() -> Vec<Info> {
    let mut found: Vec<(u8, Info)> = layout()
        .slots
        .iter()
        .filter_map(|slot| match slot.module.factory {
            Factory::Effect(make, place) => Some((
                place,
                Info {
                    name: slot.prefix.strip_prefix("fx.").unwrap_or(&slot.prefix),
                    first: slot.first,
                    len: slot.module.params.len(),
                    make,
                },
            )),
            _ => None,
        })
        .collect();
    found.sort_by_key(|(place, info)| (*place, info.name));
    found.into_iter().map(|(_, info)| info).collect()
}

/// Which effect runs when. Copied to the audio thread as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FxOrder {
    slots: [u8; MAX_EFFECTS],
    len: usize,
}

impl Default for FxOrder {
    fn default() -> Self {
        Self::from_names::<&str>(&[]).0
    }
}

impl FxOrder {
    /// The order a new patch has.
    pub fn names_by_default() -> Vec<&'static str> {
        effects().into_iter().map(|e| e.name).collect()
    }

    /// The named effects first, then any others, with a warning for each name that is unknown or
    /// repeated.
    pub fn from_names<S: AsRef<str>>(names: &[S]) -> (Self, Vec<String>) {
        let known = Self::names_by_default();
        let (mut order, mut warnings) = (Vec::new(), Vec::new());
        for name in names {
            let name = name.as_ref();
            match known.iter().position(|k| *k == name) {
                Some(i) if !order.contains(&i) => order.push(i),
                Some(_) => warnings.push(format!("effect \"{name}\" is listed twice")),
                None => warnings.push(format!("there is no effect \"{name}\"")),
            }
        }
        for i in 0..known.len() {
            if !order.contains(&i) {
                order.push(i);
            }
        }
        let mut slots = [0; MAX_EFFECTS];
        let len = order.len().min(MAX_EFFECTS);
        for (slot, i) in slots.iter_mut().zip(order) {
            *slot = i as u8;
        }
        (Self { slots, len }, warnings)
    }

    pub fn names(&self) -> Vec<&'static str> {
        let known = Self::names_by_default();
        let order = self.slots[..self.len].iter();
        order
            .filter_map(|i| known.get(usize::from(*i)).copied())
            .collect()
    }
}

struct Unit {
    first: usize,
    len: usize,
    effect: Box<dyn Effect>,
    /// Has sound inside it that must be cleared before it is used again.
    used: bool,
}

pub(crate) struct Rack {
    units: Vec<Unit>,
    order: FxOrder,
    next: Option<FxOrder>,
    /// 1 normally; dips to 0 to change the order.
    fade: f32,
    fade_step: f32,
    sample_rate: f32,
    /// Parameter values at the start and end of the chunk, with modulation.
    start: Vec<f32>,
    end: Vec<f32>,
    /// What modulation adds, in real units. Kept when the last voice ends, for the tails.
    offsets: Vec<f32>,
    fresh: bool,
    /// Samples since anything went in or came out.
    quiet: usize,
}

impl Rack {
    pub fn new() -> Self {
        let defaults = layout().defaults();
        Self {
            units: effects()
                .into_iter()
                .map(|info| Unit {
                    first: info.first,
                    len: info.len,
                    effect: (info.make)(),
                    used: false,
                })
                .collect(),
            order: FxOrder::default(),
            next: None,
            fade: 1.0,
            fade_step: 0.0,
            sample_rate: 48_000.0,
            start: defaults.clone(),
            end: defaults.clone(),
            offsets: vec![0.0; defaults.len()],
            fresh: true,
            quiet: 0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.fade_step = 1.0 / (FADE_SECONDS * sample_rate).max(1.0);
        for unit in &mut self.units {
            unit.effect.prepare(sample_rate);
        }
    }

    pub fn reset(&mut self) {
        for unit in &mut self.units {
            unit.effect.reset();
            unit.used = false;
        }
        self.order = self.next.take().unwrap_or(self.order);
        self.fade = 1.0;
        self.offsets.fill(0.0);
        self.fresh = true;
        self.quiet = 0;
    }

    /// Whether the effects have nothing left to say, so silence in is silence out.
    pub fn asleep(&self) -> bool {
        self.quiet as f32 >= SLEEP_AFTER_SECONDS * self.sample_rate
    }

    /// Asleep, and with no new order to take on.
    pub fn resting(&self) -> bool {
        self.asleep() && self.next.is_none()
    }

    pub fn forget_modulation(&mut self) {
        self.offsets.fill(0.0);
    }

    pub fn set_order(&mut self, order: FxOrder) {
        self.next = (order != self.order).then_some(order);
    }

    /// Takes on a voice's modulation: what it adds to each effect parameter.
    pub fn follow(&mut self, offset: impl Fn(usize) -> f32) {
        for unit in &self.units {
            let slots = self.offsets.iter_mut().enumerate();
            for (i, slot) in slots.skip(unit.first).take(unit.len) {
                *slot = offset(i);
            }
        }
    }

    /// How long the effects that are on may ring after the notes end.
    pub fn tail_seconds(&self, values: &[f32]) -> f32 {
        self.units
            .iter()
            .filter(|u| values[u.first + FX_ON] >= 0.5)
            .map(|u| {
                let slice = &values[u.first..u.first + u.len];
                u.effect.tail_seconds(ParamBlock {
                    start: slice,
                    end: slice,
                })
            })
            .sum()
    }

    /// `left` and `right` are at most `CHUNK` long. `base` is the unmodulated values.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], base: &[f32], tempo: f32) {
        let len = left.len().min(right.len()).min(CHUNK);
        let (left, right) = (&mut left[..len], &mut right[..len]);
        let params = &layout().params;
        for unit in &self.units {
            for i in unit.first..unit.first + unit.len {
                // Rounding only what modulation moved: `on` is a switch that must ramp.
                let value = match self.offsets[i] {
                    0.0 => base[i],
                    offset => params[i].desc.range.clamp(base[i] + offset),
                };
                self.start[i] = if self.fresh { value } else { self.end[i] };
                self.end[i] = value;
            }
        }
        self.fresh = false;

        // Running effects on silence is not free: in a browser, where tiny numbers cannot be
        // flushed to zero, it can cost more than playing.
        let silent_in = left.iter().chain(right.iter()).all(|s| *s == 0.0);
        if silent_in && self.resting() {
            return;
        }

        let cx = FxCtx {
            sample_rate: self.sample_rate,
            tempo,
        };
        for &index in &self.order.slots[..self.order.len] {
            let Some(unit) = self.units.get_mut(usize::from(index)) else {
                continue;
            };
            let range = unit.first..unit.first + unit.len;
            let (start, end) = (&self.start[range.clone()], &self.end[range]);
            let wet = |v: &[f32]| v[FX_ON] * v[FX_MIX] / 100.0;
            if start[FX_ON] == 0.0 && end[FX_ON] == 0.0 {
                if std::mem::take(&mut unit.used) {
                    unit.effect.reset();
                }
                continue;
            }
            unit.used = true;
            let (mut dry_left, mut dry_right) = ([0.0; CHUNK], [0.0; CHUNK]);
            dry_left[..len].copy_from_slice(left);
            dry_right[..len].copy_from_slice(right);
            unit.effect
                .process(left, right, ParamBlock { start, end }, &cx);
            // A broken effect must not take the rest of the sound with it.
            if !left.iter().chain(right.iter()).all(|s| s.is_finite()) {
                unit.effect.reset();
                left.copy_from_slice(&dry_left[..len]);
                right.copy_from_slice(&dry_right[..len]);
                continue;
            }
            let (from, to) = (wet(start), wet(end));
            for (out, dry) in [(&mut *left, &dry_left), (&mut *right, &dry_right)] {
                for (i, sample) in out.iter_mut().enumerate() {
                    let amount = from + (to - from) * (i + 1) as f32 / len as f32;
                    *sample = dry[i] + (*sample - dry[i]) * amount;
                }
            }
        }

        let silent_out = left.iter().chain(right.iter()).all(|s| s.abs() < SILENT);
        self.quiet = match silent_in && silent_out {
            true => self.quiet.saturating_add(len),
            false => 0,
        };

        if self.next.is_none() && self.fade >= 1.0 {
            return;
        }
        for i in 0..len {
            let step = if self.next.is_some() {
                -self.fade_step
            } else {
                self.fade_step
            };
            self.fade = (self.fade + step).clamp(0.0, 1.0);
            left[i] *= self.fade;
            right[i] *= self.fade;
        }
        if self.fade <= 0.0 {
            self.order = self.next.take().unwrap_or(self.order);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// Runs `seconds` of input, silent but for a click at the start if `click`, and returns the
    /// loudest sample of the last tenth of a second.
    fn run(rack: &mut Rack, values: &[f32], seconds: f32, click: bool) -> f32 {
        let total = (seconds * RATE) as usize;
        let mut peak = 0.0f32;
        for start in (0..total).step_by(CHUNK) {
            let (mut left, mut right) = ([0.0; CHUNK], [0.0; CHUNK]);
            if click && start == 0 {
                (left[0], right[0]) = (1.0, 1.0);
            }
            rack.process(&mut left, &mut right, values, 120.0);
            if start + 4800 >= total {
                peak = left.iter().fold(peak, |p, s| p.max(s.abs()));
            }
        }
        peak
    }

    #[test]
    fn sleeps_only_once_the_tails_are_over() {
        let mut values = layout().defaults();
        let mut set = |id: &str, value: f32| values[layout().index_of(id).unwrap()] = value;
        set("fx.delay.on", 1.0);
        set("fx.delay.sync", 0.0);
        set("fx.delay.time", 2.0);
        set("fx.delay.feedback", 50.0);
        let mut rack = Rack::new();
        rack.prepare(RATE);

        // The second echo of a long delay comes after seconds of silence.
        assert!(
            run(&mut rack, &values, 4.05, true) > 0.01,
            "an echo was cut"
        );
        assert!(!rack.asleep());
        run(&mut rack, &values, 60.0, false);
        assert!(rack.asleep());
        assert!(run(&mut rack, &values, 4.05, true) > 0.01, "did not wake");
    }
}
