//! Between ticks and time. Every answer is worked out from the start of the song and never by
//! adding up, so the last note of a long song is as exact as the first.

use crate::document::{FASTEST, SLOWEST, TICKS, Tempo};

#[derive(Debug, Clone, Copy)]
struct Stretch {
    tick: f64,
    seconds: f64,
    seconds_per_tick: f64,
    bpm: f64,
}

/// Never empty, and by time.
#[derive(Debug, Clone)]
pub struct TempoMap(Vec<Stretch>);

/// Where the song is at some moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    /// Quarter notes from the start.
    pub beats: f64,
    pub seconds: f64,
    pub bpm: f64,
}

impl TempoMap {
    /// The first tempo counts from 0, and `tempos` must be by time. None at all means 120.
    pub fn new(tempos: &[Tempo]) -> Self {
        let mut stretches: Vec<Stretch> = Vec::with_capacity(tempos.len().max(1));
        let usual = Tempo { at: 0, bpm: 120.0 };
        let first = tempos.first().copied().unwrap_or(usual);
        for tempo in [first].iter().chain(tempos.iter().skip(1)) {
            let tick = if stretches.is_empty() {
                0.0
            } else {
                f64::from(tempo.at)
            };
            let bpm = tempo.bpm.clamp(SLOWEST, FASTEST);
            let seconds = stretches
                .last()
                .map_or(0.0, |s| s.seconds + (tick - s.tick) * s.seconds_per_tick);
            stretches.push(Stretch {
                tick,
                seconds,
                seconds_per_tick: 60.0 / (bpm * f64::from(TICKS)),
                bpm,
            });
        }
        Self(stretches)
    }

    /// The last stretch for which `begun` holds, or the first.
    fn stretch(&self, begun: impl Fn(&Stretch) -> bool) -> Stretch {
        let after = self.0.partition_point(begun);
        self.0[after.saturating_sub(1)]
    }

    pub fn seconds(&self, tick: f64) -> f64 {
        let stretch = self.stretch(|s| s.tick <= tick);
        stretch.seconds + (tick - stretch.tick) * stretch.seconds_per_tick
    }

    /// The sample on which something at `tick` happens.
    pub fn sample(&self, tick: u32, rate: f64) -> u64 {
        (self.seconds(f64::from(tick)) * rate).round() as u64
    }

    /// The first sample after this one that is at another tempo.
    pub fn next_change(&self, sample: u64, rate: f64) -> Option<u64> {
        let seconds = sample as f64 / rate;
        let next = self.0.partition_point(|s| s.seconds <= seconds).max(1);
        let begins = (self.0.get(next)?.seconds * rate).ceil() as u64;
        // Rounding could say that it is here already.
        Some(begins.max(sample + 1))
    }

    pub fn moment(&self, sample: u64, rate: f64) -> Moment {
        let seconds = sample as f64 / rate;
        let stretch = self.stretch(|s| s.seconds <= seconds);
        let ticks = stretch.tick + (seconds - stretch.seconds) / stretch.seconds_per_tick;
        Moment {
            beats: ticks / f64::from(TICKS),
            seconds,
            bpm: stretch.bpm,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hour_in_is_on_the_exact_sample() {
        let map = TempoMap::new(&[Tempo { at: 0, bpm: 120.0 }]);
        for rate in [44_100u32, 48_000, 96_000] {
            let hour = 120 * 60 * TICKS;
            assert_eq!(map.sample(hour, rate.into()), u64::from(rate) * 3600);
            // A 128th note after that: a sixty-fourth of a second.
            let after = (f64::from(rate) * (3600.0 + 1.0 / 64.0)).round() as u64;
            assert_eq!(map.sample(hour + TICKS / 32, rate.into()), after);
        }
    }

    #[test]
    fn a_tempo_change_counts_from_where_it_is() {
        let map = TempoMap::new(&[
            Tempo { at: 0, bpm: 60.0 },
            Tempo {
                at: 4 * TICKS,
                bpm: 120.0,
            },
        ]);
        assert_eq!(map.sample(4 * TICKS, 48_000.0), 4 * 48_000);
        assert_eq!(map.sample(6 * TICKS, 48_000.0), 5 * 48_000);
        let moment = map.moment(5 * 48_000, 48_000.0);
        assert_eq!((moment.beats, moment.bpm), (6.0, 120.0));
        assert_eq!(map.moment(48_000, 48_000.0).beats, 1.0);
        assert_eq!(map.next_change(9, 48_000.0), Some(4 * 48_000));
        assert_eq!(map.next_change(4 * 48_000, 48_000.0), None);
    }

    #[test]
    fn the_sample_a_change_is_on_has_the_new_tempo() {
        let tempos: Vec<Tempo> = (0..200)
            .map(|i| Tempo {
                at: i * 777,
                bpm: 60.0 + f64::from(i * 37 % 100) + 0.3,
            })
            .collect();
        let map = TempoMap::new(&tempos);
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let mut at = 0;
            for pair in tempos.windows(2) {
                let next = map.next_change(at, rate).unwrap();
                assert_eq!(map.moment(next - 1, rate).bpm, pair[0].bpm);
                assert_eq!(map.moment(next, rate).bpm, pair[1].bpm);
                at = next;
            }
            assert_eq!(map.next_change(at, rate), None);
        }
    }
}
