//! A song as a document: its tracks, clips and notes, how they are edited, and the plain lists of
//! notes they come to. See PLAN-STUDIO.md.

mod compile;
mod document;
#[cfg(test)]
mod drums_tests;
mod edit;
mod effects;
mod midi;
mod pads;
#[cfg(any(feature = "page", test))]
pub mod page;
mod tempo;

pub use compile::{
    MOST_NOTES, Played, compile, lanes_from_bytes, lanes_to_bytes, tempos_from_bytes,
    tempos_to_bytes,
};
pub use document::*;
pub use edit::{Done, Edit, Editor, NewClip, NewNote, Place, Settings, Span, Variant};
pub use effects::{Effect, FX, MOST_EFFECTS};
pub use midi::{from_midi, to_midi};
pub use pads::{
    BRIGHTEST, DARKEST, HIGHEST_PAD, LONGEST_DECAY, LOWEST_PAD, MOST_CHOKES, MOST_TUNE, Pad,
    PadSource, SHORTEST_DECAY,
};
pub use tempo::{Moment, TempoMap};
