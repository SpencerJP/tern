//! The presets that come with Tern, built in so that there is nothing to install. The files are
//! in `presets/factory`; a new one needs a line here, and a test says if it is missing.

macro_rules! presets {
    ($($name:literal),* $(,)?) => {
        /// Each name and patch, by name.
        pub const FACTORY: &[(&str, &str)] =
            &[$(($name, include_str!(concat!("../../../presets/factory/", $name, ".json")))),*];
    };
}

presets![
    "808 Drop",
    "Acid Line",
    "Afterglow",
    "Bright Edge",
    "Cathedral Pipes",
    "Chip Runner",
    "Droplet",
    "Dust Halo",
    "Falling Star",
    "Felt Keys",
    "Glass Choir",
    "Glide Whistle",
    "Growl Vowel",
    "Hat Tick",
    "Hollow Reed",
    "Kalimba Box",
    "Kick Round",
    "Machine Hum",
    "Nylon Ghost",
    "Reese Wall",
    "Riser Eight",
    "Rubber Band",
    "Saw Pick",
    "Slow Tide",
    "Snare Paper",
    "Soft Clav",
    "Stack Anthem",
    "Sub Floor",
    "Sync Scream",
    "Tine Piano",
    "Toy Organ",
    "Warm Room",
    "Wobble Gate",
];

#[cfg(test)]
mod tests {
    use tern_engine::{Engine, Event, Patch, Transport};

    use super::*;
    use crate::extras;

    #[test]
    fn damaged_preset_files_never_panic() {
        let mut random = tern_dsp::Random::new(3);
        let mut any = |n: usize| ((random.next_value() * n as f32) as usize).min(n - 1);
        const BITS: &[&str] = &["{", "}", "[", "]", ",", "\"", "-", "9e99", "null", ":", "a"];
        for round in 0..4000 {
            let mut text = FACTORY[round % FACTORY.len()].1.to_owned().into_bytes();
            for _ in 0..1 + any(4) {
                let at = any(text.len());
                match any(3) {
                    0 => drop(text.remove(at)),
                    1 => drop(text.splice(at..at, BITS[any(BITS.len())].bytes())),
                    _ => text[at] = b' ' + any(95) as u8,
                }
            }
            let Ok((patch, _)) = Patch::parse(&String::from_utf8_lossy(&text)) else {
                continue;
            };
            let _ = (
                patch.values(),
                patch.routes(),
                patch.lfos(),
                patch.fx_order(),
            );
            let _ = (patch.tables(), patch.tags(), patch.to_json());
        }
    }

    #[test]
    fn every_file_is_built_in() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../presets/factory");
        let files = std::fs::read_dir(folder).unwrap().count();
        assert_eq!(files, FACTORY.len());
        assert!(FACTORY.len() >= 30);
    }

    #[test]
    fn every_preset_loads_cleanly_and_makes_a_sound_that_does_not_clip() {
        for (name, text) in FACTORY {
            let (patch, mut warnings) = Patch::parse(text).unwrap();
            assert_eq!(patch.name, *name);
            assert!(!patch.tags().is_empty(), "{name} has no tags");
            let (values, more) = patch.values();
            warnings.extend(more);
            let (routes, more) = patch.routes();
            warnings.extend(more);
            let (lfos, more) = patch.lfos();
            warnings.extend(more);
            let (order, more) = patch.fx_order();
            warnings.extend(more);
            let (extras, mut audio) = extras();
            warnings.extend(extras.replace(Default::default(), None, routes, lfos, order));
            assert!(warnings.is_empty(), "{name}: {warnings:?}");

            let mut engine = Engine::default();
            for (index, value) in values.iter().enumerate() {
                engine.set_param(index, *value);
            }
            engine.prepare(48_000.0);
            audio.apply(&mut engine);
            engine.handle(Event::NoteOn {
                note: 48,
                velocity: 1.0,
            });
            let (mut left, mut right) = (vec![0.0f32; 96_000], vec![0.0f32; 96_000]);
            let out = [&mut left[..], &mut right[..]];
            engine.process(out, &[], &Transport::default());
            let peak = left
                .iter()
                .chain(&right)
                .fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak.is_finite() && peak > 0.02, "{name} peaks at {peak}");
            assert!(peak < 1.0, "{name} clips at {peak}");
        }
    }
}
