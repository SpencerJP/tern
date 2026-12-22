//! Offline rendering through the same `Engine::process` the plugin calls.

use std::collections::BTreeMap;

use tern_engine::{
    Engine, EngineConfig, Event, FxOrder, LfoShape, ModTable, Point, Route, TimedEvent, Transport,
    UserTable, layout, patch::lfo_source,
};

use crate::wav::Audio;

const MAX_SECONDS: f64 = 600.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub number: u8,
    pub start: f64,
    pub length: f64,
    /// 1..127, as in MIDI.
    pub velocity: u8,
}

/// `C4` is middle C, MIDI note 60. Ableton calls the same key C3.
fn note_number(name: &str) -> Option<u8> {
    let mut chars = name.chars();
    let base = match chars.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    let (shift, octave) = match rest.chars().next()? {
        '#' => (1, &rest[1..]),
        'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let number = (octave
        .parse::<i32>()
        .ok()?
        .checked_add(1)?
        .checked_mul(12)?)
    .checked_add(base + shift)?;
    u8::try_from(number).ok().filter(|n| *n <= 127)
}

/// `NOTE:START:LENGTH[:VELOCITY]`, comma-separated, times in seconds.
pub fn parse_notes(text: &str) -> Result<Vec<Note>, String> {
    text.split(',')
        .map(|item| {
            let parts: Vec<&str> = item.trim().split(':').collect();
            let bad = || format!("bad note `{item}`; use NOTE:START:LENGTH[:VELOCITY]");
            let (name, start, length, velocity) = match parts[..] {
                [n, s, l] => (n, s, l, "100"),
                [n, s, l, v] => (n, s, l, v),
                _ => return Err(bad()),
            };
            let time = |t: &str| {
                let value: f64 = t.parse().map_err(|_| bad())?;
                let allowed = (0.0..=MAX_SECONDS).contains(&value);
                if allowed { Ok(value) } else { Err(bad()) }
            };
            Ok(Note {
                number: note_number(name).ok_or_else(bad)?,
                start: time(start)?,
                length: time(length)?,
                velocity: velocity
                    .parse()
                    .ok()
                    .filter(|v| (1..=127).contains(v))
                    .ok_or_else(bad)?,
            })
        })
        .collect()
}

pub struct Settings {
    /// One per parameter, in `layout()` order.
    pub values: Vec<f32>,
    /// Imported wavetables by oscillator, from 0.
    pub tables: BTreeMap<usize, UserTable>,
    pub routes: Vec<Route>,
    pub lfos: BTreeMap<String, Vec<Point>>,
    /// Effect names, first to last. Empty means the usual order.
    pub fx_order: Vec<String>,
    pub notes: Vec<Note>,
    pub seed: u64,
    pub rate: u32,
    pub block: usize,
}

pub fn render(settings: &Settings) -> Audio {
    let rate = f64::from(settings.rate);
    let at = |seconds: f64| (seconds * rate).round() as usize;
    let mut events = Vec::new();
    for note in &settings.notes {
        let on = Event::NoteOn {
            note: note.number,
            velocity: f32::from(note.velocity) / 127.0,
        };
        events.push((at(note.start), 1, on));
        let off = Event::NoteOff { note: note.number };
        events.push((at(note.start + note.length).max(at(note.start) + 1), 0, off));
    }
    // At the same sample, end the old note before starting the next.
    events.sort_by_key(|e| (e.0, e.1));

    let release = layout()
        .index_of("env1.release")
        .map_or(0.0, |i| f64::from(settings.values[i]));
    let mut engine = Engine::new(EngineConfig {
        seed: settings.seed,
    });
    for (index, value) in settings.values.iter().enumerate() {
        engine.set_param(index, *value);
    }
    engine.prepare(settings.rate as f32);
    engine.set_fx_order(FxOrder::from_names(&settings.fx_order).0);
    // Applies the order at once, before anything sounds.
    engine.reset();
    // Long enough for the release and then whatever the effects still hold.
    let tail = release + 0.05 + f64::from(engine.tail_seconds());
    let last = events.last().map_or(0, |e| e.0);
    let total = (last + at(tail)).min(at(MAX_SECONDS));
    for (osc, table) in &settings.tables {
        match table.build() {
            Ok(built) => drop(engine.swap_table(*osc, Some(built))),
            Err(e) => eprintln!("warning: {e}"),
        }
    }

    let (mods, warnings) = ModTable::build(&settings.routes);
    warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    drop(engine.swap_mods(mods));
    for (name, points) in &settings.lfos {
        match (lfo_source(name), LfoShape::from_points(points)) {
            (Some(source), Ok(shape)) => drop(engine.swap_shape(source, Some(shape))),
            (_, Err(e)) => eprintln!("warning: {name}: {e}"),
            (None, _) => eprintln!("warning: there is no {name}"),
        }
    }

    let (mut left, mut right) = (vec![0.0; total], vec![0.0; total]);
    let mut next = 0;
    let mut pos = 0;
    let mut local = Vec::new();
    while pos < total {
        let end = (pos + settings.block.max(1)).min(total);
        local.clear();
        while next < events.len() && events[next].0 < end {
            local.push(TimedEvent {
                offset: events[next].0 - pos,
                event: events[next].2,
            });
            next += 1;
        }
        let out = [&mut left[pos..end], &mut right[pos..end]];
        engine.process(out, &local, &Transport::default());
        pos = end;
    }
    Audio {
        rate: settings.rate,
        left,
        right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::analyze;

    fn settings(notes: &str, block: usize) -> Settings {
        let mut values = layout().defaults();
        let random = layout().index_of("osc1.random").unwrap();
        values[random] = 100.0;
        Settings {
            values,
            tables: BTreeMap::new(),
            routes: Vec::new(),
            lfos: BTreeMap::new(),
            fx_order: Vec::new(),
            notes: parse_notes(notes).unwrap(),
            seed: 3,
            rate: 48_000,
            block,
        }
    }

    #[test]
    fn note_names_follow_c4_is_60() {
        assert_eq!(note_number("C4"), Some(60));
        assert_eq!(note_number("A4"), Some(69));
        assert_eq!(note_number("Bb3"), Some(58));
        assert_eq!(note_number("f#2"), Some(42));
        for bad in ["", "H2", "C", "C99", "C-9", "C999999999999"] {
            assert_eq!(note_number(bad), None, "{bad}");
        }
        for bad in ["C4", "C4:0", "C4:-1:1", "C4:0:nan", "C4:0:1:0"] {
            assert!(parse_notes(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_render_has_the_right_pitch_and_no_clicks() {
        let report = analyze(&render(&settings("C2:0:1", 512)));
        let f0 = report.f0_hz.unwrap();
        assert!((f0 - 65.406).abs() < 0.3, "{f0}");
        assert_eq!(report.clicks, 0);
        assert!(report.seconds > 1.0 && report.seconds < 1.2);
    }

    #[test]
    fn the_same_seed_gives_the_same_audio_at_any_block_size() {
        let first = render(&settings("C3:0:0.2,E3:0.1:0.2", 512));
        let second = render(&settings("C3:0:0.2,E3:0.1:0.2", 7));
        assert_eq!(first.left, second.left);
    }
}
