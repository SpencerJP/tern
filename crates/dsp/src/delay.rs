//! A delay line read between samples.

#[derive(Debug, Clone, Default)]
pub struct DelayLine {
    buffer: Vec<f32>,
    write: usize,
}

impl DelayLine {
    /// Room for delays up to `longest` samples. Allocates.
    pub fn resize(&mut self, longest: usize) {
        self.buffer = vec![0.0; (longest + 4).next_power_of_two()];
        self.write = 0;
    }

    pub fn clear(&mut self) {
        self.buffer.fill(0.0);
    }

    #[inline]
    pub fn push(&mut self, sample: f32) {
        let mask = self.buffer.len().wrapping_sub(1);
        if let Some(slot) = self.buffer.get_mut(self.write & mask) {
            *slot = sample;
        }
        self.write = self.write.wrapping_add(1);
    }

    /// The sample pushed `delay` pushes ago, so 1 is the last one. Held within the line.
    #[inline]
    pub fn read(&self, delay: f32) -> f32 {
        let len = self.buffer.len();
        if len < 4 {
            return 0.0;
        }
        let delay = delay.clamp(1.0, (len - 2) as f32);
        let whole = delay as usize;
        let t = delay - whole as f32;
        let at = |back: usize| self.buffer[self.write.wrapping_sub(back) & (len - 1)];
        let (a, b) = (at(whole), at(whole + 1));
        a + (b - a) * t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_was_written_so_long_ago() {
        let mut line = DelayLine::default();
        line.resize(10);
        for i in 0..40 {
            line.push(i as f32);
        }
        assert_eq!(line.read(1.0), 39.0);
        assert_eq!(line.read(5.0), 35.0);
        assert_eq!(line.read(2.5), 37.5);
        assert!(line.read(1e9).is_finite() && line.read(-3.0) == 39.0);
        assert_eq!(DelayLine::default().read(3.0), 0.0);
    }
}
