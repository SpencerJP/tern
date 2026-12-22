//! Control server and client: JSON over a WebSocket, on this computer only.

mod client;
mod describe;
mod discovery;
mod extras;
mod factory;
mod history;
pub mod presets;
mod server;
pub use extras::{Extras, ExtrasReceiver, Lfos, extras};

pub use client::Client;
pub use describe::param_info;
pub use discovery::{InstanceFile, choose, list_instances, worktree_root};
pub use server::{Listen, Server, Target, capture, nearest, random_token};
