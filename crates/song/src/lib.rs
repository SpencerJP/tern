//! A song as a document: its tracks, clips and notes, how they are edited, and the plain lists of
//! notes they come to. See PLAN-STUDIO.md.

mod compile;
mod document;
mod tempo;

pub use compile::{MOST_NOTES, Played, compile};
pub use document::*;
pub use tempo::{Moment, TempoMap};
