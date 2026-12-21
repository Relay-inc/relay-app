use crate::{Frame, Outcome, CAP_BACKLOG, HEARTBEAT_MS, REPLAY_TO};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};

// shortcut: a command id older than this many later ones is forgotten and would apply again, raise it when a sender can have more unanswered
const LEDGER: usize = 1024;

struct Sub {
    acked: u64,
    passive: bool,
    seen: u64,
}

pub struct Host {
    epoch: u64,
    seq: u64,
    state: Value,
    // holds the events seq-len+1..=seq
    ring: VecDeque<Value>,
    cap: usize,
    subs: BTreeMap<String, Sub>,
    // what each device that went away had acknowledged, for `CAP_BACKLOG`
    left: BTreeMap<String, u64>,
    ledger: VecDeque<(String, Outcome)>,
    last_ping: u64,
}

impl Host {
    pub fn new(epoch: u64, state: Value, ring_cap: usize) -> Host {
        Host { epoch, seq: 0, state, ring: VecDeque::new(), cap: ring_cap, subs: BTreeMap::new(), left: BTreeMap::new(), ledger: VecDeque::new(), last_ping: 0 }
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// the sequence number of the last event; the state is true at it
    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn state(&self) -> &Value {
        &self.state
    }

    /// Numbers the event and returns the frame for each subscriber; `state` is the state after it.
    pub fn append(&mut self, payload: Value, state: Value) -> Vec<(String, Frame)> {
        self.seq += 1;
        self.state = state;
        self.ring.push_back(payload.clone());
        while self.ring.len() > self.cap {
            self.ring.pop_front();
        }
        let seq = self.seq;
        self.subs.keys().map(|d| (d.clone(), Frame::Event { seq, payload: payload.clone() })).collect()
    }

    /// Handles a frame from `device` and returns the frames to send back to it. `apply` runs a command that is
    /// new and for this epoch.
    pub fn receive(&mut self, device: &str, frame: Frame, now: u64, mut apply: impl FnMut(&str, &Value) -> Outcome) -> Vec<Frame> {
        if let Some(s) = self.subs.get_mut(device) {
            s.seen = now;
        }
        match frame {
            Frame::Hello { epoch, cursor, passive, caps, .. } => self.hello(device, epoch, cursor, passive, caps.iter().any(|c| c == CAP_BACKLOG), now),
            Frame::Ack { seq } => {
                let top = self.seq;
                if let Some(s) = self.subs.get_mut(device) {
                    s.acked = s.acked.max(seq.min(top));
                }
                vec![]
            }
            Frame::Cmd { id, kind, body, epoch } => {
                let outcome = match self.ledger.iter().find(|(i, _)| *i == id) {
                    Some((_, o)) => o.clone(),
                    None if epoch != self.epoch => Outcome::Rejected("epoch changed".into()),
                    None => {
                        let o = apply(&kind, &body);
                        self.ledger.push_back((id.clone(), o.clone()));
                        if self.ledger.len() > LEDGER {
                            self.ledger.pop_front();
                        }
                        o
                    }
                };
                vec![Frame::Result { id, outcome }]
            }
            Frame::Ping { ts } => vec![Frame::Pong { ts }],
            _ => vec![],
        }
    }

    fn hello(&mut self, device: &str, epoch: Option<u64>, cursor: Option<u64>, passive: bool, backlog: bool, now: u64) -> Vec<Frame> {
        let floor = self.seq - self.ring.len() as u64;
        let resume = match (epoch, cursor) {
            (Some(e), Some(c)) if e == self.epoch && (floor..=self.seq).contains(&c) => Some(c),
            _ => None,
        };
        let mut out = vec![];
        // a new instance of a device that left: what it had acknowledged, when the ring still holds what came after
        let missed = self.left.remove(device).filter(|a| backlog && epoch.is_none() && (floor..self.seq).contains(a));
        let from = match resume {
            Some(c) => c,
            None if missed.is_some() => {
                let mut state = self.state.clone();
                if state.is_object() { state[REPLAY_TO] = self.seq.into(); }
                out.push(Frame::State { epoch: self.epoch, seq: missed.unwrap_or(0), state });
                missed.unwrap_or(0)
            }
            None => {
                if epoch.is_some() {
                    let reason = if epoch == Some(self.epoch) { "cursor out of range" } else { "epoch changed" };
                    out.push(Frame::Reset { epoch: self.epoch, reason: reason.into() });
                }
                out.push(Frame::State { epoch: self.epoch, seq: self.seq, state: self.state.clone() });
                self.seq
            }
        };
        for (i, payload) in self.ring.iter().enumerate().skip((from - floor) as usize) {
            out.push(Frame::Event { seq: floor + 1 + i as u64, payload: payload.clone() });
        }
        self.subs.insert(device.to_string(), Sub { acked: from, passive, seen: now });
        out
    }

    pub fn drop_subscriber(&mut self, device: &str) {
        if let Some(s) = self.subs.remove(device) {
            // bounded by the devices there are; a passive one never keeps the ring
            if !s.passive { self.left.insert(device.to_string(), s.acked); }
        }
    }

    /// The lowest sequence number every non-passive subscriber has confirmed.
    pub fn min_acked(&self) -> Option<u64> {
        self.subs.values().filter(|s| !s.passive).map(|s| s.acked).min()
    }

    /// Forgets events up to and including `upto`.
    pub fn trim(&mut self, upto: u64) {
        let floor = self.seq - self.ring.len() as u64;
        self.ring.drain(..upto.saturating_sub(floor).min(self.ring.len() as u64) as usize);
    }

    /// Subscribers that sent nothing for two heartbeats; the caller drops their connections.
    pub fn dead(&self, now: u64) -> Vec<String> {
        self.subs.iter().filter(|(_, s)| now.saturating_sub(s.seen) > 2 * HEARTBEAT_MS).map(|(d, _)| d.clone()).collect()
    }

    /// A ping for every subscriber once a heartbeat has passed since the last ones, else nothing.
    pub fn pings(&mut self, now: u64) -> Vec<(String, Frame)> {
        if now.saturating_sub(self.last_ping) < HEARTBEAT_MS {
            return vec![];
        }
        self.last_ping = now;
        self.subs.keys().map(|d| (d.clone(), Frame::Ping { ts: now })).collect()
    }
}
