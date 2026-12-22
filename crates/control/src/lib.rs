//! Control server and client: JSON over a WebSocket, on this computer only.

mod client;
mod discovery;
mod server;

pub use client::Client;
pub use discovery::{InstanceFile, list_instances};
pub use server::{Server, Target, nearest};
