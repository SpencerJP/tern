//! The effects that a track's sound goes through, in the song's order, before its volume.
//!
//! Effects can be added, moved and taken out while it sounds. That dips it for a moment, as a cut in
//! an effect's sound would click. Turning a knob only ever moves that knob.

use tern_dsp::LinearSmoother;
use tern_engine::{CHUNK, FxCtx, FxUnit, Range, registry::ModuleDesc};
use tern_song::{Effect, FX, Id};

/// How long the dip takes, each way.
const FADE_SECONDS: f32 = 0.004;
/// Below this, -120 dB, what comes out counts as silence.
const SILENT: f32 = 1e-6;
/// How long there must be silence, in and out, before the effects stop running. Longer than the
/// longest wait between a delay's echoes.
const SLEEP_AFTER_SECONDS: f32 = 5.0;
/// Room for what automation does in a block. Past that, which would take a dozen lanes in a block of
/// a thousand samples, a move comes early.
const MOVES: usize = 1024;
/// The place of `on` in the parameters of every effect. The song has it apart from the others.
const ON: usize = 0;

/// A parameter, and the value that whoever sets it by hand gave it.
struct Knob {
    now: LinearSmoother,
    hand: f32,
    /// Automation has it.
    led: bool,
}

struct Unit {
    id: Id,
    desc: &'static ModuleDesc,
    /// None until it is made, which takes long enough to be heard as a gap.
    effect: Option<FxUnit>,
    knobs: Vec<Knob>,
    /// The values at either end of a chunk.
    start: Vec<f32>,
    end: Vec<f32>,
}

/// Something that happens in the middle of a block.
#[derive(Clone, Copy)]
enum Move {
    Knob {
        effect: Id,
        param: usize,
        value: f32,
        samples: u32,
    },
    Tempo(f32),
}

pub struct Chain {
    rate: f32,
    /// In no order, and for a while with some that the song no longer has.
    units: Vec<Unit>,
    /// What the song has, but for what this version cannot make.
    wanted: Vec<Id>,
    /// What is heard, and what is to be after the dip.
    order: Vec<Id>,
    next: Option<Vec<Id>>,
    /// What was heard before the last dip, until there is time to free it.
    spent: Vec<Id>,
    /// 1, or on its way to 0 and back.
    fade: f32,
    /// Samples since anything went in or came out.
    quiet: usize,
    tempo: f32,
    /// What is to happen in this block, and at which of its samples, by time.
    moves: Vec<(usize, Move)>,
}

/// An effect of the song as this version has it.
fn known(effect: &Effect) -> Option<&'static ModuleDesc> {
    (effect.kind == FX).then(|| FxUnit::describe(&effect.effect))?
}

/// The values of all its parameters, in the order of its description.
fn values(effect: &Effect, desc: &'static ModuleDesc) -> impl Iterator<Item = f32> {
    desc.params.iter().enumerate().map(|(i, param)| {
        let value = match i {
            ON => f32::from(effect.on),
            _ => *effect.params.get(param.id).unwrap_or(&param.default),
        };
        param.range.clamp(value)
    })
}

impl Unit {
    fn new(effect: &Effect, desc: &'static ModuleDesc, rate: f32) -> Self {
        let knobs = desc.params.iter().zip(values(effect, desc));
        let knobs: Vec<Knob> = knobs
            .map(|(param, hand)| {
                let mut now = LinearSmoother::new(hand);
                now.prepare(rate, param.smoothing_ms);
                Knob {
                    now,
                    hand,
                    led: false,
                }
            })
            .collect();
        Self {
            id: effect.id,
            desc,
            effect: None,
            start: vec![0.0; knobs.len()],
            end: vec![0.0; knobs.len()],
            knobs,
        }
    }

    /// Has a knob go to where it was set by hand.
    fn settle(&mut self, param: usize) {
        if let (Some(knob), Some(desc)) = (self.knobs.get_mut(param), self.desc.params.get(param)) {
            if desc.smoothing_ms > 0.0 {
                knob.now.set_target(knob.hand);
            } else {
                knob.now.snap(knob.hand);
            }
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], cx: &FxCtx) {
        let ends = self.start.iter_mut().zip(&mut self.end);
        for ((start, end), knob) in ends.zip(&mut self.knobs) {
            *start = knob.now.current();
            *end = knob.now.advance(left.len() as u32);
        }
        if let Some(effect) = &mut self.effect {
            effect.process(left, right, [&self.start, &self.end], cx);
        }
    }
}

impl Chain {
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            units: Vec::new(),
            wanted: Vec::new(),
            order: Vec::new(),
            next: None,
            spent: Vec::new(),
            fade: 1.0,
            quiet: usize::MAX,
            tempo: 120.0,
            moves: Vec::new(),
        }
    }

    /// Takes on what the song has now. Returns what will not sound as it should, and the knobs that
    /// were turned: whoever did that takes them from automation. New effects are left for
    /// `build_next`. This allocates, so not while rendering.
    pub fn change(&mut self, effects: &[Effect]) -> (Vec<String>, Vec<(Id, usize)>) {
        let (mut warnings, mut turned) = (Vec::new(), Vec::new());
        self.wanted.clear();
        for effect in effects {
            let Some(desc) = known(effect) else {
                // The song has said so of another kind.
                if effect.kind == FX {
                    warnings.push(format!("there is no effect \"{}\"", effect.effect));
                }
                continue;
            };
            self.wanted.push(effect.id);
            let Some(unit) = self.units.iter_mut().find(|u| u.id == effect.id) else {
                self.units.push(Unit::new(effect, desc, self.rate));
                continue;
            };
            for (param, value) in values(effect, desc).enumerate() {
                let Some(knob) = unit.knobs.get_mut(param).filter(|k| k.hand != value) else {
                    continue;
                };
                knob.hand = value;
                turned.push((effect.id, param));
                if !knob.led {
                    unit.settle(param);
                }
            }
        }
        if !self.units.is_empty() {
            self.moves.reserve(MOVES);
        }
        self.arrange();
        (warnings, turned)
    }

    /// Has what the song wants be heard, as far as it is made.
    fn arrange(&mut self) {
        let made = |id: &Id| {
            let unit = self.units.iter().find(|u| u.id == *id);
            unit.is_some_and(|u| u.effect.is_some())
        };
        let to: Vec<Id> = self.wanted.iter().copied().filter(made).collect();
        self.next = (to != self.order).then_some(to);
        // There is nothing to hear a click in.
        if self.still()
            && let Some(next) = self.next.take()
        {
            self.order = next;
            self.fade = 1.0;
        }
        self.sweep();
    }

    /// Frees what is no longer heard or wanted.
    fn sweep(&mut self) {
        self.spent = Vec::new();
        let (wanted, order) = (&self.wanted, &self.order);
        self.units
            .retain(|u| wanted.contains(&u.id) || order.contains(&u.id));
    }

    /// How many effects are still to be made.
    pub fn pending(&self) -> usize {
        self.units.iter().filter(|u| u.effect.is_none()).count()
    }

    /// Makes one of them. False if there are none. This allocates, so not while rendering.
    pub fn build_next(&mut self) -> bool {
        self.sweep();
        let Some(unit) = self.units.iter_mut().find(|u| u.effect.is_none()) else {
            return false;
        };
        unit.effect = FxUnit::new(unit.desc);
        match &mut unit.effect {
            Some(effect) => effect.prepare(self.rate),
            None => self.units.retain(|u| u.effect.is_some()),
        }
        self.arrange();
        true
    }

    /// A parameter of one of the effects: its place in `Chain::automate`, and its range.
    pub fn param(&self, effect: Id, name: &str) -> Option<(usize, Range)> {
        let unit = self.units.iter().find(|u| u.id == effect)?;
        let params = &unit.desc.params;
        let at = params.iter().position(|p| p.id == name)?;
        Some((at, params[at].range))
    }

    fn knob(&mut self, effect: Id, param: usize) -> Option<&mut Knob> {
        let unit = self.units.iter_mut().find(|u| u.id == effect)?;
        unit.knobs.get_mut(param)
    }

    /// Has a knob go somewhere in so many samples, or at once for 0, from sample `at` of the block that
    /// is processed next. It is automation's from then on, until `release`.
    pub fn automate(&mut self, at: usize, effect: Id, param: usize, value: f32, samples: u32) {
        self.queue(
            at,
            Move::Knob {
                effect,
                param,
                value,
                samples,
            },
        );
    }

    pub fn set_tempo(&mut self, at: usize, tempo: f32) {
        // What was asked for last, as the block may have more than one.
        let last = self.moves.iter().rev().find_map(|(_, m)| match m {
            Move::Tempo(tempo) => Some(*tempo),
            Move::Knob { .. } => None,
        });
        if last.unwrap_or(self.tempo) != tempo {
            self.queue(at, Move::Tempo(tempo));
        }
    }

    fn queue(&mut self, at: usize, to: Move) {
        if self.units.is_empty() {
            // Whatever is added later has to know this much.
            if let Move::Tempo(tempo) = to {
                self.tempo = tempo;
            }
        } else if self.moves.len() < self.moves.capacity() {
            self.moves.push((at, to));
        } else {
            self.act(to);
        }
    }

    fn act(&mut self, to: Move) {
        match to {
            Move::Knob {
                effect,
                param,
                value,
                samples,
            } => {
                if let Some(knob) = self.knob(effect, param) {
                    knob.led = true;
                    knob.now.glide(value, samples);
                }
            }
            Move::Tempo(tempo) => self.tempo = tempo,
        }
    }

    /// Gives a knob back to whoever sets it by hand.
    pub fn release(&mut self, effect: Id, param: usize) {
        if let Some(unit) = self.units.iter_mut().find(|u| u.id == effect)
            && let Some(knob) = unit.knobs.get_mut(param)
        {
            knob.led = false;
            unit.settle(param);
        }
    }

    /// Whether it has been silent, in and out, for long enough to be over.
    fn still(&self) -> bool {
        self.quiet as f32 >= SLEEP_AFTER_SECONDS * self.rate
    }

    /// Whether silence in is silence out.
    pub fn asleep(&self) -> bool {
        self.next.is_none() && (self.order.is_empty() || self.still())
    }

    /// Works in place on a block, after everything that is to happen in it is known.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        let silent_in = left.iter().chain(right.iter()).all(|s| *s == 0.0);
        let idle = self.next.is_none() && self.fade >= 1.0;
        // Running effects on silence is not free: in a browser, where tiny numbers cannot be
        // flushed to zero, it can cost more than playing.
        let skip = idle && (self.order.is_empty() || (silent_in && self.still()));
        let (mut done, mut acted) = (0, 0);
        while !skip && done < frames {
            while let Some(&(at, to)) = self.moves.get(acted)
                && at <= done
            {
                self.act(to);
                acted += 1;
            }
            let until = self.moves.get(acted).map_or(frames, |(at, _)| *at);
            let to = until.min(frames).min(done + CHUNK);
            self.chunk(&mut left[done..to], &mut right[done..to]);
            done = to;
        }
        while let Some(&(_, to)) = self.moves.get(acted) {
            self.act(to);
            acted += 1;
        }
        self.moves.clear();
        let silent_out = || left.iter().chain(right.iter()).all(|s| s.abs() < SILENT);
        self.quiet = match silent_in && (skip || silent_out()) {
            true => self.quiet.saturating_add(frames),
            false => 0,
        };
    }

    fn chunk(&mut self, left: &mut [f32], right: &mut [f32]) {
        let cx = FxCtx {
            sample_rate: self.rate,
            tempo: self.tempo,
        };
        for id in &self.order {
            if let Some(unit) = self.units.iter_mut().find(|u| u.id == *id) {
                unit.process(left, right, &cx);
            }
        }
        if self.next.is_none() && self.fade >= 1.0 {
            return;
        }
        let step = 1.0 / (FADE_SECONDS * self.rate).max(1.0);
        let step = if self.next.is_some() { -step } else { step };
        for (left, right) in left.iter_mut().zip(right) {
            self.fade = (self.fade + step).clamp(0.0, 1.0);
            *left *= self.fade;
            *right *= self.fade;
        }
        if self.fade <= 0.0
            && let Some(next) = self.next.take()
        {
            // Each change can only come to one of these, and it makes room for it.
            self.spent = std::mem::replace(&mut self.order, next);
            // Or one that comes back would go on from where it was.
            for unit in &mut self.units {
                if let Some(effect) = unit
                    .effect
                    .as_mut()
                    .filter(|_| !self.order.contains(&unit.id))
                {
                    effect.reset();
                }
            }
        }
    }
}
