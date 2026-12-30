//! What a drum track promises, from PLAN-DRUMS.md D2.

use tern_song::{File, TempoMap};
use tern_studio::{
    bounce::{BLOCK, Bounce},
    load,
    recording::{PIECE, Recording, pack},
    render,
};

const RATES: [f32; 3] = [44_100.0, 48_000.0, 96_000.0];

/// A pad with one of our sounds. `more` goes into the pad, and `sound_more` into its source.
fn sample(note: u8, sound: &str, more: &str, sound_more: &str) -> String {
    format!(r#"{{"note":{note}{more},"source":{{"kind":"sample","sound":"{sound}"{sound_more}}}}}"#)
}

fn tern(note: u8, preset: &str, plays: u8) -> String {
    format!(
        r#"{{"note":{note},"source":{{"kind":"tern","patch":"factory/{preset}","note":{plays}}}}}"#
    )
}

fn hit(at: u32, length: u32, note: u8, more: &str) -> (u32, u32, u8, String) {
    (at, length, note, more.into())
}

/// A song of one drum track, with one clip a bar long at 120 bpm.
fn song(pads: &[String], hits: &[(u32, u32, u8, String)]) -> File {
    let notes: Vec<String> = hits
        .iter()
        .enumerate()
        .map(|(i, (at, length, note, more))| {
            let id = i + 3;
            format!(r#"{{"id":{id},"at":{at},"length":{length},"note":{note},"velocity":1{more}}}"#)
        })
        .collect();
    let text = format!(
        r#"{{"song":{{"format":3,"tempo":[{{"at":0,"bpm":120}}],"tracks":[{{"id":1,
        "instrument":{{"kind":"drums","pads":[{}]}},"clips":[{{"id":2,"at":0,"length":3840,
        "content":{{"kind":"notes","loop":3840,"notes":[{}]}}}}]}}]}}}}"#,
        pads.join(","),
        notes.join(",")
    );
    File::parse(&text).unwrap().0
}

fn sides(file: &File, rate: f32, block: usize) -> [Vec<f32>; 2] {
    let (sides, warnings) = render(file, rate, block);
    assert_eq!(warnings, Vec::<String>::new());
    assert!(sides.iter().flatten().all(|s| s.is_finite()));
    sides
}

fn left(file: &File) -> Vec<f32> {
    let [left, _] = sides(file, 48_000.0, 512);
    left
}

fn loudest(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |most, s| most.max(s.abs()))
}

/// Whether two renders are the same between two samples, the shorter being silent past its end.
fn same(a: &[f32], b: &[f32], part: std::ops::Range<usize>) -> bool {
    let at = |side: &[f32], i: usize| side.get(i).copied().unwrap_or(0.0);
    part.into_iter().all(|i| (at(a, i) - at(b, i)).abs() < 1e-6)
}

fn sample_of(tick: u32, rate: f32) -> usize {
    let tempo = [tern_song::Tempo { at: 0, bpm: 120.0 }];
    TempoMap::new(&tempo).sample(tick, rate.into()) as usize
}

const SOUNDS: [&str; 12] = [
    "kick-deep",
    "kick-punch",
    "snare",
    "clap",
    "rim",
    "hat-closed",
    "hat-open",
    "shaker",
    "tom-low",
    "tom-high",
    "cowbell",
    "crash",
];

#[test]
fn every_sound_is_heard_and_stays_below_full_scale() {
    for (note, sound) in (36..).zip(SOUNDS) {
        let file = song(&[sample(note, sound, "", "")], &[hit(0, 240, note, "")]);
        for rate in RATES {
            let [left, right] = sides(&file, rate, 512);
            let peak = loudest(&left);
            assert!(peak > 0.1 && peak < 1.0, "{sound} at {rate}: {peak}");
            assert_eq!(left, right, "{sound}");
        }
    }
}

#[test]
fn hits_land_on_their_sample_at_any_rate_and_block_size() {
    // Off the grid too.
    for tick in [0, 1, 961, 2399] {
        let file = song(&[sample(36, "snare", "", "")], &[hit(tick, 240, 36, "")]);
        for rate in RATES {
            let [first, _] = sides(&file, rate, 512);
            let start = first.iter().position(|s| *s != 0.0).unwrap();
            assert_eq!(start, sample_of(tick, rate), "tick {tick} at {rate}");
            for block in [1, 7, 64, 1024, 3000] {
                let [other, _] = sides(&file, rate, block);
                let both = first.len().max(other.len());
                assert!(same(&first, &other, 0..both), "block {block} at {rate}");
            }
        }
    }
}

#[test]
fn a_hit_in_a_choke_group_cuts_off_the_others() {
    let together = |choke: &str| {
        let pads = [
            sample(42, "hat-closed", choke, ""),
            sample(46, "hat-open", choke, ""),
        ];
        left(&song(&pads, &[hit(0, 240, 46, ""), hit(480, 240, 42, "")]))
    };
    let closed_alone = left(&song(
        &[sample(42, "hat-closed", "", "")],
        &[hit(480, 240, 42, "")],
    ));
    let cut = sample_of(480, 48_000.0);
    let after = cut + 480..cut + 4800;
    assert!(same(
        &together(r#","choke":1"#),
        &closed_alone,
        after.clone()
    ));
    assert!(!same(&together(""), &closed_alone, after));
    // Not all at once, which would click.
    let choked = together(r#","choke":1"#);
    assert!(loudest(&choked[cut..cut + 48]) > 0.0);
}

#[test]
fn a_pad_plays_one_hit_at_a_time() {
    let pads = [sample(36, "crash", "", "")];
    let twice = left(&song(&pads, &[hit(0, 240, 36, ""), hit(480, 240, 36, "")]));
    let once = left(&song(&pads, &[hit(480, 240, 36, "")]));
    let from = sample_of(480, 48_000.0) + 480;
    assert!(same(&twice, &once, from..from + 48_000));
}

#[test]
fn a_hit_goes_on_after_its_note_ends() {
    let pads = [sample(36, "crash", "", "")];
    let short = left(&song(&pads, &[hit(0, 10, 36, "")]));
    let long = left(&song(&pads, &[hit(0, 1900, 36, "")]));
    assert!(same(&short, &long, 0..48_000));
    assert!(loudest(&short[24_000..48_000]) > 0.01);
}

#[test]
fn pitch_and_tune_play_a_sound_faster() {
    let plain = left(&song(
        &[sample(36, "kick-deep", "", "")],
        &[hit(0, 240, 36, "")],
    ));
    let pitched = left(&song(
        &[sample(36, "kick-deep", "", "")],
        &[hit(0, 240, 36, r#","pitch":12"#)],
    ));
    let tuned = left(&song(
        &[sample(36, "kick-deep", "", r#","tune":12"#)],
        &[hit(0, 240, 36, "")],
    ));
    assert_eq!(pitched, tuned);
    // Past the rise at the start, sample for every other sample.
    for i in 100..10_000 {
        assert!((pitched[i] - plain[2 * i]).abs() < 1e-6, "sample {i}");
    }
}

#[test]
fn a_pads_knobs_shape_its_sound() {
    let with = |more: &str| {
        left(&song(
            &[sample(36, "crash", "", more)],
            &[hit(0, 240, 36, "")],
        ))
    };
    let plain = with("");
    let late = &plain[..];
    let short = with(r#","decay":0.1"#);
    assert!(loudest(&short[9600..]) < loudest(&late[9600..]) * 0.05);
    let step = |s: &[f32]| s.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>();
    assert!(step(&with(r#","tone":500"#)[..4800]) < step(&plain[..4800]) * 0.5);
    // Half of the crash is gone, so it is over by the middle of its usual length.
    let from = 45_000;
    assert_eq!(loudest(&with(r#","start":0.5"#)[from..]), 0.0);
    assert!(loudest(&plain[from..]) > 0.0);
    assert!(with(r#","drive":1"#) != plain);
}

#[test]
fn pads_have_their_own_volume_pan_mute_and_solo() {
    let play = |kick: &str, snare: &str| {
        let pads = [
            sample(36, "kick-deep", kick, ""),
            sample(38, "snare", snare, ""),
        ];
        sides(
            &song(&pads, &[hit(0, 240, 36, ""), hit(0, 240, 38, "")]),
            48_000.0,
            512,
        )
    };
    let alone = |note: u8, sound: &str| {
        left(&song(
            &[sample(note, sound, "", "")],
            &[hit(0, 240, note, "")],
        ))
    };
    let (kick, snare) = (alone(36, "kick-deep"), alone(38, "snare"));

    let [muted, _] = play(r#","mute":true"#, "");
    assert!(same(&muted, &snare, 0..48_000));
    let [soloed, _] = play(r#","solo":true"#, "");
    assert!(same(&soloed, &kick, 0..48_000));
    let [quiet, _] = play(r#","mute":true"#, r#","gain_db":-6"#);
    let ratio = loudest(&quiet) / loudest(&snare);
    assert!((ratio - 0.501).abs() < 0.01, "{ratio}");
    let [l, r] = play(r#","mute":true"#, r#","pan":1"#);
    assert_eq!(loudest(&l), 0.0);
    assert!(same(&r, &snare, 0..48_000));
}

#[test]
fn a_tern_pad_plays_its_patch_until_the_note_ends() {
    let pads = [tern(36, "Toy Organ", 60)];
    let short = left(&song(&pads, &[hit(0, 240, 36, "")]));
    let long = left(&song(&pads, &[hit(0, 1920, 36, "")]));
    assert!(loudest(&short[..4800]) > 0.02);
    assert!(loudest(&long[24_000..48_000]) > loudest(&short[24_000..48_000]) * 4.0);
}

#[test]
fn what_has_no_pad_or_no_sound_is_silent_and_said() {
    let none = left(&song(
        &[sample(36, "snare", "", "")],
        &[hit(0, 240, 40, "")],
    ));
    assert_eq!(loudest(&none), 0.0);

    let pads = [
        sample(36, "gong", "", ""),
        r#"{"note":37,"name":"Odd","source":{"kind":"granular"}}"#.into(),
        tern(38, "No Such Preset", 60),
    ];
    let file = song(&pads, &[hit(0, 240, 36, ""), hit(0, 240, 37, "")]);
    // The sound and the preset. The song itself has spoken of the third when it was read.
    let ([left, _], warnings) = render(&file, 48_000.0, 512);
    assert_eq!(loudest(&left), 0.0);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings.iter().all(|w| w.starts_with("Drums: ")),
        "{warnings:?}"
    );
}

#[test]
fn nothing_rings_for_ever_through_seeks_and_loops() {
    let pads = [
        tern(36, "Toy Organ", 48),
        tern(37, "Acid Line", 33),
        sample(38, "crash", "", ""),
    ];
    let hits = [
        hit(0, 960, 36, ""),
        hit(480, 3000, 37, ""),
        hit(1000, 240, 38, ""),
        hit(1920, 1920, 36, ""),
    ];
    let mut player = load(&song(&pads, &hits), 48_000.0).player;
    let (mut l, mut r) = (vec![0.0f32; 997], vec![0.0f32; 997]);
    let mut dice = 5u32;
    for round in 0..300 {
        dice ^= dice << 13;
        dice ^= dice >> 17;
        dice ^= dice << 5;
        match dice % 5 {
            0 => player.play(),
            1 => player.stop(),
            2 => player.seek(dice % 3800),
            3 => player.set_cycle(Some((dice % 2000, dice % 2000 + 100 + dice % 1500))),
            _ => player.set_cycle(None),
        }
        for _ in 0..=round % 7 {
            player.render(&mut l, &mut r);
        }
    }
    player.stop();
    assert_eq!(player.sounding(), 0);
    // Ten seconds is more than any of these takes to die away.
    for _ in 0..500 {
        player.render(&mut l, &mut r);
    }
    assert!(player.asleep());
    assert!(loudest(&l) < 1e-4, "{}", loudest(&l));
}

#[test]
fn a_general_midi_part_has_a_sound_for_every_note() {
    for note in 36..=99 {
        let pad = tern_song::Pad::general(note);
        let tern_song::PadSource::Sample { sound, .. } = pad.source else {
            panic!("note {note}");
        };
        assert!(SOUNDS.contains(&sound.as_str()), "{sound}");
    }
}

fn pads_of(file: &File) -> Vec<tern_song::Pad> {
    match &file.song.tracks[0].instrument {
        tern_song::Instrument::Drums { pads } => pads.clone(),
        other => panic!("{other:?}"),
    }
}

/// So many blocks of the left side.
fn hear(player: &mut tern_studio::Player, blocks: usize) -> Vec<f32> {
    let (mut l, mut r) = (vec![0.0f32; 480], vec![0.0f32; 480]);
    let mut heard = Vec::new();
    for _ in 0..blocks {
        player.render(&mut l, &mut r);
        heard.extend_from_slice(&l);
    }
    heard
}

#[test]
fn a_key_plays_a_pad_whether_or_not_the_song_is_playing() {
    let file = song(
        &[sample(36, "snare", "", ""), tern(37, "Toy Organ", 60)],
        &[],
    );
    let mut player = load(&file, 48_000.0).player;
    player.key(1, 36, 1.0);
    assert!(loudest(&hear(&mut player, 10)) > 0.1);
    player.key(1, 36, 0.0);
    hear(&mut player, 200);
    // A synth goes on while the key is down, and dies away after.
    player.key(1, 37, 1.0);
    hear(&mut player, 50);
    assert!(loudest(&hear(&mut player, 10)) > 0.02);
    player.key(1, 37, 0.0);
    // Ten seconds, as in the test of seeks and loops.
    hear(&mut player, 1000);
    assert!(player.asleep());
    // No such track, and no such pad.
    player.key(9, 36, 1.0);
    player.key(1, 90, 1.0);
    assert_eq!(loudest(&hear(&mut player, 10)), 0.0);
}

#[test]
fn giving_a_kit_its_own_pads_again_changes_no_sample() {
    let file = song(
        &[sample(36, "crash", "", ""), tern(37, "Toy Organ", 48)],
        &[hit(0, 3000, 36, ""), hit(0, 3000, 37, "")],
    );
    let run = |again: bool| {
        let mut player = load(&file, 48_000.0).player;
        player.play();
        let mut heard = hear(&mut player, 20);
        if again {
            let warnings = player.set_pads(1, &file, &pads_of(&file));
            assert_eq!(warnings, Vec::<String>::new());
            assert_eq!(player.pending(), 0, "no synth is made again");
        }
        heard.extend(hear(&mut player, 60));
        heard
    };
    assert_eq!(run(false), run(true));
}

#[test]
fn pads_can_be_changed_while_they_sound() {
    let before = song(&[sample(36, "crash", "", "")], &[]);
    let quieter = song(&[sample(36, "crash", r#","gain_db":-12"#, "")], &[]);
    let mut player = load(&before, 48_000.0).player;
    player.key(1, 36, 1.0);
    let first = hear(&mut player, 10);
    player.set_pads(1, &quieter, &pads_of(&quieter));
    let turned = hear(&mut player, 10);
    let step = |s: &[f32]| s.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    assert!(loudest(&turned[960..]) < loudest(&first) * 0.5);
    let join = [first[first.len() - 1], turned[0]];
    assert!(step(&join) <= step(&first), "a click");

    // A pad taken away while it sounds fades out.
    let none = song(&[], &[]);
    player.set_pads(1, &none, &pads_of(&none));
    let gone = hear(&mut player, 10);
    assert!(loudest(&gone[..24]) > 0.0);
    assert_eq!(loudest(&gone[960..]), 0.0);
}

#[test]
fn a_new_tern_pad_is_silent_until_its_synth_is_made() {
    let before = song(&[sample(36, "snare", "", "")], &[]);
    let after = song(
        &[sample(36, "snare", "", ""), tern(37, "Toy Organ", 60)],
        &[],
    );
    let mut player = load(&before, 48_000.0).player;
    let warnings = player.set_pads(1, &after, &pads_of(&after));
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(player.pending(), 1);
    player.key(1, 37, 1.0);
    assert_eq!(loudest(&hear(&mut player, 10)), 0.0);
    assert_eq!(player.build_next(), Some(Vec::new()));
    assert_eq!(player.build_next(), None);
    assert_eq!(player.pending(), 0);
    player.key(1, 37, 1.0);
    assert!(loudest(&hear(&mut player, 20)) > 0.02);
}

/// The page's list of our sounds is written out, so it is checked here.
#[test]
fn the_page_offers_every_sound() {
    let page = include_str!("../../../ui/src/studio/features/drums/kits.ts");
    for sound in SOUNDS {
        assert!(page.contains(&format!("[\"{sound}\"")), "{sound}");
    }
}

/// A bar with a ringing sample and a synth on a pad.
fn kit_to_freeze() -> File {
    song(
        &[
            sample(36, "crash", r#","pan":0.3"#, ""),
            tern(37, "Glass Choir", 57),
        ],
        &[hit(0, 960, 36, ""), hit(960, 1440, 37, "")],
    )
}

fn recorded(file: &File) -> Recording {
    let mut stem = Bounce::stem(file.clone(), 48_000.0);
    let (mut sound, mut bytes) = (Vec::new(), Vec::new());
    while stem.step(BLOCK, &mut sound) {}
    sound
        .chunks(PIECE * 2)
        .for_each(|piece| pack(piece, &mut bytes));
    let mut recording = Recording::default();
    assert!(recording.take(&bytes));
    recording
}

fn apart(a: &[f32], b: &[f32]) -> f32 {
    let each: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
    loudest(&each) / loudest(a)
}

#[test]
fn a_frozen_drum_track_sounds_as_it_did() {
    let file = kit_to_freeze();
    let (mut live, mut frozen) = (load(&file, 48_000.0).player, load(&file, 48_000.0).player);
    assert!(frozen.freeze(1, recorded(&file)));
    live.play();
    frozen.play();
    let (live, played) = (hear(&mut live, 700), hear(&mut frozen, 700));
    // Not the first few milliseconds, where the join into the recording is mended.
    let error = apart(&live[480..], &played[480..]);
    assert!(error < 0.001, "{error}");
    assert!(frozen.asleep());
}

#[test]
fn freezing_a_drum_track_while_it_rings_does_not_double_it() {
    let file = kit_to_freeze();
    let (mut live, mut frozen) = (load(&file, 48_000.0).player, load(&file, 48_000.0).player);
    live.play();
    frozen.play();
    let _ = (hear(&mut live, 40), hear(&mut frozen, 40));
    assert!(frozen.freeze(1, recorded(&file)));
    // Past the few milliseconds that mend the join.
    let _ = (hear(&mut live, 8), hear(&mut frozen, 8));
    let error = apart(&hear(&mut live, 40), &hear(&mut frozen, 40));
    assert!(error < 0.001, "{error}");
}

#[test]
fn changing_the_pads_of_a_frozen_track_thaws_it() {
    let file = kit_to_freeze();
    let mut player = load(&file, 48_000.0).player;
    assert!(player.freeze(1, recorded(&file)));
    let _ = player.set_pads(1, &file, &pads_of(&file));
    assert!(!player.frozen(1));
}

#[test]
fn a_pads_synth_does_less_work_when_asked_like_any_other() {
    let file = song(&[tern(36, "Glass Choir", 57)], &[hit(0, 1920, 36, "")]);
    let heard = |lean| {
        let mut player = load(&file, 48_000.0).player;
        player.set_lean(lean);
        player.play();
        hear(&mut player, 200)
    };
    assert!(apart(&heard(false), &heard(true)) > 0.01);
}
