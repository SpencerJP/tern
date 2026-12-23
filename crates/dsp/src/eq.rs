//! Shelves, a bell and the two passes, as state-variable filters (Andrew Simper's published formulas), so they
//! stay stable while their settings move.

use std::f32::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EqKind {
    LowShelf,
    Bell,
    HighShelf,
    LowPass,
    HighPass,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EqCoefficients {
    a1: f32,
    a2: f32,
    a3: f32,
    mix: [f32; 3],
}

impl EqCoefficients {
    /// `frequency` is in cycles per sample.
    pub fn new(kind: EqKind, frequency: f32, q: f32, gain_db: f32) -> Self {
        let a = 10.0f32.powf(gain_db / 40.0);
        let g = (PI * frequency.clamp(0.0001, 0.49)).tan();
        let q = q.max(0.1);
        let (g, k, mix) = match kind {
            EqKind::LowShelf => {
                let k = 1.0 / q;
                (g / a.sqrt(), k, [1.0, k * (a - 1.0), a * a - 1.0])
            }
            EqKind::Bell => {
                let k = 1.0 / (q * a);
                (g, k, [1.0, k * (a * a - 1.0), 0.0])
            }
            EqKind::HighShelf => {
                let k = 1.0 / q;
                let mix = [a * a, k * (1.0 - a) * a, 1.0 - a * a];
                (g * a.sqrt(), k, mix)
            }
            // The passes take no gain. Their level at the frequency is `q`.
            EqKind::LowPass => (g, 1.0 / q, [0.0, 0.0, 1.0]),
            EqKind::HighPass => {
                let k = 1.0 / q;
                (g, k, [1.0, -k, -1.0])
            }
        };
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self {
            a1,
            a2,
            a3: g * a2,
            mix,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EqBand {
    state: [f32; 2],
}

impl EqBand {
    pub fn reset(&mut self) {
        self.state = [0.0; 2];
    }

    #[inline]
    pub fn step(&mut self, c: &EqCoefficients, input: f32) -> f32 {
        let [first, second] = &mut self.state;
        let v3 = input - *second;
        let v1 = c.a1 * *first + c.a2 * v3;
        let v2 = *second + c.a2 * *first + c.a3 * v3;
        *first = 2.0 * v1 - *first;
        *second = 2.0 * v2 - *second;
        c.mix[0] * input + c.mix[1] * v1 + c.mix[2] * v2
    }
}
