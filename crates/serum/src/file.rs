//! The `.fxp` file: a VST2 preset header around two zlib streams, the settings and then any
//! wavetables stored in the preset. The offsets were found by comparing many presets and by
//! loading altered ones into Serum; anything out of range reads as empty.

use miniz_oxide::{
    DataFormat, MZFlush, MZStatus,
    inflate::stream::{InflateState, inflate},
};

/// Above anything a preset can hold (two tables of 256 frames), so a junk file cannot ask for
/// much memory.
const LIMIT: usize = 5 << 20;
/// How many bytes of the second stream are oscillator A's table, then B's.
const TABLE_SIZES: usize = 18_792;

const SLOTS: usize = 16;
const SLOT_BYTES: usize = 40;
const NOISE_DIRECT: usize = 19_532;
const NOISE_DIRECT_OLD: usize = 15_050;
const TABLE_NAMES: usize = 15_368;
const NAME_BYTES: usize = 512;
/// The settings come in two sizes; the larger keeps its LFOs elsewhere.
const LARGE: usize = 100_000;

/// Where one LFO's segment curves, x positions and y positions are, each a run of `f64`.
struct Shape {
    curves: usize,
    x: usize,
    y: usize,
    points: usize,
}

pub struct Preset {
    pub chunk: Vec<u8>,
    /// Wavetables stored in the preset, for oscillator A and B; empty when there is none.
    pub tables: [Vec<f32>; 2],
}

/// Inflates one zlib stream. Returns it with how much of `data` it took.
fn unpack(data: &[u8]) -> Option<(Vec<u8>, usize)> {
    let mut state = InflateState::new_boxed(DataFormat::Zlib);
    let (mut out, mut used) = (Vec::new(), 0);
    let mut block = vec![0; 1 << 16];
    loop {
        let step = inflate(&mut state, data.get(used..)?, &mut block, MZFlush::None);
        used += step.bytes_consumed;
        out.extend_from_slice(block.get(..step.bytes_written)?);
        if out.len() > LIMIT {
            return None;
        }
        match step.status {
            Ok(MZStatus::StreamEnd) => return Some((out, used)),
            Ok(_) if step.bytes_consumed + step.bytes_written > 0 => {}
            _ => return None,
        }
    }
}

/// One row of the modulation matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    /// -1 to 1 of the destination knob's travel.
    pub amount: f32,
    /// 0 to 1, a second scaling of the amount.
    pub out: f32,
    pub source: u8,
    /// A second source that scales this one; 0 is none.
    pub via: u8,
    /// The index of Serum's parameter.
    pub dest: usize,
    /// A setting whose meaning is not known; nearly always 0.
    pub option: u8,
    /// Whether the source swings the knob both ways around where it is set.
    pub bipolar: bool,
}

/// A point of a drawn LFO as stored: y is measured from the top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    /// Of the segment starting here; 0.5 is a straight line.
    pub curve: f32,
}

impl Preset {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let tag = |at: usize, want: &[u8]| bytes.get(at..at + 4) == Some(want);
        if !tag(0, b"CcnK") || !tag(8, b"FPCh") {
            return Err("this is not an .fxp preset".into());
        }
        if !tag(16, b"XfsX") {
            return Err("this preset is for another plugin, not Serum".into());
        }
        let data = bytes.get(60..).ok_or("the preset is cut short")?;
        let (chunk, used) = unpack(data).ok_or("the preset's data is damaged")?;
        let mut preset = Self {
            chunk,
            tables: Default::default(),
        };
        let extra = data.get(used..).and_then(unpack).map(|(extra, _)| extra);
        let mut rest = extra.as_deref().unwrap_or_default();
        for (osc, table) in preset.tables.iter_mut().enumerate() {
            let at = preset.chunk.get(TABLE_SIZES + osc * 4..);
            let size = at
                .and_then(|b| b.first_chunk())
                .map_or(0, |b| usize::try_from(u32::from_le_bytes(*b)).unwrap_or(0));
            let Some((mine, after)) = rest.split_at_checked(size) else {
                break;
            };
            let samples = mine.as_chunks::<4>().0.iter();
            *table = samples.map(|b| f32::from_le_bytes(*b)).collect();
            rest = after;
        }
        Ok(preset)
    }

    fn bytes<const N: usize>(&self, at: usize) -> [u8; N] {
        let found = self.chunk.get(at..at + N).and_then(|b| b.try_into().ok());
        found.unwrap_or([0; N])
    }

    /// The rows in use, each with its number from 1.
    pub fn slots(&self) -> Vec<(usize, Slot)> {
        let number = |at| {
            let v = f32::from_le_bytes(self.bytes(at));
            if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        };
        (0..SLOTS)
            .map(|i| {
                let at = i * SLOT_BYTES;
                let [source] = self.bytes(at + 20);
                let [via] = self.bytes(at + 22);
                let [option] = self.bytes(at + 28);
                let [direction] = self.bytes(at + 12);
                let slot = Slot {
                    option,
                    bipolar: direction == 1,
                    amount: number(at + 4),
                    out: number(at + 8),
                    source,
                    via,
                    dest: usize::from(u16::from_le_bytes(self.bytes(at + 26))),
                };
                (i + 1, slot)
            })
            .filter(|(_, slot)| slot.source != 0 && slot.amount != 0.0)
            .collect()
    }

    /// Whether the noise goes straight to the output, past the effects. Serum does not list
    /// this as a parameter; the places were found by changing bytes and listening to Serum.
    pub fn noise_direct(&self) -> bool {
        let newer = self.chunk.get(NOISE_DIRECT..NOISE_DIRECT + 4);
        newer == Some(&1.0f32.to_le_bytes()[..]) || self.chunk.get(NOISE_DIRECT_OLD) == Some(&1)
    }

    /// The wavetable of oscillator A (0), B (1) or the noise sample (2), relative to Serum's
    /// folders.
    pub fn table_name(&self, which: usize) -> String {
        let start = TABLE_NAMES + which.min(2) * NAME_BYTES;
        let field = self.chunk.get(start..start + NAME_BYTES).unwrap_or(&[]);
        let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
        let name = String::from_utf8_lossy(&field[..end]);
        if name.chars().any(|c| c.is_control() || c == '\u{fffd}') {
            String::new()
        } else {
            // Some presets write the folder with a slash in front.
            name.trim_start_matches(['/', '\\']).to_owned()
        }
    }

    fn shape(&self, lfo: usize) -> Option<Shape> {
        if self.chunk.len() > LARGE {
            let start = 34_016 + lfo * 11_560;
            (lfo < 8).then_some(Shape {
                curves: start,
                x: start + 3_840,
                y: start + 7_680,
                points: 480,
            })
        } else {
            (lfo < 4).then_some(Shape {
                curves: 640 + lfo * 520,
                x: 2_720 + lfo * 520,
                y: 4_800 + lfo * 520,
                points: 64,
            })
        }
    }

    /// The shape of an LFO (from 0), or nothing if it cannot be read. LFO 5 to 8 can only be
    /// found in the larger settings.
    pub fn lfo(&self, lfo: usize) -> Vec<Point> {
        let Some(shape) = self.shape(lfo) else {
            return Vec::new();
        };
        let value = |block: usize, i: usize| {
            let at = block + i * 8;
            f64::from_le_bytes(self.bytes(at)) as f32
        };
        let inside = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
        let mut points: Vec<Point> = Vec::new();
        for i in 0..shape.points {
            let point = Point {
                x: value(shape.x, i),
                y: value(shape.y, i),
                curve: value(shape.curves, i),
            };
            let ordered = points.last().is_none_or(|last| point.x >= last.x);
            if !inside(point.x) || !inside(point.y) || !ordered {
                return Vec::new();
            }
            points.push(point);
            if point.x >= 1.0 {
                return points;
            }
        }
        Vec::new()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A preset built here, so no Xfer content is needed.
    pub(crate) fn fxp(chunk: &[u8]) -> Vec<u8> {
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(chunk, 6);
        let mut file = vec![0; 60];
        file[..4].copy_from_slice(b"CcnK");
        file[8..12].copy_from_slice(b"FPCh");
        file[16..20].copy_from_slice(b"XfsX");
        file.extend(packed);
        file
    }

    pub(crate) fn empty() -> Vec<u8> {
        vec![0; 20_704]
    }

    /// A preset with its own wavetables for A and B.
    pub(crate) fn fxp_with_tables(mut chunk: Vec<u8>, a: &[f32], b: &[f32]) -> Vec<u8> {
        for (i, table) in [a, b].iter().enumerate() {
            let at = TABLE_SIZES + i * 4;
            chunk[at..at + 4].copy_from_slice(&(table.len() as u32 * 4).to_le_bytes());
        }
        let extra: Vec<u8> = a.iter().chain(b).flat_map(|v| v.to_le_bytes()).collect();
        let mut file = fxp(&chunk);
        file.extend(miniz_oxide::deflate::compress_to_vec_zlib(&extra, 6));
        file
    }

    pub(crate) fn put_slot(chunk: &mut [u8], row: usize, slot: Slot) {
        let at = (row - 1) * SLOT_BYTES;
        chunk[at + 4..at + 8].copy_from_slice(&slot.amount.to_le_bytes());
        chunk[at + 8..at + 12].copy_from_slice(&slot.out.to_le_bytes());
        chunk[at + 12] = u8::from(slot.bipolar);
        chunk[at + 20] = slot.source;
        chunk[at + 22] = slot.via;
        chunk[at + 26..at + 28].copy_from_slice(&(slot.dest as u16).to_le_bytes());
    }

    pub(crate) fn put_name(chunk: &mut [u8], which: usize, name: &str) {
        let start = TABLE_NAMES + which * NAME_BYTES;
        chunk[start..start + name.len()].copy_from_slice(name.as_bytes());
    }

    pub(crate) fn put_lfo(chunk: &mut [u8], lfo: usize, points: &[[f64; 3]]) {
        let large = chunk.len() > LARGE;
        for (i, [x, y, curve]) in points.iter().enumerate() {
            let blocks = if large {
                let start = 34_016 + lfo * 11_560;
                [start + 3_840, start + 7_680, start]
            } else {
                [2_720, 4_800, 640].map(|block| block + lfo * 520)
            };
            for (block, v) in blocks.into_iter().zip([x, y, curve]) {
                let at = block + i * 8;
                chunk[at..at + 8].copy_from_slice(&v.to_le_bytes());
            }
        }
    }

    #[test]
    fn the_matrix_names_and_shapes_are_read_back() {
        let mut chunk = empty();
        let slot = Slot {
            amount: -0.5,
            out: 1.0,
            source: 5,
            via: 17,
            dest: 45,
            option: 0,
            bipolar: true,
        };
        put_slot(&mut chunk, 3, slot);
        put_name(&mut chunk, 1, "Analog/Saw.wav");
        let drawn = [[0.0, 1.0, 0.5], [0.25, 0.0, 0.75], [1.0, 1.0, 0.5]];
        put_lfo(&mut chunk, 2, &drawn);
        let preset = Preset::parse(&fxp(&chunk)).unwrap();
        assert_eq!(preset.slots(), [(3, slot)]);
        assert_eq!(preset.table_name(1), "Analog/Saw.wav");
        assert_eq!(preset.table_name(0), "");
        let shape = preset.lfo(2);
        assert_eq!(shape.len(), 3);
        let second = Point {
            x: 0.25,
            y: 0.0,
            curve: 0.75,
        };
        assert_eq!(shape[1], second);
    }

    #[test]
    fn junk_is_refused_or_read_as_nothing() {
        assert!(Preset::parse(b"").is_err());
        assert!(Preset::parse(b"RIFF....WAVE").is_err());
        let mut other = fxp(&empty());
        other[16..20].copy_from_slice(b"Nr8v");
        assert!(Preset::parse(&other).is_err());
        let mut damaged = fxp(&empty());
        damaged.truncate(70);
        assert!(Preset::parse(&damaged).is_err());
        // A stream far shorter than a preset: nothing to read, and no panic.
        let short = Preset::parse(&fxp(&[7; 100])).unwrap();
        assert!(short.table_name(2).is_empty() && short.lfo(3).is_empty());
        short.slots();
        let wild = Preset::parse(&fxp(&vec![0xff; 20_704])).unwrap();
        assert!(wild.table_name(0).is_empty() && wild.lfo(0).is_empty());
        assert!(wild.slots().is_empty());
    }

    #[test]
    fn the_larger_settings_keep_eight_shapes_elsewhere() {
        let mut chunk = vec![0; 172_736];
        put_lfo(&mut chunk, 6, &[[0.0, 1.0, 0.5], [1.0, 0.0, 0.5]]);
        let preset = Preset::parse(&fxp(&chunk)).unwrap();
        assert_eq!(preset.lfo(6).len(), 2);
        assert!(preset.lfo(8).is_empty());
    }

    #[test]
    fn stored_wavetables_are_split_between_the_oscillators() {
        let file = fxp_with_tables(empty(), &[0.5, -0.5], &[0.25, 0.0, 1.0]);
        let preset = Preset::parse(&file).unwrap();
        assert_eq!(preset.tables, [vec![0.5, -0.5], vec![0.25, 0.0, 1.0]]);
        assert!(Preset::parse(&fxp(&empty())).unwrap().tables[0].is_empty());
        // Sizes that do not fit what follows are ignored.
        let mut chunk = empty();
        chunk[TABLE_SIZES..TABLE_SIZES + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Preset::parse(&fxp(&chunk)).unwrap().tables[0].is_empty());
    }

    #[test]
    fn a_huge_stream_is_refused() {
        assert!(Preset::parse(&fxp(&vec![0; LIMIT + 1])).is_err());
    }
}
