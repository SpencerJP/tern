//! Control server and client: JSON over a WebSocket, on this computer only.

mod client;
mod describe;
mod discovery;
mod server;
mod tables;
pub use tables::{TableReceiver, Tables, tables};

pub use client::Client;
pub use describe::param_info;
pub use discovery::{InstanceFile, choose, list_instances, worktree_root};
pub use server::{Listen, Server, Target, nearest, random_token};
