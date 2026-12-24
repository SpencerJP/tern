//! Serum 1 `.fxp` presets to Tern patches. The result is close, not exact: the engines differ,
//! and everything that could not be carried over is listed.
//!
//! Knob values come from Serum itself (`host`), because only it knows how the file stores them.
//! The modulation matrix, wavetable names and LFO shapes are read from the file (`file`).

pub mod file;
#[cfg(windows)]
pub mod host;
pub mod map;

pub use file::Preset;
pub use map::{Imported, Knobs, Recording, import};
