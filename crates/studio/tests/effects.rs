//! Effects on a track: what they do to its sound, and what changing them must not.

use tern_engine::registry::{self, Factory};
use tern_song::{Effect, File};
use tern_studio::{
    Player, Target,
    bounce::{BLOCK, Bounce},
    load,
    recording::{PIECE, Recording, pack},
};

const RATE: f32 = 48_000.0;
const BAR: usize = 96_000;

/// A held note at 120, or a beat on a kick and a hat.
fn song(instrument: &str, effects: &str, lanes: &str) -> File {
    let text = format!(
        r#"{{"song":{{"format":4,"tempo":[{{"at":0,"bpm":120}}],"tracks":[{{"id":1,"gain_db":-6,
        "instrument":{instrument},"effects":[{effects}],"lanes":[{lanes}],
        "clips":[{{"id":2,"at":0,"length":7680,"content":{{"kind":"notes","loop":7680,"notes":[
        {{"id":3,"at":0,"length":7000,"note":36,"velocity":0.8}},
        {{"id":4,"at":960,"length":240,"note":38,"velocity":0.8}}]}}}}]}}]}}}}"#
    );
    let (file, warnings) = File::parse(&text).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    file
}

const SYNTH: &str = r#"{"kind":"tern","patch":"factory/Toy Organ"}"#;
const DRUMS: &str = r#"{"kind":"drums","pads":[
    {"note":36,"source":{"kind":"sample","sound":"kick-deep"}},
    {"note":38,"source":{"kind":"sample","sound":"snare"}}]}"#;

fn effect(id: u32, name: &str, params: &str) -> String {
    format!(r#"{{"id":{id},"kind":"fx","effect":"{name}","on":true,"params":{{{params}}}}}"#)
}

fn read(effects: &str) -> Vec<Effect> {
    song(SYNTH, effects, "").song.tracks.remove(0).effects
}

fn run(player: &mut Player, frames: usize) -> Vec<f32> {
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    for (l, r) in left.chunks_mut(128).zip(right.chunks_mut(128)) {
        player.render(l, r);
    }
    left
}

fn build(player: &mut Player) {
    while player.build_next().is_some() {}
}

fn peak(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |most, s| most.max(s.abs()))
}

fn level(sound: &[f32]) -> f32 {
    (sound.iter().map(|s| s * s).sum::<f32>() / sound.len() as f32).sqrt()
}

fn steepest(sound: &[f32]) -> f32 {
    let steps = sound.iter().zip(sound.iter().skip(1));
    steps.fold(0.0, |most, (a, b)| most.max((a - b).abs()))
}

fn bounced(file: &File) -> Vec<f32> {
    let mut bounce = Bounce::new(file, RATE);
    assert!(bounce.warnings.is_empty(), "{:?}", bounce.warnings);
    let mut sound = Vec::new();
    while bounce.step(BLOCK, &mut sound) {}
    sound
}

/// The names of all there are.
fn names() -> Vec<&'static str> {
    let effects = registry::all().filter(|m| matches!(m.factory, Factory::Effect(..)));
    effects.filter_map(|m| m.id.strip_prefix("fx.")).collect()
}

#[test]
fn each_of_them_changes_a_synth_and_a_drum_track_and_none_breaks_it() {
    let names = names();
    assert_eq!(names.len(), 11);
    for instrument in [SYNTH, DRUMS] {
        let plain = bounced(&song(instrument, "", ""));
        for name in &names {
            // An EQ does nothing at first, and neither does a compressor above the sound.
            let params = match *name {
                "eq" => r#""low.gain":9"#,
                "compressor" => r#""threshold":-40,"ratio":8"#,
                _ => "",
            };
            let sound = bounced(&song(instrument, &effect(9, name, params), ""));
            let apart: Vec<f32> = plain.iter().zip(&sound).map(|(a, b)| a - b).collect();
            let peak = peak(&sound);
            assert!(peak > 0.01 && peak < 4.0, "{name}: {peak}");
            assert!(level(&apart) > level(&plain) * 0.01, "{name} did nothing");
        }
    }
}

#[test]
fn with_none_or_all_off_it_sounds_the_same_to_the_last_bit() {
    for instrument in [SYNTH, DRUMS] {
        let plain = bounced(&song(instrument, "", ""));
        let off = effect(9, "reverb", "").replace("true", "false");
        let off = bounced(&song(instrument, &off, ""));
        // Only longer, until the effects are sure to be quiet.
        assert_eq!(plain[..], off[..plain.len().min(off.len())]);
        assert!(off.len() >= plain.len());
    }
}

#[test]
fn what_it_does_not_know_lets_the_sound_through_and_is_said() {
    let plain = bounced(&song(SYNTH, "", ""));
    let mut bounce = Bounce::new(&song(SYNTH, &effect(9, "shiny", ""), ""), RATE);
    assert!(bounce.warnings[0].contains("there is no effect \"shiny\""));
    let mut sound = Vec::new();
    while bounce.step(BLOCK, &mut sound) {}
    assert_eq!(plain, sound);
}

#[test]
fn values_out_of_range_are_limited() {
    let wild = effect(9, "compressor", r#""threshold":-9000,"ratio":1e9,"none":3"#);
    let sound = bounced(&song(SYNTH, &wild, ""));
    assert!(sound.iter().all(|s| s.is_finite()) && peak(&sound) < 4.0);
}

#[test]
fn a_file_has_the_end_of_a_reverb() {
    let long = effect(9, "reverb", r#""decay":4,"mix":60"#);
    let plain = bounced(&song(DRUMS, "", ""));
    let wet = bounced(&song(DRUMS, &long, ""));
    let more = (wet.len() - plain.len()) as f32 / 2.0 / RATE;
    assert!(more > 2.0 && more < 25.0, "{more} s more");
    // It died away, and was not cut.
    assert!(peak(&wet[wet.len() - 200..]) < 0.0002);
}

#[test]
fn adding_moving_and_removing_makes_no_click_and_no_gap() {
    let eq = effect(9, "eq", r#""low.gain":6"#);
    let filter = effect(10, "filter", r#""cutoff":500"#);
    let drive = effect(11, "distortion", r#""drive":12"#);
    let file = song(SYNTH, "", "");
    let mut player = load(&file, RATE).player;
    player.play();
    run(&mut player, 20_000);
    let steps = [
        ("add", eq.clone()),
        ("two", format!("{eq},{filter}")),
        ("drive", format!("{eq},{filter},{drive}")),
        ("moved", format!("{drive},{filter},{eq}")),
        ("fewer", format!("{drive},{eq}")),
        ("one", drive.clone()),
        ("back", format!("{drive},{filter}")),
        ("none", String::new()),
    ];
    for (what, effects) in steps {
        let before = run(&mut player, 4_800);
        player.set_effects(1, &read(&effects));
        // As a page does, a little later.
        let waiting = run(&mut player, 1_024);
        build(&mut player);
        let change = run(&mut player, 1_024);
        let after = run(&mut player, 4_800);
        let normal = steepest(&before).max(steepest(&after));
        let steep = steepest(&[&before[4_200..], &waiting, &change, &after[..600]].concat());
        assert!(steep < normal * 1.2, "{what}: {steep} and {normal}");
        assert!(peak(&after) > 0.01, "{what}");
        // No more than the dip is missing.
        let quiet = change.iter().filter(|s| s.abs() < 1e-5).count();
        assert!(quiet < 300, "{what}: {quiet}");
    }
    assert!(player.pending() == 0);
}

#[test]
fn a_knob_moves_under_the_sound_and_the_effect_goes_on() {
    let wet = |mix: u32| effect(9, "reverb", &format!(r#""decay":3,"mix":{mix}"#));
    let mut player = load(&song(DRUMS, &wet(100), ""), RATE).player;
    player.play();
    run(&mut player, BAR);
    player.set_effects(1, &read(&wet(90)));
    assert_eq!(player.pending(), 0, "it was made anew");
    let tail = run(&mut player, 4_800);
    assert!(peak(&tail) > 0.0005, "the tail is gone");
    let off = wet(90).replace("true", "false");
    player.set_effects(1, &read(&off));
    let end = run(&mut player, BAR);
    assert!(steepest(&end) < 0.5);
}

#[test]
fn automation_moves_an_effect_until_someone_else_does() {
    let lane = r#"{"id":8,"target":{"kind":"effect","effect":9,"param":"cutoff"},
        "points":[{"at":0,"value":0.1},{"at":3840,"value":0.1},{"at":3840,"value":1.0}]}"#;
    let filter = |cutoff: u32| effect(9, "filter", &format!(r#""cutoff":{cutoff},"resonance":0"#));
    let bass = r#"{"kind":"tern","patch":"factory/Bright Edge"}"#;
    let mut player = load(&song(bass, &filter(300), lane), RATE).player;
    player.play();
    run(&mut player, 9_600);
    // How much of it is high.
    let bright = |sound: &[f32]| {
        let steps: Vec<f32> = sound.windows(2).map(|w| w[1] - w[0]).collect();
        level(&steps) / level(sound).max(1e-9)
    };
    let dark = bright(&run(&mut player, 48_000));
    run(&mut player, BAR - 48_000);
    let open = bright(&run(&mut player, 48_000));
    assert!(open > dark * 2.0, "{dark} {open}");
    // By hand, back to dark, and the lane says so.
    player.set_effects(1, &read(&filter(200)));
    run(&mut player, 9_600);
    assert_eq!(player.taken().collect::<Vec<_>>(), [8]);
    let held = bright(&run(&mut player, 24_000));
    assert!(held < open / 2.0, "{held} {open}");
    player.give_back();
    run(&mut player, 4_800);
    assert!(bright(&run(&mut player, 24_000)) > held * 2.0);
    // Without its lane it is back where it was set.
    player.swap_lanes(1, Vec::new());
    run(&mut player, 4_800);
    assert!(bright(&run(&mut player, 9_600)) < open / 2.0);
}

#[test]
fn a_frozen_track_goes_through_its_effects_and_their_knobs_leave_it_frozen() {
    let lane = r#"{"id":8,"target":{"kind":"effect","effect":9,"param":"mix"},
        "points":[{"at":0,"value":0.2},{"at":7680,"value":0.9}]}"#;
    let drive = |amount: u32| effect(9, "distortion", &format!(r#""drive":{amount}"#));
    let file = song(SYNTH, &drive(20), lane);
    let mut stem = Bounce::stem(file.clone(), RATE);
    let (mut sound, mut bytes) = (Vec::new(), Vec::new());
    while stem.step(BLOCK, &mut sound) {}
    sound
        .chunks(PIECE * 2)
        .for_each(|piece| pack(piece, &mut bytes));
    let mut recording = Recording::default();
    assert!(recording.take(&bytes));

    let (mut live, mut frozen) = (load(&file, RATE).player, load(&file, RATE).player);
    assert!(frozen.freeze(1, recording));
    live.play();
    frozen.play();
    let (a, b) = (run(&mut live, BAR), run(&mut frozen, BAR));
    let apart: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
    assert!(
        peak(&apart) < peak(&a) * 0.01,
        "{} {}",
        peak(&apart),
        peak(&a)
    );
    frozen.set_effects(1, &read(&drive(5)));
    let mix = Target::Effect(9, 1);
    assert!(frozen.take_over(1, mix));
    assert!(frozen.frozen(1));
    frozen.set_effects(1, &[]);
    run(&mut frozen, 1000);
    assert!(frozen.frozen(1));
}

#[test]
fn it_sleeps_once_its_effects_are_quiet_and_wakes_again() {
    let echo = effect(9, "delay", r#""sync":0,"time":1.5,"feedback":30,"mix":50"#);
    let mut player = load(&song(DRUMS, &echo, ""), RATE).player;
    player.play();
    run(&mut player, BAR * 2);
    player.stop();
    run(&mut player, 4_800);
    assert!(!player.asleep(), "echoes are still to come");
    for _ in 0..40 {
        run(&mut player, 48_000);
    }
    assert!(player.asleep());
    player.seek(0);
    player.play();
    assert!(peak(&run(&mut player, 9_600)) > 0.01);
}

#[test]
fn an_effect_that_comes_back_starts_empty() {
    let wet = effect(9, "reverb", r#""decay":8,"mix":100"#);
    let mut player = load(&song(DRUMS, &wet, ""), RATE).player;
    player.play();
    run(&mut player, 48_000);
    player.set_effects(1, &[]);
    run(&mut player, 2_000);
    player.stop();
    run(&mut player, 48_000);
    // The reverb was ringing when it was taken out.
    player.set_effects(1, &read(&wet));
    build(&mut player);
    assert!(peak(&run(&mut player, 9_600)) < 1e-4);
}
