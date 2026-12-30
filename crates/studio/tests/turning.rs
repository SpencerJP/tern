//! Turning a track to another sound while it plays.

use std::sync::Arc;

use tern_measure::Meter;
use tern_session::{FACTORY, synth::Synth};
use tern_song::File;
use tern_studio::{Player, load};

const RATE: f32 = 48_000.0;
/// Off the beat, so that no note starts at a turn.
const APART: usize = 19_968;

/// Eight bars at 120 with a chord held all through.
const SONG: &str = r#"{"song":{"format":1,"tempo":[{"at":0,"bpm":120}],"tracks":[{"id":1,
    "gain_db":-12,"instrument":{"kind":"tern","patch":"factory/PRESET"},
    "clips":[{"id":2,"at":0,"length":61440,"content":{"kind":"notes","loop":61440,"notes":[
      {"id":3,"at":0,"length":61440,"note":45,"velocity":0.8},
      {"id":4,"at":0,"length":61440,"note":57,"velocity":0.8}]}}]}]}}"#;

fn start(preset: &str) -> (Player, Arc<Synth>) {
    let (file, _) = File::parse(&SONG.replace("PRESET", preset)).unwrap();
    let mut loaded = load(&file, RATE);
    loaded.player.play();
    let (_, synth) = loaded.synths.remove(0);
    (loaded.player, synth)
}

/// Left and right by turns.
fn run(player: &mut Player, frames: usize) -> Vec<f32> {
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    for (l, r) in left.chunks_mut(128).zip(right.chunks_mut(128)) {
        player.render(l, r);
    }
    left.into_iter()
        .zip(right)
        .flat_map(|(l, r)| [l, r])
        .collect()
}

fn turn(player: &mut Player, synth: &Synth, patch: &str) {
    assert!(synth.load(patch).unwrap().is_empty());
    player.turn(1);
}

fn clicks(sound: &[f32]) -> Vec<f64> {
    let mut meter = Meter::new(RATE.into(), Vec::new());
    meter.push(sound);
    meter.finish().clicks
}

/// The first frame in which the sound is above a level.
fn rises(sound: &[f32], level: f32) -> usize {
    let above = sound.iter().position(|s| s.abs() > level);
    above.unwrap_or(sound.len()) / 2
}

#[test]
fn turning_makes_no_click_and_no_gap() {
    let (first, _) = FACTORY[0];
    let (mut player, synth) = start(first);
    let mut sound = run(&mut player, APART);
    let mut cut = sound.clone();
    // Every other sound there is, in no order.
    for i in 1..FACTORY.len() {
        let (name, patch) = FACTORY[i * 13 % FACTORY.len()];
        turn(&mut player, &synth, patch);
        let next = run(&mut player, APART);
        let own = run(&mut start(name).0, APART);
        // It is there as soon as when the song starts with it, or in 20 ms.
        let peak = own
            .iter()
            .take(9600)
            .fold(0.0f32, |most, s| most.max(s.abs()));
        let [late, usual] = [&next, &own].map(|s| rises(s, peak / 2.0));
        assert!(peak > 0.001 && late < usual + 960, "{name}: {late} {usual}");
        sound.extend(next);
        cut.extend(own);
    }
    let at_turns = |sound: &[f32]| {
        let apart = APART as f64 / f64::from(RATE);
        let near = |at: &f64| (at / apart - (at / apart).round()).abs() * apart < 0.02;
        clicks(sound).iter().filter(|at| near(at)).count()
    };
    assert_eq!(at_turns(&sound), 0);
    // It would have heard them.
    assert!(at_turns(&cut) > 0);
}

#[test]
fn a_trim_turns_a_track_down_past_its_volume() {
    let level = |sound: &[f32]| (sound.iter().map(|s| s * s).sum::<f32>() / 2.0).sqrt();
    let (mut player, synth) = start("Toy Organ");
    let (mut plain, _) = start("Toy Organ");
    player.set_trim(1, -6.0);
    run(&mut player, 9600);
    run(&mut plain, 9600);
    let ratio = level(&run(&mut player, 9600)) / level(&run(&mut plain, 9600));
    assert!((ratio - 0.501).abs() < 0.001, "{ratio}");
    // The next one has its own from its first sample.
    let patch = synth.patch_json();
    turn(&mut player, &synth, &patch);
    player.set_trim(1, 0.0);
    let (mut fresh, _) = start("Toy Organ");
    let [turned, fresh] = [&mut player, &mut fresh].map(|p| level(&run(p, 9600)));
    assert!((turned / fresh - 1.0).abs() < 0.05, "{turned} {fresh}");
}
