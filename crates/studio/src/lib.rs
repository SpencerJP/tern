//! Plays a song: keeps time, gives each track's synth its notes, and mixes them. See
//! PLAN-STUDIO.md.

pub mod bounce;
pub mod builder;
mod chain;
mod click;
mod drums;
mod lane;
mod load;
pub mod page;
mod player;
pub mod recording;
mod track;
pub mod trial;

pub use drums::Sounds;
pub use lane::{Lane, Target};
pub use load::{Loaded, add, load, open, render};
pub use player::Player;
pub use track::{Silence, Source, Strip};
