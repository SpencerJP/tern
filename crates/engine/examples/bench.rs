//! CPU cost against the budgets in PLAN.md B11, as a share of one core at 48 kHz.
//! Run with `cargo xtask bench`: the numbers only mean something in a release build.

use std::{process::ExitCode, time::Instant};

use tern_engine::{Engine, Event, ModTable, Route, Transport, layout};

const RATE: f32 = 48_000.0;
const SECONDS: usize = 3;
/// Each block's time is the best of this many runs, which leaves out interruptions by other
/// programs but keeps spikes the engine causes itself.
const RUNS: usize = 5;

struct Case {
    name: &'static str,
    /// How many engines take turns on one core, and the buffer they are each given.
    instances: usize,
    block: usize,
    voices: u8,
    settings: &'static [(&'static str, f32)],
    /// Largest allowed average share, in percent.
    budget: Option<f64>,
}

const CASES: &[Case] = &[
    Case {
        name: "idle",
        instances: 1,
        block: 64,
        voices: 0,
        settings: &[],
        budget: Some(0.5),
    },
    Case {
        name: "8 voices, 1 osc, filter",
        instances: 1,
        block: 64,
        voices: 8,
        settings: &[("osc1.type", 1.0), ("filter1.on", 1.0)],
        budget: Some(3.0),
    },
    Case {
        name: "8 voices, 2 osc x7, filter, mod, all FX",
        instances: 1,
        block: 64,
        voices: 8,
        settings: &[
            ("osc1.type", 1.0),
            ("osc1.unison", 7.0),
            ("osc2.on", 1.0),
            ("osc2.type", 1.0),
            ("osc2.unison", 7.0),
            ("filter1.on", 1.0),
            ("filter1.type", 1.0),
            ("fx.hyper.on", 1.0),
            ("fx.distortion.on", 1.0),
            ("fx.flanger.on", 1.0),
            ("fx.phaser.on", 1.0),
            ("fx.chorus.on", 1.0),
            ("fx.delay.on", 1.0),
            ("fx.compressor.on", 1.0),
            ("fx.reverb.on", 1.0),
            ("fx.eq.on", 1.0),
            ("fx.filter.on", 1.0),
        ],
        budget: Some(15.0),
    },
    Case {
        name: "8 voices, everything x16 with warps",
        instances: 1,
        block: 64,
        voices: 8,
        settings: &[
            ("osc1.type", 1.0),
            ("osc1.unison", 16.0),
            ("osc1.warp", 1.0),
            ("osc1.warp.amount", 50.0),
            ("osc2.on", 1.0),
            ("osc2.type", 1.0),
            ("osc2.unison", 16.0),
            ("osc2.warp", 2.0),
            ("osc2.warp.amount", 50.0),
            ("osc3.on", 1.0),
            ("osc3.type", 1.0),
            ("osc3.unison", 16.0),
            ("sub.on", 1.0),
            ("noise.on", 1.0),
            ("filter1.on", 1.0),
            ("filter1.type", 8.0),
            ("filter2.on", 1.0),
            ("master.routing", 1.0),
        ],
        budget: None,
    },
    Case {
        name: "10 instances, 1 osc + filter, 128 buf",
        instances: 10,
        block: 128,
        voices: 8,
        settings: &[("osc1.type", 1.0), ("filter1.on", 1.0)],
        budget: Some(30.0),
    },
    Case {
        name: "32 voices, 1 osc, filter",
        instances: 1,
        block: 64,
        voices: 32,
        settings: &[("osc1.type", 1.0), ("filter1.on", 1.0)],
        budget: None,
    },
    // The most that stacking costs: here to be seen, as no budget covers it.
    Case {
        name: "32 voices, 3 osc x16",
        instances: 1,
        block: 64,
        voices: 32,
        settings: &[
            ("osc1.unison", 16.0),
            ("osc2.on", 1.0),
            ("osc2.unison", 16.0),
            ("osc3.on", 1.0),
            ("osc3.unison", 16.0),
            ("filter1.on", 1.0),
        ],
        budget: None,
    },
];

/// The average and the worst block, each as a percentage of the time the audio lasts.
fn measure(case: &Case) -> Result<(f64, f64), String> {
    let mut best = run(case)?;
    for _ in 1..RUNS {
        for (best, took) in best.iter_mut().zip(run(case)?) {
            *best = best.min(took);
        }
    }
    let block_time = case.block as f64 / f64::from(RATE);
    let total: f64 = best.iter().sum();
    let worst = best.iter().fold(0.0f64, |m, t| m.max(*t));
    Ok((
        total / (best.len() as f64 * block_time) * 100.0,
        worst / block_time * 100.0,
    ))
}

/// The time each block took, in seconds.
fn run(case: &Case) -> Result<Vec<f64>, String> {
    let mut engines = Vec::with_capacity(case.instances);
    for _ in 0..case.instances {
        engines.push(start(case)?);
    }
    let (mut left, mut right) = (vec![0.0; case.block], vec![0.0; case.block]);
    let blocks = SECONDS * RATE as usize / case.block;
    let mut times = Vec::with_capacity(blocks);
    for _ in 0..blocks {
        let started = Instant::now();
        for engine in &mut engines {
            engine.process([&mut left, &mut right], &[], &Transport::default());
            std::hint::black_box((&left, &right));
        }
        let took = started.elapsed().as_secs_f64();
        times.push(took);
    }
    Ok(times)
}

/// One engine, playing.
fn start(case: &Case) -> Result<Engine, String> {
    let mut engine = Engine::default();
    for (id, value) in case.settings {
        let index = layout().index_of(id).ok_or(format!("no parameter {id}"))?;
        engine.set_param(index, *value);
    }
    engine.prepare(RATE);
    // Always some modulation, as a real patch would have.
    let routes: Vec<_> = [
        ("lfo1", "osc1.wt.position"),
        ("env2", "filter1.cutoff"),
        ("lfo2", "osc1.fine"),
        ("velocity", "filter1.resonance"),
    ]
    .map(|(src, dst)| Route {
        src: src.into(),
        dst: dst.into(),
        amount: 0.3,
        bipolar: false,
        via: None,
    })
    .into();
    engine.swap_mods(ModTable::build(&routes).0);
    for voice in 0..case.voices {
        engine.handle(Event::NoteOn {
            note: 36 + (voice * 7) % 61,
            velocity: 0.8,
        });
    }
    Ok(engine)
}

fn main() -> ExitCode {
    if cfg!(debug_assertions) {
        eprintln!("error: build this with --release");
        return ExitCode::from(2);
    }
    let mut failed = false;
    println!(
        "{:<42}{:>9}{:>9}{:>9}",
        "case", "average", "budget", "worst"
    );
    for case in CASES {
        let (average, worst) = match measure(case) {
            Ok(result) => result,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
        };
        let over = case.budget.is_some_and(|b| average > b || worst > 50.0);
        failed |= over;
        let budget = case.budget.map_or("-".into(), |b| format!("{b}%"));
        println!(
            "{:<42}{:>8.2}%{budget:>9}{:>8.1}%{}",
            case.name,
            average,
            worst,
            if over { "  OVER" } else { "" }
        );
    }
    ExitCode::from(u8::from(failed))
}
