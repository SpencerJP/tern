//! CPU cost against the budgets in PLAN.md B11, as a share of one core at 48 kHz.
//! Run with `cargo xtask bench`: the numbers only mean something in a release build.

use std::{process::ExitCode, time::Instant};

use tern_engine::{Engine, Event, Transport, layout};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 64;
const SECONDS: usize = 5;

struct Case {
    name: &'static str,
    voices: u8,
    settings: &'static [(&'static str, f32)],
    /// Largest allowed average share, in percent.
    budget: Option<f64>,
}

const CASES: &[Case] = &[
    Case {
        name: "idle",
        voices: 0,
        settings: &[],
        budget: Some(0.5),
    },
    Case {
        name: "8 voices, 1 osc",
        voices: 8,
        settings: &[("osc1.type", 1.0)],
        budget: Some(3.0),
    },
    Case {
        name: "8 voices, 2 osc x7 unison",
        voices: 8,
        settings: &[
            ("osc1.type", 1.0),
            ("osc1.unison", 7.0),
            ("osc2.on", 1.0),
            ("osc2.type", 1.0),
            ("osc2.unison", 7.0),
        ],
        budget: Some(15.0),
    },
    Case {
        name: "8 voices, everything x16 with warps",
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
        ],
        budget: None,
    },
];

/// The average and the worst block, each as a percentage of the time the audio lasts.
fn measure(case: &Case) -> Result<(f64, f64), String> {
    let mut engine = Engine::default();
    for (id, value) in case.settings {
        let index = layout().index_of(id).ok_or(format!("no parameter {id}"))?;
        engine.set_param(index, *value);
    }
    engine.prepare(RATE);
    for voice in 0..case.voices {
        engine.handle(Event::NoteOn {
            note: 36 + voice * 7,
            velocity: 0.8,
        });
    }
    let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
    let blocks = SECONDS * RATE as usize / BLOCK;
    let block_time = BLOCK as f64 / f64::from(RATE);
    let (mut total, mut worst) = (0.0, 0.0f64);
    for _ in 0..blocks {
        let started = Instant::now();
        engine.process([&mut left, &mut right], &[], &Transport::default());
        let took = started.elapsed().as_secs_f64();
        std::hint::black_box((&left, &right));
        total += took;
        worst = worst.max(took);
    }
    Ok((
        total / (blocks as f64 * block_time) * 100.0,
        worst / block_time * 100.0,
    ))
}

fn main() -> ExitCode {
    if cfg!(debug_assertions) {
        eprintln!("error: build this with --release");
        return ExitCode::from(2);
    }
    let mut failed = false;
    println!(
        "{:<38}{:>9}{:>9}{:>9}",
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
            "{:<38}{:>8.2}%{budget:>9}{:>8.1}%{}",
            case.name,
            average,
            worst,
            if over { "  OVER" } else { "" }
        );
    }
    ExitCode::from(u8::from(failed))
}
