//! Automation and tempo changes: smooth, on time, and the same wherever playing begins.

use std::sync::{Arc, Mutex};

use tern_engine::{Event, Transport, layout};
use tern_song::{File, Id, Point, Target as Named, Tempo, TempoMap};
use tern_studio::{Lane, Player, Source, Strip, Target, load, render};

const RATE: f32 = 48_000.0;
/// At 120 beats a minute.
const BAR: u32 = 4 * 960;
const BAR_SAMPLES: usize = 96_000;
const STRIP: Strip = Strip {
    gain_db: 0.0,
    pan: 0.0,
    mute: false,
    solo: false,
};

#[derive(Default)]
struct Told {
    /// The sample, and the parameter's value from then on.
    values: Vec<(u64, f32, u32)>,
    released: usize,
    /// The sample, the tempo and the beat of every part.
    parts: Vec<(u64, f32, f64)>,
}

/// Always at full level, and writes down what it is told.
struct Level {
    at: u64,
    asleep: bool,
    told: Arc<Mutex<Told>>,
}

impl Source for Level {
    fn play(&mut self, _: Event) {}

    fn render(&mut self, [left, right]: [&mut [f32]; 2], transport: &Transport) {
        if let Some(position) = transport.position {
            let part = (self.at, transport.tempo, position.beats);
            self.told.lock().unwrap().parts.push(part);
        }
        self.at += left.len() as u64;
        left.fill(1.0);
        right.fill(1.0);
    }

    fn automate(&mut self, _: usize, value: f32, samples: u32) {
        let mut told = self.told.lock().unwrap();
        told.values.push((self.at, value, samples));
    }

    fn release(&mut self, _: usize) {
        self.told.lock().unwrap().released += 1;
    }

    fn asleep(&self) -> bool {
        self.asleep
    }
}

fn lane(id: Id, target: Named, points: &[(u32, f32)]) -> Lane {
    let points = points.iter().map(|&(at, value)| Point { at, value });
    let points = points.collect();
    Lane::new(&tern_song::Lane { id, target, points }, |_, _| None).unwrap()
}

fn knob(points: &[(u32, f32)]) -> Lane {
    let param = "filter1.cutoff".into();
    lane(9, Named::Param { param }, points)
}

fn player(asleep: bool, lanes: Vec<Lane>) -> (Player, Arc<Mutex<Told>>) {
    let mut player = Player::new(RATE, TempoMap::new(&[Tempo { at: 0, bpm: 120.0 }]));
    let told = Arc::<Mutex<Told>>::default();
    let level = Level {
        at: 0,
        asleep,
        told: told.clone(),
    };
    player.add_track(1, Box::new(level), STRIP);
    player.swap_lanes(1, lanes);
    (player, told)
}

fn run(player: &mut Player, frames: usize, block: usize) -> [Vec<f32>; 2] {
    let mut out = [vec![0.0; frames], vec![0.0; frames]];
    let [left, right] = &mut out;
    for (l, r) in left.chunks_mut(block).zip(right.chunks_mut(block)) {
        player.render(l, r);
    }
    out
}

fn steepest(samples: &[f32]) -> f32 {
    let steps = samples.windows(2).map(|w| (w[1] - w[0]).abs());
    steps.fold(0.0, f32::max)
}

#[test]
fn a_volume_sweep_is_smooth_and_the_same_from_anywhere() {
    let sweep = || vec![lane(5, Named::Volume, &[(0, 0.2), (8 * BAR, 0.8537)])];
    let (mut whole, _) = player(true, sweep());
    whole.play();
    let [all, _] = run(&mut whole, 8 * BAR_SAMPLES, 128);
    assert!(all.is_sorted(), "it only gets louder");
    // -53.6 dB to 0 dB is straight in dB: half way, half of it.
    let db = |s: f32| 20.0 * s.log10();
    assert!((db(all[4 * BAR_SAMPLES]) + 26.8).abs() < 0.02);
    assert!(db(all[8 * BAR_SAMPLES - 1]).abs() < 0.02);
    assert!(steepest(&all) < 2e-5, "{}", steepest(&all));
    // Neither on a bar nor on a step of the first.
    for from in [3 * BAR, 5 * BAR + 77] {
        for asleep in [true, false] {
            let (mut late, _) = player(asleep, sweep());
            late.seek(from);
            run(&mut late, 1000, 128);
            late.play();
            let [part, _] = run(&mut late, BAR_SAMPLES, 128);
            for (i, (a, b)) in part.iter().zip(&all[from as usize * 25..]).enumerate() {
                assert!((a - b).abs() < 1e-5, "from {from}, sample {i}: {a} {b}");
            }
        }
    }
}

#[test]
fn a_jump_and_a_loop_are_faded_and_pan_goes_along() {
    let lanes = vec![
        lane(
            5,
            Named::Volume,
            &[(960, 0.8537), (960, 0.0), (1920, 0.8537)],
        ),
        // Moving all the time, which must not hurry the other's jump.
        lane(6, Named::Pan, &[(0, 0.5), (1920, 1.0)]),
    ];
    let (mut player, _) = player(false, lanes);
    player.set_cycle(Some((0, 1500)));
    run(&mut player, 4800, 128);
    player.play();
    let [left, right] = run(&mut player, 100_000, 128);
    // The jump takes 5 ms: 240 samples or a little more.
    assert!(steepest(&right) < 1.0 / 200.0, "{}", steepest(&right));
    assert!(steepest(&left) < 1.0 / 200.0, "{}", steepest(&left));
    assert!(right[23_900] > 0.99 && right[24_300] < 0.001);
    assert!((left[12_000] - 0.75).abs() < 0.01, "{}", left[12_000]);
}

#[test]
fn a_knob_moves_in_steps_of_32_and_only_when_it_has_to() {
    let (mut player, told) = player(true, vec![knob(&[(0, 0.0), (960, 1.0)])]);
    player.play();
    run(&mut player, 48_000, 128);
    let told = told.lock().unwrap();
    // At once to where it begins, and then every 32 samples of the half second.
    assert_eq!((told.values[0].0, told.values[0].2), (0, 0));
    assert_eq!(told.values.len(), 1 + 24_000 / 32);
    assert!(told.values[1..].iter().all(|v| v.0 % 32 == 0 && v.2 == 32));
    assert!(told.values.is_sorted_by_key(|v| v.1));
    let range = layout().params[layout().index_of("filter1.cutoff").unwrap()]
        .desc
        .range;
    assert_eq!(told.values[375].1, range.from_position(0.5));
}

#[test]
fn a_hand_takes_over_until_it_plays_again_or_gives_back() {
    let index = layout().index_of("filter1.cutoff").unwrap();
    let lanes = vec![
        knob(&[(0, 0.0), (8 * BAR, 1.0)]),
        lane(5, Named::Volume, &[(0, 0.0)]),
    ];
    let (mut player, told) = player(false, lanes);
    player.play();
    run(&mut player, 9600, 128);
    assert!(player.take_over(1, Target::Param(index)));
    assert!(!player.take_over(1, Target::Param(index)), "once");
    assert!(!player.take_over(1, Target::Pan) && !player.take_over(7, Target::Pan));
    let count = || told.lock().unwrap().values.len();
    let before = count();
    run(&mut player, 9600, 128);
    assert_eq!((count(), told.lock().unwrap().released), (before, 1));
    // Moving the volume by hand does the same, and muting does not.
    assert!(run(&mut player, 128, 128)[0][0] < 0.001);
    let mute = Strip {
        mute: true,
        ..STRIP
    };
    player.set_strip(1, mute);
    player.set_strip(1, STRIP);
    assert_eq!(player.taken().collect::<Vec<_>>(), [9]);
    let down = Strip {
        gain_db: -6.0,
        ..STRIP
    };
    player.set_strip(1, down);
    let [left, _] = run(&mut player, 9600, 128);
    assert!((left[9000] - 0.501).abs() < 0.001 && steepest(&left) < 0.01);
    // An edit to the automation leaves it so.
    let again = vec![lane(5, Named::Volume, &[(0, 0.0), (99, 0.1)])];
    player.swap_lanes(1, again);
    assert_eq!(player.taken().collect::<Vec<_>>(), [5]);
    player.give_back();
    assert_eq!(player.taken().count(), 0);
    let [left, _] = run(&mut player, 9600, 128);
    assert!(left[9000] < 0.01 && steepest(&left) < 0.01);
    player.set_strip(1, STRIP);
    player.stop();
    assert_eq!(player.taken().count(), 1);
    player.play();
    assert_eq!(player.taken().count(), 0);
}

#[test]
fn the_tempo_changes_on_its_sample_inside_a_block() {
    let tempos = [(0, 120.0), (960, 60.0), (1921, 173.0)].map(|(at, bpm)| Tempo { at, bpm });
    let map = TempoMap::new(&tempos);
    let mut first = None;
    for block in [128, 1000] {
        let (mut player, told) = player(true, Vec::new());
        player.swap_tempo(map.clone());
        player.play();
        run(&mut player, 144_000, block);
        let told = told.lock().unwrap();
        for (at, tempo, beats) in &told.parts {
            let moment = map.moment(*at, RATE.into());
            assert_eq!((*tempo, *beats), (moment.bpm as f32, moment.beats));
        }
        let changes: Vec<u64> = (told.parts.windows(2))
            .filter(|w| w[0].1 != w[1].1)
            .map(|w| w[1].0)
            .collect();
        assert_eq!(changes, [24_000, 72_050]);
        assert_eq!(first.get_or_insert_with(|| changes.clone()), &changes);
    }
}

/// Eight bars of a saw, a note to every beat, with the filter opening all the way.
fn sweep(lanes: &str) -> File {
    let notes: Vec<String> = (0..32)
        .map(|i| {
            let (id, at) = (100 + i, i * 960);
            format!(r#"{{"id":{id},"at":{at},"length":900,"note":45,"velocity":1}}"#)
        })
        .collect();
    let text = format!(
        r#"{{"song":{{"format":2,"tempo":[{{"at":0,"bpm":120}}],"tracks":[{{"id":1,
        "instrument":{{"kind":"tern","patch":"a"}},"lanes":[{lanes}],"clips":[{{"id":2,"at":0,
        "length":30720,"content":{{"kind":"notes","loop":30720,"notes":[{}]}}}}]}}]}},
        "patches":{{"a":{{"format":1,"params":{{"filter1.on":1,"filter1.cutoff":200,
        "osc1.random":0}}}}}}}}"#,
        notes.join(",")
    );
    let (file, warnings) = File::parse(&text).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    file
}

const SWEEP: &str = r#"{"id":50,"target":{"kind":"param","param":"filter1.cutoff"},
    "points":[{"at":0,"value":0.2},{"at":30720,"value":0.9}]}"#;

/// How bright a sound is: the size of its steps beside its own.
fn bright(samples: &[f32]) -> f32 {
    let steps: f32 = samples.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
    (steps / samples.iter().map(|s| s * s).sum::<f32>()).sqrt()
}

#[test]
fn a_filter_sweep_over_eight_bars_sounds_the_same_from_anywhere() {
    let file = sweep(SWEEP);
    let mut whole = load(&file, RATE).player;
    whole.play();
    let [all, _] = run(&mut whole, 8 * BAR_SAMPLES, 128);
    // Every beat is brighter than the one before.
    let beats: Vec<f32> = all.chunks(24_000).map(|b| bright(&b[..20_000])).collect();
    assert!(beats.is_sorted(), "{beats:?}");
    assert!(beats[31] > beats[0] * 5.0, "{beats:?}");
    for from in [2 * BAR, 6 * BAR - 960] {
        let mut late = load(&file, RATE).player;
        late.seek(from);
        late.play();
        let [part, _] = run(&mut late, 48_000, 128);
        let loud = part.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(loud > 0.05);
        let there = &all[from as usize * 25..];
        // The tail of the note before is in the one and not in the other, for a moment.
        for (i, (a, b)) in part.iter().zip(there).enumerate().skip(24_000) {
            assert!(
                (a - b).abs() < loud * 1e-3,
                "from {from}, sample {i}: {a} {b}"
            );
        }
    }
}

#[test]
fn an_automated_song_sounds_the_same_in_any_block() {
    let lanes = format!(
        r#"{SWEEP},{{"id":51,"target":{{"kind":"volume"}},"points":[{{"at":0,"value":0.8}},
        {{"at":5000,"value":0.8}},{{"at":5000,"value":0.5}}]}},{{"id":52,"target":{{"kind":"pan"}},
        "points":[{{"at":0,"value":0}},{{"at":9999,"value":1}}]}}"#
    );
    let mut file = sweep(&lanes);
    file.song.tempo.push(Tempo {
        at: 7001,
        bpm: 97.3,
    });
    let ([live, _], warnings) = render(&file, RATE, 128);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(live == render(&file, RATE, 2048).0[0]);
}

#[test]
fn a_knob_that_is_not_there_is_said_and_the_rest_plays() {
    let lanes = SWEEP.replace("filter1.cutoff", "filter9.shine");
    let (_, warnings) = render(&sweep(&lanes), RATE, 2048);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("filter9.shine"), "{warnings:?}");
}
