//! B11: at high notes, energy that is not a harmonic of the note stays below -80 dB.

use std::f64::consts::{PI, TAU};

use tern_dsp::{FRAME, Wavetable, fft, note_to_hz};

const LENGTH: usize = 1 << 15;

/// The loudest non-harmonic component, in dB relative to the loudest harmonic.
fn worst_alias(samples: &[f32], hz: f64, sample_rate: f64) -> f64 {
    let n = samples.len();
    // Blackman-Harris: its leakage is below the limit being measured.
    let window = |i: usize| {
        let x = TAU * i as f64 / n as f64;
        0.35875 - 0.48829 * x.cos() + 0.14128 * (2.0 * x).cos() - 0.01168 * (3.0 * x).cos()
    };
    let mut real: Vec<f64> = (0..n).map(|i| f64::from(samples[i]) * window(i)).collect();
    let mut imaginary = vec![0.0; n];
    fft(&mut real, &mut imaginary);
    let spacing = hz * n as f64 / sample_rate;
    let (mut harmonic, mut other) = (0.0f64, 0.0f64);
    for bin in 0..n / 2 {
        let size = real[bin].hypot(imaginary[bin]);
        let number = (bin as f64 / spacing).round();
        if number >= 1.0 && (bin as f64 - number * spacing).abs() <= 5.0 {
            harmonic = harmonic.max(size);
        } else {
            other = other.max(size);
        }
    }
    20.0 * (other / harmonic).log10()
}

fn saw() -> Wavetable {
    Wavetable::from_harmonics(&[Box::new(|h| (-2.0 / (PI * h as f64), 0.0))])
}

#[test]
fn a_saw_does_not_alias_at_any_pitch_or_sample_rate() {
    let table = saw();
    for sample_rate in [44_100.0f32, 48_000.0, 96_000.0] {
        for note in (36..=124).step_by(5) {
            let step = note_to_hz(note as f32 + 0.3) / sample_rate;
            let reader = table.reader(step);
            // Counted in f64, so rounding of the phase does not blur the measurement.
            let samples: Vec<f32> = (0..LENGTH)
                .map(|i| reader.sample((i as f64 * f64::from(step)).fract() as f32, 0.0))
                .collect();
            let hz = f64::from(step) * f64::from(sample_rate);
            let worst = worst_alias(&samples, hz, f64::from(sample_rate));
            assert!(worst < -80.0, "note {note} at {sample_rate}: {worst:.1} dB");
        }
    }
}

#[test]
fn a_note_keeps_its_high_harmonics() {
    let table = saw();
    for note in [24.0, 45.0, 60.0, 84.0] {
        let step = note_to_hz(note) / 48_000.0;
        let top = table.reader(step).top_harmonic() as f32 * step * 48_000.0;
        assert!(top > 11_000.0, "note {note} stops at {top} Hz");
    }
}

#[test]
fn position_moves_between_frames() {
    // A square and its inverse, so the midpoint is silent.
    let square = |sign: f32| -> Vec<f32> {
        (0..FRAME)
            .map(|i| if i < FRAME / 2 { sign } else { -sign })
            .collect()
    };
    let table = Wavetable::from_frames(&[square(1.0), square(-1.0)]);
    let reader = table.reader(0.001);
    let first = reader.sample(0.25, 0.0);
    assert!(first > 0.5, "{first}");
    assert!((reader.sample(0.25, 1.0) + first).abs() < 1e-3);
    assert!(reader.sample(0.25, 0.5).abs() < 1e-3);
}
