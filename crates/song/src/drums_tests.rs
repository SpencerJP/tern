//! A drum track as a document: what PLAN-DRUMS.md, 2.1, promises.

use crate::{
    Content, Edit, Editor, File, Id, Instrument, NewClip, NewNote, Note, Pad, PadSource, Played,
    Settings, Song, TICKS, compile, from_midi, to_midi,
};

const SIXTEENTH: u32 = TICKS / 4;
const BAR: u32 = 4 * TICKS;

fn sample(note: u8, sound: &str) -> Pad {
    Pad::new(
        note,
        sound,
        PadSource::Sample {
            sound: sound.into(),
            tune: 0,
            start: 0.0,
            decay: 4.0,
            tone: 20_000.0,
            drive: 0.0,
        },
    )
}

fn tern(note: u8, patch: &str) -> Pad {
    Pad::new(
        note,
        "Bass",
        PadSource::Tern {
            patch: patch.into(),
            preset: "Acid Line".into(),
            note: 33,
            tune: 0,
        },
    )
}

fn hit(at: u32, note: u8) -> NewNote {
    NewNote {
        at,
        length: SIXTEENTH,
        note,
        velocity: 0.8,
        pitch: 0,
        chance: 1.0,
    }
}

/// A song whose second track is a drum track with two pads. Returns its ID and its clip's.
fn drums() -> (Editor, Id, Id) {
    let mut editor = Editor::new(Song::start());
    let pads = Some(vec![sample(36, "kick-deep"), tern(37, "factory/Acid Line")]);
    let add = Edit::AddTrack { after: None, pads };
    let track = editor.edit(add).unwrap().ids[0];
    (editor, track, track + 1)
}

fn add(editor: &mut Editor, clip: Id, notes: Vec<NewNote>) {
    editor.edit(Edit::AddNotes { clip, notes }).unwrap();
}

fn pads(editor: &Editor, track: Id) -> Vec<Pad> {
    let mut tracks = editor.song().tracks.iter();
    match &tracks.find(|t| t.id == track).unwrap().instrument {
        Instrument::Drums { pads } => pads.clone(),
        other => panic!("{other:?}"),
    }
}

fn played(editor: &Editor, track: Id) -> Vec<Played> {
    let mut tracks = editor.song().tracks.iter();
    compile(tracks.find(|t| t.id == track).unwrap())
}

fn times(editor: &Editor, track: Id) -> Vec<(u32, u32)> {
    let played = played(editor, track).into_iter();
    played.map(|n| (n.at, n.end)).collect()
}

fn file(editor: &Editor) -> String {
    let song = editor.song().clone();
    let patches = Default::default();
    File { song, patches }.to_json()
}

/// Every edit, undone, leaves the song as it was, and redone, as it left it.
fn there_and_back(editor: &mut Editor, edit: Edit) {
    let before = editor.song().clone();
    editor.edit(edit.clone()).unwrap();
    let after = editor.song().clone();
    assert_ne!(before, after, "{edit:?}");
    editor.undo();
    // IDs that were used are not used again.
    let mut undone = editor.song().clone();
    undone.next_id = before.next_id;
    assert_eq!(undone, before, "{edit:?}");
    editor.redo();
    assert_eq!(editor.song(), &after, "{edit:?}");
}

#[test]
fn every_drum_edit_undoes_and_redoes_exactly() {
    let (mut editor, track, clip) = drums();
    add(&mut editor, clip, vec![hit(0, 36), hit(SIXTEENTH, 37)]);
    let mut louder = pads(&editor, track)[0].clone();
    louder.gain_db = -6.0;
    louder.choke = 1;
    for edit in [
        Edit::AddPad {
            track,
            pad: sample(38, "snare"),
        },
        Edit::SetPad {
            track,
            note: 36,
            pad: louder,
        },
        Edit::RemovePad { track, note: 37 },
        Edit::Kit {
            track,
            pads: vec![sample(40, "clap")],
        },
        Edit::SwingClip { clip, swing: 60 },
        Edit::AddTrack {
            after: Some(1),
            pads: Some(Vec::new()),
        },
    ] {
        there_and_back(&mut editor, edit);
    }
}

#[test]
fn pads_keep_their_order_and_no_two_have_one_note() {
    let (mut editor, track, _) = drums();
    let edit = Edit::AddPad {
        track,
        pad: sample(99, "crash"),
    };
    editor.edit(edit).unwrap();
    let mut low = sample(36, "kick-deep");
    low.note = 90;
    let edit = Edit::SetPad {
        track,
        note: 36,
        pad: low,
    };
    editor.edit(edit).unwrap();
    let notes: Vec<_> = pads(&editor, track).iter().map(|p| p.note).collect();
    // Where each was, whatever its note.
    assert_eq!(notes, [90, 37, 99]);

    let before = editor.song().clone();
    for edit in [
        Edit::AddPad {
            track,
            pad: sample(37, "rim"),
        },
        Edit::AddPad {
            track,
            pad: sample(35, "rim"),
        },
        Edit::AddPad {
            track,
            pad: sample(100, "rim"),
        },
        Edit::SetPad {
            track,
            note: 37,
            pad: sample(99, "rim"),
        },
        Edit::RemovePad { track, note: 36 },
        // The first track is a synth.
        Edit::RemovePad { track: 1, note: 37 },
        Edit::Kit {
            track,
            pads: vec![sample(40, "a"), sample(40, "b")],
        },
        Edit::SwingClip { clip: 2, swing: 76 },
        Edit::SwingClip { clip: 2, swing: 49 },
    ] {
        assert!(editor.edit(edit.clone()).is_err(), "{edit:?}");
    }
    assert_eq!(editor.song(), &before);
}

#[test]
fn a_dragged_pad_slider_is_one_step() {
    let (mut editor, track, _) = drums();
    let before = pads(&editor, track);
    for (i, gain_db) in [-1.0, -2.0, -3.0].into_iter().enumerate() {
        let mut pad = before[0].clone();
        pad.gain_db = gain_db;
        let edit = Edit::SetPad {
            track,
            note: 36,
            pad,
        };
        if i == 0 {
            editor.edit(edit).unwrap();
        } else {
            editor.join(edit).unwrap();
        }
    }
    assert_eq!(pads(&editor, track)[0].gain_db, -3.0);
    editor.undo();
    assert_eq!(pads(&editor, track), before);
}

fn patch_of(pad: &Pad) -> (String, String) {
    match &pad.source {
        PadSource::Tern { patch, preset, .. } => (patch.clone(), preset.clone()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn undo_leaves_the_sound_of_a_pad_as_the_synth_has_it() {
    let (mut editor, track, _) = drums();
    let mut quiet = pads(&editor, track)[1].clone();
    quiet.gain_db = -9.0;
    let edit = Edit::SetPad {
        track,
        note: 37,
        pad: quiet,
    };
    editor.edit(edit).unwrap();
    let patch = |patch: &str| Edit::Patch {
        track,
        patch: patch.into(),
        pad: Some(37),
    };
    editor.edit(patch("mine")).unwrap();
    let name = Edit::Preset {
        track,
        name: "Squelch".into(),
        pad: Some(37),
    };
    editor.edit(name).unwrap();
    let mine = ("mine".to_owned(), "Squelch".to_owned());
    editor.undo();
    assert_eq!(pads(&editor, track)[1].gain_db, 0.0);
    assert_eq!(patch_of(&pads(&editor, track)[1]), mine);
    editor.redo();
    assert_eq!(patch_of(&pads(&editor, track)[1]), mine);

    // The last edit to its sound can arrive when it has gone.
    editor.edit(Edit::RemovePad { track, note: 37 }).unwrap();
    editor.edit(patch("newer")).unwrap();
    editor.undo();
    assert_eq!(patch_of(&pads(&editor, track)[1]).0, "newer");
    editor.edit(Edit::RemoveTrack { track }).unwrap();
    editor.edit(patch("newest")).unwrap();
    editor.undo();
    assert_eq!(patch_of(&pads(&editor, track)[1]).0, "newest");

    // A sample has no patch, and a drum track none of its own.
    let wrong = [Some(36), Some(50), None];
    for pad in wrong {
        let edit = Edit::Patch {
            track,
            patch: "x".into(),
            pad,
        };
        assert!(editor.edit(edit).is_err(), "{pad:?}");
    }
}

#[test]
fn another_sound_on_a_pad_can_be_taken_back() {
    let (mut editor, track, _) = drums();
    let before = pads(&editor, track);
    let edit = Edit::SetPad {
        track,
        note: 37,
        pad: tern(37, "factory/Sub Floor"),
    };
    editor.edit(edit).unwrap();
    let edit = Edit::Patch {
        track,
        patch: "sub".into(),
        pad: Some(37),
    };
    editor.edit(edit).unwrap();
    editor.undo();
    assert_eq!(pads(&editor, track), before);
    editor.redo();
    assert_eq!(patch_of(&pads(&editor, track)[1]).0, "sub");
}

#[test]
fn a_drum_track_goes_by_drums_until_it_is_named() {
    let (mut editor, track, _) = drums();
    let edit = Edit::AddTrack {
        after: None,
        pads: Some(Vec::new()),
    };
    editor.edit(edit).unwrap();
    assert_eq!(editor.song().titles(), ["Rubber Band", "Drums", "Drums 2"]);
    let settings = Settings {
        name: "Beat".into(),
        gain_db: 0.0,
        pan: 0.0,
        mute: false,
        solo: false,
        frozen: false,
    };
    editor.edit(Edit::SetTrack { track, settings }).unwrap();
    assert_eq!(editor.song().titles()[1], "Beat");
}

#[test]
fn a_drum_song_comes_back_from_its_file() {
    let (mut editor, _, clip) = drums();
    let mut note = hit(0, 36);
    (note.pitch, note.chance) = (-3, 0.5);
    add(&mut editor, clip, vec![note, hit(SIXTEENTH, 37)]);
    let edit = Edit::SwingClip { clip, swing: 62 };
    editor.edit(edit).unwrap();
    let text = file(&editor);
    let (again, warnings) = File::parse(&text).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(&again.song, editor.song());
    assert!(text.contains(r#""pitch":-3,"chance":0.5"#), "{text}");
    assert!(text.contains(r#""swing":62"#), "{text}");
}

#[test]
fn what_is_as_usual_is_not_written() {
    let (mut editor, _, clip) = drums();
    add(&mut editor, clip, vec![hit(0, 36)]);
    let text = file(&editor);
    for key in ["pitch", "chance", "swing", "choke"] {
        assert!(!text.contains(key), "{key} in {text}");
    }
    assert!(text.contains(r#""format":3"#), "{text}");
    // An older song is brought up to date, and says nothing of it.
    let old = text.replace(r#""format":3"#, r#""format":2"#);
    let (again, warnings) = File::parse(&old).unwrap();
    assert_eq!((again.to_json(), warnings.len()), (text, 0));
}

#[test]
fn a_damaged_drum_track_is_refused_and_an_unknown_sound_is_kept() {
    let (mut editor, _, clip) = drums();
    let mut note = hit(0, 36);
    (note.pitch, note.chance) = (5, 0.5);
    add(&mut editor, clip, vec![note]);
    editor.edit(Edit::SwingClip { clip, swing: 60 }).unwrap();
    let good = file(&editor);
    for (from, to) in [
        (r#""pitch":5"#, r#""pitch":25"#),
        (r#""chance":0.5"#, r#""chance":0"#),
        (r#""chance":0.5"#, r#""chance":1.5"#),
        (r#""swing":60"#, r#""swing":90"#),
        (r#""note":37,"name""#, r#""note":36,"name""#),
        (r#""note":37,"name""#, r#""note":12,"name""#),
        (r#""note":33"#, r#""note":200"#),
        (r#""pads":["#, r#""pads":3,"was":["#),
        (r#""sound":"kick-deep""#, r#""sound":3"#),
    ] {
        let text = good.replacen(from, to, 1);
        assert_ne!(text, good, "{from}");
        assert!(File::parse(&text).is_err(), "{from} to {to}");
    }

    let later = good.replacen(r#""kind":"sample""#, r#""kind":"granular""#, 1);
    let (read, warnings) = File::parse(&later).unwrap();
    assert!(warnings[0].contains("granular"), "{warnings:?}");
    assert!(read.to_json().contains("granular"));

    let wild = good
        .replacen(r#""tone":20000.0"#, r#""tone":1e99"#, 1)
        .replacen(r#""decay":4.0"#, r#""decay":-1"#, 1);
    let (read, _) = File::parse(&wild).unwrap();
    let Instrument::Drums { pads } = &read.song.tracks[1].instrument else {
        unreachable!()
    };
    let PadSource::Sample { tone, decay, .. } = pads[0].source else {
        unreachable!()
    };
    assert_eq!((tone, decay), (20_000.0, 0.02));
}

#[test]
fn damage_to_a_drum_song_never_panics() {
    let (mut editor, _, clip) = drums();
    add(&mut editor, clip, vec![hit(0, 36), hit(SIXTEENTH, 37)]);
    let good = file(&editor);
    let mut state = 7u32;
    let mut dice = |n: usize| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as usize % n
    };
    let mut read = 0;
    for _ in 0..20_000 {
        let mut bytes = good.as_bytes().to_vec();
        for _ in 0..1 + dice(3) {
            let at = dice(bytes.len());
            bytes[at] = b"0123456789-e.,\"{}[]n"[dice(20)];
        }
        let text = String::from_utf8_lossy(&bytes);
        if let Ok((file, _)) = File::parse(&text) {
            read += 1;
            for track in &file.song.tracks {
                compile(track);
            }
        }
    }
    assert!(read > 100, "{read}");
}

#[test]
fn swing_delays_every_other_sixteenth() {
    let (mut editor, track, clip) = drums();
    let steps = (0..4).map(|i| hit(i * SIXTEENTH, 36)).collect();
    add(&mut editor, clip, steps);
    let straight = times(&editor, track);
    editor.edit(Edit::SwingClip { clip, swing: 75 }).unwrap();
    // The second of each two starts three quarters of the way through them.
    let swung = [(0, 360), (360, 480), (480, 840), (840, 960)];
    assert_eq!(times(&editor, track)[..4], swung);
    // The notes themselves stay where they are drawn.
    let Content::Notes(pattern) = &editor.clip(clip).unwrap().content else {
        unreachable!()
    };
    assert_eq!(pattern.notes[1].at, SIXTEENTH);
    editor.edit(Edit::SwingClip { clip, swing: 50 }).unwrap();
    assert_eq!(times(&editor, track), straight);
}

#[test]
fn swing_keeps_a_loop_of_an_odd_length_inside_itself() {
    let (mut editor, track, _) = drums();
    let notes = (0..3).map(|i| hit(i * SIXTEENTH, 36)).collect();
    let clips = vec![NewClip {
        track,
        at: BAR,
        length: 6 * SIXTEENTH,
        cycle: 3 * SIXTEENTH,
        offset: 0,
        swing: 75,
        notes,
    }];
    editor.edit(Edit::AddClips { clips }).unwrap();
    // The third has no partner, and is where it is drawn.
    let loop_ = [(0, 360), (360, 480), (480, 720)];
    let expected: Vec<_> = [0, 720]
        .into_iter()
        .flat_map(|from| loop_.map(|(at, end)| (BAR + from + at, BAR + from + end)))
        .collect();
    assert_eq!(times(&editor, track), expected);
}

/// A drum track with a loop of a beat, half of whose hits are left to chance, over 16 bars.
fn left_to_chance() -> (Editor, Id, Id) {
    let (mut editor, track, _) = drums();
    let mut notes: Vec<_> = (0..4).map(|i| hit(i * SIXTEENTH, 36)).collect();
    for note in &mut notes {
        note.chance = 0.5;
    }
    let clips = vec![NewClip {
        track,
        at: 0,
        length: 16 * BAR,
        cycle: TICKS,
        offset: 0,
        swing: 66,
        notes,
    }];
    let clip = editor.edit(Edit::AddClips { clips }).unwrap().ids[0];
    (editor, track, clip)
}

#[test]
fn chance_plays_some_of_the_time_and_the_same_every_time() {
    let (mut editor, track, clip) = left_to_chance();
    let whole = times(&editor, track);
    assert!((96..160).contains(&whole.len()), "{}", whole.len());
    assert_eq!(times(&editor, track), whole);
    // Not the same choices on every pass of the clip's own loop.
    let beat = |n: u32| -> Vec<_> {
        let beat = whole.iter().filter(|(at, _)| at / TICKS == n);
        beat.map(|(at, _)| at % TICKS).collect()
    };
    assert!((1..64).any(|n| beat(n) != beat(0)));

    // Cut anywhere, it plays the same from then on, and a part of it alone does too.
    let at = 5 * BAR + 100;
    let clips = vec![clip];
    editor.edit(Edit::SplitClips { clips, at }).unwrap();
    assert_eq!(times(&editor, track), whole);
    editor
        .edit(Edit::RemoveClips { clips: vec![clip] })
        .unwrap();
    let rest: Vec<_> = whole.iter().copied().filter(|n| n.0 >= at).collect();
    assert_eq!(times(&editor, track), rest);
}

#[test]
fn a_pitch_is_heard_with_its_note_and_crosses_as_bytes() {
    let (mut editor, track, clip) = drums();
    let mut note = hit(0, 36);
    note.pitch = -12;
    add(&mut editor, clip, vec![note]);
    let played = played(&editor, track);
    assert_eq!((played[0].pitch, played[0].note), (-12, 36));
    let bytes: Vec<u8> = played.iter().flat_map(|n| n.to_bytes()).collect();
    assert_eq!(Played::from_bytes(&bytes), played);
}

#[test]
fn a_changed_note_keeps_its_pitch_and_a_wrong_one_is_refused() {
    let (mut editor, _, clip) = drums();
    add(&mut editor, clip, vec![hit(0, 36)]);
    let Content::Notes(pattern) = &editor.clip(clip).unwrap().content else {
        unreachable!()
    };
    let note = Note {
        pitch: 7,
        chance: 0.25,
        ..pattern.notes[0]
    };
    let change = |note| Edit::ChangeNotes {
        clip,
        notes: vec![note],
    };
    there_and_back(&mut editor, change(note));
    for wrong in [
        Note { pitch: 25, ..note },
        Note { pitch: -25, ..note },
        Note {
            chance: 0.0,
            ..note
        },
        Note {
            chance: f32::NAN,
            ..note
        },
    ] {
        assert!(editor.edit(change(wrong)).is_err(), "{wrong:?}");
    }
}

#[test]
fn a_drum_track_comes_back_from_midi_as_one() {
    let (mut editor, track, clip) = drums();
    let two_bars = Edit::LoopClip {
        clip,
        cycle: 2 * BAR,
        fill: false,
    };
    editor.edit(two_bars).unwrap();
    add(
        &mut editor,
        clip,
        vec![hit(0, 36), hit(SIXTEENTH, 37), hit(BAR, 36)],
    );
    let midi = to_midi(editor.song());
    assert!(midi.windows(2).any(|w| w == [0x99, 36]), "not channel 10");
    let (again, warnings) = from_midi(&midi).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let [read] = &again.tracks[..] else {
        panic!("the synth track has no notes, so it is left out")
    };
    let Instrument::Drums { pads } = &read.instrument else {
        panic!("{:?}", read.instrument)
    };
    assert_eq!(pads.iter().map(|p| p.note).collect::<Vec<_>>(), [36, 37]);
    let heard = |notes: Vec<Played>| -> Vec<_> {
        notes.into_iter().map(|n| (n.at, n.end, n.note)).collect()
    };
    assert_eq!(heard(compile(read)), heard(played(&editor, track)));
    assert_eq!(again.titles(), ["Drums"]);
}

#[test]
fn drum_hits_with_no_pad_are_said_and_left_out() {
    let mut events = vec![0, 0x99, 35, 100, 10, 0x99, 20, 100, 10, 0x99, 120, 100];
    events.extend([10, 0x89, 35, 0, 0, 20, 0, 0, 120, 0]);
    let mut midi = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk".to_vec();
    midi.extend((events.len() as u32).to_be_bytes());
    midi.extend(events);
    let (song, warnings) = from_midi(&midi).unwrap();
    assert!(warnings[0].contains("drum"), "{warnings:?}");
    // The other bass drum is the bass drum.
    let notes: Vec<_> = compile(&song.tracks[0]).iter().map(|n| n.note).collect();
    assert_eq!(notes, [36]);
}

#[test]
fn pads_can_be_put_in_another_order() {
    let (mut editor, track, _) = drums();
    let notes =
        |editor: &Editor| -> Vec<u8> { pads(editor, track).iter().map(|p| p.note).collect() };
    let mut turned = pads(&editor, track).to_vec();
    turned.reverse();
    let (was, now) = (
        notes(&editor),
        turned.iter().map(|p| p.note).collect::<Vec<_>>(),
    );
    assert_ne!(was, now);
    editor
        .edit(Edit::Kit {
            track,
            pads: turned,
        })
        .unwrap();
    assert_eq!(notes(&editor), now);
    let file = File {
        song: editor.song().clone(),
        patches: Default::default(),
    };
    let (read, _) = File::parse(&file.to_json()).unwrap();
    assert_eq!(read.song, file.song);
    editor.undo();
    assert_eq!(notes(&editor), was);
}
