//! A song as a document: its tracks, clips and notes, how they are edited, and the plain lists of
//! notes they come to. See PLAN-STUDIO.md.

mod compile;
mod document;
mod edit;
mod midi;
#[cfg(any(feature = "page", test))]
pub mod page;
mod tempo;

pub use compile::{MOST_NOTES, Played, compile};
pub use document::*;
pub use edit::{Done, Edit, Editor, NewClip, NewNote, Place, Settings, Span};
pub use midi::{from_midi, to_midi};
pub use tempo::{Moment, TempoMap};
