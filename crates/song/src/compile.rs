//! Turns a track into the flat list of notes that is played, with clips cut, repeated and laid end
//! to end. Only this reaches the audio thread.

use crate::document::{Content, Lane, Point, Target, Tempo, Track};

/// The most notes one track can play. Far more than music needs, so that a tiny loop in a huge clip
/// cannot use up the memory.
pub const MOST_NOTES: usize = 1 << 20;

/// A note as played, in ticks from the start of the song.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Played {
    pub at: u32,
    /// Always after `at`.
    pub end: u32,
    pub velocity: f32,
    /// Always below 128.
    pub note: u32,
}

impl Played {
    /// Lists of these cross from one WebAssembly memory to another as bytes.
    pub fn to_bytes(self) -> [u8; 16] {
        let words = [self.at, self.end, self.velocity.to_bits(), self.note];
        let mut bytes = [0; 16];
        for (to, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *to = word.to_le_bytes();
        }
        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> Vec<Self> {
        let (notes, _) = bytes.as_chunks::<16>();
        let read =
            |b: &[u8; 16], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let note = |b| Self {
            at: read(b, 0),
            end: read(b, 4),
            velocity: f32::from_bits(read(b, 8)),
            note: read(b, 12),
        };
        notes.iter().map(note).collect()
    }
}

/// Reads what `lanes_to_bytes` and `tempos_to_bytes` write. Gives nothing past the end.
struct Words<'a>(&'a [u8]);

impl Words<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (taken, left) = self.0.split_first_chunk::<N>()?;
        self.0 = left;
        Some(*taken)
    }

    fn word(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn text(&mut self, length: u32) -> Option<String> {
        let (taken, left) = self.0.split_at_checked(length as usize)?;
        self.0 = left;
        Some(String::from_utf8_lossy(taken).into_owned())
    }
}

/// A track's automation, to cross from one WebAssembly memory to another without being read as JSON
/// on the audio thread. Lanes of a kind this version does not know are left out.
pub fn lanes_to_bytes(lanes: &[Lane]) -> Vec<u8> {
    let mut out = Vec::new();
    for lane in lanes {
        let (kind, name) = match &lane.target {
            Target::Volume => (0u32, ""),
            Target::Pan => (1, ""),
            Target::Param { param } => (2, param.as_str()),
            Target::Unknown(_) => continue,
        };
        for word in [lane.id, kind, name.len() as u32, lane.points.len() as u32] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(name.as_bytes());
        for point in &lane.points {
            out.extend_from_slice(&point.at.to_le_bytes());
            out.extend_from_slice(&point.value.to_le_bytes());
        }
    }
    out
}

/// Stops at the first that is damaged.
pub fn lanes_from_bytes(bytes: &[u8]) -> Vec<Lane> {
    let mut words = Words(bytes);
    let mut lane = || {
        let (id, kind, name, count) = (words.word()?, words.word()?, words.word()?, words.word()?);
        let name = words.text(name)?;
        let target = match kind {
            0 => Target::Volume,
            1 => Target::Pan,
            2 => Target::Param { param: name },
            _ => return None,
        };
        let mut points = Vec::new();
        for _ in 0..count {
            let at = words.word()?;
            let value = f32::from_le_bytes(words.take()?);
            points.push(Point { at, value });
        }
        Some(Lane { id, target, points })
    };
    std::iter::from_fn(&mut lane).collect()
}

pub fn tempos_to_bytes(tempos: &[Tempo]) -> Vec<u8> {
    let mut out = Vec::new();
    for tempo in tempos {
        out.extend_from_slice(&tempo.at.to_le_bytes());
        out.extend_from_slice(&tempo.bpm.to_le_bytes());
    }
    out
}

pub fn tempos_from_bytes(bytes: &[u8]) -> Vec<Tempo> {
    let mut words = Words(bytes);
    let mut tempo = || {
        let at = words.word()?;
        let bpm = f64::from_le_bytes(words.take()?);
        Some(Tempo { at, bpm })
    };
    std::iter::from_fn(&mut tempo).collect()
}

/// The notes in the order they start. No two of one pitch overlap. `track` must be settled, as it
/// is when read from a file.
pub fn compile(track: &Track) -> Vec<Played> {
    let mut out = Vec::new();
    for clip in &track.clips {
        let Content::Notes(pattern) = &clip.content else {
            continue;
        };
        let (start, end) = (i64::from(clip.at), i64::from(clip.end()));
        let cycle = i64::from(pattern.cycle.max(1));
        let mut from = start - i64::from(pattern.offset);
        if pattern.notes.first().is_none_or(|n| n.at >= pattern.cycle) {
            continue;
        }
        while from < end {
            for note in &pattern.notes {
                let at = from + i64::from(note.at);
                if note.at >= pattern.cycle || at >= end {
                    break;
                }
                // Begun before the clip does, so not heard.
                if at < start {
                    continue;
                }
                if out.len() == MOST_NOTES {
                    return out;
                }
                // A note is cut where the loop repeats.
                let stop = from + i64::from(note.end()).min(cycle);
                out.push(Played {
                    at: at as u32,
                    end: stop.min(end) as u32,
                    velocity: note.velocity,
                    note: note.note.into(),
                });
            }
            from += cycle;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Clip, Instrument, Note, Pattern};

    /// Clips as (at, length, loop, offset), all with the same three notes.
    fn play(clips: &[(u32, u32, u32, u32)]) -> Vec<(u32, u32, u32)> {
        let notes = [(0, 100, 60), (50, 400, 64), (300, 100, 67)];
        let notes = notes.map(|(at, length, note)| Note {
            id: 0,
            at,
            length,
            note,
            velocity: 1.0,
        });
        let clips = clips.iter().map(|&(at, length, cycle, offset)| Clip {
            id: 0,
            at,
            length,
            content: Content::Notes(Pattern {
                cycle,
                offset,
                notes: notes.to_vec(),
            }),
        });
        let track = Track {
            id: 0,
            name: String::new(),
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            frozen: false,
            instrument: Instrument::Tern {
                patch: "".into(),
                preset: "".into(),
            },
            clips: clips.collect(),
            lanes: Vec::new(),
        };
        let found = compile(&track);
        assert!(found.is_sorted_by_key(|n| n.at));
        assert!(found.iter().all(|n| n.end > n.at));
        found.iter().map(|n| (n.at, n.end, n.note)).collect()
    }

    #[test]
    fn a_clip_repeats_its_loop_and_cuts_what_crosses_an_edge() {
        let twice = [
            (1000, 1100, 60),
            (1050, 1400, 64),
            (1300, 1400, 67),
            (1400, 1500, 60),
            (1450, 1620, 64),
        ];
        assert_eq!(play(&[(1000, 620, 400, 0)]), twice);
    }

    #[test]
    fn an_offset_starts_part_way_without_the_notes_already_begun() {
        let expected = [(0, 100, 67), (100, 200, 60), (150, 500, 64), (400, 500, 67)];
        assert_eq!(play(&[(0, 500, 400, 300)]), expected);
    }

    #[test]
    fn notes_past_the_loop_are_not_played_and_clips_follow_one_another() {
        let expected = [(0, 40, 60), (40, 80, 60), (500, 540, 60)];
        assert_eq!(play(&[(0, 80, 40, 0), (500, 40, 40, 0)]), expected);
    }

    #[test]
    fn lanes_and_tempos_cross_as_bytes() {
        let point = |at, value| Point { at, value };
        let param = "filter1.cutoff".to_owned();
        let lanes = [
            Lane {
                id: 3,
                target: Target::Volume,
                points: vec![point(0, 0.5), point(0, 1.0)],
            },
            Lane {
                id: 9,
                target: Target::Param { param },
                points: vec![point(7, 0.25)],
            },
        ];
        let bytes = lanes_to_bytes(&lanes);
        assert_eq!(lanes_from_bytes(&bytes), lanes);
        for cut in 0..bytes.len() {
            assert!(lanes_from_bytes(&bytes[..cut]).len() < 2);
        }
        let tempos = [(0, 120.0), (960, 90.5)].map(|(at, bpm)| Tempo { at, bpm });
        assert_eq!(tempos_from_bytes(&tempos_to_bytes(&tempos)), tempos);
    }

    #[test]
    fn a_tiny_loop_cannot_fill_the_memory() {
        assert_eq!(play(&[(0, 1 << 28, 30, 0)]).len(), MOST_NOTES);
    }
}
