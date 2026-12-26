//! The audio thread must never allocate or free. Any heap use while `process` runs aborts the
//! test.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    time::{Duration, Instant},
};

use tern_engine::{
    Engine, EngineConfig, Event, FxOrder, LfoShape, ModTable, Position, Route, TimedEvent,
    Transport, UserTable, layout, modulation,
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
fn processing_never_touches_the_heap() {
    let mut engine = Engine::default();
    engine.prepare(48_000.0);
    let params = &layout().params;
    let (mut left, mut right) = (vec![0.0; 512], vec![0.0; 512]);
    // More notes than voices, so stealing is covered.
    let events: Vec<_> = (0..48)
        .map(|i| TimedEvent {
            offset: i * 10,
            event: Event::NoteOn {
                note: 30 + i as u8,
                velocity: 0.8,
            },
        })
        .collect();

    let routes: Vec<_> = modulation::sources()
        .iter()
        .map(|src| Route {
            src: src.clone(),
            dst: "filter1.cutoff".into(),
            amount: 0.1,
            bipolar: true,
            via: Some("macro1".into()),
        })
        .collect();
    let (mods, _) = ModTable::build(&routes);
    let shape = LfoShape::from_points(&[[0.0, 0.0, 0.5], [1.0, 1.0, 0.0]]).unwrap();

    let (reversed, _) = FxOrder::from_names(&["filter", "eq", "reverb", "delay"]);
    let usual = FxOrder::default();

    FORBIDDEN.with(|f| f.set(true));
    // Whatever is swapped out is kept until heap use is allowed again.
    let old_mods = engine.swap_mods(mods);
    let old_shape = engine.swap_shape(8, Some(shape));
    for (i, param) in params.iter().enumerate() {
        engine.set_param(i, param.desc.range.max());
        let out = [&mut left[..], &mut right[..]];
        engine.process(out, &events, &Transport::default());
        // What is read for the screen after each block.
        engine.modulated(|_, _| {});
        engine.playheads(|_, _, _| {});
    }
    // Every oscillator type and warp while notes are sounding.
    for choice in 0..16 {
        for (i, param) in params.iter().enumerate() {
            let id = param.id.as_str();
            if id.ends_with(".type") || id.ends_with(".warp") || id.ends_with(".table") {
                engine.set_param(i, choice as f32);
            }
        }
        let out = [&mut left[..], &mut right[..]];
        engine.process(out, &events, &Transport::default());
    }
    // Effects moving while they ring, then all switched off.
    for order in [reversed, usual] {
        engine.set_fx_order(order);
        for _ in 0..4 {
            let out = [&mut left[..], &mut right[..]];
            engine.process(out, &events, &Transport::default());
        }
    }
    for (i, param) in params.iter().enumerate() {
        if param.id.starts_with("fx.") && param.id.ends_with(".on") {
            engine.set_param(i, 0.0);
        }
    }
    let out = [&mut left[..], &mut right[..]];
    engine.process(out, &events, &Transport::default());
    // Mono and legato, with their list of held keys.
    let mode = layout().index_of("master.mode").unwrap_or(0);
    for choice in [1.0, 2.0] {
        engine.set_param(mode, choice);
        for note in 0..=127 {
            engine.handle(Event::NoteOn {
                note,
                velocity: 0.5,
            });
        }
        for note in 0..=127 {
            engine.handle(Event::NoteOff { note });
        }
        let out = [&mut left[..], &mut right[..]];
        engine.process(out, &events, &Transport::default());
    }
    engine.handle(Event::ModWheel { value: 0.5 });
    engine.handle(Event::Aftertouch { value: 0.5 });
    engine.handle(Event::AllNotesOff);
    engine.reset();
    FORBIDDEN.with(|f| f.set(false));
    drop((old_mods, old_shape));
}

/// Everything a host or a user could throw at the engine, in any order. A short run here;
/// `cargo xtask soak` runs it for as long as asked.
#[test]
fn random_input_stays_finite_and_off_the_heap() {
    storm(1, 3);
}

#[test]
#[ignore = "long: run with cargo xtask soak"]
fn soak() {
    let seconds = std::env::var("TERN_SOAK_SECONDS");
    let seconds = seconds.ok().and_then(|s| s.parse().ok()).unwrap_or(60);
    let started = Instant::now();
    let mut seed = 1;
    let (mut rounds, mut slowest) = (0, 0.0f64);
    while started.elapsed() < Duration::from_secs(seconds) {
        slowest = slowest.max(storm(seed, 20));
        seed += 20;
        rounds += 20;
    }
    println!(
        "{rounds} rounds passed; the slowest block took {:.0}% of its length",
        slowest * 100.0
    );
}

struct Dice(tern_dsp::Random);

impl Dice {
    fn unit(&mut self) -> f32 {
        self.0.next_value()
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.unit() * n as f32) as usize).min(n - 1)
    }
}

/// Runs `rounds` engines from `seed` up, panicking (or aborting) on the first fault. Returns the
/// longest a block of 64 samples or more took, as a share of the time it lasts.
fn storm(seed: u64, rounds: u64) -> f64 {
    let params = &layout().params;
    let sources = modulation::sources();
    let targets: Vec<_> = params.iter().filter(|p| p.desc.modulatable).collect();
    let mut slowest = 0.0f64;
    for seed in seed..seed + rounds {
        // Printed so a failure can be run again.
        println!("seed {seed}");
        let mut dice = Dice(tern_dsp::Random::new(seed));
        let rate = [22_050.0, 44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0][dice.below(6)];
        let mut engine = Engine::new(EngineConfig { seed });
        engine.prepare(rate);

        // Everything that is swapped in while playing is built beforehand. What comes back
        // goes into the same place, so nothing is freed until the round ends.
        let mut mods: [Option<Box<ModTable>>; 3] = std::array::from_fn(|_| {
            let routes: Vec<_> = (0..dice.below(modulation::MAX_ROUTES + 1))
                .map(|_| Route {
                    src: sources[dice.below(sources.len())].clone(),
                    dst: targets[dice.below(targets.len())].id.clone(),
                    amount: dice.unit() * 2.0 - 1.0,
                    bipolar: dice.unit() < 0.5,
                    via: (dice.unit() < 0.3).then(|| sources[dice.below(sources.len())].clone()),
                })
                .collect();
            Some(ModTable::build(&routes).0)
        });
        let mut shapes: [Option<Box<LfoShape>>; 3] = std::array::from_fn(|_| {
            let middle = dice.unit();
            let points = [
                [0.0, dice.unit(), dice.unit()],
                [middle, dice.unit(), dice.unit()],
                [1.0, dice.unit(), 0.0],
            ];
            LfoShape::from_points(&points).ok()
        });
        let mut tables: [Option<_>; 3] = std::array::from_fn(|_| {
            let samples: Vec<f32> = (0..2048 * (1 + dice.below(4)))
                .map(|_| dice.unit() * 2.0 - 1.0)
                .collect();
            let table = UserTable::from_samples("noise", &samples).unwrap();
            Some(table.build().unwrap())
        });
        let orders = [
            FxOrder::default(),
            FxOrder::from_names(&["reverb", "eq", "delay", "filter"]).0,
            FxOrder::from_names(&["compressor", "chorus", "distortion"]).0,
        ];
        let (mut left, mut right) = (vec![0.0f32; 2048], vec![0.0f32; 2048]);
        let mut events = Vec::with_capacity(16);

        for step in 0..150 {
            let size = if dice.unit() < 0.3 {
                1 + dice.below(70)
            } else {
                64 + dice.below(1985)
            };
            events.clear();
            let mut offset = 0;
            for _ in 0..dice.below(8) {
                offset = (offset + dice.below(size)).min(size - 1);
                let note = dice.below(128) as u8;
                let value = dice.unit() * 1.4 - 0.2;
                let event = match dice.below(12) {
                    0..=5 => Event::NoteOn {
                        note,
                        velocity: value,
                    },
                    6..=8 => Event::NoteOff { note },
                    9 => Event::ModWheel { value },
                    10 => Event::Aftertouch { value },
                    _ => Event::AllNotesOff,
                };
                events.push(TimedEvent { offset, event });
            }
            let transport = Transport {
                tempo: [0.0, 20.0, 120.0, 999.0, f32::NAN][dice.below(5)],
                playing: dice.unit() < 0.5,
                position: [
                    None,
                    Some(Position {
                        beats: f64::from(dice.unit()) * 1e6,
                        seconds: -1.0,
                    }),
                    Some(Position {
                        beats: f64::NAN,
                        seconds: f64::INFINITY,
                    }),
                ][dice.below(3)],
            };

            FORBIDDEN.with(|f| f.set(true));
            // Many settings at first, so each round is its own patch, then a few at a time.
            let changes = if step == 0 {
                params.len()
            } else {
                dice.below(5)
            };
            for n in 0..changes {
                let i = if step == 0 {
                    n
                } else {
                    dice.below(params.len())
                };
                let value = match dice.below(40) {
                    0 => f32::NAN,
                    1 => f32::INFINITY,
                    2 => -1e30,
                    _ => params[i].desc.range.from_position(dice.unit()),
                };
                engine.set_param(i, value);
            }
            match dice.below(30) {
                0 => {
                    let i = dice.below(mods.len());
                    if let Some(next) = mods[i].take() {
                        mods[i] = Some(engine.swap_mods(next));
                    }
                }
                1 => {
                    let i = dice.below(shapes.len());
                    let source = dice.below(sources.len());
                    let next = shapes[i].take();
                    shapes[i] = engine.swap_shape(source, next);
                }
                2 => {
                    let i = dice.below(tables.len());
                    let next = tables[i].take();
                    tables[i] = engine.swap_table(dice.below(4), next);
                }
                3 => engine.set_fx_order(orders[dice.below(orders.len())]),
                4 if dice.unit() < 0.2 => engine.reset(),
                _ => {}
            }
            let started = Instant::now();
            let out = [&mut left[..size], &mut right[..size]];
            engine.process(out, &events, &transport);
            let took = started.elapsed().as_secs_f64();
            FORBIDDEN.with(|f| f.set(false));

            if size >= 64 {
                slowest = slowest.max(took * f64::from(rate) / size as f64);
            }
            let sane = |s: &f32| s.is_finite() && s.abs() < 1000.0;
            let bad = left[..size].iter().chain(&right[..size]).find(|s| !sane(s));
            assert!(bad.is_none(), "seed {seed}, step {step}: {bad:?}");
        }
    }
    slowest
}
