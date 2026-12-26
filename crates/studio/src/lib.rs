//! Plays a song: keeps time, gives each track's synth its notes, and mixes them. See
//! PLAN-STUDIO.md.

mod click;
mod load;
pub mod page;
mod player;
mod track;

pub use load::{Loaded, add, load, render};
pub use player::Player;
pub use track::{Silence, Source, Strip};
