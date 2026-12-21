//! The one place that starts, stops and replaces a conversation's host. An operation holds its conversation's key
//! ([`Supervisor::op`]) for as long as it needs, so start, stop, replace and forget of one conversation run one after
//! the other and two conversations never wait for each other. An agent is stopped by conversation and epoch, never by
//! a pid alone: only its own host signals it.

use crate::{host_cmd, stamp, EPOCH_CHANGED};
use relay_remote::broker;
use relay_remote::reducer::state_idle;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Condvar, Mutex};

/// A stop that found its agent, or one that found nothing with that epoch (replaced, or ended meanwhile).
#[derive(Debug, PartialEq)]
pub enum Stopped { Done, Gone }

#[derive(Default)]
pub struct Supervisor {
    // the keys with an operation under way: no entry outlives its operation, so nothing accumulates
    busy: Mutex<HashSet<String>>,
    free: Condvar,
}

/// The right to operate on one conversation; released on drop (also when the operation panics).
pub struct Op<'a> { s: &'a Supervisor, key: String }
impl Drop for Op<'_> {
    fn drop(&mut self) {
        self.s.busy.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.key);
        self.s.free.notify_all();
    }
}

impl Supervisor {
    /// Wait until no other operation holds `key`, then hold it. Never hold two at once.
    pub fn op(&self, key: &str) -> Op<'_> {
        let mut b = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        while b.contains(key) { b = self.free.wait(b).unwrap_or_else(|e| e.into_inner()); }
        b.insert(key.into());
        Op { s: self, key: key.into() }
    }

    /// The host's state, as its subscription delivers it. The epoch it runs under when that is an older protocol than ours and
    /// the conversation is idle: the caller stops that host, so the next message starts a current one on the same session.
    /// A host that reports no version is a version 1 (the first, which did not say).
    pub fn stale(&self, epoch: Option<u64>, st: &Value) -> Option<u64> {
        epoch.filter(|_| st["proto"].as_u64().unwrap_or(1) < relay_protocol::VERSION as u64 && state_idle(st))
    }

    /// Stop the agent of `key` that runs under `epoch`; one that was replaced since is left alone. `if_idle`: not one with a turn,
    /// a card or a task (the host decides, so a turn that began meanwhile is not cut off).
    pub fn stop(&self, key: &str, epoch: u64, if_idle: bool) -> Result<Stopped, String> {
        let op = self.op(key);
        self.stop_in(&op, key, None, Some(epoch), if_idle)
    }
    /// `kill` from a client, which names a pid: the conversation's agent when that is the pid its broker file names.
    pub fn kill(&self, key: &str, pid: u32) -> Result<Value, String> {
        let op = self.op(key);
        self.kill_in(&op, key, pid)
    }
    pub fn kill_in(&self, op: &Op, key: &str, pid: u32) -> Result<Value, String> { self.stop_in(op, key, Some(pid), None, false).map(|_| json!({})) }
    /// Whatever agent runs for `key` now (forget, a revoked device).
    pub fn stop_any(&self, key: &str) {
        let op = self.op(key);
        self.stop_in(&op, key, None, None, false).ok();
    }

    // `pid` (a client's) or `epoch` (the server's) says which agent is meant; neither: the one the broker file names.
    // The pid is signalled only for a broker without the numbered protocol, and never when an epoch was named.
    fn stop_in(&self, _op: &Op, key: &str, pid: Option<u32>, epoch: Option<u64>, if_idle: bool) -> Result<Stopped, String> {
        let gone = || if epoch.is_some() { Ok(Stopped::Gone) } else { Err("not that conversation's agent".to_string()) };
        let Some(m) = broker::load_meta(&broker::meta_path(key)) else { return if epoch.is_some() { Ok(Stopped::Gone) } else { Err("no such conversation".into()) } };
        if m.pid == 0 || pid.is_some_and(|p| p != m.pid) { return gone(); }
        eprintln!("relay-server: {} stopping the agent of {key} (pid {}, epoch {})", stamp(), m.pid, epoch.map_or("any".into(), |e| e.to_string()));
        match host_cmd(key, Some(m.pid), epoch, "stop", json!({"if_idle": if_idle})) {
            Some(Ok(())) => {}
            Some(Err(e)) if e == EPOCH_CHANGED => return Ok(Stopped::Gone),
            Some(Err(e)) if if_idle && e == "busy" => return Err(e),
            // the host did not answer in time, or refused: the pid, as before, unless an epoch was named
            _ if epoch.is_none() => broker::Agent::from(m.pid).kill().map_err(|e| e.to_string())?,
            _ => return gone(),
        }
        broker::forget(key, m.pid);
        Ok(Stopped::Done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    #[test]
    fn one_conversation_waits_for_its_operation_and_another_does_not() {
        let s = Arc::new(Supervisor::default());
        let a = s.op("a");
        let (tx, rx) = mpsc::channel();
        let (s2, tx2) = (s.clone(), tx.clone());
        std::thread::spawn(move || { let _o = s2.op("a"); tx2.send("a again").unwrap(); });
        let (s3, tx3) = (s.clone(), tx);
        std::thread::spawn(move || { let _o = s3.op("b"); tx3.send("b").unwrap(); });
        // a slow operation on "a" leaves "b" alone, and holds back the next on "a"
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok("b"));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        drop(a);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok("a again"));
        std::thread::sleep(Duration::from_millis(100));
        assert!(s.busy.lock().unwrap().is_empty(), "no entry outlives its operation");
    }
    #[test]
    fn a_panicking_operation_does_not_hold_its_conversation() {
        let s = Arc::new(Supervisor::default());
        let s2 = s.clone();
        assert!(std::thread::spawn(move || { let _o = s2.op("a"); panic!("boom"); }).join().is_err());
        drop(s.op("a"));
    }
    #[test]
    fn only_an_idle_host_of_an_older_protocol_is_stale() {
        let s = Supervisor::default();
        let idle = |proto: Value| json!({"turn": "idle", "cards": [], "tasks": null, "proto": proto});
        assert_eq!(s.stale(Some(7), &idle(json!(0))), Some(7));
        // not older: the current version, or one that did not say (the first, which is the current while VERSION is 1)
        assert_eq!(s.stale(Some(7), &idle(json!(relay_protocol::VERSION))), None);
        assert_eq!(s.stale(Some(7), &json!({"turn": "idle", "cards": [], "tasks": null})), None);
        // not idle: a turn, a card or a background task
        assert_eq!(s.stale(Some(7), &json!({"turn": "running", "cards": [], "tasks": null, "proto": 0})), None);
        assert_eq!(s.stale(Some(7), &json!({"turn": "idle", "cards": [{"id": "r"}], "tasks": null, "proto": 0})), None);
        assert_eq!(s.stale(Some(7), &json!({"turn": "idle", "cards": [], "tasks": {"a": 1}, "proto": 0})), None);
        assert_eq!(s.stale(None, &idle(json!(0))), None);
    }
}
