//! One numbered, acknowledged stream per conversation, as two pure state machines: the [`Host`] beside the agent
//! and a [`Subscriber`] per device. No sockets, threads or clocks: the caller moves the frames (one JSON object
//! per line, [`Frame::encode`]) and passes the time in as milliseconds. The state and the event payloads are
//! opaque JSON; turning agent output into them is the reducer's job, not this crate's.

mod host;
mod subscriber;

pub use host::Host;
pub use subscriber::{Step, Subscriber, Update};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: u32 = 1;
/// A host pings every subscriber this often; one that sent nothing for two intervals is dead. A subscriber needs no
/// clock of its own: a read timeout of two intervals on its connection is the same check.
pub const HEARTBEAT_MS: u64 = 15_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    Applied,
    Rejected(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Frame {
    /// subscriber to host: first frame of every connection
    Hello {
        version: u32,
        #[serde(default)]
        caps: Vec<String>,
        device: String,
        epoch: Option<u64>,
        cursor: Option<u64>,
        #[serde(default)]
        passive: bool,
    },
    /// host to subscriber: the whole state, true at `seq`; first on every subscription
    State { epoch: u64, seq: u64, state: Value },
    Event { seq: u64, payload: Value },
    /// host to subscriber: the cursor is unusable, a `State` follows
    Reset { epoch: u64, reason: String },
    /// subscriber to host: everything up to and including `seq` arrived
    Ack { seq: u64 },
    Cmd { id: String, kind: String, body: Value, epoch: u64 },
    Result { id: String, outcome: Outcome },
    Ping { ts: u64 },
    Pong { ts: u64 },
    /// a kind from a newer peer: skipped, so the stream survives it
    #[serde(other)]
    Unknown,
}

impl Frame {
    pub fn encode(&self) -> String {
        serde_json::to_string(self).expect("a frame always serializes")
    }

    pub fn decode(line: &str) -> Result<Frame, serde_json::Error> {
        serde_json::from_str(line)
    }
}
