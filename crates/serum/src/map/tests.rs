use tern_engine::{Patch, layout, modulation};

use super::*;
use crate::file::{
    Slot,
    tests::{empty, fxp, fxp_with_tables, put_lfo, put_name, put_slot},
};

/// Serum's parameters as far as a test needs them, with the macros in their places.
fn knobs(set: &[(&str, f32, &str)]) -> Knobs {
    let knob = |name: &str, value, shown: &str| Knob {
        name: name.to_owned(),
        value,
        shown: shown.to_owned(),
    };
    let mut all: Vec<Knob> = (0..MACROS + 4).map(|_| knob("", 0.0, "")).collect();
    all[0] = knob("Osc A On", 1.0, "on");
    for (i, (name, value, shown)) in set.iter().enumerate() {
        all[i + 1] = knob(name, *value, shown);
    }
    all[0].shown = "on".into();
    Knobs(all)
}

fn place(knobs: &Knobs, name: &str) -> usize {
    knobs.0.iter().position(|k| k.name == name).unwrap()
}

fn no_table(_: &str) -> Result<Vec<f32>, String> {
    Err("none".into())
}

fn no_sample(_: &str) -> Result<Recording, String> {
    Err("none".into())
}

fn run(chunk: &[u8], knobs: &Knobs) -> Imported {
    let preset = Preset::parse(&fxp(chunk)).unwrap();
    import("Test", &preset, knobs, &no_table, &no_sample).unwrap()
}

/// The patch as Tern will read it, which must be without complaint.
fn value(patch: &Patch, id: &str) -> f32 {
    let (values, warnings) = patch.values();
    assert!(warnings.is_empty(), "{warnings:?}");
    values[layout().index_of(id).unwrap()]
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.02 * b.abs().max(0.05)
}

#[test]
fn knobs_become_the_same_physical_values() {
    let knobs = knobs(&[
        ("A Vol", 0.5, "50% (-12.0 dB)"),
        ("A Octave", 0.3, "-2"),
        ("A Unison", 0.4, "7"),
        ("Env1 Atk", 0.4613, "668"),
        ("Filter On", 1.0, "on"),
        ("Fil Type", 0.0, "MG Low 24"),
        ("Fil Cutoff", 0.4, "1134"),
        ("OscA>Fil", 1.0, "on"),
    ]);
    let patch = run(&empty(), &knobs).patch;
    assert!(close(value(&patch, "osc1.level"), 25.0));
    assert_eq!(value(&patch, "osc1.octave"), -2.0);
    assert_eq!(value(&patch, "osc1.unison"), 7.0);
    assert!(close(value(&patch, "env1.attack"), 0.668));
    assert_eq!(value(&patch, "filter1.on"), 1.0);
    assert!(close(value(&patch, "filter1.cutoff"), 1134.0));
    assert_eq!(value(&patch, "osc2.on"), 0.0);
}

#[test]
fn envelope_curves_and_detune_match_what_serum_was_measured_to_do() {
    let knobs = knobs(&[
        ("D curve1", 0.666, "67"),
        ("A curve1", 0.5, "50"),
        ("A UniDet", 0.5, "0.25"),
        ("MasterVol", 0.7, "70% (-9.3 dB)"),
    ]);
    let patch = run(&empty(), &knobs).patch;
    assert!(close(value(&patch, "env1.decay_curve"), -58.0));
    assert_eq!(value(&patch, "env1.attack_curve"), 0.0);
    // 0.354 semitones of Tern's 1.
    assert!(close(value(&patch, "osc1.detune"), 35.4));
    assert!(value(&patch, "master.gain").abs() < 0.01);
}

#[test]
fn the_matrix_is_carried_over_and_the_rest_is_listed() {
    let knobs = knobs(&[("Fil Cutoff", 0.4, "1134"), ("A Pan", 0.5, "0")]);
    let mut chunk = empty();
    let slot = |source, via, dest| Slot {
        amount: 0.5,
        out: 1.0,
        source,
        via,
        dest,
        option: 0,
        bipolar: false,
    };
    put_slot(&mut chunk, 1, slot(5, 17, place(&knobs, "Fil Cutoff")));
    put_slot(&mut chunk, 2, slot(14, 0, place(&knobs, "A Pan")));
    put_slot(&mut chunk, 3, slot(2, 0, 600));
    let drawn = [[0.0, 1.0, 0.5], [0.25, 0.0, 0.5], [1.0, 1.0, 0.5]];
    put_lfo(&mut chunk, 0, &drawn);
    // Serum's two-way routes swing half the amount each way.
    let both = Slot {
        bipolar: true,
        ..slot(5, 0, place(&knobs, "A Pan"))
    };
    put_slot(&mut chunk, 4, both);
    let imported = run(&chunk, &knobs);
    let (routes, warnings) = imported.patch.routes();
    assert!(warnings.is_empty());
    assert_eq!(routes.len(), 2);
    assert!(!routes[0].bipolar && routes[1].bipolar);
    assert!(close(routes[1].amount, 0.25), "{}", routes[1].amount);
    assert_eq!(
        (routes[0].src.as_str(), routes[0].dst.as_str()),
        ("lfo1", "filter1.cutoff")
    );
    assert_eq!(routes[0].via.as_deref(), Some("macro1"));
    // Serum's cutoff knob spans more octaves than Tern's.
    assert!(routes[0].amount > 0.55 && routes[0].amount < 0.6);
    let lost = imported.left_out.join("\n");
    assert!(lost.contains("modulation 2: source 14"), "{lost}");
    assert!(lost.contains("modulation 3"), "{lost}");
    // The drawn shape, turned the right way up.
    let (lfos, _) = imported.patch.lfos();
    assert_eq!(lfos["lfo1"][1], [0.25, 1.0, 0.0]);
}

#[test]
fn every_source_number_names_a_tern_source() {
    for code in 0..=255 {
        if let Some(name) = source(code) {
            assert!(modulation::sources().contains(&name), "{name}");
        }
    }
}

#[test]
fn everything_switched_on_names_only_parameters_tern_has() {
    let on = [
        "Osc B On",
        "Osc N On",
        "Osc S On",
        "Filter On",
        "Hyp Enable",
        "Dist Enable",
        "Flg Enable",
        "Phs Enable",
        "Cho Enable",
        "Dly Enable",
        "Comp Enable",
        "Rev Enable",
        "EQ Enable",
        "FX Fil Enable",
    ];
    let mut set: Vec<(&str, f32, &str)> = on.iter().map(|name| (*name, 1.0, "on")).collect();
    set.extend([
        ("Fil Type", 0.0, "Formant-I"),
        ("FX Fil Type", 0.0, "Cmb +"),
        ("WarpOscA", 0.0, "FM (from B)"),
        ("WarpOscB", 0.0, "Bend +/-"),
        ("SubOscShape", 0.0, "Pulse"),
        ("EQ TypL", 0.0, "Shelf"),
        ("EQ TypH", 0.0, "Peak"),
        ("Dly_BPM_Sync", 1.0, "on"),
        ("Dly_TimL", 0.5, "1/4"),
        ("Flg_Rate", 0.5, "0.30 Hz"),
    ]);
    let imported = run(&empty(), &knobs(&set));
    let (_, warnings) = imported.patch.values();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(imported.patch.fx_order().1.is_empty());
    let lost = imported.left_out.join("\n");
    assert!(!lost.contains("importer bug"), "{lost}");
    assert_eq!(value(&imported.patch, "fx.reverb.on"), 1.0);
    assert_eq!(value(&imported.patch, "osc1.warp.amount"), 0.0);
}

#[test]
fn a_wavetable_stored_in_the_preset_is_used() {
    let cycle: Vec<f32> = (0..2048).map(|i| (i as f32 / 2048.0) - 0.5).collect();
    let file = fxp_with_tables(empty(), &cycle, &[]);
    let preset = Preset::parse(&file).unwrap();
    let imported = import("Test", &preset, &knobs(&[]), &no_table, &no_sample).unwrap();
    let (tables, _) = imported.patch.tables();
    assert_eq!((tables.len(), tables[0].0), (1, 0));
    assert_eq!(tables[0].1.name, "Test");
}

#[test]
fn a_named_wavetable_is_embedded_or_reported() {
    let knobs = knobs(&[("A WTPos", 0.25, "64")]);
    let mut chunk = empty();
    put_name(&mut chunk, 0, "Analog/Mine.wav");
    let missing = run(&chunk, &knobs);
    assert!(missing.left_out.join("\n").contains("Analog/Mine.wav"));

    let preset = Preset::parse(&fxp(&chunk)).unwrap();
    let ramp = |name: &str| {
        assert_eq!(name, "Analog/Mine.wav");
        Ok((0..4096).map(|i| (i % 2048) as f32 / 2048.0).collect())
    };
    let imported = import("Test", &preset, &knobs, &ramp, &no_sample).unwrap();
    let (tables, _) = imported.patch.tables();
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].1.name, "Mine");
    assert_eq!(value(&imported.patch, "osc1.wt.position"), 25.0);
}

#[test]
fn reverb_length_and_level_follow_what_serum_was_measured_to_do() {
    let knobs = knobs(&[
        ("Rev Enable", 1.0, "on"),
        ("Verb Wet", 0.5, "50"),
        ("VerbSize", 0.35, "35"),
    ]);
    let patch = run(&empty(), &knobs).patch;
    assert!(close(value(&patch, "fx.reverb.decay"), 2.8));
    // Tern's reverb is much louder while a note sounds, at the same setting.
    assert!(close(value(&patch, "fx.reverb.mix"), 30.0));
}

#[test]
fn the_compressor_allows_for_terns_quieter_signal_and_carries_multiband_over() {
    let knobs = knobs(&[
        ("Comp Enable", 1.0, "on"),
        ("Cmp_Thr", 0.5, "-18.8"),
        ("Cmp_Rat", 0.9, "32:1"),
        ("Comp_Wet", 0.8, "80"),
        ("CmpMBnd", 1.0, "MultBand"),
        ("CompMB L", 0.5, "100"),
        ("CompMB M", 1.0, "200"),
        ("CompMB H", 0.0, "0"),
    ]);
    let imported = run(&empty(), &knobs);
    let patch = imported.patch;
    assert!(close(value(&patch, "fx.compressor.threshold"), -36.8));
    assert!(close(value(&patch, "fx.compressor.mix"), 80.0));
    assert_eq!(value(&patch, "fx.compressor.multiband"), 1.0);
    assert_eq!(value(&patch, "fx.compressor.low"), 0.0);
    assert!(close(value(&patch, "fx.compressor.mid"), 5.0));
    assert!(close(value(&patch, "fx.compressor.high"), -5.0));
    assert!(!imported.left_out.join(" ").contains("multiband"));

    let single = self::knobs(&[("Comp Enable", 1.0, "on"), ("Cmp_Thr", 0.5, "-18.8")]);
    let patch = run(&empty(), &single).patch;
    assert!(close(value(&patch, "fx.compressor.threshold"), -24.3));
}

#[test]
fn a_different_right_delay_time_is_carried_over() {
    let knobs = knobs(&[
        ("Dly Enable", 1.0, "on"),
        ("Dly_BPM_Sync", 1.0, "on"),
        ("Dly_Link", 0.0, "Unlink"),
        ("Dly_TimL", 0.4, "1/4"),
        ("Dly_TimR", 0.3, "1/8"),
    ]);
    let imported = run(&empty(), &knobs);
    assert_eq!(value(&imported.patch, "fx.delay.split"), 1.0);
    assert!(!imported.left_out.join(" ").contains("right"));
}

#[test]
fn the_filter_inside_the_distortion_is_carried_over() {
    let knobs = knobs(&[
        ("Dist Enable", 1.0, "on"),
        ("Dist_Mode", 0.1, "HardClip"),
        ("Dist_PrePost", 1.0, "Post"),
        ("Dist_Freq", 0.5, "  330"),
        ("Dist_BW", 0.5, "1.9"),
        ("Dist_L/B/H", 0.25, "25"),
    ]);
    let imported = run(&empty(), &knobs);
    let patch = imported.patch;
    assert_eq!(patch.params["fx.distortion.filter"].as_str(), Some("Post"));
    assert!(close(value(&patch, "fx.distortion.cutoff"), 330.0));
    assert!(close(value(&patch, "fx.distortion.resonance"), 50.0));
    assert!(close(value(&patch, "fx.distortion.morph"), 25.0));
    assert!(!imported.left_out.join(" ").contains("filter inside"));
}

#[test]
fn the_pitch_bend_range_is_carried_over() {
    let knobs = knobs(&[("Bend U", 0.625, "12"), ("Bend D", 0.25, "-24")]);
    let imported = run(&empty(), &knobs);
    assert_eq!(value(&imported.patch, "master.bend_up"), 12.0);
    assert_eq!(value(&imported.patch, "master.bend_down"), -24.0);
    assert!(!imported.left_out.join(" ").contains("bend range"));
}

#[test]
fn the_eq_bands_keep_their_type_place_and_width() {
    let knobs = knobs(&[
        ("EQ Enable", 1.0, "on"),
        ("EQ TypL", 1.0, "LPF"),
        ("EQ FrqL", 0.5, "656"),
        ("EQ Q L", 0.6, "60"),
        ("EQ VolL", 0.5, "0.0"),
        ("EQ TypH", 0.5, "Peak"),
        ("EQ FrqH", 0.666, "2041"),
        ("EQ Q H", 0.75, "75"),
        ("EQ VolH", 0.75, "12.0"),
    ]);
    let imported = run(&empty(), &knobs);
    let patch = imported.patch;
    // The low band sits two octaves under what Serum shows, and its third type is a high-pass.
    assert_eq!(patch.params["fx.eq.low.type"].as_str(), Some("High-pass"));
    assert!(close(value(&patch, "fx.eq.low.frequency"), 164.0));
    assert!(close(value(&patch, "fx.eq.low.q"), 2.5));
    assert_eq!(patch.params["fx.eq.high.type"].as_str(), Some("Peak"));
    assert!(close(value(&patch, "fx.eq.high.frequency"), 2041.0));
    assert!(close(value(&patch, "fx.eq.high.gain"), 12.0));
    assert!(close(value(&patch, "fx.eq.high.q"), 6.0));
    assert_eq!(value(&patch, "fx.eq.mid.gain"), 0.0);
    assert!(!imported.left_out.join(" ").contains("band type"));
}

#[test]
fn lfo_smoothing_is_carried_over() {
    let knobs = knobs(&[
        ("Fil Cutoff", 0.5, "330 Hz"),
        ("Filter On", 1.0, "on"),
        ("Fil Type", 0.0, "MG Low 12"),
        ("LFO1 Rate", 0.5, "1/4"),
        ("LFO1 smooth", 0.75, "75"),
    ]);
    let mut chunk = empty();
    let route = Slot {
        source: 5,
        via: 0,
        amount: 0.5,
        out: 1.0,
        dest: place(&knobs, "Fil Cutoff"),
        option: 0,
        bipolar: false,
    };
    put_slot(&mut chunk, 1, route);
    put_lfo(&mut chunk, 0, &[[0.0, 1.0, 0.5], [1.0, 0.0, 0.5]]);
    let imported = run(&chunk, &knobs);
    assert_eq!(value(&imported.patch, "lfo1.smooth"), 75.0);
    assert!(!imported.left_out.join(" ").contains("smoothing"));
}

#[test]
fn warps_keep_the_source_that_drives_them() {
    let knobs = knobs(&[
        ("Osc B On", 1.0, "on"),
        ("WarpOscA", 0.913, "FM (Noise)"),
        ("A Warp", 0.5, "50"),
        ("WarpOscB", 0.7826, "FM (from A)"),
        ("B Warp", 0.25, "25"),
    ]);
    let imported = run(&empty(), &knobs);
    let patch = imported.patch;
    assert_eq!(patch.params["osc1.warp.from"].as_str(), Some("Noise"));
    assert_eq!(patch.params["osc2.warp"].as_str(), Some("FM"));
    assert_eq!(patch.params["osc2.warp.from"].as_str(), Some("Prev Osc"));
    assert!(close(value(&patch, "osc2.warp.amount"), 25.0));
    assert!(!imported.left_out.join(" ").contains("warp"));
}

#[test]
fn an_eight_bar_lfo_is_carried_over() {
    let knobs = knobs(&[
        ("Fil Cutoff", 0.5, "330 Hz"),
        ("Filter On", 1.0, "on"),
        ("Fil Type", 0.0, "MG Low 12"),
        ("LFO1 Rate", 0.5, "8 bar"),
    ]);
    let mut chunk = empty();
    let route = Slot {
        source: 5,
        via: 0,
        amount: 0.5,
        out: 1.0,
        dest: place(&knobs, "Fil Cutoff"),
        option: 0,
        bipolar: false,
    };
    put_slot(&mut chunk, 1, route);
    put_lfo(&mut chunk, 0, &[[0.0, 1.0, 0.5], [1.0, 0.0, 0.5]]);
    let imported = run(&chunk, &knobs);
    assert_eq!(
        imported.patch.params["lfo1.division"].as_str(),
        Some("8 bars")
    );
    assert!(!imported.left_out.join(" ").contains("speed"));
}

#[test]
fn a_delay_time_longer_than_the_delay_has_is_reported() {
    let knobs = knobs(&[
        ("Dly Enable", 1.0, "on"),
        ("Dly_BPM_Sync", 1.0, "on"),
        ("Dly_TimL", 0.5, "8 bar"),
    ]);
    let lost = run(&empty(), &knobs).left_out.join("\n");
    assert!(lost.contains("delay time 8 bar"), "{lost}");
    assert!(!lost.contains("importer bug"), "{lost}");
}

#[test]
fn a_note_is_as_loud_however_hard_it_is_played_as_in_serum() {
    let patch = run(&empty(), &knobs(&[])).patch;
    assert_eq!(value(&patch, "master.velocity"), 0.0);
}

#[test]
fn a_modulated_semitone_knob_moves_the_pitch_the_same_distance() {
    let knobs = knobs(&[("A Semi", 0.5, "0")]);
    let mut chunk = empty();
    let slot = Slot {
        amount: 0.5,
        out: 1.0,
        source: 5,
        via: 0,
        dest: place(&knobs, "A Semi"),
        option: 0,
        bipolar: false,
    };
    put_slot(&mut chunk, 1, slot);
    put_lfo(&mut chunk, 0, &[[0.0, 1.0, 0.5], [1.0, 0.0, 0.5]]);
    let (routes, _) = run(&chunk, &knobs).patch.routes();
    assert_eq!(routes[0].dst, "osc1.pitch");
    // Half of Serum's 24 semitones, out of the 96 of Tern's pitch.
    assert!(close(routes[0].amount, 0.125), "{}", routes[0].amount);
}

#[test]
fn a_noise_sample_is_embedded_and_played_as_serum_plays_it() {
    let mut chunk = empty();
    put_name(&mut chunk, 2, "Attacks_Misc/snare.wav");
    let preset = Preset::parse(&fxp(&chunk)).unwrap();
    let recording = |name: &str| {
        assert_eq!(name, "Attacks_Misc/snare.wav");
        let left: Vec<f32> = (0..100).map(|i| i as f32 / 100.0).collect();
        Ok((44_100, left.clone(), left))
    };
    let play = |pitch: f32, shown: &str| {
        let knobs = knobs(&[
            ("Osc N On", 1.0, "on"),
            ("Noise Pitch", pitch, shown),
            ("Noise RandPhase", 0.0, "0"),
        ]);
        import("Test", &preset, &knobs, &no_table, &recording).unwrap()
    };
    let imported = play(0.617_187_5, "15.00");
    assert_eq!(imported.patch.sample().0.unwrap().name, "snare");
    assert_eq!(value(&imported.patch, "noise.type"), 4.0);
    assert_eq!(value(&imported.patch, "noise.random"), 0.0);
    assert_eq!(value(&imported.patch, "noise.oneshot"), 1.0);
    // Shown in semitones, it follows the keys, from an octave above Tern's own middle.
    assert_eq!(value(&imported.patch, "noise.track"), 1.0);
    assert!(close(value(&imported.patch, "noise.tune"), 3.0));
    // Shown as a percentage it does not, and the two halves of the knob differ.
    let up = play(0.75, "75");
    assert_eq!(value(&up.patch, "noise.track"), 0.0);
    assert!(close(value(&up.patch, "noise.tune"), 24.0));
    assert!(close(value(&play(0.4, "40").patch, "noise.tune"), -38.4));
}

#[test]
fn a_noise_sample_that_cannot_be_read_is_reported() {
    let mut chunk = empty();
    put_name(&mut chunk, 2, "Organics/gone.wav");
    let imported = run(&chunk, &knobs(&[("Osc N On", 1.0, "on")]));
    assert!(imported.left_out.join("\n").contains("Organics/gone.wav"));
    assert!(imported.patch.sample().0.is_none());
}

#[test]
fn noise_sent_straight_out_skips_the_effects() {
    let knobs = knobs(&[("Osc N On", 1.0, "on")]);
    // Old presets and newer ones keep the switch in different places.
    for (at, bytes) in [(15_050, &[1u8][..]), (19_532, &1.0f32.to_le_bytes()[..])] {
        let mut chunk = empty();
        chunk[at..at + bytes.len()].copy_from_slice(bytes);
        assert_eq!(
            value(&run(&chunk, &knobs).patch, "noise.route"),
            4.0,
            "{at}"
        );
    }
    assert_eq!(value(&run(&empty(), &knobs).patch, "noise.route"), 3.0);
}
