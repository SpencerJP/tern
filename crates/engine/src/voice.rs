//! One playing note: its sound sources, filters and modulation sources.

use tern_dsp::{LinearSmoother, Random, Wavetable};

use crate::{
    Position, Sample,
    modulation::{self, LfoShape, ModTable},
    module::{
        BlockCtx, CHUNK, LEVEL, ModSource, Modulator, ON, Oscillator, PAN, PHASE, ParamBlock,
        Playhead, RANDOM, SourceCtx, VoiceFilter,
    },
    modules::{filter, master},
    params::{Layout, Slot},
    registry::Factory,
};

/// Time to reach a new velocity when a voice is reused, so stealing does not click.
const VELOCITY_MS: f32 = 2.0;

struct Osc {
    unit: Box<dyn Oscillator>,
    slot: &'static Slot,
    /// Where its `route` parameter is.
    route: usize,
}

struct Filtered {
    unit: Box<dyn VoiceFilter>,
    slot: &'static Slot,
}

struct Source {
    /// `None` for a plain knob, such as a macro.
    unit: Option<Box<dyn ModSource>>,
    slot: &'static Slot,
    /// Its place in `modulation::sources()`.
    index: usize,
}

/// What every voice reads during one chunk.
pub struct Chunk<'a> {
    /// Unmodulated parameter values at the start and end.
    pub start: &'a [f32],
    pub end: &'a [f32],
    pub sample_rate: f32,
    pub imported: &'a [Option<Box<Wavetable>>],
    pub sample: Option<&'a Sample>,
    pub mods: &'a ModTable,
    pub shapes: &'a [Option<Box<LfoShape>>],
    pub tempo: f32,
    pub clock: u64,
    pub position: Option<Position>,
    pub modwheel: f32,
    /// The pitch wheel, -1 to 1.
    pub bend: f32,
    pub aftertouch: f32,
    pub lean: bool,
}

pub struct Voice {
    oscillators: Vec<Osc>,
    filters: Vec<Filtered>,
    /// What each oscillator last put out, in mono, for the others to be modulated by.
    heard: Vec<[f32; CHUNK]>,
    /// The first one that makes a signal is envelope 1, which sets the volume.
    sources: Vec<Source>,
    /// The latest value of each modulation source.
    values: Vec<f32>,
    /// This voice's parameter values, with its modulation applied.
    start: Vec<f32>,
    end: Vec<f32>,
    /// Where modulated parameters ended the last chunk.
    previous: Vec<f32>,
    /// No chunk has been rendered since `previous` stopped being true.
    fresh: bool,
    note: u8,
    /// In semitones, on its way to `note` while gliding.
    pitch: f32,
    glide_from: f32,
    glide_done: f32,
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

/// A stereo bus for one chunk.
pub type Bus = [[f32; CHUNK]; 2];

impl Voice {
    pub fn new(layout: &'static Layout) -> Self {
        let (mut oscillators, mut filters, mut sources) = (Vec::new(), Vec::new(), Vec::new());
        let names = modulation::sources();
        for slot in &layout.slots {
            let index = names.iter().position(|name| *name == slot.prefix);
            match slot.module.factory {
                Factory::Osc(build) => oscillators.push(Osc {
                    unit: build(),
                    slot,
                    route: slot
                        .module
                        .params
                        .iter()
                        .position(|p| p.id == "route")
                        .unwrap_or(0),
                }),
                Factory::Filter(build) => filters.push(Filtered {
                    unit: build(),
                    slot,
                }),
                Factory::ModSource(build) => sources.push(Source {
                    unit: Some(build()),
                    slot,
                    index: index.unwrap_or(0),
                }),
                Factory::Control => sources.push(Source {
                    unit: None,
                    slot,
                    index: index.unwrap_or(0),
                }),
                // Effects run on the mix of all voices, not per voice.
                Factory::Effect(..) | Factory::None => {}
            }
        }
        let defaults = layout.defaults();
        Self {
            heard: vec![[0.0; CHUNK]; oscillators.len()],
            oscillators,
            filters,
            sources,
            values: vec![0.0; names.len()],
            start: defaults.clone(),
            end: defaults.clone(),
            previous: defaults,
            fresh: true,
            note: 0,
            pitch: 0.0,
            glide_from: 0.0,
            glide_done: 1.0,
            held: false,
            active: false,
            velocity: LinearSmoother::new(0.0),
            age: 0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f32) {
        self.velocity.prepare(sample_rate, VELOCITY_MS);
        for filter in &mut self.filters {
            filter.unit.prepare(sample_rate);
        }
        for unit in self.sources.iter_mut().filter_map(|s| s.unit.as_mut()) {
            unit.prepare(sample_rate);
        }
    }

    pub fn reset(&mut self) {
        self.active = false;
        self.held = false;
        self.fresh = true;
        for unit in self.sources.iter_mut().filter_map(|s| s.unit.as_mut()) {
            unit.reset();
        }
    }

    /// The routes changed, so there is nothing to ramp from.
    pub fn refresh(&mut self) {
        self.fresh = true;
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

    /// This voice's value of a parameter, with its modulation.
    pub fn param(&self, index: usize) -> f32 {
        self.end[index]
    }

    /// Where each modulation source that is running has got to, with its place in
    /// `modulation::sources()`. `used` is a bit for each source a route takes from. Real-time safe.
    pub fn playheads(&self, used: u64, mut found: impl FnMut(usize, Playhead)) {
        let mut amp = true;
        for source in &self.sources {
            let Some(unit) = &source.unit else {
                continue;
            };
            // As in `modulate`: the rest stand still, so have nothing true to show.
            let is_amp = std::mem::replace(&mut amp, false);
            if !is_amp && used & (1 << source.index) == 0 {
                continue;
            }
            if let Some(at) = unit.playhead() {
                found(source.index, at);
            }
        }
    }

    /// `glide_from` is the pitch to slide from, if any.
    pub fn start(
        &mut self,
        note: u8,
        velocity: f32,
        glide_from: Option<f32>,
        age: u64,
        params: &[LinearSmoother],
        random: &mut Random,
    ) {
        if self.active {
            // Stolen: keep the phases and the level, and move from there.
            self.velocity.set_target(velocity);
        } else {
            self.velocity.snap(velocity);
            self.fresh = true;
            self.heard.fill([0.0; CHUNK]);
            for osc in &mut self.oscillators {
                let phase = params[osc.slot.first + PHASE].target();
                let spread = params[osc.slot.first + RANDOM].target();
                osc.unit.reset(phase / 100.0, spread / 100.0, random);
            }
            for filter in &mut self.filters {
                filter.unit.reset();
            }
            for unit in self.sources.iter_mut().filter_map(|s| s.unit.as_mut()) {
                unit.reset();
            }
        }
        self.note = note;
        self.glide_from = glide_from.unwrap_or(f32::from(note));
        self.pitch = self.glide_from;
        self.glide_done = 0.0;
        self.age = age;
        self.held = true;
        self.active = true;
        self.trigger();
    }

    /// Moves a held voice to another note, gliding from where it is.
    pub fn retarget(&mut self, note: u8, velocity: f32, retrigger: bool) {
        self.glide_from = self.pitch;
        self.glide_done = 0.0;
        self.note = note;
        if retrigger {
            self.velocity.set_target(velocity);
            self.trigger();
        }
    }

    fn trigger(&mut self) {
        for unit in self.sources.iter_mut().filter_map(|s| s.unit.as_mut()) {
            unit.note_on();
        }
    }

    pub fn release(&mut self) {
        if !self.held {
            return;
        }
        self.held = false;
        for unit in self.sources.iter_mut().filter_map(|s| s.unit.as_mut()) {
            unit.note_off();
        }
    }

    /// Runs the modulation sources and works out this chunk's parameter values. Fills `volume`
    /// with envelope 1.
    fn modulate(&mut self, volume: &mut [f32], chunk: &Chunk) {
        self.start.copy_from_slice(chunk.start);
        self.end.copy_from_slice(chunk.end);
        // Sources that are themselves modulated carry on from the last chunk.
        if !self.fresh {
            for dst in chunk.mods.destinations() {
                self.start[dst] = self.previous[dst];
                self.end[dst] = self.previous[dst];
            }
        }

        self.values[modulation::VELOCITY] = self.velocity.target();
        self.values[modulation::NOTE] = self.pitch / 127.0;
        self.values[modulation::MODWHEEL] = chunk.modwheel;
        self.values[modulation::AFTERTOUCH] = chunk.aftertouch;
        let mut amp = true;
        for source in &mut self.sources {
            let index = source.index;
            let Some(unit) = &mut source.unit else {
                self.values[index] = self.end[source.slot.first] / 100.0;
                continue;
            };
            let is_amp = std::mem::replace(&mut amp, false);
            if !is_amp && chunk.mods.used & (1 << index) == 0 {
                continue;
            }
            let mut out = [0.0; CHUNK];
            let out = &mut out[..volume.len()];
            let cx = SourceCtx {
                tempo: chunk.tempo,
                clock: chunk.clock,
                position: chunk.position,
                shape: chunk.shapes.get(index).and_then(Option::as_deref),
            };
            unit.process(out, block(source.slot, &self.start, &self.end), &cx);
            self.values[index] = out.last().copied().unwrap_or(0.0);
            if is_amp {
                volume.copy_from_slice(out);
            }
        }

        chunk.mods.apply(&self.values, chunk.end, &mut self.end);
        for dst in chunk.mods.destinations() {
            self.start[dst] = if self.fresh {
                self.end[dst]
            } else {
                self.previous[dst]
            };
            self.previous[dst] = self.end[dst];
        }
        self.fresh = false;
    }

    fn glide(&mut self, len: usize, sample_rate: f32) {
        if self.glide_done < 1.0 {
            let samples = self.end[master::GLIDE] * sample_rate;
            self.glide_done = if samples >= 1.0 {
                (self.glide_done + len as f32 / samples).min(1.0)
            } else {
                1.0
            };
        }
        let to = f32::from(self.note);
        self.pitch = to + (self.glide_from - to) * (1.0 - self.glide_done);
    }

    /// Adds this voice to the buffers, which hold at most `CHUNK` samples. `dry` is for what
    /// goes round the effects.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32], dry: &mut Bus, chunk: &Chunk) {
        let len = left.len();
        let mut volume = [0.0; CHUNK];
        let volume = &mut volume[..len];
        self.modulate(volume, chunk);
        let sensitivity = self.end[master::VELOCITY] / 100.0;
        for value in volume.iter_mut() {
            *value *= 1.0 - sensitivity * (1.0 - self.velocity.next_value());
        }
        self.glide(len, chunk.sample_rate);

        // What goes into each filter, and what goes past them.
        let mut into: [Bus; 2] = [[[0.0; CHUNK]; 2]; 2];
        let mut direct: Bus = [[0.0; CHUNK]; 2];
        let mut past: Bus = [[0.0; CHUNK]; 2];
        self.sound(len, chunk, &mut into, &mut direct, &mut past);

        let series = self.end[master::ROUTING] >= 0.5;
        for (number, filter) in self.filters.iter_mut().enumerate().take(into.len()) {
            let params = block(filter.slot, &self.start, &self.end);
            let (from, to) = params.ramp(filter::ON);
            if from != 0.0 || to != 0.0 {
                let [l, r] = &mut into[number];
                filter.unit.process(&mut l[..len], &mut r[..len], params);
            }
            let output = into[number];
            let target = if series && number == 0 {
                &mut into[1]
            } else {
                &mut direct
            };
            for (to, from) in target.iter_mut().zip(&output) {
                for (to, from) in to.iter_mut().zip(from).take(len) {
                    *to += from;
                }
            }
        }

        for i in 0..len {
            left[i] += direct[0][i] * volume[i];
            right[i] += direct[1][i] * volume[i];
            dry[0][i] += past[0][i] * volume[i];
            dry[1][i] += past[1][i] * volume[i];
        }

        let amp = self.sources.iter().find_map(|s| s.unit.as_ref());
        if amp.is_none_or(|unit| unit.is_finished()) {
            self.active = false;
            self.held = false;
        }
    }

    /// Which oscillator slot modulates this one.
    fn source_of(&self, index: usize) -> Option<usize> {
        let osc = self.oscillators.get(index)?;
        let kind = osc.slot.module.id;
        let same = |at: usize| {
            let other = self.oscillators.get(at)?;
            (other.slot.module.id == kind).then_some(at)
        };
        match osc
            .unit
            .modulator(block(osc.slot, &self.start, &self.end))?
        {
            Modulator::Next => same(index + 1),
            Modulator::Previous => same(index.checked_sub(1)?),
            Modulator::Module(id) => {
                let mut slots = self.oscillators.iter();
                slots.position(|o| o.slot.module.id == id && id != kind)
            }
        }
    }

    /// Runs the oscillators, sub and noise into the buses their routes name.
    fn sound(
        &mut self,
        len: usize,
        chunk: &Chunk,
        into: &mut [Bus; 2],
        direct: &mut Bus,
        past: &mut Bus,
    ) {
        let mut samples = [[0.0; CHUNK]; 2];
        // Each one after whatever modulates it, and otherwise last to first. Where they modulate
        // each other, one of them hears the other's previous chunk.
        let mut done = 0u32;
        for _ in 0..self.oscillators.len() {
            let waiting = |index: &usize| done & (1 << index) == 0;
            let ready = |index: &usize| {
                self.source_of(*index)
                    .is_none_or(|source| !waiting(&source))
            };
            let all = (0..self.oscillators.len()).rev().filter(waiting);
            let Some(index) = all.clone().find(ready).or_else(|| all.clone().next()) else {
                break;
            };
            done |= 1 << index;
            let source = self.source_of(index);
            let modulator = source
                .and_then(|source| self.heard.get(source).copied())
                .unwrap_or([0.0; CHUNK]);
            let (Some(osc), Some(heard)) =
                (self.oscillators.get_mut(index), self.heard.get_mut(index))
            else {
                continue;
            };
            *heard = [0.0; CHUNK];

            let params = block(osc.slot, &self.start, &self.end);
            let (on_from, on_to) = params.ramp(ON);
            if on_from == 0.0 && on_to == 0.0 {
                continue;
            }
            // The wheel's two ends each have their own distance, in semitones.
            let range = if chunk.bend >= 0.0 {
                self.end[master::BEND_UP]
            } else {
                -self.end[master::BEND_DOWN]
            };
            let cx = BlockCtx {
                sample_rate: chunk.sample_rate,
                note: self.pitch + chunk.bend * range,
                modulator: &modulator[..len],
                // Numbered slots come first in the list, so this is the slot's number.
                imported: chunk.imported.get(index).and_then(Option::as_deref),
                sample: chunk.sample,
                lean: chunk.lean,
            };
            let [from_left, from_right] = &mut samples;
            osc.unit
                .process(&mut from_left[..len], &mut from_right[..len], params, &cx);
            for i in 0..len {
                heard[i] = 0.5 * (from_left[i] + from_right[i]);
            }
            let gains = |on: f32, level: f32, pan: f32| {
                let gain = on * level / 100.0;
                let pan = pan / 100.0;
                (gain * (1.0 - pan).min(1.0), gain * (1.0 + pan).min(1.0))
            };
            let (level_from, level_to) = params.ramp(LEVEL);
            let (pan_from, pan_to) = params.ramp(PAN);
            let from = gains(on_from, level_from, pan_from);
            let to = gains(on_to, level_to, pan_to);
            let step_left = (to.0 - from.0) / len as f32;
            let step_right = (to.1 - from.1) / len as f32;
            for i in 0..len {
                let t = (i + 1) as f32;
                from_left[i] *= from.0 + step_left * t;
                from_right[i] *= from.1 + step_right * t;
            }
            let send = |bus: &mut Bus, level: f32| {
                for i in 0..len {
                    bus[0][i] += from_left[i] * level;
                    bus[1][i] += from_right[i] * level;
                }
            };
            let [first, second] = into;
            match params.get(osc.route) as usize {
                0 => send(first, 1.0),
                1 => send(second, 1.0),
                // Half to each, so that with both filters off it is as loud as before.
                2 => {
                    send(first, 0.5);
                    send(second, 0.5);
                }
                3 => send(direct, 1.0),
                _ => send(past, 1.0),
            }
        }
    }
}
