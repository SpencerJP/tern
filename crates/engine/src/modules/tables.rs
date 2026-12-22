//! The factory wavetables, generated from formulas the first time they are needed.

use std::{
    f64::consts::{PI, TAU},
    sync::OnceLock,
};

use tern_dsp::{FRAME, Harmonics, Wavetable};

/// The names of the factory tables. New ones may only be added at the end.
pub const NAMES: &[&str] = &[
    "Basic Shapes",
    "Pulse Width",
    "Harmonic Sweep",
    "Vowels",
    "Organ",
    "FM",
];

/// The classic shapes of the `Basic` oscillator type, in the order of its `Shape` choice.
pub struct Tables {
    pub basic: Wavetable,
    /// In the order of `NAMES`.
    pub factory: Vec<Wavetable>,
}

fn sine(h: usize) -> (f64, f64) {
    (if h == 1 { 1.0 } else { 0.0 }, 0.0)
}

/// Rises from -1 to 1 over the cycle.
fn saw(h: usize) -> (f64, f64) {
    (-2.0 / (PI * h as f64), 0.0)
}

fn square(h: usize) -> (f64, f64) {
    pulse(0.5, h)
}

/// 1 at the start of the cycle and -1 halfway.
fn triangle(h: usize) -> (f64, f64) {
    let size = if h % 2 == 1 {
        8.0 / (PI * h as f64).powi(2)
    } else {
        0.0
    };
    (0.0, size)
}

/// High for the first `width` of the cycle.
fn pulse(width: f64, h: usize) -> (f64, f64) {
    let angle = TAU * h as f64 * width;
    let scale = 2.0 / (PI * h as f64);
    (scale * (1.0 - angle.cos()), scale * angle.sin())
}

fn boxed(f: impl Fn(usize) -> (f64, f64) + 'static) -> Harmonics {
    Box::new(f)
}

/// Peaks at `formants` times the fundamental, over a saw.
fn vowel(formants: [f64; 3]) -> Harmonics {
    boxed(move |h| {
        let near = |centre: f64| (-((h as f64 - centre) / (1.0 + centre * 0.12)).powi(2)).exp();
        let gain = near(formants[0]) + 0.6 * near(formants[1]) + 0.35 * near(formants[2]);
        let (sine, cosine) = saw(h);
        let lift = gain * (h as f64).sqrt() + 0.02;
        (sine * lift, cosine * lift)
    })
}

/// Levels of harmonics 1, 2, 3, 4, 6 and 8, like organ drawbars.
fn organ(bars: [f64; 6]) -> Harmonics {
    boxed(move |h| {
        let place = [1, 2, 3, 4, 6, 8].iter().position(|n| *n == h);
        (place.map_or(0.0, |i| bars[i]), 0.0)
    })
}

/// A sine whose phase is modulated by one three times as fast, more in each frame.
fn fm_frames() -> Vec<Vec<f32>> {
    (0..16)
        .map(|frame| {
            let depth = f64::from(frame) * 0.25;
            (0..FRAME)
                .map(|i| {
                    let x = TAU * i as f64 / FRAME as f64;
                    (x + depth * (3.0 * x).sin()).sin() as f32
                })
                .collect()
        })
        .collect()
}

fn build(index: usize) -> Wavetable {
    let frames: Vec<Harmonics> = match index {
        0 => vec![boxed(sine), boxed(triangle), boxed(saw), boxed(square)],
        1 => (0..16)
            .map(|i| boxed(move |h| pulse(0.5 - 0.03 * f64::from(i), h)))
            .collect(),
        2 => (0..16)
            .map(|i| {
                let top = 2.0f64.powf(f64::from(i) * 0.5).round() as usize;
                boxed(move |h| if h <= top { saw(h) } else { (0.0, 0.0) })
            })
            .collect(),
        // Roughly A, E, I, O and U over a note near 110 Hz.
        3 => vec![
            vowel([7.0, 11.0, 23.0]),
            vowel([4.0, 18.0, 23.0]),
            vowel([2.5, 21.0, 27.0]),
            vowel([4.5, 7.5, 23.0]),
            vowel([3.0, 6.5, 21.0]),
        ],
        4 => vec![
            organ([1.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            organ([1.0, 0.8, 0.0, 0.0, 0.0, 0.0]),
            organ([1.0, 0.8, 0.6, 0.0, 0.0, 0.0]),
            organ([1.0, 0.8, 0.6, 0.5, 0.0, 0.0]),
            organ([1.0, 0.5, 0.8, 0.3, 0.6, 0.0]),
            organ([1.0, 1.0, 1.0, 1.0, 1.0, 1.0]),
        ],
        _ => return Wavetable::from_frames(&fm_frames()),
    };
    Wavetable::from_harmonics(&frames)
}

/// Built once, then never changed. The first call takes a moment and allocates, so the engine
/// makes it before any audio is processed.
pub fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| Tables {
        basic: Wavetable::from_harmonics(&[
            boxed(sine),
            boxed(saw),
            boxed(square),
            boxed(triangle),
        ]),
        factory: (0..NAMES.len())
            .map(|i| {
                let mut table = build(i);
                table.normalize();
                table
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_is_audible_and_bounded() {
        let all = tables().factory.iter().chain([&tables().basic]);
        for (i, table) in all.enumerate() {
            let reader = table.reader(0.002);
            for frame in 0..table.frames() {
                let position = frame as f32 / (table.frames() - 1).max(1) as f32;
                let peak = (0..FRAME)
                    .map(|s| reader.sample(s as f32 / FRAME as f32, position).abs())
                    .fold(0.0f32, f32::max);
                assert!(
                    (0.02..1.3).contains(&peak),
                    "table {i} frame {frame}: {peak}"
                );
            }
        }
    }

    #[test]
    fn the_basic_shapes_start_where_they_should() {
        let reader = tables().basic.reader(0.001);
        let at = |shape: f32, phase: f32| reader.sample(phase, shape / 3.0);
        assert!((at(0.0, 0.25) - 1.0).abs() < 0.01, "sine");
        assert!((at(1.0, 0.25) + 0.5).abs() < 0.01, "saw");
        assert!((at(2.0, 0.25) - 1.0).abs() < 0.01, "square");
        assert!((at(3.0, 0.5) + 1.0).abs() < 0.01, "triangle");
    }
}
