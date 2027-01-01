//! Standard MIDI files. One is made from what each track plays, so clips and their repeats come out
//! as plain notes. One that is read becomes a song with a clip for each track.

use std::collections::BTreeSet;

use crate::{
    compile::{MOST_NOTES, compile},
    document::{
        Clip, Content, Cycle, FASTEST, FORMAT, Id, Instrument, LONGEST, MOST_TEMPOS, MOST_TRACKS,
        Meter, Note, Pattern, SHORTEST_LOOP, SLOWEST, STRAIGHT, Song, TICKS, Tempo, Track,
    },
    edit::LONGEST_NAME,
    pads::{HIGHEST_PAD, LOWEST_PAD, Pad},
};

/// The longest time between two events that a file can say.
const LONGEST_WAIT: u32 = 0x0fff_ffff;
const NAME: u8 = 0x03;
const END: u8 = 0x2f;
const TEMPO: u8 = 0x51;
const METER: u8 = 0x58;

fn chunk(out: &mut Vec<u8>, kind: [u8; 4], body: &[u8]) {
    out.extend_from_slice(&kind);
    // Far below 4 GB: a track has at most `MOST_NOTES`.
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
}

fn number(out: &mut Vec<u8>, value: u32) {
    for place in (1..4).rev().filter(|place| value >> (7 * place) > 0) {
        out.push((value >> (7 * place)) as u8 & 0x7f | 0x80);
    }
    out.push(value as u8 & 0x7f);
}

fn meta(out: &mut Vec<u8>, kind: u8, data: &[u8]) {
    meta_after(out, 0, kind, data);
}

fn meta_after(out: &mut Vec<u8>, wait: u32, kind: u8, data: &[u8]) {
    number(out, wait);
    out.extend_from_slice(&[0xff, kind]);
    number(out, data.len() as u32);
    out.extend_from_slice(data);
}

/// Has every track, also those that are muted.
pub fn to_midi(song: &Song) -> Vec<u8> {
    let mut out = Vec::new();
    let mut head = Vec::new();
    let tracks = u16::try_from(song.tracks.len() + 1).unwrap_or(u16::MAX);
    // Format 1: tracks that play together, the first with the tempo.
    for word in [1, tracks, TICKS as u16] {
        head.extend_from_slice(&word.to_be_bytes());
    }
    chunk(&mut out, *b"MThd", &head);

    let mut time = Vec::new();
    let beat = |tempo: &Tempo| ((60_000_000.0 / tempo.bpm).round() as u32).to_be_bytes();
    if let Some(tempo) = song.tempo.first() {
        meta(&mut time, TEMPO, &beat(tempo)[1..]);
    }
    if let Some(meter) = song.meter.first() {
        // The unit as a power of two, then clicks and 32nd notes, which are as everyone has them.
        let unit = meter.unit.trailing_zeros() as u8;
        meta(&mut time, METER, &[meter.beats as u8, unit, 24, 8]);
    }
    for (before, tempo) in song.tempo.iter().zip(song.tempo.iter().skip(1)) {
        let wait = (tempo.at - before.at).min(LONGEST_WAIT);
        meta_after(&mut time, wait, TEMPO, &beat(tempo)[1..]);
    }
    meta(&mut time, END, &[]);
    chunk(&mut out, *b"MTrk", &time);

    for (track, title) in song.tracks.iter().zip(song.titles()) {
        let mut body = Vec::new();
        meta(&mut body, NAME, title.as_bytes());
        // At one time, notes end before others begin.
        let mut events = Vec::new();
        for note in compile(track) {
            let loud = (note.velocity * 127.0).round().clamp(1.0, 127.0) as u8;
            events.push((note.at, true, note.note as u8, loud));
            events.push((note.end, false, note.note as u8, 64));
        }
        events.sort_unstable();
        let channel = match track.instrument {
            Instrument::Drums { .. } => DRUMS,
            _ => 0,
        };
        let mut last = 0;
        for (at, on, note, velocity) in events {
            number(&mut body, (at - last).min(LONGEST_WAIT));
            let status = if on { 0x90 } else { 0x80 };
            body.extend_from_slice(&[status | channel, note, velocity]);
            last = at;
        }
        meta(&mut body, END, &[]);
        chunk(&mut out, *b"MTrk", &body);
    }
    out
}

/// Bytes still to read. Each read gives nothing once they have run out.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, left) = self.0.split_at_checked(count)?;
        self.0 = left;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn number(&mut self) -> Option<u32> {
        let mut value = 0;
        for _ in 0..4 {
            let byte = self.byte()?;
            value = value << 7 | u32::from(byte & 0x7f);
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    }

    fn chunk(&mut self) -> Option<(&'a [u8], &'a [u8])> {
        let kind = self.take(4)?;
        let length = self.take(4)?;
        let length = length.iter().fold(0, |n, b| n << 8 | usize::from(*b));
        // What there is of one that was cut off.
        let length = length.min(self.0.len());
        Some((kind, self.take(length)?))
    }
}

/// Channel 10, counted from 0, is the one for drums.
const DRUMS: u8 = 9;
/// The other bass drum of General MIDI, which has no pad of its own.
const ACOUSTIC_KICK: u8 = 35;

/// Gives each drum hit its pad's note, and takes out those that have none. Says whether any had
/// none.
fn to_pads(notes: &mut Vec<Raw>) -> bool {
    for note in notes.iter_mut() {
        if note.2 == ACOUSTIC_KICK {
            note.2 = LOWEST_PAD;
        }
    }
    let all = notes.len();
    notes.retain(|n| (LOWEST_PAD..=HIGHEST_PAD).contains(&n.2));
    notes.len() < all
}

/// A note in the file's own ticks: start, end, pitch and velocity.
type Raw = (u64, u64, u8, u8);

/// The notes of one channel.
struct Channel {
    notes: Vec<Raw>,
    /// The start and velocity of those that are down.
    down: [Option<(u64, u8)>; 128],
}

impl Channel {
    const fn new() -> Self {
        Self {
            notes: Vec::new(),
            down: [None; 128],
        }
    }

    fn end(&mut self, note: u8, at: u64) {
        if let Some((from, velocity)) = self.down[usize::from(note)].take() {
            self.notes.push((from, at.max(from + 1), note, velocity));
        }
    }
}

#[derive(Default)]
struct Found {
    /// By time, as read: microseconds in a quarter note.
    tempos: Vec<(u64, u32)>,
    meters: Vec<(u64, Meter)>,
    pedal: bool,
    cut: bool,
}

/// Reads one track's notes by channel, and its name.
fn read_track(body: &[u8], found: &mut Found) -> (String, [Channel; 16]) {
    let mut channels = [const { Channel::new() }; 16];
    let mut name = String::new();
    let mut bytes = Bytes(body);
    let mut at = 0u64;
    let mut status = 0u8;
    let mut event = |bytes: &mut Bytes| -> Option<bool> {
        at += u64::from(bytes.number()?);
        let first = *bytes.0.first()?;
        // The status can be left out where it is the same as before.
        if first >= 0x80 {
            bytes.take(1)?;
            status = first;
        }
        if status == 0xff {
            let kind = bytes.byte()?;
            let length = bytes.number()? as usize;
            let data = bytes.take(length)?;
            match (kind, data) {
                (END, _) => return Some(false),
                (NAME, _) if name.is_empty() => {
                    let text = String::from_utf8_lossy(data);
                    let clean = text.chars().filter(|c| !c.is_control());
                    name = clean.take(LONGEST_NAME).collect();
                }
                (TEMPO, [a, b, c]) => {
                    let beat = u32::from_be_bytes([0, *a, *b, *c]);
                    found.tempos.push((at, beat));
                }
                (METER, [beats, unit, ..]) if *beats > 0 && *beats <= 32 && *unit <= 5 => {
                    let meter = Meter {
                        at: 0,
                        beats: (*beats).into(),
                        unit: 1 << unit,
                    };
                    found.meters.push((at, meter));
                }
                _ => {}
            }
            return Some(true);
        }
        if status >= 0xf0 {
            let length = bytes.number()? as usize;
            bytes.take(length)?;
            return Some(true);
        }
        if status < 0x80 {
            return None;
        }
        let channel = &mut channels[usize::from(status & 0x0f)];
        let one = bytes.byte()? & 0x7f;
        // Programs and pressure have one number, and the rest two.
        let two = match status >> 4 {
            0xc | 0xd => 0,
            _ => bytes.byte()? & 0x7f,
        };
        match status >> 4 {
            0x8 => channel.end(one, at),
            0x9 => {
                // A key that is down already is played again. No velocity lets it go.
                channel.end(one, at);
                if two > 0 {
                    channel.down[usize::from(one)] = Some((at, two));
                }
            }
            0xb if one == 64 && two >= 64 => found.pedal = true,
            _ => {}
        }
        Some(true)
    };
    let whole = loop {
        match event(&mut bytes) {
            Some(true) => {}
            Some(false) => break true,
            // Some leave the end out.
            None => break bytes.0.is_empty(),
        }
    };
    found.cut |= !whole;
    for channel in &mut channels {
        for note in 0..128 {
            channel.end(note, at);
        }
        channel.notes.sort_unstable();
    }
    (name, channels)
}

/// Reads a file from anywhere, and never panics. Also returns a warning for each thing in it that a
/// song cannot have yet.
pub fn from_midi(file: &[u8]) -> Result<(Song, Vec<String>), String> {
    let mut chunks = Bytes(file);
    let head = chunks.chunk().filter(|(kind, _)| *kind == b"MThd");
    let Some((_, &[_, format, _, _, high, low, ..])) = head else {
        return Err("not a MIDI file".into());
    };
    if format > 1 {
        return Err("a MIDI file of a kind that is hardly ever used (format 2)".into());
    }
    let division = u64::from(u16::from_be_bytes([high, low]));
    if division == 0 || high >= 0x80 {
        return Err("the MIDI file counts in film frames and not in beats".into());
    }

    let mut found = Found::default();
    let mut parts = Vec::new();
    let mut unplayed = false;
    while let Some((kind, body)) = chunks.chunk() {
        if kind != b"MTrk" {
            continue;
        }
        let (name, channels) = read_track(body, &mut found);
        let used = channels.iter().filter(|c| !c.notes.is_empty()).count();
        for (number, mut channel) in (1..).zip(channels) {
            let drums = number == i32::from(DRUMS) + 1;
            if drums {
                unplayed |= to_pads(&mut channel.notes);
            }
            if channel.notes.is_empty() {
                continue;
            }
            let name = match (name.trim(), used) {
                ("", 1) if format == 1 => String::new(),
                ("", _) => format!("Channel {number}"),
                (name, 1) => name.to_owned(),
                (name, _) => format!("{name} {number}"),
            };
            parts.push((name, drums, channel.notes));
        }
    }
    let count: usize = parts.iter().map(|(_, _, notes)| notes.len()).sum();
    if count == 0 {
        return Err("there are no notes in the MIDI file".into());
    }
    if count > MOST_NOTES || parts.len() > MOST_TRACKS {
        return Err("there is too much in the MIDI file".into());
    }

    let mut warnings = Vec::new();
    let mut warn = |on: bool, text: &str| {
        if on {
            warnings.push(text.to_owned());
        }
    };
    found.tempos.sort_by_key(|t| t.0);
    found.meters.sort_by_key(|m| m.0);
    found.tempos.dedup_by_key(|t| t.1);
    found.meters.dedup_by_key(|m| m.1);
    warn(
        found.cut,
        "part of the MIDI file is damaged, and is missing",
    );
    let one = "the time signature changes in the MIDI file, and the song has only the first";
    warn(found.meters.len() > 1, one);
    let none = "some drum hits in the MIDI file have no pad, and were left out";
    warn(unplayed, none);
    warn(found.pedal, "the MIDI file's sustain pedal was left out");

    // Until it says one, the tempo is 120.
    let mut tempo = vec![Tempo { at: 0, bpm: 120.0 }];
    for (at, beat) in found.tempos {
        let at = (at.saturating_mul(TICKS.into()) + division / 2) / division;
        let Some(at) = u32::try_from(at).ok().filter(|at| *at <= LONGEST) else {
            break;
        };
        // They are by time, and of two at one time the last counts.
        if tempo.last().is_some_and(|t| t.at == at) {
            tempo.pop();
        }
        let bpm = (60_000_000.0 / f64::from(beat.max(1))).clamp(SLOWEST, FASTEST);
        tempo.push(Tempo { at, bpm });
    }
    let many = "the tempo changes too often in the MIDI file, and the last changes were left out";
    warn(tempo.len() > MOST_TEMPOS, many);
    tempo.truncate(MOST_TEMPOS);
    let usual = Meter {
        at: 0,
        beats: 4,
        unit: 4,
    };
    let meter = found.meters.first().map_or(usual, |m| m.1);
    let bar = u64::from(meter.beats * 4 * TICKS / meter.unit);
    let mut ids = 1..Id::MAX;
    let mut next = || ids.next().unwrap_or(Id::MAX);
    let mut tracks = Vec::new();
    let mut end = 0;
    for (name, drums, notes) in parts {
        let ticks = |at: u64| (at * u64::from(TICKS) + division / 2) / division;
        let first = notes.iter().map(|n| ticks(n.0)).min().unwrap_or(0) / bar * bar;
        let last = notes.iter().map(|n| ticks(n.1)).max().unwrap_or(0);
        let last = last.max(first + 1).next_multiple_of(bar);
        if last > u64::from(LONGEST) {
            return Err("the MIDI file is too long".into());
        }
        // All below `LONGEST`, so they fit.
        let (at, length) = (first as u32, (last - first) as u32);
        let mut track = Track::new(next(), next(), name);
        let id = track.clips[0].id;
        if drums {
            let used: BTreeSet<u8> = notes.iter().map(|n| n.2).collect();
            let pads = used.into_iter().map(Pad::general).collect();
            track.instrument = Instrument::Drums { pads };
        }
        let notes = notes.into_iter().map(|(from, to, note, velocity)| {
            let from = ticks(from);
            Note {
                id: next(),
                at: (from - first) as u32,
                length: ticks(to).saturating_sub(from).max(1) as u32,
                note,
                velocity: f32::from(velocity) / 127.0,
                pitch: 0,
                chance: 1.0,
            }
        });
        let mut pattern = Pattern {
            cycle: length.max(SHORTEST_LOOP),
            offset: 0,
            swing: STRAIGHT,
            notes: notes.collect(),
        };
        pattern.settle();
        track.clips = vec![Clip {
            id,
            at,
            length,
            content: Content::Notes(pattern),
        }];
        end = end.max(at + length);
        tracks.push(track);
    }
    let mut song = Song {
        format: FORMAT,
        next_id: 0,
        tempo,
        meter: vec![meter],
        cycle: Some(Cycle {
            start: 0,
            end: end.max(SHORTEST_LOOP),
            on: false,
        }),
        tracks,
        effects: Vec::new(),
    };
    warnings.extend(song.settle()?);
    Ok((song, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edit, Editor, NewClip, NewNote, Played};

    const BAR: u32 = 4 * TICKS;

    /// Two tracks, the second with a clip that repeats and one that begins part way.
    fn song() -> Song {
        let mut editor = Editor::new(Song::start());
        let other = editor
            .edit(Edit::AddTrack {
                after: None,
                pads: None,
            })
            .unwrap()
            .ids[0];
        let clip = |track, at, length, offset| NewClip {
            track,
            at,
            length,
            cycle: BAR,
            offset,
            swing: 50,
            notes: (0..8)
                .map(|i| NewNote {
                    at: i * 480,
                    length: 480 + i * 7,
                    note: 40 + i as u8 % 3,
                    velocity: (1 + i * 15) as f32 / 127.0,
                    pitch: 0,
                    chance: 1.0,
                })
                .collect(),
        };
        let clips = vec![
            clip(1, BAR, BAR, 0),
            clip(other, BAR / 2, 3 * BAR, 0),
            clip(other, 5 * BAR, BAR, 700),
        ];
        editor.edit(Edit::AddClips { clips }).unwrap();
        for (at, bpm) in [(0, 133.0), (BAR, 90.0), (BAR + 1, 91.0)] {
            editor.edit(Edit::SetTempo { at, bpm }).unwrap();
        }
        editor.song().clone()
    }

    fn played(song: &Song) -> Vec<Vec<Played>> {
        song.tracks.iter().map(compile).collect()
    }

    #[test]
    fn a_song_comes_back_from_midi_as_it_sounded() {
        let song = song();
        let (again, warnings) = from_midi(&to_midi(&song)).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(again.tracks[1].name, "Rubber Band 2");
        assert_eq!(again.tempo.len(), 3);
        for (now, then) in again.tempo.iter().zip(&song.tempo) {
            assert_eq!(now.at, then.at);
            assert!((now.bpm - then.bpm).abs() < 0.001);
        }
        assert_eq!(again.meter, song.meter);
        for (now, then) in played(&again).iter().zip(played(&song)) {
            assert_eq!(now.len(), then.len());
            for (a, b) in now.iter().zip(then) {
                assert_eq!((a.at, a.end, a.note), (b.at, b.end, b.note));
                assert!((a.velocity - b.velocity).abs() < 0.001);
            }
        }
        // A clip begins at the bar that its first note is in.
        assert_eq!((again.tracks[1].clips[0].at, song.tracks.len()), (0, 2));
    }

    #[test]
    fn the_bytes_are_as_the_standard_has_them() {
        let mut song = Song::start();
        song.tracks[0].name = "A".into();
        if let Content::Notes(pattern) = &mut song.tracks[0].clips[0].content {
            pattern.notes.push(Note {
                id: 3,
                at: 0,
                length: 200,
                note: 60,
                velocity: 1.0,
                pitch: 0,
                chance: 1.0,
            });
        }
        let head = b"MThd\0\0\0\x06\0\x01\0\x02\x03\xc0";
        let time =
            b"MTrk\0\0\0\x13\0\xff\x51\x03\x07\xa1\x20\0\xff\x58\x04\x04\x02\x18\x08\0\xff\x2f\0";
        let track = b"MTrk\0\0\0\x12\0\xff\x03\x01A\0\x90\x3c\x7f\x81\x48\x80\x3c\x40\0\xff\x2f\0";
        assert_eq!(to_midi(&song), [&head[..], time, track].concat());
    }

    /// A file of one track, format 0, with 96 ticks to a quarter note.
    fn file(events: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        chunk(&mut out, *b"MThd", &[0, 0, 0, 1, 0, 96]);
        chunk(&mut out, *b"MTrk", events);
        out
    }

    #[test]
    fn the_ways_others_write_files_are_read() {
        let events = [
            // Channel 1, with no velocity to end a note, and no status where it is the same.
            &[0, 0x90, 60, 100, 48, 60, 0, 0, 62, 100, 48, 62, 0][..],
            // A system message, a program, a pedal, and channel 10.
            &[0, 0xf0, 2, 1, 0xf7, 0, 0xc9, 5, 0, 0xb9, 64, 127],
            &[96, 0x99, 36, 127],
            // Played again without being let go, and then held to the end.
            &[96, 0x99, 36, 127, 96, 0xff, 0x2f, 0],
        ];
        let (song, warnings) = from_midi(&file(&events.concat())).unwrap();
        assert_eq!(warnings, ["the MIDI file's sustain pedal was left out"]);
        let names: Vec<_> = song.tracks.iter().map(|t| &t.name).collect();
        assert_eq!(names, ["Channel 1", "Channel 10"]);
        let times =
            |notes: &[Played]| -> Vec<_> { notes.iter().map(|n| (n.at, n.end, n.note)).collect() };
        let [first, second] = &played(&song)[..] else {
            unreachable!()
        };
        assert_eq!(times(first), [(0, 480, 60), (480, 960, 62)]);
        assert_eq!(times(second), [(1920, 2880, 36), (2880, 3840, 36)]);
        assert_eq!(song.tempo[0].bpm, 120.0);
    }

    #[test]
    fn what_a_song_cannot_have_is_said() {
        let events = [
            &[0, 0xff, 0x58, 4, 4, 2, 24, 8, 0, 0x90, 60, 100][..],
            &[96, 0xff, 0x58, 4, 3, 2, 24, 8, 0, 0x80, 60, 0],
        ];
        let (_, warnings) = from_midi(&file(&events.concat())).unwrap();
        // The end was left out, which is no damage.
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("time signature changes"));
        let error = |bytes: &[u8]| from_midi(bytes).unwrap_err();
        assert!(error(b"RIFF").contains("not a MIDI file"));
        assert!(error(&file(&[0, 0xff, 0x2f, 0])).contains("no notes"));
        let far = [0xff, 0xff, 0xff, 0x7f, 0x90, 60, 100, 1, 60, 0];
        assert!(error(&file(&far)).contains("too long"));
    }

    #[test]
    fn a_damaged_file_never_panics() {
        let good = to_midi(&song());
        let mut state = 9u32;
        let mut dice = |n: usize| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as usize % n
        };
        let mut read = 0;
        for _ in 0..20_000 {
            let mut bad = good.clone();
            for _ in 0..=dice(6) {
                let at = dice(bad.len());
                bad[at] = dice(256) as u8;
            }
            bad.truncate(if dice(3) == 0 {
                dice(bad.len())
            } else {
                bad.len()
            });
            if let Ok((song, _)) = from_midi(&bad) {
                let mut settled = song.clone();
                settled.settle().unwrap();
                assert_eq!(settled, song);
                read += 1;
            }
        }
        assert!(read > 1000, "{read}");
    }
}
