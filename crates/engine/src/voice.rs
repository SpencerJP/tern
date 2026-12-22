//! One playing note: its oscillators and its volume envelope.

use tern_dsp::{LinearSmoother, Random};

use crate::{
    module::{BlockCtx, CHUNK, ModSource, Oscillator, ParamBlock},
    modules::basic_osc,
    params::{Layout, Slot},
    registry::Factory,
};

/// Time to reach a new velocity when a voice is reused, so stealing does not click.
const VELOCITY_MS: f32 = 2.0;

struct Osc {
    unit: Box<dyn Oscillator>,
    slot: &'static Slot,
}

struct Env {
    unit: Box<dyn ModSource>,
    slot: &'static Slot,
}

pub struct Voice {
    oscillators: Vec<Osc>,
    /// Envelope 1, which sets the volume.
    amp: Option<Env>,
    note: u8,
    held: bool,
    active: bool,
    velocity: LinearSmoother,
    age: u64,
}

fn block<'a>(slot: &Slot, start: &'a [f32], end: &'a [f32]) -> ParamBlock<'a> {
    let range = slot.first..slot.first + slot.module.params.len();
    ParamBlock {
        start: &start[range.clone()],
        end: &end[range],
    }
}

impl Voice {
    pub fn new(layout: &'static Layout) -> Self {
        let mut oscillators = Vec::new();
        let mut amp = None;
        for slot in &layout.slots {
            match slot.module.factory {
                Factory::Osc(build) => oscillators.push(Osc {
                    unit: build(),
                    slot,
                }),
                Factory::ModSource(build) if amp.is_none() => {
                    amp = Some(Env {
                        unit: build(),
                        slot,
                    });
                }
                _ => {}
            }
        }
        Self {
            oscillators,
            amp,
            note: 0,
            held: false,
            active: false,
            velocity: LinearSmoother::new(0.0),
            age: 0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f32) {
        self.velocity.prepare(sample_rate, VELOCITY_MS);
        if let Some(amp) = &mut self.amp {
            amp.unit.prepare(sample_rate);
        }
    }

    pub fn reset(&mut self) {
        self.active = false;
        self.held = false;
        if let Some(amp) = &mut self.amp {
            amp.unit.reset();
        }
    }

    pub fn note(&self) -> u8 {
        self.note
    }

    pub fn is_held(&self) -> bool {
        self.held
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn age(&self) -> u64 {
        self.age
    }

    pub fn start(
        &mut self,
        note: u8,
        velocity: f32,
        age: u64,
        params: &[LinearSmoother],
        random: &mut Random,
    ) {
        if self.active {
            // Stolen: keep the phases and the level, and move from there.
            self.velocity.set_target(velocity);
        } else {
            self.velocity.snap(velocity);
            for osc in &mut self.oscillators {
                let phase = params[osc.slot.first + basic_osc::PHASE].target();
                let spread = params[osc.slot.first + basic_osc::RANDOM].target();
                let phase = phase + spread * random.next_value();
                osc.unit.reset(phase / 100.0);
            }
        }
        self.note = note;
        self.age = age;
        self.held = true;
        self.active = true;
        if let Some(amp) = &mut self.amp {
            amp.unit.note_on();
        }
    }

    pub fn release(&mut self) {
        if !self.held {
            return;
        }
        self.held = false;
        if let Some(amp) = &mut self.amp {
            amp.unit.note_off();
        }
    }

    /// Adds this voice to the buffers, which hold at most `CHUNK` samples.
    pub fn render(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        start: &[f32],
        end: &[f32],
        sample_rate: f32,
    ) {
        let len = left.len();
        let mut volume = [0.0; CHUNK];
        let volume = &mut volume[..len];
        if let Some(amp) = &mut self.amp {
            amp.unit.process(volume, block(amp.slot, start, end));
        }
        for value in volume.iter_mut() {
            *value *= self.velocity.next_value();
        }

        let cx = BlockCtx {
            sample_rate,
            note: f32::from(self.note),
        };
        let mut samples = [0.0; CHUNK];
        let samples = &mut samples[..len];
        for osc in &mut self.oscillators {
            let params = block(osc.slot, start, end);
            let (on_from, on_to) = params.ramp(basic_osc::ON);
            if on_from == 0.0 && on_to == 0.0 {
                continue;
            }
            osc.unit.process(samples, params, &cx);
            let gains = |on: f32, level: f32, pan: f32| {
                let gain = on * level / 100.0;
                let pan = pan / 100.0;
                (gain * (1.0 - pan).min(1.0), gain * (1.0 + pan).min(1.0))
            };
            let (level_from, level_to) = params.ramp(basic_osc::LEVEL);
            let (pan_from, pan_to) = params.ramp(basic_osc::PAN);
            let from = gains(on_from, level_from, pan_from);
            let to = gains(on_to, level_to, pan_to);
            let step_left = (to.0 - from.0) / len as f32;
            let step_right = (to.1 - from.1) / len as f32;
            for i in 0..len {
                let value = samples[i] * volume[i];
                let t = (i + 1) as f32;
                left[i] += value * (from.0 + step_left * t);
                right[i] += value * (from.1 + step_right * t);
            }
        }

        if self.amp.as_ref().is_none_or(|amp| amp.unit.is_finished()) {
            self.active = false;
            self.held = false;
        }
    }
}
