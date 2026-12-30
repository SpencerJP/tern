//! The main oscillator: a wavetable with unison and a warp. Its `Basic` type reads a table of
//! classic shapes.

use tern_dsp::{FRAME, Random, Wavetable, note_to_hz};

use super::{
    tables::{self, tables},
    warps::{self, WARPS},
};
use crate::{
    module::{
        BlockCtx, CHUNK, Modulator, Oscillator, ParamBlock, both_ways, percent, pitch_param,
        route_param, shared_params, stepped,
    },
    params::{ParamDesc, Range, Unit},
    registry::{Factory, ModuleDesc, ModuleKind},
};

/// How many oscillators the synth has.
pub const SLOTS: usize = 3;
pub const MAX_UNISON: usize = 16;
/// Copies when lean: the middle and both sides.
const LEAN_UNISON: usize = 3;
/// The detune of the outermost copies at 100 %, in semitones.
const DETUNE_RANGE: f32 = 1.0;

// Positions in `PARAMS`, after the five every oscillator has.
const OCTAVE: usize = 5;
const SEMI: usize = 6;
const FINE: usize = 7;
const SHAPE: usize = 8;
const TYPE: usize = 9;
const TABLE: usize = 10;
const POSITION: usize = 11;
const UNISON: usize = 12;
const DETUNE: usize = 13;
const BLEND: usize = 14;
const WIDTH: usize = 15;
const WARP: usize = 16;
const AMOUNT: usize = 17;
const PITCH: usize = 19;
const FROM: usize = 20;

/// Where a warp that needs a modulator gets it. Only add at the end.
pub const SOURCES: &[&str] = &["Next Osc", "Prev Osc", "Noise", "Sub"];

pub const SHAPES: &[&str] = &["Sine", "Saw", "Square", "Triangle"];
/// `Imported` plays the wavetable loaded into the slot.
pub const TYPES: &[&str] = &["Basic", "Wavetable", "Imported"];

const SHARED: [ParamDesc; 5] = shared_params(0.0);

const PARAMS: &[ParamDesc] = &[
    SHARED[0],
    SHARED[1],
    SHARED[2],
    SHARED[3],
    SHARED[4],
    stepped("octave", "Octave", Range::Steps { min: -4, max: 4 }, 0.0),
    stepped("semi", "Semitones", Range::Steps { min: -12, max: 12 }, 0.0),
    both_ways("fine", "Fine", Unit::Cents),
    stepped("basic.shape", "Shape", Range::Choice(SHAPES), 1.0),
    stepped("type", "Type", Range::Choice(TYPES), 0.0),
    stepped("wt.table", "Table", Range::Choice(tables::NAMES), 0.0),
    percent("wt.position", "Position", 0.0),
    stepped(
        "unison",
        "Unison",
        Range::Steps {
            min: 1,
            max: MAX_UNISON as i32,
        },
        1.0,
    ),
    // Serum's default of 0.25, which is 2 x 0.25^2.5 semitones.
    percent("detune", "Detune", 6.25),
    percent("blend", "Blend", 75.0),
    percent("width", "Width", 100.0),
    stepped("warp", "Warp", Range::Choice(warps::NAMES), 0.0),
    percent("warp.amount", "Warp Amount", 0.0),
    route_param(),
    pitch_param(),
    stepped("warp.from", "Warp From", Range::Choice(SOURCES), 0.0),
];

pub static DESC: ModuleDesc = ModuleDesc {
    kind: ModuleKind::Osc,
    id: "osc",
    name: "Osc",
    slots: SLOTS,
    numbered: true,
    params: PARAMS,
    first_slot_defaults: &[("on", 1.0)],
    factory: Factory::Osc(|| Box::<Osc>::default()),
};

/// The most frames and points in a picture of a table.
pub const VIEW_FRAMES: usize = 32;
pub const VIEW_POINTS: usize = 128;

/// What an oscillator with these settings reads, thinned out enough to draw. Empty if it is set
/// to play an imported table, which `picture` is for. Not for the audio thread.
pub fn preview(kind: f32, shape: f32, table: f32) -> Vec<Vec<f32>> {
    let (table, only) = match kind as usize {
        0 => {
            let place = shape / (SHAPES.len() - 1) as f32;
            (Some(&tables().basic), Some(place))
        }
        1 => (tables().factory.get(table as usize), None),
        _ => (None, None),
    };
    table.map_or_else(Vec::new, |table| draw(table, only))
}

/// As `preview`, for an imported table.
pub fn picture(table: &Wavetable) -> Vec<Vec<f32>> {
    draw(table, None)
}

/// All of a table, or `only` the wave at one place.
fn draw(table: &Wavetable, only: Option<f32>) -> Vec<Vec<f32>> {
    let count = only.map_or(table.frames().min(VIEW_FRAMES), |_| 1);
    let reader = table.reader(1.0 / VIEW_POINTS as f32);
    (0..count)
        .map(|frame| {
            let position = only.unwrap_or(frame as f32 / (count.max(2) - 1) as f32);
            (0..VIEW_POINTS)
                .map(|i| reader.sample(i as f32 / VIEW_POINTS as f32, position))
                .collect()
        })
        .collect()
}

/// Every frame of the built-in wave these settings play, one after another, to start editing
/// from. Empty for an imported one. Not for the audio thread.
pub fn built_in(kind: f32, shape: f32, table: f32) -> Vec<f32> {
    let (found, only) = match kind as usize {
        0 => {
            let place = shape / (SHAPES.len() - 1) as f32;
            (Some(&tables().basic), Some(place))
        }
        1 => (tables().factory.get(table as usize), None),
        _ => (None, None),
    };
    let Some(found) = found else {
        return Vec::new();
    };
    let count = only.map_or(found.frames(), |_| 1);
    let reader = found.reader(1.0 / FRAME as f32);
    (0..count)
        .flat_map(|frame| {
            let position = only.unwrap_or(frame as f32 / (count.max(2) - 1) as f32);
            (0..FRAME).map(move |i| (i as f32 / FRAME as f32, position))
        })
        .map(|(phase, position)| reader.sample(phase, position))
        .collect()
}

#[derive(Default)]
struct Osc {
    /// One per unison copy, in cycles, 0..1.
    phases: [f32; MAX_UNISON],
}

/// One value per sample, moving from the chunk's start to its end.
fn ramp(params: ParamBlock, index: usize, len: usize) -> [f32; CHUNK] {
    let (from, to) = params.ramp(index);
    let step = (to - from) / len.max(1) as f32;
    std::array::from_fn(|i| (from + step * (i + 1) as f32) / 100.0)
}

/// Where copy `k` of `count` sits, from -1 to 1.
fn spread(k: usize, count: usize) -> f32 {
    if count < 2 {
        0.0
    } else {
        2.0 * k as f32 / (count - 1) as f32 - 1.0
    }
}

impl Oscillator for Osc {
    fn reset(&mut self, phase: f32, spread: f32, random: &mut Random) {
        for copy in &mut self.phases {
            *copy = (phase + spread * random.next_value()).rem_euclid(1.0);
        }
    }

    fn modulator(&self, params: ParamBlock) -> Option<Modulator> {
        let warp = WARPS.get(params.get(WARP) as usize)?;
        let from = match params.get(FROM) as usize {
            1 => Modulator::Previous,
            2 => Modulator::Module("noise"),
            3 => Modulator::Module("sub"),
            _ => Modulator::Next,
        };
        warp.needs_modulator().then_some(from)
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: ParamBlock, cx: &BlockCtx) {
        let len = left.len().min(right.len()).min(CHUNK);
        left.fill(0.0);
        right.fill(0.0);

        let amount = ramp(params, AMOUNT, len);
        let shape = params.get(SHAPE) / (SHAPES.len() - 1) as f32;
        let (table, position): (Option<&Wavetable>, _) = match params.get(TYPE) as usize {
            0 => (Some(&tables().basic), [shape; CHUNK]),
            1 => {
                let index = params.get(TABLE) as usize;
                (tables().factory.get(index), ramp(params, POSITION, len))
            }
            _ => (cx.imported, ramp(params, POSITION, len)),
        };
        let Some(table) = table else {
            return;
        };
        let warp = WARPS.get(params.get(WARP) as usize).copied();
        let mut warp = warp.unwrap_or(WARPS[0]);
        if warp.needs_modulator() && cx.modulator.iter().all(|m| *m == 0.0) {
            warp = WARPS[0];
        }
        let amount = &amount[..len];
        let loudest = amount.iter().fold(0.0f32, |most, a| most.max(*a));
        let rate = warp.rate(loudest);

        let most = if cx.lean { LEAN_UNISON } else { MAX_UNISON };
        let count = (params.get(UNISON) as usize).clamp(1, most);
        let detune = params.get(DETUNE) / 100.0 * DETUNE_RANGE;
        let blend = params.get(BLEND) / 100.0;
        let width = params.get(WIDTH) / 100.0;
        // The one or two copies nearest the middle are at full level.
        let middle = 1.0 / (count.max(2) - 1) as f32 + 1e-4;
        let weight = |x: f32| if x.abs() <= middle { 1.0 } else { blend };
        let power: f32 = (0..count).map(|k| weight(spread(k, count)).powi(2)).sum();
        let level = 1.0 / power.sqrt();

        let note = cx.note
            + 12.0 * params.get(OCTAVE)
            + params.get(SEMI)
            + params.get(FINE) / 100.0
            + params.get(PITCH);

        for (k, phase) in self.phases.iter_mut().take(count).enumerate() {
            let x = spread(k, count);
            // Above about 0.45 cycles per sample there is nothing left to play.
            let step = (note_to_hz(note + x * detune) / cx.sample_rate).min(0.45);
            let reader = table.reader((step * rate).min(0.45));
            let mut phases = [0.0; CHUNK];
            for value in &mut phases[..len] {
                *value = *phase;
                *phase += step;
                *phase -= phase.floor();
            }
            warp.phases(&mut phases[..len], amount, cx.modulator);
            let mut samples = [0.0; CHUNK];
            reader.render(&phases[..len], &position[..len], &mut samples[..len]);
            warp.samples(&mut samples[..len], amount, cx.modulator);
            let pan = x * width;
            let gain = weight(x) * level;
            let to_left = gain * (1.0 - pan).min(1.0);
            let to_right = gain * (1.0 + pan).min(1.0);
            for i in 0..len {
                left[i] += samples[i] * to_left;
                right[i] += samples[i] * to_right;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_a_table_follows_the_settings() {
        let saw = preview(0.0, 1.0, 0.0);
        assert_eq!((saw.len(), saw[0].len()), (1, VIEW_POINTS));
        assert!(saw[0][VIEW_POINTS / 4] < -0.3 && saw[0][3 * VIEW_POINTS / 4] > 0.3);
        let organ = preview(1.0, 0.0, 4.0);
        assert!(organ.len() > 1 && organ.len() <= VIEW_FRAMES);
        assert_ne!(organ[0], organ[organ.len() - 1]);
        assert!(preview(2.0, 0.0, 0.0).is_empty());
    }
}
