//! Frozen and muted tracks: they cost next to nothing, and nobody can hear the difference.

use tern_song::{File, Tempo, TempoMap, compile};
use tern_studio::{
    Player, Strip,
    bounce::{BLOCK, Bounce},
    load,
    recording::{PIECE, Recording, pack},
};

const RATE: f32 = 48_000.0;
const BAR: usize = 96_000;

/// Two bars at 120: a held note, and one more in the second. With a sweep, and the volume automated.
const SONG: &str = r#"{"song":{"format":2,"tempo":[{"at":0,"bpm":120}],"tracks":[{"id":1,
    "gain_db":-6,"pan":0.4,"instrument":{"kind":"tern","patch":"factory/PRESET"},
    "lanes":[{"id":7,"target":{"kind":"param","param":"filter1.cutoff"},
      "points":[{"at":0,"value":0.4},{"at":7680,"value":0.9}]},
     {"id":8,"target":{"kind":"volume"},"points":[{"at":0,"value":0.8},{"at":7680,"value":0.6}]}],
    "clips":[{"id":2,"at":0,"length":7680,"content":{"kind":"notes","loop":7680,"notes":[
      {"id":3,"at":0,"length":7000,"note":45,"velocity":0.8},
      {"id":4,"at":4800,"length":1000,"note":57,"velocity":0.8}]}}]}]}}"#;

fn song(preset: &str) -> File {
    File::parse(&SONG.replace("PRESET", preset)).unwrap().0
}

fn recorded(file: &File) -> Recording {
    let mut stem = Bounce::stem(file.clone(), RATE);
    let (mut sound, mut bytes) = (Vec::new(), Vec::new());
    while stem.step(BLOCK, &mut sound) {}
    sound
        .chunks(PIECE * 2)
        .for_each(|piece| pack(piece, &mut bytes));
    let mut recording = Recording::default();
    assert!(recording.take(&bytes));
    recording
}

fn run(player: &mut Player, frames: usize) -> Vec<f32> {
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    for (l, r) in left.chunks_mut(128).zip(right.chunks_mut(128)) {
        player.render(l, r);
    }
    left
}

fn peak(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |most, s| most.max(s.abs()))
}

/// The largest step from one sample to the next.
fn steepest(sound: &[f32]) -> f32 {
    let steps = sound.iter().zip(sound.iter().skip(1));
    steps.fold(0.0, |most, (a, b)| most.max((a - b).abs()))
}

#[test]
fn a_frozen_track_sounds_as_it_did() {
    for preset in ["Rubber Band", "Warm Room", "Kick Round", "Glass Choir"] {
        let file = song(preset);
        let (mut live, mut frozen) = (load(&file, RATE).player, load(&file, RATE).player);
        assert!(frozen.freeze(1, recorded(&file)) && frozen.frozen(1));
        live.play();
        frozen.play();
        let (live, played) = (run(&mut live, BAR * 3), run(&mut frozen, BAR * 3));
        let apart: Vec<f32> = live.iter().zip(&played).map(|(a, b)| a - b).collect();
        assert!(peak(&live) > 0.01, "{preset}");
        let error = peak(&apart) / peak(&live);
        assert!(error < 0.001, "{preset}: {error}");
        // Its synth never woke, and effects sleep after five seconds of silence.
        assert!(frozen.asleep(), "{preset}");
    }
}

#[test]
fn it_can_be_frozen_thawed_looped_and_stopped_without_a_click() {
    let file = song("Rubber Band");
    let mut player = load(&file, RATE).player;
    player.play();
    let normal = steepest(&run(&mut player, BAR));
    let hear = |player: &mut Player, frames: usize, what: &str| {
        let sound = run(player, frames);
        let steep = steepest(&sound);
        assert!(steep < normal * 1.5, "{what}: {steep} and {normal}");
        peak(&sound)
    };
    player.seek(0);
    hear(&mut player, 20_000, "live");
    player.freeze(1, recorded(&file));
    assert!(hear(&mut player, 9000, "frozen") > 0.01);
    player.set_cycle(Some((960, 2000)));
    assert!(hear(&mut player, BAR, "looped") > 0.01);
    player.thaw(1);
    // The note that is held there starts again.
    assert!(hear(&mut player, 9000, "thawed") > 0.01);
    player.freeze(1, recorded(&file));
    hear(&mut player, 9000, "frozen again");
    player.stop();
    hear(&mut player, 1000, "stopped");
    assert_eq!(hear(&mut player, 1000, "over"), 0.0);
}

#[test]
fn whatever_changes_its_sound_thaws_it() {
    let file = song("Rubber Band");
    let track = &file.song.tracks[0];
    let frozen = || {
        let mut player = load(&file, RATE).player;
        assert!(player.freeze(1, recorded(&file)));
        player
    };
    let mut player = frozen();
    // These are not in the recording.
    let strip = Strip {
        gain_db: -9.0,
        pan: 0.0,
        mute: false,
        solo: false,
    };
    player.set_strip(1, strip);
    let fewer = player.read_lanes(1, &track.lanes[..1]).0;
    player.swap_lanes(1, fewer);
    player.set_cycle(Some((0, 960)));
    assert!(player.frozen(1) && player.take_spent().is_none());

    player.swap_lanes(1, Vec::new());
    assert!(!player.frozen(1) && player.take_spent().is_some());
    let mut player = frozen();
    player.swap_notes(1, compile(track));
    assert!(!player.frozen(1));
    let mut player = frozen();
    player.swap_tempo(TempoMap::new(&[Tempo { at: 0, bpm: 90.0 }]));
    assert!(!player.frozen(1));
    let mut player = frozen();
    let cutoff = tern_engine::layout().index_of("filter1.cutoff").unwrap();
    player.take_over(1, tern_studio::Target::Param(cutoff));
    assert!(!player.frozen(1));
    // Not while someone has the knob.
    assert!(!player.freeze(1, recorded(&file)));
    player.play();
    assert!(player.freeze(1, recorded(&file)));
}

#[test]
fn a_muted_track_falls_asleep_and_comes_back_in_its_place() {
    let mut file = song("Rubber Band");
    file.song.tracks[0].lanes.clear();
    let clips = &mut file.song.tracks[0].clips;
    clips[0].length = 960 * 4 * 20;
    let mut player = load(&file, RATE).player;
    let mute = |on| Strip {
        gain_db: 0.0,
        pan: 0.0,
        mute: on,
        solo: false,
    };
    player.set_strip(1, mute(false));
    player.play();
    assert!(peak(&run(&mut player, BAR / 2)) > 0.01);
    // For a moment, it plays on unheard.
    player.set_strip(1, mute(true));
    run(&mut player, BAR / 8);
    assert!(player.sounding() > 0);
    player.set_strip(1, mute(false));
    assert!(peak(&run(&mut player, 2000)) > 0.01);

    player.set_strip(1, mute(true));
    run(&mut player, BAR * 6);
    assert!(player.sounding() == 0 && player.asleep());
    // In the middle of a held note.
    player.set_strip(1, mute(false));
    let back = run(&mut player, BAR / 8);
    assert!(player.sounding() == 1 && peak(&back) > 0.01);
}
