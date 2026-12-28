// A conversation followed through its broker's host (relay_protocol, shared with the phone: relay_remote::link): one on a
// work machine (a TLS stream) or on this Mac (the broker's socket). The connection, the commands and their outcomes are
// here; what the host's state and events say is the frame loop's (frames.rs run_host) and the sink's (tauri_sink.rs state).
// A broker without the numbered protocol is followed by its lines.
use crate::{broker, App};
use relay_remote::client::Host;
use relay_remote::link::{told, Link, Opened, NO_MESSAGE, WAIT};
use serde_json::{json, Value};
use relay_remote::link::{held, rp};
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

const NO_STOP: &str = "There is no connection to the conversation right now: the conversation will be stopped when the connection is back.";

static GEN: AtomicU64 = AtomicU64::new(0);

/// The connection of a conversation followed through its host. `updates`: what `follow` read from it, `end` ends the connection.
pub(super) struct HostConn { pub link: Arc<Link>, pub updates: Receiver<rp::Update>, pub end: Box<dyn FnOnce() + Send>, pub gen: u64 }

/// What a work machine's connection gives: a `broker::Conn`'s parts, and for a conversation followed through its host the
/// connection to read it from (`frames` is empty then). `stdin` and the agent's stop go as commands to the host.
pub(super) struct Remote { pub agent: broker::Agent, pub stdin: Box<dyn Write + Send>, pub frames: Box<dyn BufRead + Send>, pub backlog: usize, pub host: Option<HostConn> }

impl From<broker::Conn> for Remote {
    fn from(c: broker::Conn) -> Self { Remote { agent: c.agent, stdin: c.stdin, frames: c.frames, backlog: c.backlog, host: None } }
}

/// shortcut: callers hold the app's `procs` lock while a line waits for the host (up to WAIT), so a hung broker or a work machine that does not answer holds up the other conversations (not the window) for up to 10 s; write through a queue on its own thread once a broker is seen to hang
/// Each line written is an `input` command, applied or refused: the line is never kept for later, so a message that could not
/// be sent is not sent behind the user's back. Fails at once without a connection (the caller may hold the app's locks).
struct HostLines { link: Arc<Link>, buf: Vec<u8> }
impl Write for HostLines {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(b);
        while let Some(i) = self.buf.iter().position(|c| *c == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=i).collect();
            let line = String::from_utf8_lossy(&line[..i]).into_owned();
            if !self.link.connected() { return Err(std::io::Error::other(NO_MESSAGE)); }
            told(self.link.run(WAIT, "input", json!({"line": line}), true), NO_MESSAGE).map_err(std::io::Error::other)?;
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

/// The conversation `key` on machine `m`, started there (`launch`) or taken back: through its host when its broker speaks
/// the numbered protocol, else by its lines. None when there is no broker any more (taking back only).
pub(super) fn dial(state: &App, m: &Value, key: &str, launch: Option<(&broker::Meta, &broker::Spec, relay_remote::proto::Switch)>) -> Result<Option<Remote>, String> {
    let c = state.machines.client(m);
    let host = match launch { Some((meta, spec, switch)) => c.launch_host(meta, spec, switch)?, None => c.attach_host(key)? };
    match host {
        Host::Numbered { pid, mut r, mut w } => {
            // a connection that went resumes the conversation's subscriber
            let link = state.machines.link(key).unwrap_or_else(|| Arc::new(Link::new(&c.me()[..16])));
            match link.open(&mut r, &mut w)? {
                Opened::Host(first) => {
                    let end = Box::new({ let w = w.clone(); move || w.shutdown() });
                    return Ok(Some(hosted(state, key, link, pid, first, r, w, end, false)));
                }
                Opened::Old => w.shutdown(),
            }
        }
        Host::Gone if launch.is_none() => return Ok(None),
        Host::Gone => return Err("relay-server: no broker".into()),
        Host::Old => {}
    }
    // shortcut: a broker from before the numbered protocol is followed by its lines (frames.rs Reader::run, the server's card
    // poll): delete that path when no server older than this version can be paired with (brokers outlive a server update by up to GRACE_SECS)
    match c.attach(key)? {
        Some(conn) => Ok(Some(conn.into())),
        None if launch.is_some() => Err("relay-server: no broker".into()),
        None => Ok(None),
    }
}

/// The conversation `key` on this Mac: started (`launch`) or taken back after the app restarted, through its broker's host
/// when it speaks the numbered protocol, else by its lines (a broker an older app started). None when its broker is gone.
pub(super) fn dial_local(state: &App, key: &str, launch: Option<(&broker::Meta, &std::process::Command)>) -> Result<Option<Remote>, String> {
    let (pid, s) = match launch {
        Some((meta, cmd)) => broker::launch_host(meta, cmd)?,
        None => match broker::greet(key)? { broker::Greeted::Numbered(pid, s) => (pid, s), broker::Greeted::Old => return Ok(broker::reattach(key).map(Into::into)) },
    };
    // a conversation started now is a new host (a new epoch); one taken back resumes the subscriber it had
    let link = state.machines.link(key).filter(|_| launch.is_none()).unwrap_or_else(|| Arc::new(Link::resuming(broker::APP)));
    // the broker pings every heartbeat: a connection silent for two is dead, and a write that stalls is too
    let e = |e: std::io::Error| e.to_string();
    s.set_read_timeout(Some(std::time::Duration::from_millis(2 * rp::HEARTBEAT_MS))).and_then(|_| s.set_write_timeout(Some(WAIT))).map_err(e)?;
    let (mut r, mut w) = (BufReader::new(s.try_clone().map_err(e)?), Socket(Arc::new(Mutex::new(s.try_clone().map_err(e)?))));
    let end = Box::new(move || { s.shutdown(std::net::Shutdown::Both).ok(); });
    match link.open(&mut r, &mut w)? {
        Opened::Host(first) => Ok(Some(hosted(state, key, link, pid, first, r, w, end, true))),
        // a broker of the in-between version (it greets with `?` and then closes): by its lines
        Opened::Old => { end(); if launch.is_some() { Err("broker: not the numbered protocol".into()) } else { Ok(broker::reattach(key).map(Into::into)) } }
    }
}

/// The write half of a socket to a local broker: the link's commands and the replies `Link::receive` writes share its lock, so
/// frames from two threads never mix (a TLS writer does that itself).
#[derive(Clone)]
struct Socket(Arc<Mutex<relay_remote::sock::UnixStream>>);
impl Write for Socket {
    // the whole write under the lock: a short write must not let another thread's frame in between
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { held(&self.0).write_all(b)?; Ok(b.len()) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

/// The conversation as a `Remote`, once its hello is out: `stdin` and the stop go through `link`. `local`: on this Mac, where
/// a stop that no connection takes ends the agent by its pid, as it always did.
#[allow(clippy::too_many_arguments)]
fn hosted(state: &App, key: &str, link: Arc<Link>, pid: u32, first: Option<String>, r: impl BufRead + Send + 'static, w: impl Write + Clone + Send + 'static, end: Box<dyn FnOnce() + Send>, local: bool) -> Remote {
    state.machines.host(key, link.clone());
    let gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    link.attach(w.clone(), gen);
    let updates = follow(link.clone(), first, r, w, gen);
    let l = link.clone();
    let stop = Arc::new(move |pid: u32| {
        let sent = if local && !l.connected() { Err(NO_STOP.to_string()) } else { told(l.run(WAIT, "stop", json!({}), false), NO_STOP) };
        sent.or_else(|e| if local { broker::Agent::from(pid).kill() } else { Err(std::io::Error::other(e)) })
    });
    Remote { agent: broker::Agent::remote(pid, stop), stdin: Box::new(HostLines { link: link.clone(), buf: vec![] }), frames: Box::new(std::io::empty()), backlog: 0, host: Some(HostConn { link, updates, end, gen }) }
}

/// Reads the connection on a thread of its own, from the moment it is there, and queues the updates for the frame loop. The
/// result of a command must come in while the loop waits: whoever writes a line holds the app's `procs` lock until its
/// result is there, and the loop takes that lock for a state. Ends, and lets the connection go, when it closes or has a gap.
fn follow(link: Arc<Link>, first: Option<String>, r: impl BufRead + Send + 'static, mut w: impl Write + Send + 'static, gen: u64) -> Receiver<rp::Update> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for l in first.into_iter().chain(r.lines().map_while(Result::ok)) {
            let Some(u) = link.receive(&mut w, &l) else { break };
            if u.is_some_and(|u| tx.send(u).is_err()) { break; }
        }
        link.detach(gen);
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_refused_at_once_without_a_connection() {
        let link = Arc::new(Link::new("mac"));
        let mut w = HostLines { link, buf: vec![] };
        // a line in two writes, as `writeln!` makes it: nothing is run before the newline
        assert!(w.write_all(b"{\"type\":\"user\"}").is_ok());
        let e = w.write_all(b"\n").unwrap_err();
        assert_eq!(e.to_string(), NO_MESSAGE);
    }

    // 0.0.102: the first line of a new conversation waited for its result while nobody read the connection yet, so no
    // conversation started ("claude start: There is no connection to the conversation right now")
    #[cfg(unix)]
    #[test]
    fn a_line_gets_its_result_while_the_frame_loop_has_not_taken_an_update() {
        use std::os::unix::net::UnixStream;
        let (app, host) = UnixStream::pair().unwrap();
        let t = std::thread::spawn(move || {
            let mut w = host.try_clone().unwrap();
            let mut h = rp::Host::new(7, json!({"turn": "idle"}), 16);
            let mut got = vec![];
            for l in BufReader::new(host).lines().map_while(Result::ok) {
                let replies = h.receive("app", rp::Frame::decode(&l).unwrap(), 0, |_, b| { got.push(b["line"].clone()); rp::Outcome::Applied });
                for f in replies { relay_remote::link::put(&mut w, &f).unwrap(); }
            }
            got
        });
        let link = Arc::new(Link::resuming(broker::APP));
        let (mut r, mut w) = (BufReader::new(app.try_clone().unwrap()), app.try_clone().unwrap());
        let Ok(Opened::Host(first)) = link.open(&mut r, &mut w) else { panic!("no state") };
        link.attach(app.try_clone().unwrap(), 1);
        let updates = follow(link.clone(), first, r, w, 1);
        // both are written before anyone takes an update, as `send` does with the `procs` lock held
        let mut lines = HostLines { link: link.clone(), buf: vec![] };
        writeln!(lines, "init").unwrap();
        writeln!(lines, "hi").unwrap();
        assert!(matches!(updates.recv().unwrap(), rp::Update::State(_)), "the state is kept for the frame loop");
        app.shutdown(std::net::Shutdown::Both).unwrap();
        assert!(updates.recv().is_err(), "the updates end with the connection");
        assert!(!link.connected());
        assert_eq!(t.join().unwrap(), [json!("init"), json!("hi")]);
    }
}
