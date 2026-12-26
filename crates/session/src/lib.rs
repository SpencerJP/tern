//! What a running synth does for its clients, whatever carries their messages: commands, undo,
//! modulation and presets. No networking, files or clock, so it also builds for a browser.

mod describe;
mod extras;
mod factory;
mod history;
mod kept;
pub mod presets;
mod session;
pub mod synth;

pub use describe::param_info;
pub use extras::{Extras, ExtrasReceiver, Head, Job, Lfos, Picture, extras};
pub use factory::FACTORY;
pub use kept::{Change, Kept};
pub use session::{Connection, MAX_NAME, Session, Target, capture, edits, nearest};
