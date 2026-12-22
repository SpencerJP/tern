use super::*;

fn note_on(offset: usize, note: u8) -> TimedEvent {
    let event = Event::NoteOn {
        note,
        velocity: 1.0,
    };
    TimedEvent { offset, event }
}

fn note_off(offset: usize, note: u8) -> TimedEvent {
    let event = Event::NoteOff { note };
    TimedEvent { offset, event }
}

fn index(id: &str) -> usize {
    layout().index_of(id).unwrap()
}

/// Renders in blocks of `block` samples and returns the left and right channels.
fn render_with(
    engine: &mut Engine,
    total: usize,
    block: usize,
    events: &[TimedEvent],
) -> (Vec<f32>, Vec<f32>) {
    let (mut left, mut right) = (vec![0.0; total], vec![0.0; total]);
    let mut pos = 0;
    while pos < total {
        let end = (pos + block).min(total);
        let local: Vec<_> = events
            .iter()
            .filter(|e| (pos..end).contains(&e.offset))
            .map(|e| TimedEvent {
                offset: e.offset - pos,
                ..*e
            })
            .collect();
        let out = [&mut left[pos..end], &mut right[pos..end]];
        engine.process(out, &local, &Transport::default());
        pos = end;
    }
    (left, right)
}

fn engine(rate: f32, settings: &[(&str, f32)]) -> Engine {
    let mut engine = Engine::default();
    for (id, value) in settings {
        engine.set_param(index(id), *value);
    }
    engine.prepare(rate);
    engine
}

#[test]
fn zero_latency() {
    for start in [0, 1, 31, 32, 33, 500] {
        for attack in [0.0, 0.002] {
            let mut synth = engine(48_000.0, &[("env1.attack", attack)]);
            let (out, _) = render_with(&mut synth, 1024, 64, &[note_on(start, 69)]);
            assert!(out[..start].iter().all(|s| *s == 0.0), "early, {start}");
            assert!(out[start] != 0.0, "no sound on the note's sample, {start}");
        }
    }
}

#[test]
fn block_size_does_not_change_the_sound() {
    let settings = [
        ("osc2.on", 1.0),
        ("osc2.fine", 7.0),
        ("osc2.pan", 40.0),
        ("osc3.on", 1.0),
        ("osc3.basic.shape", 2.0),
        ("osc3.random", 100.0),
        ("env1.decay", 0.05),
        ("env1.sustain", 40.0),
        ("osc1.type", 1.0),
        ("osc1.wt.position", 40.0),
        ("osc1.unison", 7.0),
        ("osc1.warp", 7.0),
        ("osc1.warp.amount", 30.0),
        ("sub.on", 1.0),
        ("noise.on", 1.0),
    ];
    let events = [
        note_on(100, 45),
        note_on(1234, 69),
        note_off(3000, 45),
        note_off(5000, 69),
    ];
    let mut synth = engine(48_000.0, &settings);
    let reference = render_with(&mut synth, 8192, 8192, &events);
    for block in [1, 17, 64, 512, 2048] {
        synth.reset();
        let out = render_with(&mut synth, 8192, block, &events);
        assert_eq!(out, reference, "block {block}");
    }
}

#[test]
fn pitch_is_right_at_every_sample_rate() {
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        let mut synth = engine(rate, &[("osc1.basic.shape", 0.0)]);
        let (out, _) = render_with(&mut synth, rate as usize, 256, &[note_on(0, 69)]);
        let crossings = out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((439..=441).contains(&crossings), "{crossings} Hz at {rate}");
    }
}

#[test]
fn released_notes_end_in_silence() {
    let mut synth = engine(48_000.0, &[]);
    let events = [note_on(0, 69), note_off(1000, 69)];
    let (out, _) = render_with(&mut synth, 8000, 128, &events);
    assert!(out[4000..].iter().all(|s| *s == 0.0));
}

#[test]
fn oscillators_can_be_switched_off() {
    let mut synth = engine(48_000.0, &[("osc1.on", 0.0)]);
    let (out, _) = render_with(&mut synth, 512, 128, &[note_on(0, 69)]);
    assert!(out.iter().all(|s| *s == 0.0));
}

#[test]
fn pan_moves_the_sound() {
    let mut synth = engine(48_000.0, &[("osc1.pan", -100.0)]);
    let (left, right) = render_with(&mut synth, 512, 128, &[note_on(0, 69)]);
    assert!(left.iter().any(|s| *s != 0.0));
    assert!(right.iter().all(|s| *s == 0.0));
}

#[test]
fn stealing_a_voice_does_not_click() {
    let settings = [("osc1.basic.shape", 0.0), ("env1.attack", 0.01)];
    let mut synth = engine(48_000.0, &settings);
    let mut events: Vec<_> = (0..MAX_VOICES).map(|_| note_on(0, 45)).collect();
    events.push(note_on(4800, 57));
    let (out, _) = render_with(&mut synth, 9600, 256, &events);
    let jump = |range: std::ops::Range<usize>| {
        let pairs = out[range].windows(2);
        pairs.map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max)
    };
    assert!(jump(4700..4900) < 1.5 * jump(3000..4700));
}

/// Random settings, changed while notes play, must never produce NaN, infinity or a blast.
#[test]
fn random_settings_stay_bounded() {
    let mut random = tern_dsp::Random::new(7);
    let params = &layout().params;
    for round in 0..50 {
        let mut synth = engine([44_100.0, 48_000.0, 96_000.0][round % 3], &[]);
        for step in 0..40 {
            for _ in 0..4 {
                let i = (random.next_value() * params.len() as f32) as usize;
                let range = params[i].desc.range;
                let value = range.min() + random.next_value() * (range.max() - range.min());
                synth.set_param(i, value);
            }
            let note = (random.next_value() * 127.0) as u8;
            let events = [if step % 3 == 2 {
                TimedEvent {
                    offset: 5,
                    event: Event::AllNotesOff,
                }
            } else {
                note_on(5, note)
            }];
            let (left, right) = render_with(&mut synth, 300, 300, &events);
            let sane = |s: &f32| s.is_finite() && s.abs() < 60.0;
            assert!(left.iter().chain(&right).all(sane), "round {round}");
        }
    }
    let mut synth = Engine::default();
    synth.set_param(0, f32::NAN);
    synth.prepare(48_000.0);
    let (out, _) = render_with(&mut synth, 64, 64, &[note_on(0, 69)]);
    assert!(out.iter().all(|s| s.is_finite()));
}

/// One second of a held A4 (440 Hz), after the start has settled.
fn held(settings: &[(&str, f32)]) -> (Vec<f32>, Vec<f32>) {
    let mut synth = engine(48_000.0, settings);
    let (left, right) = render_with(&mut synth, 52_800, 512, &[note_on(0, 69)]);
    (left[4800..].to_vec(), right[4800..].to_vec())
}

fn rising_crossings(samples: &[f32]) -> usize {
    samples
        .windows(2)
        .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
        .count()
}

#[test]
fn unison_spreads_the_sound_across_both_sides() {
    let (left, right) = held(&[]);
    assert_eq!(left, right, "one copy is in the middle");
    let (left, right) = held(&[("osc1.unison", 7.0)]);
    assert_ne!(left, right);
    let (left, right) = held(&[("osc1.unison", 7.0), ("osc1.width", 0.0)]);
    assert_eq!(left, right);
}

#[test]
fn every_table_type_and_warp_makes_its_own_sound() {
    let mut heard: Vec<Vec<f32>> = Vec::new();
    for table in 0..modules::tables::NAMES.len() {
        let settings = [
            ("osc1.type", 1.0),
            ("osc1.wt.table", table as f32),
            ("osc1.wt.position", 60.0),
        ];
        heard.push(held(&settings).0);
    }
    // The second oscillator is silent, but still modulates the first.
    for warp in 1..modules::warps::NAMES.len() {
        let settings = [
            ("osc1.warp", warp as f32),
            ("osc1.warp.amount", 60.0),
            ("osc2.on", 1.0),
            ("osc2.level", 0.0),
            ("osc2.octave", 1.0),
        ];
        heard.push(held(&settings).0);
    }
    for (i, sound) in heard.iter().enumerate() {
        assert!(sound.iter().any(|s| s.abs() > 0.01), "sound {i} is silent");
        let same = heard.iter().skip(i + 1).any(|other| other == sound);
        assert!(!same, "sound {i} repeats another");
    }
}

#[test]
fn modulation_needs_the_next_oscillator() {
    let fm = [("osc1.warp", 7.0), ("osc1.warp.amount", 60.0)];
    assert_eq!(held(&fm), held(&[]));
}

#[test]
fn the_sub_plays_below_the_note() {
    let (left, _) = held(&[("osc1.on", 0.0), ("sub.on", 1.0)]);
    let found = rising_crossings(&left);
    assert!((219..=221).contains(&found), "{found} Hz");
}

#[test]
fn noise_can_play_once_or_loop() {
    let tail = |once: f32| {
        let settings = [("osc1.on", 0.0), ("noise.on", 1.0), ("noise.oneshot", once)];
        let mut synth = engine(48_000.0, &settings);
        let (left, _) = render_with(&mut synth, 96_000, 512, &[note_on(0, 60)]);
        left[90_000..].iter().any(|s| *s != 0.0)
    };
    assert!(tail(0.0));
    assert!(!tail(1.0));
}

#[test]
fn a_loaded_wavetable_plays_and_can_be_taken_back() {
    let imported = [("osc1.type", 2.0)];
    assert!(
        held(&imported).0.iter().all(|s| *s == 0.0),
        "nothing loaded"
    );
    let mut synth = engine(48_000.0, &imported);
    let cycle: Vec<f32> = (0..2048)
        .map(|i| (std::f32::consts::TAU * i as f32 / 2048.0).sin())
        .collect();
    let table = Box::new(Table::from_frames(&[cycle]));
    assert!(synth.swap_table(0, Some(table)).is_none());
    let (out, _) = render_with(&mut synth, 4800, 512, &[note_on(0, 69)]);
    assert!(out.iter().any(|s| s.abs() > 0.05));
    assert!(synth.swap_table(0, None).is_some());
    assert!(synth.swap_table(9, None).is_none());
}
