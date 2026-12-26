use crate::{Frame, Outcome, VERSION};
use serde_json::Value;

/// What the caller applies to its copy of the state.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    State(Value),
    Event(u64, Value),
}

#[derive(Default)]
pub struct Step {
    pub update: Option<Update>,
    pub reply: Vec<Frame>,
    /// commands whose result arrived, once each
    pub done: Vec<(String, Outcome)>,
    /// the stream has a gap: drop the connection and connect again
    pub reconnect: bool,
}

pub struct Subscriber {
    device: String,
    passive: bool,
    caps: Vec<String>,
    epoch: Option<u64>,
    cursor: u64,
    outbox: Vec<Frame>,
    nonce: u64,
    next: u64,
}

impl Subscriber {
    /// `nonce` is random per instance: the host answers a command id it saw before from its ledger, so an id
    /// reused after an app restart would be reported applied without being applied.
    pub fn new(device: impl Into<String>, passive: bool, nonce: u64) -> Subscriber {
        Subscriber { device: device.into(), passive, caps: vec![], epoch: None, cursor: 0, outbox: vec![], nonce, next: 0 }
    }

    /// The capabilities the hello carries (see `CAP_BACKLOG`).
    pub fn with_caps(mut self, caps: &[&str]) -> Subscriber {
        self.caps = caps.iter().map(|c| c.to_string()).collect();
        self
    }

    pub fn epoch(&self) -> Option<u64> {
        self.epoch
    }

    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    /// commands still waiting for their result
    pub fn pending(&self) -> usize {
        self.outbox.len()
    }

    /// The frames to send first on every (re)connect: the hello, then each unanswered command again.
    pub fn connect(&self) -> Vec<Frame> {
        let hello = Frame::Hello {
            version: VERSION,
            caps: self.caps.clone(),
            device: self.device.clone(),
            epoch: self.epoch,
            cursor: self.epoch.map(|_| self.cursor),
            passive: self.passive,
        };
        std::iter::once(hello).chain(self.outbox.iter().cloned()).collect()
    }

    /// Keeps the command until its result arrives; the frame is for the live connection, if there is one.
    pub fn command(&mut self, kind: &str, body: Value) -> (String, Frame) {
        self.next += 1;
        let id = format!("{}-{:x}-{}", self.device, self.nonce, self.next);
        let frame = Frame::Cmd { id: id.clone(), kind: kind.into(), body, epoch: self.epoch.unwrap_or(0) };
        self.outbox.push(frame.clone());
        (id, frame)
    }

    /// Gives up on a command that got no result: it is not sent again, and a result that still arrives reports nothing.
    pub fn withdraw(&mut self, id: &str) {
        self.outbox.retain(|f| !matches!(f, Frame::Cmd { id: i, .. } if i == id));
    }

    /// Forgets the commands of `kind` about `id` that got no result: a newer one about the same thing takes their place.
    pub fn supersede(&mut self, kind: &str, id: &Value) {
        self.outbox.retain(|f| !matches!(f, Frame::Cmd { kind: k, body, .. } if k == kind && body["id"] == *id));
    }

    pub fn receive(&mut self, frame: Frame) -> Step {
        let mut step = Step::default();
        match frame {
            Frame::State { epoch, seq, state } => {
                self.epoch = Some(epoch);
                self.cursor = seq;
                step.update = Some(Update::State(state));
                step.reply.push(Frame::Ack { seq });
            }
            // without a state there is nothing to apply it to; the state is on its way
            Frame::Event { .. } if self.epoch.is_none() => {}
            Frame::Event { seq, payload } if seq == self.cursor + 1 => {
                self.cursor = seq;
                step.update = Some(Update::Event(seq, payload));
                step.reply.push(Frame::Ack { seq });
            }
            Frame::Event { seq, .. } if seq <= self.cursor => step.reply.push(Frame::Ack { seq: self.cursor }),
            Frame::Event { .. } => step.reconnect = true,
            // the old cursor means nothing now; a hello without it gets the state
            Frame::Reset { .. } => {
                self.epoch = None;
                self.cursor = 0;
            }
            Frame::Result { id, outcome } => {
                if let Some(i) = self.outbox.iter().position(|f| matches!(f, Frame::Cmd { id: i, .. } if *i == id)) {
                    self.outbox.remove(i);
                    step.done.push((id, outcome));
                }
            }
            Frame::Ping { ts } => step.reply.push(Frame::Pong { ts }),
            _ => {}
        }
        step
    }
}
