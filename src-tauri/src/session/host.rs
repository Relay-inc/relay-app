// A work machine's conversation followed through its broker's host (relay_protocol, shared with the phone: relay_remote::link).
// The connection, the commands and their outcomes are here; what the host's state and events say is the frame loop's
// (frames.rs run_host) and the sink's (tauri_sink.rs state). A broker without the numbered protocol is followed by its lines.
use crate::{broker, App};
use relay_remote::client::Host;
use relay_remote::link::{told, Link, Opened, NO_MESSAGE, WAIT};
use relay_remote::tls;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const NO_STOP: &str = "There is no connection to the server right now: the conversation will be stopped when the connection is back.";

/// The connection of a conversation followed through its host.
pub(super) struct HostConn { pub link: Arc<Link>, pub first: Option<String>, pub r: BufReader<tls::Reader>, pub w: tls::Writer, pub gen: u64 }

/// What a work machine's connection gives: a `broker::Conn`'s parts, and for a conversation followed through its host the
/// connection to read it from (`frames` is empty then). `stdin` and the agent's stop go as commands to the host.
pub(super) struct Remote { pub agent: broker::Agent, pub stdin: Box<dyn Write + Send>, pub frames: Box<dyn BufRead + Send>, pub backlog: usize, pub host: Option<HostConn> }

impl From<broker::Conn> for Remote {
    fn from(c: broker::Conn) -> Self { Remote { agent: c.agent, stdin: c.stdin, frames: c.frames, backlog: c.backlog, host: None } }
}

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
pub(super) fn dial(state: &App, m: &Value, key: &str, launch: Option<(&broker::Meta, &broker::Spec)>) -> Result<Option<Remote>, String> {
    static GEN: AtomicU64 = AtomicU64::new(0);
    let c = state.machines.client(m);
    let host = match launch { Some((meta, spec)) => c.launch_host(meta, spec)?, None => c.attach_host(key)? };
    match host {
        Host::Numbered { pid, mut r, mut w } => {
            // a connection that went resumes the conversation's subscriber
            let link = state.machines.link(key).unwrap_or_else(|| Arc::new(Link::new(&c.me()[..16])));
            if let Opened::Host(first) = link.open(&mut r, &mut w)? {
                state.machines.host(key, link.clone());
                let gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
                link.attach(&w, gen);
                let l = link.clone();
                let stop = Arc::new(move |_| told(l.run(WAIT, "stop", json!({}), false), NO_STOP).map_err(std::io::Error::other));
                return Ok(Some(Remote { agent: broker::Agent::remote(pid, stop), stdin: Box::new(HostLines { link: link.clone(), buf: vec![] }), frames: Box::new(std::io::empty()), backlog: 0, host: Some(HostConn { link, first, r, w, gen }) }));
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
}
