//! A conversation followed through its broker's host (relay_protocol), for an app that follows conversations running on a
//! server (the phone, the Mac). A `Link` lives as long as the app: a connection that went resumes from the subscriber's
//! cursor, and the commands that got no result go out again with it. The app owns the reading loop (what it does with the
//! state and the events is its own); this is the part both need: the handshake, the commands and their outcomes, the cards.

use crate::tls;
use agent_core::pending;
pub use relay_protocol as rp;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// How long a command waits for the host's answer.
pub const WAIT: Duration = Duration::from_secs(10);
pub const NO_ANSWER: &str = "There is no connection to the server right now: your answer will be sent when the connection is back.";
pub const NO_MESSAGE: &str = "There is no connection to the server right now: your message was not sent.";

pub struct Link { st: Mutex<LinkState>, changed: Condvar }
struct LinkState {
    sub: rp::Subscriber,
    /// the live connection (and its `gen`), once the hello is out
    w: Option<(tls::Writer, u64)>,
    /// the commands someone waits for, with their result once it is in
    waiting: HashMap<String, Option<rp::Outcome>>,
}

/// What `Link::open` found on a connection.
pub enum Opened {
    /// the broker closed instead of answering: it has not heard of the protocol, follow it by its lines
    Old,
    /// the hello is out; the first line the host sent, when the state was awaited (a conversation not followed before)
    Host(Option<String>),
}

impl Link {
    pub fn new(device: &str) -> Link {
        let nonce = u64::from_str_radix(&pending::new_id(), 16).unwrap_or(1);
        Link { st: Mutex::new(LinkState { sub: rp::Subscriber::new(device, false, nonce), w: None, waiting: HashMap::new() }), changed: Condvar::new() }
    }

    /// The hello goes out (and each command without a result again). For a conversation not followed before its state is
    /// awaited, since a broker that closes instead has not heard of the protocol.
    pub fn open(&self, r: &mut BufReader<tls::Reader>, w: &mut tls::Writer) -> Result<Opened, String> {
        let (hello, fresh) = { let g = held(&self.st); (g.sub.connect(), g.sub.epoch().is_none()) };
        for f in &hello { put(w, f).map_err(|e| e.to_string())?; }
        if !fresh { return Ok(Opened::Host(None)); }
        let mut l = String::new();
        if r.read_line(&mut l).unwrap_or(0) == 0 { w.shutdown(); return Ok(Opened::Old); }
        Ok(Opened::Host(Some(l)))
    }
    /// `w` is the connection numbered `gen` now: commands waiting for one go out on it.
    pub fn attach(&self, w: &tls::Writer, gen: u64) {
        held(&self.st).w = Some((w.clone(), gen));
        self.changed.notify_all();
    }
    /// The connection numbered `gen` ended (a newer one stays).
    pub fn detach(&self, gen: u64) {
        let mut g = held(&self.st);
        if g.w.as_ref().is_some_and(|(_, n)| *n == gen) { g.w = None; }
    }
    /// One line from the host: its replies go out on `w`, the results reach whoever waits for them. None when the
    /// connection must go (the stream has a gap, or a reply could not be written); else the update to apply, if any.
    pub fn receive(&self, w: &mut impl Write, line: &str) -> Option<Option<rp::Update>> {
        let Ok(f) = rp::Frame::decode(line) else { return Some(None) };
        let step = {
            let mut g = held(&self.st);
            let step = g.sub.receive(f);
            for (id, o) in &step.done { if let Some(slot) = g.waiting.get_mut(id) { *slot = Some(o.clone()); } }
            step
        };
        self.changed.notify_all();
        for f in &step.reply { if put(w, f).is_err() { return None; } }
        if step.reconnect { return None; }
        Some(step.update)
    }

    /// A command for the host and its result, waited for up to `wait`; None when there was none by then. With `withdraw` a
    /// command without a result is taken back, so it is never delivered behind the user's back; else it stays in the
    /// outbox and goes out again when the connection is back (the host applies a command once, by its id).
    pub fn run(&self, wait: Duration, kind: &str, body: Value, withdraw: bool) -> Option<rp::Outcome> {
        let deadline = Instant::now() + wait;
        let mut g = held(&self.st);
        // a command carries the epoch of the state it is for: there is none before the first one
        while g.sub.epoch().is_none() { g = self.nap(g, deadline)?; }
        let (id, frame) = g.sub.command(kind, body);
        g.waiting.insert(id.clone(), None);
        let mut sent = None;
        let out = loop {
            if let Some(o) = g.waiting.get_mut(&id).and_then(Option::take) { break Some(o); }
            // once on each connection (a reconnect's hello sends it too: the host answers a repeat from its ledger)
            if let Some((mut w, n)) = g.w.clone().filter(|(_, n)| sent != Some(*n)) {
                sent = Some(n);
                drop(g);
                put(&mut w, &frame).ok();
                g = held(&self.st);
                continue;
            }
            match self.nap(g, deadline) {
                Some(x) => g = x,
                None => { g = held(&self.st); break g.waiting.get_mut(&id).and_then(Option::take) }
            }
        };
        g.waiting.remove(&id);
        if out.is_none() && withdraw { g.sub.withdraw(&id); }
        out
    }
    /// Waits for a change until `deadline`; None once it has passed.
    fn nap<'a>(&self, g: MutexGuard<'a, LinkState>, deadline: Instant) -> Option<MutexGuard<'a, LinkState>> {
        let left = deadline.checked_duration_since(Instant::now())?;
        Some(self.changed.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0)
    }
    /// Whether a connection is out now: a message sent without one cannot be delivered, so it is refused at once.
    pub fn connected(&self) -> bool { held(&self.st).w.is_some() }
}

/// One frame is one write, so frames from two threads never mix.
pub fn put(w: &mut impl Write, f: &rp::Frame) -> std::io::Result<()> { w.write_all(format!("{}\n", f.encode()).as_bytes()) }

/// What the user is told about a command: the host's answer, or `none` when it did not come in time.
pub fn told(o: Option<rp::Outcome>, none: &str) -> Result<(), String> {
    match o { Some(rp::Outcome::Applied) => Ok(()), Some(rp::Outcome::Rejected(why)) => Err(why), None => Err(none.into()) }
}

/// The cards a host's state has open, as this app's: of conversation `key` and `provider`, answered through the host.
pub fn open_cards(key: &str, provider: &str, state: &Value) -> Vec<pending::Request> {
    let mut open: Vec<pending::Request> = serde_json::from_value(state["cards"].clone()).unwrap_or_default();
    for r in &mut open { (r.project, r.provider, r.relay) = (key.to_string(), provider.to_string(), true); }
    open
}

/// A conversation's cards as the host's state has them: they replace the app's for it, and the ones that were not there
/// before come back, to announce.
pub fn host_cards(cards: &mut Vec<pending::Request>, key: &str, provider: &str, state: &Value) -> Vec<pending::Request> {
    let open = open_cards(key, provider, state);
    let new = open.iter().filter(|r| !cards.iter().any(|c| c.project == key && c.id == r.id)).cloned().collect();
    cards.retain(|c| c.project != key);
    cards.extend(open);
    new
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    fn card(id: &str, project: &str, at: f64, relay: bool) -> pending::Request {
        let mut r = pending::Request::new("permission", "Bash", json!({}));
        (r.id, r.project, r.at, r.relay) = (id.into(), project.into(), at, relay);
        r
    }
    fn link_with_state() -> Link {
        let l = Link::new("phone");
        held(&l.st).sub.receive(rp::Frame::State { epoch: 7, seq: 0, state: json!({}) });
        l
    }

    #[test]
    fn the_host_state_replaces_one_conversations_cards_and_announces_the_new_ones() {
        let mut cards = vec![card("a", "c:1", 1.0, true), card("b", "c:1", 2.0, true), card("z", "c:2", 3.0, true)];
        let state = json!({"cards": [serde_json::to_value(card("b", "", 2.0, false)).unwrap(), serde_json::to_value(card("n", "", 4.0, false)).unwrap()]});
        let new = host_cards(&mut cards, "c:1", "claude", &state);
        // "a" is gone (answered elsewhere), "b" stays and is not announced again, "n" is new, the other conversation is untouched
        assert_eq!(new.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["n"]);
        assert_eq!(cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["z", "b", "n"]);
        // what the app's answer and the webview need is set on the host's cards
        assert!(cards.iter().filter(|c| c.project == "c:1").all(|c| c.relay && c.provider == "claude"));
        // a state without cards closes them all
        host_cards(&mut cards, "c:1", "claude", &json!({"cards": []}));
        assert_eq!(cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["z"]);
    }

    #[test]
    fn what_the_host_said_is_what_the_user_is_told() {
        assert_eq!(told(Some(rp::Outcome::Applied), NO_MESSAGE), Ok(()));
        assert_eq!(told(Some(rp::Outcome::Rejected("answered already".into())), NO_MESSAGE), Err("answered already".into()));
        assert_eq!(told(None, NO_MESSAGE), Err(NO_MESSAGE.into()));
    }

    #[test]
    fn a_message_without_a_connection_is_taken_back_and_an_answer_stays_for_the_reconnect() {
        let l = link_with_state();
        let wait = Duration::from_millis(50);
        assert_eq!(l.run(wait, "input", json!({"line": "hi"}), true), None);
        assert_eq!(held(&l.st).sub.pending(), 0, "never delivered behind the user's back");
        assert_eq!(l.run(wait, "answer", json!({"id": "x", "decision": {}}), false), None);
        let g = held(&l.st);
        assert_eq!(g.sub.pending(), 1, "sent again with the hello of the next connection");
        assert!(g.waiting.is_empty());
    }

    #[test]
    fn a_command_waits_for_the_first_state_and_returns_the_result_when_it_comes() {
        // no state yet, so no epoch to carry: nothing is sent or kept
        let l = Link::new("phone");
        assert_eq!(l.run(Duration::from_millis(50), "input", json!({}), true), None);
        assert_eq!(held(&l.st).sub.pending(), 0);
        let l = Arc::new(link_with_state());
        let l2 = l.clone();
        let t = std::thread::spawn(move || {
            // the reader thread's part: the result of the command somebody waits for arrives as a frame
            let id = loop { if let Some(id) = held(&l2.st).waiting.keys().next().cloned() { break id } std::thread::sleep(Duration::from_millis(5)); };
            let line = rp::Frame::Result { id, outcome: rp::Outcome::Rejected("answered already".into()) }.encode();
            assert!(matches!(l2.receive(&mut Vec::new(), &line), Some(None)));
        });
        assert_eq!(l.run(Duration::from_secs(5), "answer", json!({}), false), Some(rp::Outcome::Rejected("answered already".into())));
        t.join().unwrap();
    }

    #[test]
    fn a_gap_in_the_stream_ends_the_connection_and_a_state_is_acknowledged() {
        let l = Link::new("mac");
        let mut out = Vec::new();
        let state = rp::Frame::State { epoch: 1, seq: 4, state: json!({"turn": "idle"}) }.encode();
        assert!(matches!(l.receive(&mut out, &state), Some(Some(rp::Update::State(_)))));
        assert_eq!(String::from_utf8(out).unwrap().trim(), rp::Frame::Ack { seq: 4 }.encode());
        assert!(l.receive(&mut Vec::new(), &rp::Frame::Event { seq: 9, payload: json!({}) }.encode()).is_none(), "seq 5 is missing");
        assert!(matches!(l.receive(&mut Vec::new(), "not a frame"), Some(None)));
    }
}
