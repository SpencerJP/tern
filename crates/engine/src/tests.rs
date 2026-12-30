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

#[test]
fn the_output_is_capped_however_hard_the_effects_are_pushed() {
    let settings = [
        ("master.gain", 24.0),
        ("fx.compressor.on", 1.0),
        ("fx.compressor.threshold", 0.0),
        ("fx.compressor.makeup", 30.0),
        ("fx.eq.on", 1.0),
        ("fx.eq.low.gain", 24.0),
        ("fx.eq.mid.gain", 24.0),
        ("fx.eq.high.gain", 24.0),
    ];
    let mut synth = engine(48_000.0, &settings);
    let (left, right) = render_with(&mut synth, 9600, 512, &[note_on(0, 45)]);
    let peak = left
        .iter()
        .chain(&right)
        .fold(0.0f32, |p, s| p.max(s.abs()));
    assert_eq!(peak, 16.0);
}

#[test]
fn the_cap_leaves_ordinary_levels_alone_and_silences_nan() {
    assert_eq!(safe(0.5), 0.5);
    assert_eq!(safe(-4.0), -4.0);
    assert_eq!(safe(f32::NEG_INFINITY), -16.0);
    assert_eq!(safe(f32::NAN), 0.0);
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
fn a_resting_engine_wakes_as_if_it_had_run_all_along() {
    // One is kept from resting by an event that changes nothing.
    let play = |restless: bool| {
        let mut engine = Engine::default();
        for (id, value) in [
            ("fx.delay.on", 1.0),
            ("fx.reverb.on", 1.0),
            ("lfo1.rate", 3.0),
        ] {
            engine.set_param(layout().index_of(id).unwrap(), value);
        }
        engine.prepare(48_000.0);
        let mut out = Vec::new();
        let (mut left, mut right) = ([0.0; 480], [0.0; 480]);
        let mut rested = 0;
        for block in 0..4000 {
            let mut events = Vec::new();
            match block {
                0 | 3700 => events.push(note_on(7, 60)),
                20 | 3750 => events.push(TimedEvent {
                    offset: 100,
                    event: Event::NoteOff { note: 60 },
                }),
                // Moved while it rests.
                3600 => engine.set_param(layout().index_of("filter1.cutoff").unwrap(), 900.0),
                _ => {}
            }
            if restless {
                engine.still = 0;
            }
            rested += usize::from(engine.still >= 2);
            engine.process([&mut left, &mut right], &events, &Transport::default());
            out.extend(left);
        }
        (out, rested)
    };
    let ((rested, times), (restless, never)) = (play(false), play(true));
    assert!(times > 500 && never == 0, "{times} {never}");
    assert!(rested == restless);
}

#[test]
fn a_lean_engine_does_with_fewer_voices_and_copies() {
    let play = |lean: bool| {
        let mut engine = Engine::default();
        engine.set_param(layout().index_of("osc1.unison").unwrap(), 9.0);
        engine.prepare(48_000.0);
        engine.set_lean(lean);
        let events: Vec<_> = (0..20).map(|i| note_on(0, 40 + i)).collect();
        let (mut left, mut right) = ([0.0; 4800], [0.0; 4800]);
        engine.process([&mut left, &mut right], &events, &Transport::default());
        let voices = engine.voices.iter().filter(|v| v.is_active()).count();
        let notes = engine.voices.iter().filter(|v| v.is_active());
        let newest = notes.map(Voice::note).max();
        assert_eq!(newest, Some(59));
        (voices, left)
    };
    let ((few, thin), (many, full)) = (play(true), play(false));
    assert_eq!((few, many), (LEAN_VOICES, 20));
    assert!(thin.iter().any(|s| s.abs() > 0.01) && thin != full);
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

fn route(src: &str, dst: &str, amount: f32) -> Route {
    Route {
        src: src.into(),
        dst: dst.into(),
        amount,
        bipolar: false,
        via: None,
    }
}

fn source(name: &str) -> usize {
    modulation::sources()
        .iter()
        .position(|s| s == name)
        .unwrap()
}

fn modulate(engine: &mut Engine, routes: &[Route]) {
    let (table, warnings) = ModTable::build(routes);
    assert!(warnings.is_empty(), "{warnings:?}");
    engine.swap_mods(table);
}

/// The biggest jump between neighbouring samples.
fn jump(samples: &[f32]) -> f32 {
    samples
        .windows(2)
        .fold(0.0, |most, w| most.max((w[1] - w[0]).abs()))
}

fn loudness(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

/// Upward zero crossings per second, which for a sine is its pitch.
fn pitch(samples: &[f32], rate: f32) -> f32 {
    let crossings = samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0);
    crossings.count() as f32 * rate / samples.len() as f32
}

const SINE: (&str, f32) = ("osc1.basic.shape", 0.0);

#[test]
fn a_filter_takes_the_highs_away_and_routes_can_go_round_it() {
    let bright = |settings: &[(&str, f32)]| {
        let mut synth = engine(48_000.0, settings);
        let (out, _) = render_with(&mut synth, 9600, 512, &[note_on(0, 45)]);
        jump(&out[4800..])
    };
    let open = bright(&[]);
    let shut = bright(&[("filter1.on", 1.0), ("filter1.cutoff", 200.0)]);
    assert!(shut < open / 10.0, "{shut} {open}");
    let past = bright(&[
        ("filter1.on", 1.0),
        ("filter1.cutoff", 200.0),
        ("osc1.route", 3.0),
    ]);
    assert!((past - open).abs() < 1e-4);
    // In series, the second filter also gets what comes out of the first.
    let second = [("filter2.on", 1.0), ("filter2.cutoff", 200.0)];
    assert!((bright(&second) - open).abs() < 1e-4, "parallel");
    let series = bright(&[second[0], second[1], ("master.routing", 1.0)]);
    assert!(series < open / 10.0);
}

#[test]
fn modulation_reaches_the_sound() {
    let level = |routes: &[Route]| {
        let mut synth = engine(48_000.0, &[SINE, ("macro1.value", 100.0)]);
        modulate(&mut synth, routes);
        let (out, _) = render_with(&mut synth, 9600, 512, &[note_on(0, 69)]);
        loudness(&out[4800..])
    };
    let plain = level(&[]);
    assert!(level(&[route("macro1", "osc1.level", -0.5)]) < plain * 0.5);
    assert!(level(&[route("velocity", "master.gain", -0.3)]) < plain * 0.2);
    // An LFO on the pitch, which wobbles around the note when bipolar.
    let mut synth = engine(48_000.0, &[SINE, ("lfo1.rate", 5.0), ("lfo1.shape", 4.0)]);
    let wobble = Route {
        bipolar: true,
        ..route("lfo1", "osc1.fine", 0.5)
    };
    modulate(&mut synth, &[wobble]);
    let (out, _) = render_with(&mut synth, 9600, 512, &[note_on(0, 69)]);
    let (up, down) = (pitch(&out[..4800], 48_000.0), pitch(&out[4800..], 48_000.0));
    assert!(up >= 460.0 && down <= 420.0, "{up} {down}");
}

#[test]
fn controllers_modulate() {
    let mut synth = engine(48_000.0, &[SINE]);
    modulate(
        &mut synth,
        &[
            route("modwheel", "osc1.level", -0.5),
            route("aftertouch", "osc1.level", -0.5),
        ],
    );
    let (out, _) = render_with(&mut synth, 4800, 512, &[note_on(0, 69)]);
    let plain = loudness(&out[2400..]);
    synth.handle(Event::ModWheel { value: 1.0 });
    let (out, _) = render_with(&mut synth, 4800, 512, &[]);
    let half = loudness(&out[2400..]);
    synth.handle(Event::Aftertouch { value: 1.0 });
    let (out, _) = render_with(&mut synth, 4800, 512, &[]);
    assert!(half < plain * 0.5 && loudness(&out[2400..]) < plain * 0.01);
}

#[test]
fn drawn_and_synced_lfos_work() {
    let mut synth = engine(48_000.0, &[SINE, ("lfo1.shape", 5.0), ("lfo1.sync", 1.0)]);
    modulate(&mut synth, &[route("lfo1", "osc1.level", -1.0)]);
    let shape = LfoShape::from_points(&[[0.0, 1.0, 0.0], [1.0, 1.0, 0.0]]).unwrap();
    assert!(synth.swap_shape(source("lfo1"), Some(shape)).is_none());
    let (out, _) = render_with(&mut synth, 9600, 512, &[note_on(0, 69)]);
    // A shape that is always at the top holds the level at nothing.
    assert!(loudness(&out[4800..]) < 1e-3, "{}", loudness(&out[4800..]));
}

#[test]
fn mono_returns_to_the_held_key_and_legato_keeps_the_envelope() {
    let play = |mode: f32| {
        let settings = [SINE, ("master.mode", mode), ("env1.attack", 0.05)];
        let mut synth = engine(48_000.0, &settings);
        let events = [note_on(0, 57), note_on(9600, 69), note_off(19_200, 69)];
        render_with(&mut synth, 28_800, 512, &events).0
    };
    for mode in [1.0, 2.0] {
        let out = play(mode);
        assert!((pitch(&out[12_000..19_200], 48_000.0) - 440.0).abs() < 6.0);
        assert!((pitch(&out[21_600..], 48_000.0) - 220.0).abs() < 6.0);
        assert!(jump(&out) < 0.04, "mode {mode}: {}", jump(&out));
    }
    let poly = play(0.0);
    assert!(loudness(&poly[12_000..19_200]) > loudness(&play(1.0)[12_000..19_200]) * 1.2);
}

#[test]
fn glide_slides_between_notes() {
    let settings = [SINE, ("master.mode", 1.0), ("master.glide", 0.2)];
    let mut synth = engine(48_000.0, &settings);
    let events = [note_on(0, 57), note_on(9600, 69)];
    let (out, _) = render_with(&mut synth, 28_800, 512, &events);
    let middle = pitch(&out[12_000..16_800], 48_000.0);
    assert!(middle > 250.0 && middle < 420.0, "{middle}");
    assert!((pitch(&out[21_600..], 48_000.0) - 440.0).abs() < 6.0);
}

#[test]
fn stealing_and_retriggering_do_not_click() {
    let settings = [SINE, ("env1.attack", 0.005), ("env1.release", 0.1)];
    let mut synth = engine(48_000.0, &settings);
    // The same key again and again, then more keys than there are voices.
    let mut events: Vec<_> = (1..8).map(|i| note_on(i * 777, 57)).collect();
    events.extend((0..40).map(|i| note_on(6000 + i * 100, 57)));
    let (out, _) = render_with(&mut synth, 14_400, 512, &events);
    let steady = jump(&out[12_000..]);
    assert!(jump(&out) <= steady * 1.5 + 0.01, "{} {steady}", jump(&out));
}

#[test]
fn switching_a_filter_does_not_click() {
    let mut synth = engine(48_000.0, &[SINE, ("filter1.cutoff", 100.0)]);
    let (mut out, _) = render_with(&mut synth, 4800, 512, &[note_on(0, 69)]);
    let plain = jump(&out);
    for on in [1.0, 0.0, 1.0] {
        synth.set_param(index("filter1.on"), on);
        out.extend(render_with(&mut synth, 4800, 512, &[]).0);
    }
    assert!(jump(&out) < plain * 1.5, "{} {plain}", jump(&out));
}

#[test]
fn a_free_lfo_sounds_the_same_wherever_the_song_is_joined() {
    // Where the LFO has moved the level, just after a note `after` samples past `position`.
    let level = |sync: f32, position: Position, after: usize| {
        let settings = [("lfo1.mode", 1.0), ("lfo1.sync", sync), ("lfo1.rate", 0.7)];
        let mut synth = engine(48_000.0, &settings);
        modulate(&mut synth, &[route("lfo1", "osc1.level", -0.5)]);
        let (mut left, mut right) = (vec![0.0; after + 32], vec![0.0; after + 32]);
        let transport = Transport {
            tempo: 90.0,
            playing: true,
            position: Some(position),
        };
        synth.process([&mut left, &mut right], &[note_on(after, 60)], &transport);
        let mut found = f32::NAN;
        synth.modulated(|i, value| {
            if i == index("osc1.level") {
                found = value;
            }
        });
        found
    };
    let at = |seconds: f64| Position {
        beats: seconds * 1.5,
        seconds,
    };
    for sync in [0.0, 1.0] {
        let played = level(sync, at(0.0), 48_000 * 3 + 7);
        let joined = level(sync, at(3.0 + 7.0 / 48_000.0), 0);
        assert!((played - joined).abs() < 1e-3, "{played} {joined}");
        let elsewhere = level(sync, at(3.1), 0);
        assert!((elsewhere - joined).abs() > 1e-2, "{elsewhere} {joined}");
    }
}

#[test]
fn it_is_asleep_only_when_nothing_is_left_to_hear() {
    let mut synth = engine(48_000.0, &[("env1.release", 0.01)]);
    // The effects wait five seconds, longer than any echo.
    render_with(&mut synth, 48_000 * 6, 512, &[]);
    assert!(synth.asleep());
    render_with(&mut synth, 512, 512, &[note_on(0, 60)]);
    assert!(!synth.asleep());
    render_with(&mut synth, 48_000 * 6, 512, &[note_off(0, 60)]);
    assert!(synth.asleep());
}

#[test]
fn modulated_sound_does_not_depend_on_the_block_size() {
    let settings = [
        ("filter1.on", 1.0),
        ("filter1.resonance", 60.0),
        ("lfo1.rate", 7.0),
        ("env2.decay", 0.1),
        ("env2.sustain", 20.0),
    ];
    let play = |block: usize| {
        let mut synth = engine(48_000.0, &settings);
        modulate(
            &mut synth,
            &[
                route("lfo1", "osc1.fine", 0.2),
                route("env2", "filter1.cutoff", -0.4),
            ],
        );
        let events = [note_on(5, 52), note_off(3001, 52)];
        render_with(&mut synth, 4096, block, &events).0
    };
    let reference = play(64);
    for block in [1, 17, 512, 2048] {
        let worst = play(block)
            .iter()
            .zip(&reference)
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(worst < 0.01, "block {block}: {worst}");
    }
}

#[test]
fn random_settings_with_fast_modulation_stay_finite() {
    let params = &layout().params;
    let names = modulation::sources();
    let targets: Vec<_> = params.iter().filter(|p| p.desc.modulatable).collect();
    let mut random = tern_dsp::Random::new(5);
    let mut any = |n: usize| ((random.next_value() * n as f32) as usize).min(n - 1);
    let rates = [44_100.0, 48_000.0, 96_000.0];
    for round in 0..12 {
        let mut synth = Engine::default();
        for (i, param) in params.iter().enumerate() {
            let value = param.desc.range.from_position(any(101) as f32 / 100.0);
            synth.set_param(i, value);
        }
        synth.prepare(rates[round % rates.len()]);
        let routes: Vec<_> = (0..modulation::MAX_ROUTES)
            .map(|_| Route {
                src: names[any(names.len())].clone(),
                dst: targets[any(targets.len())].id.clone(),
                amount: any(201) as f32 / 100.0 - 1.0,
                bipolar: any(2) == 1,
                via: (any(3) == 0).then(|| names[any(names.len())].clone()),
            })
            .collect();
        modulate(&mut synth, &routes);
        synth.handle(Event::ModWheel { value: 0.7 });
        synth.handle(Event::Aftertouch { value: 0.3 });
        let events: Vec<_> = (0..40)
            .map(|i| {
                let note = any(128) as u8;
                if i % 4 == 3 {
                    note_off(i * 200, note)
                } else {
                    note_on(i * 200, note)
                }
            })
            .collect();
        let (left, right) = render_with(&mut synth, 8192, 137, &events);
        let peak = left
            .iter()
            .chain(&right)
            .fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak.is_finite() && peak < 1000.0, "round {round}: {peak}");
    }
}

mod fx;

#[test]
fn the_pitch_control_moves_the_oscillators_and_the_sub() {
    for (on, id) in [("osc1.on", "osc1.pitch"), ("sub.on", "sub.pitch")] {
        let mut settings = vec![SINE, ("sub.octave", 0.0), ("osc1.on", 0.0), (on, 1.0)];
        let plain = pitch(&held(&settings).0, 48_000.0);
        settings.push((id, 12.0));
        let raised = pitch(&held(&settings).0, 48_000.0);
        assert!(
            (raised / plain - 2.0).abs() < 0.05,
            "{id}: {plain} to {raised}"
        );
    }
}

#[test]
fn an_envelope_on_pitch_drops_into_the_note() {
    let mut synth = engine(
        48_000.0,
        &[SINE, ("env2.decay", 0.05), ("env2.sustain", 0.0)],
    );
    // A quarter of the 96 semitone range is two octaves.
    modulate(&mut synth, &[route("env2", "osc1.pitch", 0.25)]);
    let (out, _) = render_with(&mut synth, 24_000, 64, &[note_on(0, 45)]);
    let (start, settled) = (&out[..480], &out[12_000..]);
    assert!((pitch(settled, 48_000.0) - 110.0).abs() < 3.0);
    assert!(pitch(start, 48_000.0) > 250.0);
}

#[test]
fn modulated_values_can_be_watched() {
    let mut synth = engine(48_000.0, &[("filter1.on", 1.0), ("filter1.cutoff", 500.0)]);
    let cutoff = index("filter1.cutoff");
    let route = modulation::Route {
        src: "env1".into(),
        dst: "filter1.cutoff".into(),
        amount: 0.3,
        bipolar: false,
        via: None,
    };
    synth.swap_mods(ModTable::build(&[route]).0);
    let watch = |synth: &Engine| {
        let mut seen = Vec::new();
        synth.modulated(|param, value| seen.push((param, value)));
        seen
    };
    assert!(
        watch(&synth).is_empty(),
        "nothing moves while nothing plays"
    );
    render_with(&mut synth, 4096, 64, &[note_on(0, 60)]);
    let seen = watch(&synth);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, cutoff);
    assert!(seen[0].1 > 600.0, "{seen:?}");
    render_with(&mut synth, 48_000, 64, &[note_off(0, 60)]);
    assert!(watch(&synth).is_empty());
}

#[test]
fn the_pitch_wheel_bends_by_the_range_each_way() {
    let bent = |value: f32, settings: &[(&str, f32)]| {
        let settings: Vec<_> = [SINE].iter().chain(settings).copied().collect();
        let mut synth = engine(48_000.0, &settings);
        let wheel = TimedEvent {
            offset: 0,
            event: Event::PitchBend { value },
        };
        let (out, _) = render_with(&mut synth, 48_000, 512, &[wheel, note_on(0, 69)]);
        pitch(&out[4800..], 48_000.0)
    };
    let near = |hz: f32, note: f32| (hz - 440.0 * 2f32.powf((note - 69.0) / 12.0)).abs() < 3.0;
    assert!(near(bent(0.0, &[]), 69.0));
    // Two semitones each way unless the range says otherwise.
    assert!(near(bent(1.0, &[]), 71.0));
    assert!(near(bent(-1.0, &[]), 67.0));
    assert!(near(bent(0.5, &[]), 70.0));
    assert!(near(bent(1.0, &[("master.bend_up", 12.0)]), 81.0));
    assert!(near(bent(-1.0, &[("master.bend_down", -24.0)]), 45.0));
}

#[test]
fn a_smoothed_lfo_starts_from_nothing_and_lags_behind_its_shape() {
    // A square LFO that shuts the level for its first quarter second and then opens it.
    let play = |smooth: f32| {
        let settings = [SINE, ("lfo1.shape", 4.0), ("lfo1.smooth", smooth)];
        let mut synth = engine(48_000.0, &settings);
        modulate(&mut synth, &[route("lfo1", "osc1.level", -1.0)]);
        render_with(&mut synth, 24_000, 512, &[note_on(0, 69)]).0
    };
    let (sharp, smooth) = (play(0.0), play(100.0));
    let full = loudness(&sharp[14_000..16_000]);
    assert!(loudness(&sharp[480..960]) < full / 100.0);
    assert!(loudness(&smooth[480..960]) > full / 2.0);
    // Just before the LFO drops it is still closing, and just after it is still closed in part.
    let before = loudness(&smooth[11_000..11_900]);
    assert!(
        before < full * 0.8 && before > full / 10.0,
        "{before} {full}"
    );
    assert!(loudness(&smooth[12_100..13_000]) < full * 0.8);
}

/// The left channel of one note with FM on some oscillator.
fn frequency_modulated(settings: &[(&str, f32)]) -> Vec<f32> {
    let mut synth = engine(48_000.0, settings);
    render_with(&mut synth, 9600, 512, &[note_on(0, 57)]).0
}

fn difference(a: &[f32], b: &[f32]) -> f32 {
    let apart: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
    loudness(&apart)
}

#[test]
fn an_oscillator_can_be_modulated_by_the_one_before_it() {
    let sines = [SINE, ("osc2.on", 1.0), ("osc2.basic.shape", 0.0)];
    // The same pair both ways round, with only the modulated one heard.
    let forwards = [
        ("osc1.warp", 7.0),
        ("osc1.warp.amount", 60.0),
        ("osc2.level", 0.0),
    ];
    let backwards = [
        ("osc2.warp", 7.0),
        ("osc2.warp.amount", 60.0),
        ("osc2.warp.from", 1.0),
        ("osc1.level", 0.0),
    ];
    let next = frequency_modulated(&[&sines[..], &forwards].concat());
    let previous = frequency_modulated(&[&sines[..], &backwards].concat());
    let plain = frequency_modulated(&[&sines[..], &[("osc2.level", 0.0)]].concat());
    assert!(difference(&next, &plain) > 0.05);
    assert!(
        difference(&next, &previous) < 1e-6,
        "{}",
        difference(&next, &previous)
    );
}

#[test]
fn an_oscillator_can_be_modulated_by_the_noise_or_the_sub() {
    for (source, on, level) in [
        (2.0, "noise.on", "noise.level"),
        (3.0, "sub.on", "sub.level"),
    ] {
        let warped = [
            SINE,
            ("osc1.warp", 7.0),
            ("osc1.warp.amount", 60.0),
            ("osc1.warp.from", source),
            (level, 0.0),
        ];
        let clean = frequency_modulated(&[SINE]);
        // As with another oscillator, the source has to be on, though it need not be heard.
        assert!(difference(&frequency_modulated(&warped), &clean) < 1e-6);
        let with = [&warped[..], &[(on, 1.0)]].concat();
        assert!(difference(&frequency_modulated(&with), &clean) > 0.05);
    }
}

#[test]
fn oscillators_modulating_each_other_stay_bounded() {
    let both = [
        ("osc2.on", 1.0),
        ("osc1.warp", 7.0),
        ("osc1.warp.amount", 100.0),
        ("osc2.warp", 7.0),
        ("osc2.warp.amount", 100.0),
        ("osc2.warp.from", 1.0),
    ];
    let out = frequency_modulated(&both);
    assert!(out.iter().all(|s| s.is_finite() && s.abs() < 4.0));
    assert!(loudness(&out) > 0.01);
}

#[test]
fn how_much_velocity_turns_a_note_down_can_be_set() {
    let level = |sensitivity: f32, velocity: f32| {
        let mut synth = engine(48_000.0, &[SINE, ("master.velocity", sensitivity)]);
        let on = Event::NoteOn { note: 69, velocity };
        let events = [TimedEvent {
            offset: 0,
            event: on,
        }];
        let (out, _) = render_with(&mut synth, 9600, 512, &events);
        loudness(&out[4800..])
    };
    let full = level(100.0, 1.0);
    assert!((level(100.0, 0.25) / full - 0.25).abs() < 0.01);
    assert!((level(50.0, 0.5) / full - 0.75).abs() < 0.01);
    assert!((level(0.0, 0.25) / full - 1.0).abs() < 0.01);
}

/// Plays note `note` with the noise alone, playing a ramp recorded at 48 kHz.
fn sampled(note: u8, settings: &[(&str, f32)]) -> Vec<f32> {
    let mut all = vec![
        ("osc1.on", 0.0),
        ("noise.on", 1.0),
        ("noise.type", 4.0),
        ("noise.phase", 0.0),
        ("noise.random", 0.0),
        ("env1.attack", 0.0),
    ];
    all.extend_from_slice(settings);
    let mut synth = engine(48_000.0, &all);
    let cycle: Vec<f32> = (0..480)
        .map(|i| (std::f32::consts::TAU * i as f32 / 48.0).sin())
        .collect();
    let recording = UserSample::from_channels("tone", 48_000, &cycle, &cycle).unwrap();
    assert!(
        synth
            .swap_sample(Some(recording.build().unwrap()))
            .is_none()
    );
    render_with(&mut synth, 4800, 512, &[note_on(0, note)]).0
}

#[test]
fn the_noise_can_play_a_loaded_sample() {
    let recorded = sampled(60, &[]);
    assert!((pitch(&recorded, 48_000.0) - 1000.0).abs() < 20.0);
    // Its own speed whatever the note, unless it follows the keys.
    assert!((pitch(&sampled(72, &[]), 48_000.0) - 1000.0).abs() < 20.0);
    let tracked = sampled(72, &[("noise.track", 1.0)]);
    assert!((pitch(&tracked, 48_000.0) - 2000.0).abs() < 40.0);
    let tuned = sampled(60, &[("noise.tune", -12.0)]);
    let half = pitch(&tuned, 48_000.0);
    // A tenth of a second counts in steps of 10 Hz.
    assert!((half - 500.0).abs() < 15.0, "{half}");
    // Ten milliseconds long: played once it ends, looped it goes on.
    assert!(recorded[4000..].iter().any(|s| s.abs() > 0.05));
    let once = sampled(60, &[("noise.oneshot", 1.0)]);
    assert!(once[..400].iter().any(|s| s.abs() > 0.05));
    assert!(once[600..].iter().all(|s| *s == 0.0));
}

#[test]
fn the_sample_noise_is_silent_with_nothing_loaded() {
    let settings = [("osc1.on", 0.0), ("noise.on", 1.0), ("noise.type", 4.0)];
    assert!(held(&settings).0.iter().all(|s| *s == 0.0));
}

#[test]
fn a_source_can_go_round_the_effects() {
    let out = |route: f32, distortion: f32| {
        let settings = [
            ("osc1.route", route),
            ("fx.distortion.on", distortion),
            ("fx.distortion.drive", 30.0),
        ];
        held(&settings).0
    };
    assert_eq!(out(4.0, 1.0), out(4.0, 0.0));
    assert_ne!(out(3.0, 1.0), out(3.0, 0.0));
    // With no effects on, it is as loud as the other way round the filters.
    assert_eq!(out(4.0, 0.0), out(3.0, 0.0));
}

#[test]
fn filter_drive_rises_as_serums_does() {
    let level = |drive: f32| {
        let settings = [
            ("filter1.on", 1.0),
            ("filter1.drive", drive),
            ("osc1.level", 0.5),
        ];
        let out = held(&settings).0;
        out.iter().map(|s| s * s).sum::<f32>().sqrt()
    };
    // Measured in Serum on a signal too quiet to clip.
    for (drive, db) in [
        (10.0, 3.4),
        (23.0, 7.2),
        (40.0, 11.7),
        (60.0, 16.4),
        (100.0, 24.1),
    ] {
        let found = 20.0 * (level(drive) / level(0.0)).log10();
        assert!((found - db).abs() < 0.6, "{found} dB at {drive}, not {db}");
    }
}
