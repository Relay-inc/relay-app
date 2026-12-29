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

/// A hello capability: a subscriber that went away and comes back as a new instance (an app restart, so with no epoch or
/// cursor of its own) is resumed from what the host last had acknowledged by that device. The state comes first, as for any
/// new subscription, with `replay_to` (the host's sequence number then) added; the events after the device's last
/// acknowledgement follow, those numbered up to `replay_to` being the ones it missed. A host that does not know the
/// capability sends a fresh state alone.
pub const CAP_BACKLOG: &str = "backlog";
/// A hello capability: the server's own follower, which asks the host to end its agent once the conversation was idle for
/// the host's grace, whoever follows it (devices follow every conversation that runs, not only the one that is open).
/// It lasts for the host's life. A host that does not know it keeps the agent up while anybody follows.
pub const CAP_IDLE: &str = "idle";
/// The key `CAP_BACKLOG` adds to the state of a hello it resumed: the events up to this number are the missed ones.
pub const REPLAY_TO: &str = "replay_to";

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
