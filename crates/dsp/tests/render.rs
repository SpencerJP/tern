//! `Reader::render` is a faster way of calling `sample`, so the two must give the same numbers.

use tern_dsp::{Harmonics, Random, Wavetable};

#[test]
fn render_matches_sample() {
    let frames: [Harmonics; 3] = [
        Box::new(|h| (1.0 / h as f64, 0.0)),
        Box::new(|h| (0.0, f64::from(u8::from(h % 2 == 1)) / h as f64)),
        Box::new(|h| (1.0 / (h * h) as f64, 0.0)),
    ];
    let table = Wavetable::from_harmonics(&frames);
    let mut random = Random::new(9);
    for step in [0.0001, 0.003, 0.02, 0.3] {
        let reader = table.reader(step);
        // Longer than a lane group and not a multiple of it, with the ends included.
        let mut phases: Vec<f32> = (0..61).map(|_| random.next_value()).collect();
        let mut positions: Vec<f32> = (0..61).map(|_| random.next_value()).collect();
        phases.extend([0.0, 0.999_999, 1.0]);
        positions.extend([0.0, 1.0, 0.5]);
        let mut out = vec![0.0; phases.len()];
        reader.render(&phases, &positions, &mut out);
        for i in 0..out.len() {
            let one = reader.sample(phases[i], positions[i]);
            assert!(
                (out[i] - one).abs() < 1e-6,
                "step {step}, {i}: {} {one}",
                out[i]
            );
        }
    }
}
