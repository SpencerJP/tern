//! The engine inside a web page. JavaScript writes a patch into `input`, calls `load`, then asks
//! for `BLOCK` samples at a time with `render` and reads them from `left` and `right`.

pub mod app;
mod kept;

use std::cell::RefCell;

use tern_engine::{Engine, Event, Patch, Setup, Transport};

/// What an `AudioWorklet` asks for.
pub const BLOCK: usize = 128;

struct Synth {
    engine: Engine,
    input: Vec<u8>,
    left: [f32; BLOCK],
    right: [f32; BLOCK],
}

thread_local! {
    static SYNTH: RefCell<Synth> = RefCell::new(Synth {
        engine: Engine::default(),
        input: Vec::new(),
        left: [0.0; BLOCK],
        right: [0.0; BLOCK],
    });
}

fn with<T>(act: impl FnOnce(&mut Synth) -> T) -> T {
    SYNTH.with_borrow_mut(act)
}

/// Makes room for `len` bytes of patch JSON and says where to write them.
#[unsafe(no_mangle)]
pub extern "C" fn input(len: usize) -> *mut u8 {
    with(|synth| {
        synth.input.clear();
        synth.input.resize(len.min(1 << 20), 0);
        synth.input.as_mut_ptr()
    })
}

/// Loads the patch in `input`. False if it cannot be read.
#[unsafe(no_mangle)]
pub extern "C" fn load(sample_rate: f32) -> bool {
    with(|synth| {
        let Ok(text) = std::str::from_utf8(&synth.input) else {
            return false;
        };
        let Ok((patch, _)) = Patch::parse(text) else {
            return false;
        };
        let (values, _) = patch.values();
        let (tables, _) = patch.tables();
        let (sample, _) = patch.sample();
        let (routes, _) = patch.routes();
        let (lfos, _) = patch.lfos();
        let (fx_order, _) = patch.fx_order();
        synth.engine = Engine::default();
        synth.engine.set_up(
            &Setup {
                values: &values,
                tables: tables.iter().map(|(osc, table)| (*osc, table)).collect(),
                sample: sample.as_ref(),
                routes: &routes,
                lfos: &lfos,
                fx_order: &fx_order,
            },
            sample_rate,
        );
        true
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn note_on(note: u8, velocity: f32) {
    with(|synth| synth.engine.handle(Event::NoteOn { note, velocity }));
}

#[unsafe(no_mangle)]
pub extern "C" fn note_off(note: u8) {
    with(|synth| synth.engine.handle(Event::NoteOff { note }));
}

#[unsafe(no_mangle)]
pub extern "C" fn render() {
    with(|synth| {
        let out = [&mut synth.left[..], &mut synth.right[..]];
        let transport = Transport {
            tempo: 120.0,
            playing: false,
            position: None,
        };
        synth.engine.process(out, &[], &transport);
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn left() -> *const f32 {
    with(|synth| synth.left.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn right() -> *const f32 {
    with(|synth| synth.right.as_ptr())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn give(text: &str) -> bool {
        input(text.len());
        with(|synth| synth.input.copy_from_slice(text.as_bytes()));
        load(48_000.0)
    }

    fn loudest() -> f32 {
        (0..200)
            .map(|_| {
                render();
                with(|synth| synth.left.iter().fold(0.0_f32, |a, s| a.max(s.abs())))
            })
            .fold(0.0, f32::max)
    }

    #[test]
    fn a_loaded_patch_plays_a_note_and_a_broken_one_is_refused() {
        assert!(!give("{"));
        assert!(give(r#"{"format":1,"params":{"osc1.basic.shape":"Saw"}}"#));
        assert_eq!(loudest(), 0.0);
        note_on(60, 0.8);
        assert!(loudest() > 0.01);
    }
}
