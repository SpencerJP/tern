//! Control server and client: JSON over a WebSocket, on this computer only.

mod client;
mod discovery;
pub mod presets;
mod server;

pub use client::Client;
pub use discovery::{InstanceFile, choose, list_instances, worktree_root};
pub use server::{Listen, Server, random_token};
pub use tern_session::{
    Extras, ExtrasReceiver, Lfos, Target, capture, extras, nearest, param_info,
};
