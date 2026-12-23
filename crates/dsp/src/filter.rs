//! One channel of a filter. Every design is topology-preserving or a delay line, so fast cutoff
//! changes cannot make it blow up.

use std::f32::consts::{PI, SQRT_2};

/// The kinds, in the order of the synth's choice list, so only ever add at the end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FilterKind {
    #[default]
    Low12,
    Low24,
    Band12,
    Band24,
    High12,
    High24,
    Notch12,
    Notch24,
    Ladder,
    Comb,
    Formant,
    Phaser,
}

impl FilterKind {
    pub const ALL: [Self; 12] = [
        Self::Low12,
        Self::Low24,
        Self::Band12,
        Self::Band24,
        Self::High12,
        Self::High24,
        Self::Notch12,
        Self::Notch24,
        Self::Ladder,
        Self::Comb,
        Self::Formant,
        Self::Phaser,
    ];
}

/// What can change while a filter runs.
#[derive(Debug, Clone, Copy)]
pub struct FilterSettings {
    /// In cycles per sample: Hz divided by the sample rate.
    pub cutoff: f32,
    /// 0 to 1.
    pub resonance: f32,
    /// 0 to 1. Its meaning depends on the kind.
    pub character: f32,
}

/// The lowest frequency a comb can be tuned to, which sets how long its delay line is.
const COMB_LOWEST_HZ: f32 = 20.0;
const PHASER_STAGES: usize = 8;

/// Formant centre frequencies for the vowels a, e, i, o, u.
const VOWELS: [[f32; 3]; 5] = [
    [800.0, 1150.0, 2900.0],
    [400.0, 1600.0, 2700.0],
    [350.0, 1700.0, 2700.0],
    [450.0, 800.0, 2830.0],
    [325.0, 700.0, 2530.0],
];

#[derive(Debug, Default)]
pub struct Filter {
    kind: FilterKind,
    state: [f32; PHASER_STAGES],
    /// The phaser's last output, for its feedback.
    feedback: f32,
    delay: Vec<f32>,
    write: usize,
    sample_rate: f32,
}

/// Warped integrator gain for a frequency in cycles per sample.
fn gain(cutoff: f32) -> f32 {
    (PI * cutoff.clamp(0.0001, 0.45)).tan()
}

/// A smooth limiter that is nearly straight for quiet signals.
pub fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// A state-variable stage's coefficients.
#[derive(Debug, Clone, Copy)]
struct Svf {
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
}

impl Svf {
    #[inline]
    fn new(g: f32, k: f32) -> Self {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self {
            k,
            a1,
            a2,
            a3: g * a2,
        }
    }

    /// Returns (low, band, high).
    #[inline]
    fn step(self, first: &mut f32, second: &mut f32, x: f32) -> (f32, f32, f32) {
        let v3 = x - *second;
        let v1 = self.a1 * *first + self.a2 * v3;
        let v2 = *second + self.a2 * *first + self.a3 * v3;
        *first = 2.0 * v1 - *first;
        *second = 2.0 * v2 - *second;
        (v2, v1, x - self.k * v1 - v2)
    }
}

/// A second-order filter that slides from low-pass through band-pass to high-pass. The band is
/// not levelled, so resonance lifts it along with the peak of the other two.
#[derive(Debug, Clone, Copy, Default)]
pub struct MorphFilter {
    state: [f32; 2],
}

/// A `MorphFilter`'s settings, worked out once for many samples.
#[derive(Debug, Clone, Copy)]
pub struct MorphCoefficients(Svf);

impl MorphCoefficients {
    /// `cutoff` is in cycles per sample.
    pub fn new(cutoff: f32, q: f32) -> Self {
        Self(Svf::new(gain(cutoff), 1.0 / q.max(0.5)))
    }
}

impl MorphFilter {
    /// `morph` is 0 for low-pass, 0.5 for band-pass and 1 for high-pass.
    #[inline]
    pub fn step(&mut self, c: &MorphCoefficients, morph: f32, input: f32) -> f32 {
        let [first, second] = &mut self.state;
        let (low, band, high) = c.0.step(first, second, input);
        if morph < 0.5 {
            low + (band - low) * 2.0 * morph
        } else {
            band + (high - band) * (2.0 * morph - 1.0)
        }
    }
}

impl Filter {
    /// Allocates. Not real-time.
    pub fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.delay = vec![0.0; (sample_rate / COMB_LOWEST_HZ) as usize + 4];
        self.reset();
    }

    pub fn reset(&mut self) {
        self.state = [0.0; PHASER_STAGES];
        self.feedback = 0.0;
        self.delay.fill(0.0);
        self.write = 0;
    }

    /// Filters in place, moving from the first settings to the second across the buffer.
    pub fn process(
        &mut self,
        kind: FilterKind,
        audio: &mut [f32],
        from: FilterSettings,
        to: FilterSettings,
    ) {
        if kind != self.kind {
            self.kind = kind;
            self.reset();
        }
        let step = 1.0 / audio.len().max(1) as f32;
        let res = |t: f32| (from.resonance + (to.resonance - from.resonance) * t).clamp(0.0, 1.0);
        let character = to.character.clamp(0.0, 1.0);
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        use FilterKind::*;
        match kind {
            Low12 | Low24 | Band12 | Band24 | High12 | High24 | Notch12 | Notch24 => {
                let (g0, g1) = (gain(from.cutoff), gain(to.cutoff));
                let steep = matches!(kind, Low24 | Band24 | High24 | Notch24);
                // Which of the three outputs to take, as weights.
                let (low, band, high) = match kind {
                    Low12 | Low24 => (1.0, 0.0, 0.0),
                    Band12 | Band24 => (0.0, 1.0, 0.0),
                    High12 | High24 => (0.0, 0.0, 1.0),
                    _ => (1.0, 0.0, 1.0),
                };
                let pick =
                    |out: (f32, f32, f32), k: f32| low * out.0 + band * k * out.1 + high * out.2;
                let held = (g0 == g1 && from.resonance == to.resonance)
                    .then(|| Svf::new(g1, 2.0 - 1.96 * res(1.0)));
                let held_second = held.map(|_| Svf::new(g1, SQRT_2));
                let [a, b, c, d, ..] = &mut self.state;
                for (i, sample) in audio.iter_mut().enumerate() {
                    let t = (i + 1) as f32 * step;
                    let first =
                        held.unwrap_or_else(|| Svf::new(lerp(g0, g1, t), 2.0 - 1.96 * res(t)));
                    let mut out = pick(first.step(a, b, *sample), first.k);
                    if steep {
                        let second =
                            held_second.unwrap_or_else(|| Svf::new(lerp(g0, g1, t), SQRT_2));
                        out = pick(second.step(c, d, out), second.k);
                    }
                    *sample = out;
                }
            }
            Ladder => {
                let (g0, g1) = (gain(from.cutoff), gain(to.cutoff));
                for (i, sample) in audio.iter_mut().enumerate() {
                    let t = (i + 1) as f32 * step;
                    let g = lerp(g0, g1, t);
                    let k = 3.9 * res(t);
                    let part = g / (1.0 + g);
                    let [a, b, c, d, ..] = &mut self.state;
                    let held =
                        (part * part * part * *a + part * part * *b + part * *c + *d) / (1.0 + g);
                    let squared = part * part;
                    // The character restores the bass that resonance takes away.
                    let input = *sample * (1.0 + k * character);
                    let mut x = soft_clip((input - k * held) / (1.0 + k * squared * squared));
                    for state in [a, b, c, d] {
                        let v = (x - *state) * part;
                        x = v + *state;
                        *state = x + v;
                    }
                    *sample = x;
                }
            }
            Comb => {
                let size = self.delay.len();
                if size < 4 {
                    return;
                }
                let length = |c: f32| (1.0 / c.max(0.0001)).clamp(2.0, (size - 2) as f32);
                let (d0, d1) = (length(from.cutoff), length(to.cutoff));
                for (i, sample) in audio.iter_mut().enumerate() {
                    let t = (i + 1) as f32 * step;
                    let back = lerp(d0, d1, t);
                    let whole = back as usize;
                    let part = back - whole as f32;
                    let a = self.delay[(self.write + size - whole) % size];
                    let b = self.delay[(self.write + size - whole - 1) % size];
                    // The character damps the high end of the echoes.
                    let damped = &mut self.state[0];
                    *damped += (lerp(a, b, part) - *damped) * (1.0 - 0.9 * character);
                    let feedback = 0.97 * res(t);
                    let out = *sample + feedback * *damped;
                    self.delay[self.write] = out;
                    self.write = (self.write + 1) % size;
                    *sample = out * (1.0 - 0.6 * feedback);
                }
            }
            Formant => {
                let place = character * (VOWELS.len() - 1) as f32;
                let first = (place as usize).min(VOWELS.len() - 2);
                let mix = place - first as f32;
                // At 1 kHz the vowels are as spoken; the cutoff shifts them up or down.
                let shift = |c: f32| c * self.sample_rate / 1000.0;
                for formant in 0..3 {
                    let hz = lerp(VOWELS[first][formant], VOWELS[first + 1][formant], mix);
                    let g0 = gain(hz * shift(from.cutoff) / self.sample_rate);
                    let g1 = gain(hz * shift(to.cutoff) / self.sample_rate);
                    // Kept in the delay line, which this kind does not otherwise use.
                    let size = audio.len();
                    if formant == 0 {
                        self.delay[..size].copy_from_slice(audio);
                        audio.fill(0.0);
                    }
                    let [first, second] = &mut self.state.as_chunks_mut::<2>().0[formant];
                    for (i, sample) in audio.iter_mut().enumerate() {
                        let t = (i + 1) as f32 * step;
                        let stage = Svf::new(lerp(g0, g1, t), 0.3 - 0.27 * res(t));
                        let (_, band, _) = stage.step(first, second, self.delay[i]);
                        *sample += stage.k * band;
                    }
                }
            }
            Phaser => {
                // The character spreads the notches apart.
                let ratio = 1.05 + 0.5 * character;
                let mut low = [0.0; PHASER_STAGES];
                let mut high = [0.0; PHASER_STAGES];
                let mut spread = 1.0;
                for stage in 0..PHASER_STAGES {
                    let g0 = gain(from.cutoff * spread);
                    let g1 = gain(to.cutoff * spread);
                    low[stage] = g0 / (1.0 + g0);
                    high[stage] = g1 / (1.0 + g1);
                    spread *= ratio;
                }
                for (i, sample) in audio.iter_mut().enumerate() {
                    let t = (i + 1) as f32 * step;
                    let mut x = *sample + 0.9 * res(t) * self.feedback;
                    for stage in 0..PHASER_STAGES {
                        let part = lerp(low[stage], high[stage], t);
                        let state = &mut self.state[stage];
                        let v = (x - *state) * part;
                        let passed = v + *state;
                        *state = passed + v;
                        x = 2.0 * passed - x;
                    }
                    self.feedback = x;
                    *sample = 0.5 * (*sample + x);
                }
            }
        }
        // A bad number would stay in the state for ever.
        if !audio.iter().all(|s| s.is_finite()) || !self.state.iter().all(|s| s.is_finite()) {
            self.reset();
            audio.fill(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Random;

    const RATE: f32 = 48_000.0;

    fn settings(hz: f32, resonance: f32, character: f32) -> FilterSettings {
        FilterSettings {
            cutoff: hz / RATE,
            resonance,
            character,
        }
    }

    /// The level of a sine after filtering, relative to before.
    fn response(kind: FilterKind, cutoff: f32, hz: f32) -> f32 {
        let mut filter = Filter::default();
        filter.prepare(RATE);
        let mut audio: Vec<f32> = (0..9600)
            .map(|i| 0.1 * (std::f32::consts::TAU * hz * i as f32 / RATE).sin())
            .collect();
        for part in audio.chunks_mut(32) {
            let s = settings(cutoff, 0.0, 0.0);
            filter.process(kind, part, s, s);
        }
        audio[4800..].iter().fold(0.0f32, |m, s| m.max(s.abs())) / 0.1
    }

    #[test]
    fn filters_pass_and_cut_the_right_side() {
        use FilterKind::*;
        for (kind, passed, cut) in [
            (Low12, 100.0, 10_000.0),
            (Low24, 100.0, 10_000.0),
            (Ladder, 100.0, 10_000.0),
            (High12, 10_000.0, 100.0),
            (High24, 10_000.0, 100.0),
            (Band12, 1000.0, 20.0),
            (Band24, 1000.0, 20.0),
            (Notch12, 60.0, 1000.0),
            (Notch24, 60.0, 1000.0),
        ] {
            assert!(response(kind, 1000.0, passed) > 0.7, "{kind:?} passes");
            assert!(response(kind, 1000.0, cut) < 0.1, "{kind:?} cuts");
        }
        assert!(response(Low24, 1000.0, 4000.0) < response(Low12, 1000.0, 4000.0));
    }

    #[test]
    fn every_kind_stays_bounded_while_everything_moves() {
        let mut random = Random::new(1);
        for rate in [44_100.0, 96_000.0] {
            for kind in FilterKind::ALL {
                let mut filter = Filter::default();
                filter.prepare(rate);
                let mut any = move || random.next_value();
                let mut before = settings(1000.0, 0.5, 0.5);
                for _ in 0..2000 {
                    let after = FilterSettings {
                        cutoff: any() * any() * 0.6,
                        resonance: any() * 1.2,
                        character: any(),
                    };
                    let mut audio: [f32; 32] = std::array::from_fn(|_| any() * 2.0 - 1.0);
                    filter.process(kind, &mut audio, before, after);
                    let peak = audio.iter().fold(0.0f32, |m, s| m.max(s.abs()));
                    assert!(peak < 200.0, "{kind:?} {peak}");
                    before = after;
                }
                random = Random::new(2);
            }
        }
    }

    #[test]
    fn bad_input_does_not_stick() {
        for kind in FilterKind::ALL {
            let mut filter = Filter::default();
            filter.prepare(RATE);
            let s = settings(1000.0, 0.9, 0.5);
            filter.process(kind, &mut [f32::NAN; 32], s, s);
            let mut audio = [0.1; 32];
            filter.process(kind, &mut audio, s, s);
            assert!(audio.iter().all(|v| v.is_finite()), "{kind:?}");
        }
    }
}
