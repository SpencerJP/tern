//! Playing a song must never allocate or free on the audio thread. Any heap use there aborts the
//! test.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

use tern_song::{File, TempoMap, compile};
use tern_studio::{
    Strip, load,
    recording::{PIECE, Recording, pack},
};

thread_local! {
    static FORBIDDEN: Cell<bool> = const { Cell::new(false) };
}

struct Guard;

fn check() {
    if FORBIDDEN.with(Cell::get) {
        // Printing would allocate, so just stop.
        std::process::abort();
    }
}

// SAFETY: forwards to the system allocator unchanged.
unsafe impl GlobalAlloc for Guard {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        check();
        // SAFETY: the caller's obligations are passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        check();
        // SAFETY: as above.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Guard = Guard;

#[test]
fn playing_seeking_looping_and_editing_never_touch_the_heap() {
    let song = r#"{"song":{"format":1,"tempo":[{"at":0,"bpm":170}],"tracks":[
        {"id":1,"instrument":{"kind":"tern","patch":"factory/Reese Wall"},
         "clips":[{"id":2,"at":0,"length":7680,"content":{"kind":"notes","loop":480,"notes":[
         {"id":3,"at":0,"length":400,"note":36,"velocity":1},
         {"id":4,"at":240,"length":240,"note":48,"velocity":1}]}}]},
        {"id":5,"instrument":{"kind":"sampler"}}]}}"#
        .replace(
            r#""instrument":{"kind":"tern""#,
            r#""lanes":[{"id":7,"target":{"kind":"param","param":"filter1.cutoff"},
            "points":[{"at":0,"value":0.1},{"at":960,"value":1}]},{"id":8,"target":{"kind":"volume"},
            "points":[{"at":0,"value":0.8},{"at":99,"value":0.8},{"at":99,"value":0.7}]}],
            "instrument":{"kind":"tern""#,
        );
    let (file, _) = File::parse(&song).unwrap();
    let loaded = load(&file, 48_000.0);
    let (mut player, synths) = (loaded.player, loaded.synths);
    let notes = compile(&file.song.tracks[0]);
    let mut fewer = notes.clone();
    fewer.remove(0);
    let tempos = [(0, 90.0), (300, 140.0)].map(|(at, bpm)| tern_song::Tempo { at, bpm });
    let slower = TempoMap::new(&tempos);
    let fewer_lanes = player.read_lanes(1, &file.song.tracks[0].lanes[1..]).0;
    let (mut bytes, mut recording) = (Vec::new(), Recording::default());
    pack(&[0.1; PIECE * 2], &mut bytes);
    assert!(recording.take(&bytes));
    let strip = Strip {
        gain_db: -6.0,
        pan: 0.3,
        mute: false,
        solo: true,
    };
    let (mut left, mut right) = (vec![0.0f32; 3000], vec![0.0f32; 3000]);
    let mut peak = 0.0f32;

    FORBIDDEN.with(|f| f.set(true));
    let mut play = |player: &mut tern_studio::Player| {
        player.render(&mut left, &mut right);
        peak = left.iter().fold(peak, |m, s| m.max(s.abs()));
    };
    player.play();
    play(&mut player);
    player.set_cycle(Some((0, 200)));
    play(&mut player);
    player.seek(100);
    let old_notes = player.swap_notes(1, fewer);
    play(&mut player);
    let old_tempo = player.swap_tempo(slower);
    let cutoff = tern_engine::layout()
        .index_of("filter1.cutoff")
        .unwrap_or(0);
    assert!(player.take_over(1, tern_studio::Target::Param(cutoff)));
    play(&mut player);
    player.give_back();
    play(&mut player);
    assert!(player.freeze(1, recording));
    play(&mut player);
    player.seek(0);
    play(&mut player);
    let old_lanes = player.swap_lanes(1, fewer_lanes);
    assert!(!player.frozen(1));
    player.set_lean(true);
    let old_recording = player.take_spent();
    player.set_strip(1, strip);
    play(&mut player);
    // What it would be given another sound with is not for the audio thread.
    FORBIDDEN.with(|f| f.set(false));
    let (_, other) = tern_session::FACTORY[0];
    assert!(synths[0].1.load(other).is_ok());
    FORBIDDEN.with(|f| f.set(true));
    player.turn(1);
    player.set_trim(1, -3.0);
    play(&mut player);
    let mut heard = 0.0f32;
    player.take_peaks(|_, [left, _]| heard = heard.max(left));
    player.stop();
    play(&mut player);
    player.set_metronome(true);
    player.count_in(1);
    play(&mut player);
    play(&mut player);
    FORBIDDEN.with(|f| f.set(false));

    assert!(peak > 0.01 && heard > 0.01, "{peak} {heard}");
    assert_eq!(old_notes, notes);
    drop(old_tempo);
    assert!(old_recording.is_some());
    assert_eq!(old_lanes.len(), 2);
}

#[test]
fn a_drum_track_never_touches_the_heap() {
    let pad = |note: u8, source: &str| format!(r#"{{"note":{note},"choke":1,"source":{source}}}"#);
    let pads = [
        pad(
            36,
            r#"{"kind":"sample","sound":"kick-deep","drive":0.5,"tone":900,"decay":0.3}"#,
        ),
        pad(37, r#"{"kind":"sample","sound":"crash","start":0.1}"#),
        pad(
            38,
            r#"{"kind":"tern","patch":"factory/Acid Line","note":33}"#,
        ),
        pad(
            39,
            r#"{"kind":"tern","patch":"factory/Hat Tick","note":72}"#,
        ),
    ]
    .join(",");
    let notes: Vec<String> = (0u32..64)
        .map(|i| {
            format!(
                r#"{{"id":{},"at":{},"length":200,"note":{},"velocity":0.7,"pitch":{}}}"#,
                i + 3,
                i * 30,
                36 + i % 4,
                i % 5
            )
        })
        .collect();
    let song = format!(
        r#"{{"song":{{"format":3,"tempo":[{{"at":0,"bpm":170}}],"tracks":[{{"id":1,
        "instrument":{{"kind":"drums","pads":[{pads}]}},"clips":[{{"id":2,"at":0,"length":7680,
        "content":{{"kind":"notes","loop":1920,"notes":[{}]}}}}]}}]}}}}"#,
        notes.join(",")
    );
    let (file, _) = File::parse(&song).unwrap();
    let mut player = load(&file, 48_000.0).player;
    let (mut left, mut right) = (vec![0.0f32; 3000], vec![0.0f32; 3000]);
    let mut peak = 0.0f32;

    FORBIDDEN.with(|f| f.set(true));
    let mut play = |player: &mut tern_studio::Player| {
        for _ in 0..10 {
            player.render(&mut left, &mut right);
            peak = left.iter().fold(peak, |m, s| m.max(s.abs()));
        }
    };
    player.play();
    play(&mut player);
    player.set_cycle(Some((0, 200)));
    play(&mut player);
    player.seek(100);
    play(&mut player);
    player.stop();
    play(&mut player);
    FORBIDDEN.with(|f| f.set(false));

    assert!(peak > 0.01, "{peak}");
}

/// Every effect there is, with automation on all of them, while they are changed between blocks.
#[test]
fn a_track_with_effects_never_touches_the_heap() {
    let modules = tern_engine::registry::all().filter_map(|m| m.id.strip_prefix("fx."));
    let names: Vec<&str> = modules.collect();
    let effects: Vec<String> = (20u32..)
        .zip(&names)
        .map(|(id, name)| {
            format!(r#"{{"id":{id},"kind":"fx","effect":"{name}","params":{{"mix":50}}}}"#)
        })
        .collect();
    let lanes: Vec<String> = (20..20 + names.len() as u32)
        .map(|id| {
            format!(
                r#"{{"id":{},"target":{{"kind":"effect","effect":{id},"param":"mix"}},
                "points":[{{"at":0,"value":0.1}},{{"at":480,"value":0.9}}]}}"#,
                id + 50
            )
        })
        .collect();
    let song = format!(
        r#"{{"song":{{"format":4,"tempo":[{{"at":0,"bpm":170}},{{"at":300,"bpm":90}}],"tracks":[{{"id":1,
        "instrument":{{"kind":"tern","patch":"factory/Reese Wall"}},"effects":[{}],"lanes":[{}],
        "clips":[{{"id":2,"at":0,"length":7680,"content":{{"kind":"notes","loop":480,"notes":[
         {{"id":3,"at":0,"length":400,"note":36,"velocity":1}}]}}}}]}}]}}}}"#,
        effects.join(","),
        lanes.join(",")
    );
    let (file, _) = File::parse(&song).unwrap();
    let mut player = load(&file, 48_000.0).player;
    let mut effects = file.song.tracks[0].effects.clone();
    let (mut left, mut right) = (vec![0.0f32; 3000], vec![0.0f32; 3000]);
    let mut peak = 0.0f32;
    let mut play = |player: &mut tern_studio::Player| {
        FORBIDDEN.with(|f| f.set(true));
        for _ in 0..4 {
            player.render(&mut left, &mut right);
            peak = left.iter().fold(peak, |m, s| m.max(s.abs()));
        }
        FORBIDDEN.with(|f| f.set(false));
    };
    player.play();
    player.set_cycle(Some((0, 40)));
    play(&mut player);
    effects.reverse();
    player.set_effects(1, &effects);
    play(&mut player);
    effects[0].params.insert("mix".into(), 10.0);
    player.set_effects(1, &effects);
    play(&mut player);
    let gone = effects.split_off(4);
    player.set_effects(1, &effects);
    play(&mut player);
    effects.extend(gone);
    player.set_effects(1, &effects);
    while player.build_next().is_some() {
        play(&mut player);
    }
    player.set_effects(1, &[]);
    play(&mut player);
    assert!(peak > 0.01, "{peak}");
}
