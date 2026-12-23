//! The standalone audio callback must never allocate or free. Any heap use while it runs aborts
//! the test.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

use tern_control::Target as _;
use tern_engine::UserTable;
use tern_host_dev::Fill as _;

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
fn filling_a_buffer_never_touches_the_heap() {
    let (store, mut audio) = tern_host_dev::new();
    audio.prepare(48_000.0);
    for note in 40..90 {
        store.note(note, Some(0.8)).unwrap();
    }
    let mut out = vec![0.0f32; 8192];
    // Both a new table and one that replaces it, so the old one has to be handed back.
    let table = UserTable::from_samples("t", &[0.0, 1.0, 0.0, -1.0]).unwrap();
    store
        .extras()
        .unwrap()
        .load_table(0, Some(table.clone()))
        .unwrap();
    audio.fill(&mut out, 2);
    store.extras().unwrap().load_table(0, Some(table)).unwrap();

    FORBIDDEN.with(|f| f.set(true));
    audio.fill(&mut out, 2);
    FORBIDDEN.with(|f| f.set(false));
}
