use std::{net::TcpStream, time::Duration};

use tern_protocol::{Command, Request, ServerMessage};
use tungstenite::{Message, WebSocket};

use crate::InstanceFile;

/// Blocking client used by the CLI and tests.
pub struct Client {
    socket: WebSocket<TcpStream>,
    seq: u32,
}

impl Client {
    pub fn connect(instance: &InstanceFile) -> Result<Self, String> {
        let stream = TcpStream::connect(("127.0.0.1", instance.port)).map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        let url = format!("ws://127.0.0.1:{}/?token={}", instance.port, instance.token);
        let (socket, _) = tungstenite::client(url, stream).map_err(|e| e.to_string())?;
        Ok(Self { socket, seq: 0 })
    }

    /// Sends a command and waits for its reply, skipping broadcasts.
    pub fn request(&mut self, command: Command) -> Result<ServerMessage, String> {
        self.seq += 1;
        let request = Request {
            seq: self.seq,
            command,
        };
        let text = serde_json::to_string(&request).map_err(|e| e.to_string())?;
        self.socket
            .send(Message::text(text))
            .map_err(|e| e.to_string())?;
        loop {
            let message = self.next_message()?;
            match &message {
                ServerMessage::Described { seq, .. }
                | ServerMessage::Value { seq, .. }
                | ServerMessage::Ok { seq, .. }
                | ServerMessage::Presets { seq, .. }
                | ServerMessage::Table { seq, .. }
                | ServerMessage::Response { seq, .. }
                | ServerMessage::Frame { seq, .. }
                    if *seq == self.seq =>
                {
                    return Ok(message);
                }
                ServerMessage::Error { seq, message } if *seq == self.seq => {
                    return Err(message.clone());
                }
                _ => {}
            }
        }
    }

    pub fn next_message(&mut self) -> Result<ServerMessage, String> {
        loop {
            if let Message::Text(text) = self.socket.read().map_err(|e| e.to_string())? {
                return serde_json::from_str(&text).map_err(|e| e.to_string());
            }
        }
    }
}
