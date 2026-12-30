//! What the player promises, from PLAN-STUDIO.md 2.9. Most tests use an instrument that only writes
//! down what it is told, so that an hour of music takes no time.

use std::sync::{Arc, Mutex};

use tern_engine::{Event, Transport};
use tern_song::{File, Played, TICKS, Tempo, TempoMap};
use tern_studio::{Player, Source, Strip, load, render};

const STRIP: Strip = Strip {
    gain_db: 0.0,
    pan: 0.0,
    mute: false,
    solo: false,
};

/// The sample it happened on, the note, and whether it started.
type Log = Arc<Mutex<Vec<(u64, u8, bool)>>>;

struct Recorder {
    at: u64,
    log: Log,
}

impl Source for Recorder {
    fn play(&mut self, event: Event) {
        let entry = match event {
            Event::NoteOn { note, .. } => (self.at, note, true),
            Event::NoteOff { note } => (self.at, note, false),
            _ => return,
        };
        self.log.lock().unwrap().push(entry);
    }

    fn render(&mut self, [left, right]: [&mut [f32]; 2], _: &Transport) {
        self.at += left.len() as u64;
        left.fill(1.0);
        right.fill(1.0);
    }

    fn asleep(&self) -> bool {
        true
    }
}

fn recorded(rate: f32, bpm: f64, notes: Vec<Played>) -> (Player, Log) {
    let mut player = Player::new(rate, TempoMap::new(&[Tempo { at: 0, bpm }]));
    let log = Log::default();
    let recorder = Recorder {
        at: 0,
        log: log.clone(),
    };
    player.add_track(1, Box::new(recorder), STRIP);
    player.swap_notes(1, notes);
    (player, log)
}

fn note(at: u32, end: u32, note: u32) -> Played {
    Played {
        at,
        end,
        velocity: 1.0,
        note,
        pitch: 0,
    }
}

fn run(player: &mut Player, frames: usize, block: usize) {
    let (mut left, mut right) = (vec![0.0; block], vec![0.0; block]);
    let mut done = 0;
    while done < frames {
        let n = block.min(frames - done);
        player.render(&mut left[..n], &mut right[..n]);
        done += n;
    }
}

struct Dice(u32);

impl Dice {
    fn below(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) % n
    }

    /// Notes by time, none of one pitch overlapping.
    fn notes(&mut self) -> Vec<Played> {
        let mut free = [0; 4];
        let mut notes = Vec::new();
        let mut at = 0;
        for _ in 0..self.below(40) {
            at += self.below(300);
            let pitch = self.below(4) as usize;
            let start = at.max(free[pitch]);
            free[pitch] = start + 1 + self.below(900);
            notes.push(note(start, free[pitch], 60 + pitch as u32));
        }
        notes.sort_by_key(|n| n.at);
        notes
    }
}

#[test]
fn a_note_sounds_on_its_exact_sample() {
    let song = r#"{"song":{"format":1,"tempo":[{"at":0,"bpm":133.0}],"tracks":[{"id":1,
        "instrument":{"kind":"tern","patch":"a"},"clips":[{"id":2,"at":0,"length":3840,"content":
        {"kind":"notes","loop":3840,"notes":[{"id":3,"at":321,"length":99,"note":69,"velocity":1}]}
        }]}]},"patches":{"a":{"format":1,"params":{"env1.attack":0.0}}}}"#;
    let (file, _) = File::parse(song).unwrap();
    for rate in [44_100.0f32, 48_000.0, 96_000.0] {
        let ([left, _], warnings) = render(&file, rate, 128);
        assert!(warnings.is_empty(), "{warnings:?}");
        let first = left.iter().position(|s| *s != 0.0).unwrap();
        let exact = 321.0 / 960.0 * 60.0 / 133.0 * f64::from(rate);
        assert_eq!(first, exact.round() as usize, "{rate}");
    }
}

#[test]
fn an_hour_in_the_last_note_is_exact() {
    let start = 125 * 60 * TICKS + 1;
    let (mut player, log) = recorded(48_000.0, 125.0, vec![note(start, start + 7, 60)]);
    player.play();
    run(&mut player, 48_000 * 3601, 2048);
    let at = |tick: f64| (tick / 960.0 / 125.0 * 60.0 * 48_000.0).round() as u64;
    let expected = [
        (at(f64::from(start)), 60, true),
        (at(f64::from(start + 7)), 60, false),
    ];
    assert_eq!(*log.lock().unwrap(), expected);
}

#[test]
fn the_block_size_changes_nothing() {
    let notes = Dice(5).notes();
    let mut first = None;
    for block in [1, 17, 128, 2048] {
        let (mut player, log) = recorded(48_000.0, 140.0, notes.clone());
        // Its ends fall inside blocks.
        player.set_cycle(Some((700, 3111)));
        player.play();
        run(&mut player, 200_000, block);
        let log = log.lock().unwrap().clone();
        assert!(log.len() > 20);
        assert_eq!(first.get_or_insert_with(|| log.clone()), &log, "{block}");
    }
}

#[test]
fn a_real_song_sounds_the_same_in_any_block() {
    let song = r#"{"song":{"format":1,"tempo":[{"at":0,"bpm":150.0}],"tracks":[
        {"id":1,"gain_db":-6,"pan":-0.5,"instrument":{"kind":"tern","patch":"factory/Wobble Gate"},
         "clips":[{"id":2,"at":100,"length":1500,"content":{"kind":"notes","loop":700,"notes":[
         {"id":3,"at":0,"length":300,"note":40,"velocity":1},
         {"id":4,"at":300,"length":300,"note":43,"velocity":0.7}]}}]},
        {"id":5,"instrument":{"kind":"tern","patch":"factory/Felt Keys"},
         "clips":[{"id":6,"at":0,"length":1000,"content":{"kind":"notes","loop":1000,"notes":[
         {"id":7,"at":5,"length":900,"note":60,"velocity":0.5}]}}]}]}}"#;
    let (file, _) = File::parse(song).unwrap();
    let ([live, _], warnings) = render(&file, 48_000.0, 128);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(live.iter().any(|s| s.abs() > 0.05));
    // What a browser plays and what is exported are the same to the last bit.
    let ([export, _], _) = render(&file, 48_000.0, 2048);
    assert!(live == export);
    // Blocks that are not a whole number of the engine's 32-sample steps make it move a sudden LFO
    // edge at another speed, so this compares a preset without any.
    let (file, _) = File::parse(&song.replace("Wobble Gate", "Felt Keys")).unwrap();
    let [([live, _], _), ([odd, _], _)] = [128, 17].map(|b| render(&file, 48_000.0, b));
    for (i, (a, b)) in live.iter().zip(&odd).enumerate() {
        assert!((a - b).abs() < 1e-4, "sample {i}: {a} {b}");
    }
}

#[test]
fn a_loop_repeats_on_its_exact_samples_and_ends_what_crosses_it() {
    // At 120, a quarter note is 24,000 samples. The second note runs past the loop's end.
    let notes = vec![note(0, 480, 60), note(960, 3000, 62)];
    let (mut player, log) = recorded(48_000.0, 120.0, notes);
    player.set_cycle(Some((0, 1920)));
    player.play();
    run(&mut player, 72_001, 1000);
    let expected = [
        (0, 60, true),
        (12_000, 60, false),
        (24_000, 62, true),
        (48_000, 62, false),
        (48_000, 60, true),
        (60_000, 60, false),
        (72_000, 62, true),
    ];
    assert_eq!(*log.lock().unwrap(), expected);
}

#[test]
fn a_note_can_follow_another_of_its_pitch() {
    let (mut player, log) = recorded(48_000.0, 120.0, vec![note(0, 960, 60), note(960, 1920, 60)]);
    player.play();
    run(&mut player, 50_000, 128);
    let expected = [
        (0, 60, true),
        (24_000, 60, false),
        (24_000, 60, true),
        (48_000, 60, false),
    ];
    assert_eq!(*log.lock().unwrap(), expected);
}

#[test]
fn joining_part_way_plays_what_playing_through_would() {
    let notes = Dice(9).notes();
    let (mut through, all) = recorded(48_000.0, 120.0, notes.clone());
    through.play();
    run(&mut through, 300_000, 512);
    let all = all.lock().unwrap().clone();
    for tick in [1, 960, 1234, 2000] {
        let (mut player, log) = recorded(48_000.0, 120.0, notes.clone());
        player.seek(tick);
        player.play();
        let from = u64::from(tick) * 25;
        run(&mut player, 300_000 - from as usize, 512);
        let started = |log: &[(u64, u8, bool)], by: u64| -> Vec<_> {
            let starts = log.iter().filter(|e| e.2);
            starts.map(|e| (e.0 + by, e.1)).collect()
        };
        let expected: Vec<_> = started(&all, 0);
        let expected: Vec<_> = expected.into_iter().filter(|e| e.0 >= from).collect();
        assert_eq!(started(&log.lock().unwrap(), from), expected, "{tick}");
    }
}

#[test]
fn an_edit_ends_only_the_notes_it_takes_away() {
    let (mut player, log) = recorded(
        48_000.0,
        120.0,
        vec![note(0, 1920, 60), note(0, 1920, 64), note(0, 1920, 67)],
    );
    player.play();
    run(&mut player, 1000, 100);
    log.lock().unwrap().clear();
    // One is longer, one is gone, one has moved, and one is new but already past.
    let edited = vec![note(0, 2880, 60), note(1, 900, 72), note(960, 1920, 67)];
    player.swap_notes(1, edited);
    assert_eq!(player.sounding(), 1);
    run(&mut player, 100_000, 100);
    let mut log = log.lock().unwrap().clone();
    log[..2].sort();
    let expected = [
        (1000, 64, false),
        (1000, 67, false),
        (24_000, 67, true),
        (48_000, 67, false),
        (72_000, 60, false),
    ];
    assert_eq!(log, expected);
}

#[test]
fn nothing_is_ever_left_sounding() {
    let mut dice = Dice(77);
    let mut started = 0;
    for _ in 0..300 {
        let (mut player, log) = recorded(48_000.0, 120.0, dice.notes());
        for _ in 0..40 {
            match dice.below(9) {
                0..=2 => player.play(),
                3 => player.stop(),
                4 => player.seek(dice.below(6000)),
                5 => {
                    let start = dice.below(4000);
                    player.set_cycle(Some((start, start + 30 + dice.below(2000))));
                }
                6 => player.set_cycle(None),
                7 => {
                    let bpm = 20.0 + f64::from(dice.below(900));
                    player.swap_tempo(TempoMap::new(&[Tempo { at: 0, bpm }]));
                }
                _ => drop(player.swap_notes(1, dice.notes())),
            }
            let frames = dice.below(9000) as usize;
            run(&mut player, frames, 1 + dice.below(2000) as usize);

            // What the instrument was told agrees with what the player thinks.
            let mut held = [false; 128];
            for (at, note, on) in log.lock().unwrap().iter() {
                let held = &mut held[usize::from(*note)];
                assert_ne!(*held, *on, "note {note} at {at}");
                *held = *on;
            }
            let held = held.iter().filter(|h| **h).count();
            assert_eq!(held, player.sounding());
        }
        started += log.lock().unwrap().iter().filter(|e| e.2).count();
        player.stop();
        assert_eq!(player.sounding(), 0);
    }
    // Enough happened for this to mean something.
    assert!(started > 5000, "{started}");
}

#[test]
fn a_tempo_change_keeps_the_playhead_on_its_beat() {
    let (mut player, log) = recorded(48_000.0, 120.0, vec![note(1920, 2000, 60)]);
    player.play();
    run(&mut player, 24_000, 512);
    player.swap_tempo(TempoMap::new(&[Tempo { at: 0, bpm: 60.0 }]));
    assert!((player.moment().beats - 1.0).abs() < 1e-3);
    run(&mut player, 50_000, 512);
    let (at, _, _) = log.lock().unwrap()[0];
    assert!((71_999..=72_001).contains(&at), "{at}");
}

#[test]
fn volume_pan_mute_and_solo() {
    let mut player = Player::new(48_000.0, TempoMap::new(&[]));
    for id in [1, 2] {
        let recorder = Recorder {
            at: 0,
            log: Log::default(),
        };
        player.add_track(id, Box::new(recorder), STRIP);
    }
    // Each instrument gives 1 all the time.
    let level = |player: &mut Player| {
        let (mut left, mut right) = ([0.0f32; 1000], [0.0f32; 1000]);
        player.render(&mut left, &mut right);
        let sides = left.iter().chain(&right);
        assert!(sides.clone().all(|s| s.is_finite()));
        let steps = left.windows(2).map(|w| (w[1] - w[0]).abs());
        assert!(steps.fold(0.0, f32::max) < 0.01, "a click");
        [left[999], right[999]].map(|s| (s * 1000.0).round() / 1000.0)
    };
    assert_eq!(level(&mut player), [2.0, 2.0]);
    player.set_strip(
        1,
        Strip {
            mute: true,
            ..STRIP
        },
    );
    assert_eq!(level(&mut player), [1.0, 1.0]);
    let quiet = Strip {
        gain_db: -20.0,
        pan: -1.0,
        solo: true,
        mute: false,
    };
    player.set_strip(1, quiet);
    assert_eq!(level(&mut player), [0.1, 0.0]);
    assert!(player.remove_track(1).is_some());
    assert_eq!(level(&mut player), [1.0, 1.0]);
    assert!(!player.set_strip(1, STRIP));
}

#[test]
fn a_song_loads_with_what_it_cannot_play_left_silent() {
    let song = r#"{"song":{"format":1,"tempo":[{"at":0,"bpm":120}],"tracks":[
        {"id":1,"name":"A","instrument":{"kind":"tern","patch":"missing"}},
        {"id":2,"name":"B","instrument":{"kind":"sampler"}}]}}"#;
    let (file, unknown) = File::parse(song).unwrap();
    assert_eq!(unknown.len(), 1);
    let loaded = load(&file, 48_000.0);
    assert_eq!(loaded.synths.len(), 1);
    assert_eq!(loaded.warnings, ["A: there is no patch \"missing\""]);
}

/// Where clicks begin: the first sound after a quiet spell.
fn clicks(player: &mut Player, frames: usize, block: usize) -> Vec<usize> {
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    for (l, r) in left.chunks_mut(block).zip(right.chunks_mut(block)) {
        player.render(l, r);
    }
    let mut quiet = 1000;
    let mut found = Vec::new();
    for (i, s) in left.iter().enumerate() {
        if s.abs() < 1e-6 {
            quiet += 1;
        } else {
            if quiet > 500 {
                // A click begins at zero, one sample before it can be seen.
                found.push(i - 1);
            }
            quiet = 0;
        }
    }
    found
}

#[test]
fn the_metronome_is_on_the_beat_also_after_the_loop() {
    // 0.5 s to a beat, and a loop of a beat and a half.
    let mut player = Player::new(48_000.0, TempoMap::new(&[Tempo { at: 0, bpm: 120.0 }]));
    player.set_metronome(true);
    player.set_cycle(Some((0, TICKS * 3 / 2)));
    player.play();
    let expected = [0, 24_000, 36_000, 60_000, 72_000];
    assert_eq!(clicks(&mut player, 90_000, 128), expected);
    player.set_metronome(false);
    player.render(&mut [0.0; 9000], &mut [0.0; 9000]);
    assert!(clicks(&mut player, 90_000, 128).is_empty());
}

#[test]
fn a_count_in_ends_on_the_sample_the_song_starts() {
    for (block, bpm) in [(128, 120.0), (1000, 97.3)] {
        let notes = vec![note(960, 1200, 60)];
        let (mut player, log) = recorded(48_000.0, bpm, notes);
        player.seek(960);
        player.count_in(1);
        assert!((player.beats() + 3.0).abs() < 0.001, "{}", player.beats());
        assert!((player.waiting() - 4.0).abs() < 0.001);
        let beat = 60.0 / bpm * 48_000.0;
        run(&mut player, (beat * 5.0) as usize, block);
        let begins = (beat * 4.0).round() as u64;
        assert_eq!(log.lock().unwrap()[0], (begins, 60, true), "{bpm}");
    }
    // The clicks themselves, with nothing else to hear, and none once the song plays.
    let mut player = Player::new(48_000.0, TempoMap::new(&[Tempo { at: 0, bpm: 120.0 }]));
    player.set_meter(3, 4);
    player.count_in(1);
    assert_eq!(clicks(&mut player, 200_000, 128), [0, 24_000, 48_000]);
    player.stop();
    player.count_in(2);
    player.stop();
    player.play();
    assert!(player.beats() > 0.0, "stopping forgets the count");
}
