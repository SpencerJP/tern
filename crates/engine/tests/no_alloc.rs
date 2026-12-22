//! The audio thread must never allocate or free. Any heap use while `process` runs aborts the
//! test.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

use tern_engine::{
    Engine, Event, FxOrder, LfoShape, ModTable, Route, TimedEvent, Transport, layout, modulation,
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
