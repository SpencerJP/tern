//! Our drum sounds, made from oscillators and seeded noise when the studio starts. Nothing is
//! recorded, so there is nothing to license.

use std::f64::consts::TAU;

/// The loudest a sound gets.
const PEAK: f64 = 0.85;
/// Seconds over which the end of each is brought down to nothing.
const TAIL: f64 = 0.005;

/// What it takes to make one sample of a sound.
struct Maker {
    rate: f64,
    seed: u64,
    /// The phase of a falling tone, and what each filter remembers.
    phase: f64,
    memory: [f64; 3],
}

impl Maker {
    /// White noise, -1 to 1.
    fn noise(&mut self) -> f64 {
        self.seed = self.seed * 16_807 % 2_147_483_647;
        self.seed as f64 / 1_073_741_823.5 - 1.0
    }

    /// A tone falling from one pitch to another, added up sample by sample so that it stays smooth.
    fn drop(&mut self, t: f64, from: f64, to: f64, seconds: f64) -> f64 {
        self.phase += TAU * (to + (from - to) * env(t, seconds)) / self.rate;
        self.phase.sin()
    }

    fn low(&mut self, x: f64, hz: f64, which: usize) -> f64 {
        let memory = &mut self.memory[which];
        *memory += (x - *memory) * (1.0 - (-TAU * hz / self.rate).exp());
        *memory
    }

    fn high(&mut self, x: f64, hz: f64, which: usize) -> f64 {
        x - self.low(x, hz, which)
    }
}

fn env(t: f64, seconds: f64) -> f64 {
    (-t / seconds).exp()
}

fn square(t: f64, hz: f64) -> f64 {
    (TAU * hz * t).sin().signum()
}

/// Square waves that do not agree, which is what a cymbal is made of.
fn metal(t: f64) -> f64 {
    let all = [205.0, 304.0, 369.0, 522.0, 800.0, 1047.0];
    all.iter().map(|f| square(t, f * 3.2)).sum::<f64>() / 6.0
}

fn hat(m: &mut Maker, t: f64, decay: f64) -> f64 {
    let x = metal(t) * 0.6 + m.noise() * 0.5;
    let once = m.high(x, 7000.0, 0);
    m.high(once, 7000.0, 1) * env(t, decay)
}

/// A tom, or a kick with little fall.
fn drum(m: &mut Maker, t: f64, from: f64, to: f64, fall: f64, decay: f64) -> f64 {
    let noise = m.noise();
    m.drop(t, from, to, fall) * env(t, decay) + noise * env(t, 0.008) * 0.15
}

type Make = fn(&mut Maker, f64) -> f64;

/// Each sound's key, as a pad names it, how long it is in seconds, and how it is made.
const ALL: [(&str, f64, Make); 12] = [
    ("kick-deep", 1.1, |m, t| {
        let noise = m.noise();
        m.drop(t, 130.0, 46.0, 0.035) * env(t, 0.32) + noise * env(t, 0.002) * 0.2
    }),
    ("kick-punch", 0.45, |m, t| {
        let noise = m.noise();
        let body = m.drop(t, 260.0, 55.0, 0.022) * env(t, 0.14);
        (2.5 * body).tanh() + noise * env(t, 0.003) * 0.3
    }),
    ("snare", 0.4, |m, t| {
        let noise = m.noise();
        let body = m.drop(t, 260.0, 180.0, 0.02) * env(t, 0.07) * 0.6;
        body + m.high(noise, 1400.0, 0) * env(t, 0.11)
    }),
    ("clap", 0.5, |m, t| {
        // Three quick claps and then the room.
        let bursts = if t < 0.03 {
            env(t % 0.01, 0.003)
        } else {
            env(t - 0.03, 0.09)
        };
        let noise = m.noise();
        let high = m.high(noise, 800.0, 0);
        m.low(high, 5000.0, 1) * bursts
    }),
    ("rim", 0.12, |m, t| {
        let noise = m.noise();
        let tones = (TAU * 1720.0 * t).sin() + (TAU * 510.0 * t).sin();
        tones * env(t, 0.012) + m.high(noise, 3000.0, 0) * env(t, 0.004)
    }),
    ("hat-closed", 0.12, |m, t| hat(m, t, 0.028)),
    ("hat-open", 0.7, |m, t| hat(m, t, 0.2)),
    ("shaker", 0.2, |m, t| {
        let rise_and_fall = if t < 0.03 {
            t / 0.03
        } else {
            env(t - 0.03, 0.04)
        };
        let noise = m.noise();
        let high = m.high(noise, 4500.0, 0);
        m.low(high, 9000.0, 1) * rise_and_fall
    }),
    ("tom-low", 0.7, |m, t| drum(m, t, 170.0, 90.0, 0.07, 0.2)),
    ("tom-high", 0.5, |m, t| drum(m, t, 300.0, 180.0, 0.05, 0.14)),
    ("cowbell", 0.5, |m, t| {
        let high = m.high(square(t, 540.0) + square(t, 800.0), 500.0, 0);
        m.low(high, 4000.0, 1) * (env(t, 0.015) * 0.6 + env(t, 0.14) * 0.4)
    }),
    ("crash", 1.8, |m, t| {
        let x = metal(t) * 0.4 + m.noise() * 0.8;
        m.high(x, 4500.0, 0) * env(t, 0.55)
    }),
];

fn make(rate: f64, seconds: f64, make: Make) -> Box<[f32]> {
    let mut maker = Maker {
        rate,
        seed: 7919,
        phase: 0.0,
        memory: [0.0; 3],
    };
    let length = (seconds * rate).round() as usize;
    let mut data: Vec<f64> = (0..length)
        .map(|i| make(&mut maker, i as f64 / rate))
        .collect();
    let peak = data.iter().fold(0.0f64, |most, s| most.max(s.abs()));
    let tail = ((TAIL * rate).round() as usize).clamp(1, length.max(1));
    for (i, s) in data.iter_mut().enumerate() {
        let left = (length - i) as f64 / tail as f64;
        *s *= PEAK / peak.max(f64::MIN_POSITIVE) * left.min(1.0);
    }
    data.into_iter().map(|s| s as f32).collect()
}

/// All of them, at one sample rate. Making them takes long enough that it is done before anything
/// plays, and tracks share the result.
pub struct Sounds {
    all: [Box<[f32]>; ALL.len()],
}

impl Sounds {
    pub fn new(rate: f32) -> Self {
        let rate = f64::from(rate);
        Self {
            all: ALL.map(|(_, seconds, how)| make(rate, seconds, how)),
        }
    }

    /// Which sound has this key.
    pub(crate) fn find(key: &str) -> Option<usize> {
        ALL.iter().position(|(k, ..)| *k == key)
    }

    pub(crate) fn get(&self, index: usize) -> &[f32] {
        self.all.get(index).map_or(&[], |s| s)
    }
}
