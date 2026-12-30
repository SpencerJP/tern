//! What a search is told of each try has to be what a comparison would say.

use std::collections::BTreeMap;

use serde_json::json;
use tern_measure::{Audio, aligned, compare};
use tern_session::FACTORY;
use tern_song::File;
use tern_studio::{bounce::Bounce, trial::Trial};

const RATE: usize = 48_000;

/// A song file of one note, with these parameters in place of the preset's.
fn song(preset: &str, params: &BTreeMap<String, f32>) -> String {
    let (_, text) = FACTORY.iter().find(|(name, _)| *name == preset).unwrap();
    let mut patch: serde_json::Value = serde_json::from_str(text).unwrap();
    for (id, value) in params {
        patch["params"][id] = json!(value);
    }
    json!({
        "song": {
            "format": 1,
            "tempo": [{ "at": 0, "bpm": 120 }],
            "tracks": [{
                "id": 1,
                "gain_db": -6,
                "instrument": { "kind": "tern", "patch": "p" },
                "clips": [{ "id": 2, "at": 0, "length": 960, "content": {
                    "kind": "notes", "loop": 960,
                    "notes": [{ "id": 3, "at": 0, "length": 960, "note": 57, "velocity": 0.8 }],
                } }],
            }],
        },
        "patches": { "p": patch },
    })
    .to_string()
}

fn render(text: &str, seconds: f32) -> Vec<f32> {
    let mut bounce = Bounce::alone(File::parse(text).unwrap().0, RATE as f32);
    let mut out = Vec::new();
    while out.len() < (seconds * RATE as f32) as usize * 2 && bounce.step(512, &mut out) {}
    out
}

fn audio(samples: &[f32]) -> Audio {
    let side = |n| samples.iter().skip(n).step_by(2).copied().collect();
    Audio {
        rate: RATE as u32,
        left: side(0),
        right: side(1),
    }
}

fn params(all: &[(&str, f32)]) -> BTreeMap<String, f32> {
    all.iter()
        .map(|(id, value)| ((*id).to_owned(), *value))
        .collect()
}

#[test]
fn a_try_scores_as_a_comparison_does_whatever_was_tried_before() {
    let target = params(&[
        ("env1.decay", 0.3),
        ("fx.reverb.on", 1.0),
        ("osc1.detune", 40.0),
    ]);
    let mut recording = render(&song("Bright Edge", &target), 1.2);
    recording.truncate(RATE * 2);
    let mut trial = Trial::new(&song("Bright Edge", &params(&[])), &recording).unwrap();
    let tries = [
        params(&[]),
        params(&[("env1.attack", 0.4)]),
        params(&[
            ("osc1.semi", 12.0),
            ("filter1.on", 1.0),
            ("filter1.cutoff", 300.0),
        ]),
        params(&[]),
        target,
    ];
    let mut scores = Vec::new();
    for tried in &tries {
        let whole = render(&song("Bright Edge", tried), 2.5);
        let (sound, reference) = aligned(audio(&whole), audio(&recording));
        let says = compare(&sound, &reference);
        let score = trial.score(tried).unwrap();
        assert!(
            (score - says.nearness()).abs() < 1e-9,
            "{score} for {}",
            says.to_text()
        );
        scores.push(score);
    }
    assert_eq!(scores[0], scores[3]);
    assert!(scores[4] > 99.99 && scores[0] < 98.0, "{scores:?}");
}

#[test]
fn modulation_is_tried_as_well() {
    let with = |amount: f32| {
        let text = song("Acid Line", &params(&[]));
        let mut file: serde_json::Value = serde_json::from_str(&text).unwrap();
        file["patches"]["p"]["mod"][0]["amount"] = json!(amount);
        file.to_string()
    };
    let recording = render(&with(0.2), 1.0);
    let mut trial = Trial::new(&with(0.48), &recording).unwrap();
    let mut score = |amount| trial.score(&params(&[("env2>filter1.cutoff", amount)]));
    assert!(score(0.48).unwrap() < 95.0);
    assert!(score(0.2).unwrap() > 99.99);
    assert_eq!(trial.score(&params(&[("env4>filter1.cutoff", 0.2)])), None);
}

#[test]
fn silence_has_no_score_and_a_song_without_a_synth_says_why() {
    let text = song("Toy Organ", &params(&[]));
    let recording = render(&text, 0.5);
    let mut trial = Trial::new(&text, &recording).unwrap();
    assert_eq!(trial.score(&params(&[("osc1.on", 0.0)])), None);
    assert!(trial.score(&params(&[])).unwrap() > 99.99);
    assert!(Trial::new("{}", &recording).is_err());
    let none = json!({ "song": { "format": 1, "tempo": [{ "at": 0, "bpm": 120 }], "tracks": [] } });
    assert!(Trial::new(&none.to_string(), &recording).is_err());
    let missing = text.replace(r#""patch":"p""#, r#""patch":"q""#);
    assert!(Trial::new(&missing, &recording).is_err());
}

/// `cargo test --release -p tern-studio --test trying -- --ignored --nocapture`
#[test]
#[ignore = "measures how long a try takes"]
fn how_long_a_try_takes() {
    for (name, _) in FACTORY {
        let text = song(name, &params(&[]));
        let recording = render(&text, 1.0);
        let mut trial = Trial::new(&text, &recording).unwrap();
        let from = std::time::Instant::now();
        for i in 0..10u8 {
            trial.score(&params(&[("master.gain", i.into())]));
        }
        println!("{name}: {:.1} ms", from.elapsed().as_secs_f64() * 100.0);
    }
}
