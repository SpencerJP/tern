//! The effects as part of the whole synth.

use super::*;
use crate::FxOrder;

fn all_on() -> Vec<(String, f32)> {
    let names = FxOrder::names_by_default();
    names.iter().map(|n| (format!("fx.{n}.on"), 1.0)).collect()
}

fn with_effects(extra: &[(&str, f32)]) -> Engine {
    let on = all_on();
    let mut settings: Vec<(&str, f32)> = on.iter().map(|(id, v)| (id.as_str(), *v)).collect();
    settings.extend_from_slice(extra);
    engine(48_000.0, &settings)
}

/// The largest step between neighbouring samples.
fn jump(audio: &[f32]) -> f32 {
    audio
        .windows(2)
        .fold(0.0, |m, w| m.max((w[1] - w[0]).abs()))
}

#[test]
fn the_order_starts_sensibly_and_can_be_changed() {
    let usual = FxOrder::default().names();
    let place = |name: &str| usual.iter().position(|n| *n == name).unwrap();
    assert!(place("distortion") < place("delay"));
    assert!(place("delay") < place("reverb"));
    let (order, warnings) = FxOrder::from_names(&["reverb", "nothing", "delay", "reverb"]);
    assert_eq!(&order.names()[..3], ["reverb", "delay", usual[0]]);
    assert_eq!(order.names().len(), usual.len());
    assert_eq!(warnings.len(), 2);
}

#[test]
fn effects_add_no_delay_and_block_size_does_not_change_them() {
    let mut synth = with_effects(&[]);
    let events = [note_on(100, 57), note_off(3000, 57)];
    let reference = render_with(&mut synth, 8192, 8192, &events);
    assert!(reference.0[..100].iter().all(|s| *s == 0.0));
    assert!(reference.0[100] != 0.0);
    for block in [1, 17, 64, 512] {
        synth.reset();
        assert_eq!(render_with(&mut synth, 8192, block, &events), reference);
    }
}

#[test]
fn switching_an_effect_on_or_off_does_not_click() {
    let settings = [("osc1.basic.shape", 0.0), ("fx.filter.cutoff", 100.0)];
    let mut synth = engine(48_000.0, &settings);
    let events = [note_on(0, 45)];
    let (before, _) = render_with(&mut synth, 4800, 64, &events);
    let steady = jump(&before[2400..]);
    let mut last = before;
    for on in [1.0, 0.0] {
        synth.set_param(index("fx.filter.on"), on);
        let (after, _) = render_with(&mut synth, 4800, 64, &[]);
        let joined = [&last[last.len() - 100..], &after[..]].concat();
        assert!(jump(&joined) < steady * 1.5, "{on}: {}", jump(&joined));
        last = after;
    }
}

#[test]
fn the_order_changes_the_sound_and_changing_it_does_not_click() {
    let settings = [
        ("osc1.basic.shape", 0.0),
        ("fx.distortion.on", 1.0),
        ("fx.distortion.drive", 70.0),
        ("fx.filter.on", 1.0),
        ("fx.filter.cutoff", 300.0),
    ];
    let mut synth = engine(48_000.0, &settings);
    let (before, _) = render_with(&mut synth, 9600, 64, &[note_on(0, 45)]);
    let (order, _) = FxOrder::from_names(&["filter", "distortion"]);
    synth.set_fx_order(order);
    let (after, _) = render_with(&mut synth, 9600, 64, &[]);
    let steady = jump(&before[4800..]).max(jump(&after[4800..]));
    let joined = [&before[9500..], &after[..2000]].concat();
    assert!(jump(&joined) < steady * 1.5, "{} {steady}", jump(&joined));
    let level = |a: &[f32]| (a.iter().map(|s| s * s).sum::<f32>() / a.len() as f32).sqrt();
    let (first, second) = (level(&before[4800..]), level(&after[4800..]));
    assert!((first - second).abs() > 0.1 * first, "{first} {second}");
}

#[test]
fn echoes_and_their_modulation_outlast_the_note() {
    let settings = [
        ("fx.delay.on", 1.0),
        ("fx.delay.sync", 0.0),
        ("fx.delay.time", 0.5),
    ];
    let mut synth = engine(48_000.0, &settings);
    let events = [note_on(0, 69), note_off(4800, 69)];
    let (out, _) = render_with(&mut synth, 48_000, 256, &events);
    assert!(out[10_000..23_000].iter().all(|s| *s == 0.0));
    assert!(out[24_000..28_800].iter().any(|s| s.abs() > 0.01));
    assert!(synth.tail_seconds() > 2.0);
}

#[test]
fn modulation_reaches_effects() {
    let settings = [("fx.filter.on", 1.0), ("fx.filter.cutoff", 40.0)];
    let loudness = |routes: &[Route]| {
        let mut synth = engine(48_000.0, &settings);
        let (mods, _) = ModTable::build(routes);
        synth.swap_mods(mods);
        let (out, _) = render_with(&mut synth, 9600, 128, &[note_on(0, 81)]);
        out[4800..].iter().fold(0.0f32, |p, s| p.max(s.abs()))
    };
    let open = Route {
        src: "velocity".into(),
        dst: "fx.filter.cutoff".into(),
        amount: 1.0,
        bipolar: false,
        via: None,
    };
    assert!(loudness(&[open]) > 10.0 * loudness(&[]));
}
