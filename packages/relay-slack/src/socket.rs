//! The Socket Mode client: apps.connections.open with the app-level token gives a `wss` URL, the client opens it and
//! Slack sends envelopes over it. Every envelope is acked with its `envelope_id` at once (Slack wants it within ~3 s),
//! before anything else looks at it. `hello` means connected, `disconnect` asks for a new connection (Slack refreshes
//! them every few hours), anything lost reconnects with backoff. One thread per client, blocking IO with a short read
//! timeout so a stop or a ping never waits long.
//!
//! What arrives goes to one callback as an `Event`: the status, and the mentions, DMs and button clicks (`Incoming`)
//! that later work (conversations, approvals) subscribes to.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

/// The client's state as the settings show it.
#[derive(Clone, Debug, PartialEq)]
pub enum Status { Connecting, Connected, Error(String) }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// `app_mention`: the bot tagged in a channel
    Mention,
    /// `message.im`: a person's message in the bot's DM
    DirectMessage,
    /// `interactive`: a button, menu or modal (block_actions, view_submission, …)
    Interactive,
    /// `app_home_opened` on the Messages tab: the agent panel opened, in the person's DM with the bot
    Opened,
}
impl Kind {
    pub fn as_str(self) -> &'static str { match self { Kind::Mention => "app_mention", Kind::DirectMessage => "message.im", Kind::Interactive => "interactive", Kind::Opened => "app_home_opened" } }
}

/// A mention, DM or interaction, acked already. `payload` is Slack's, untrusted: the event callback for the first two,
/// the interaction for the last. `channel` and `user` are "" when Slack sent none.
#[derive(Clone, Debug)]
pub struct Incoming { pub kind: Kind, pub channel: String, pub user: String, pub payload: Value }

#[derive(Clone, Debug)]
pub enum Event { Status(Status), Incoming(Incoming) }

/// One text frame from Slack.
#[derive(Debug, PartialEq)]
pub(crate) enum Frame {
    Hello,
    /// Slack's reason: `refresh_requested`, `warning`, `link_disabled`, …
    Disconnect(String),
    /// an envelope to ack, by its id
    Envelope(String),
    Other,
}

/// A frame, and what of it is handed on: None for one nobody here handles (a bot's own message, a slash command).
pub(crate) fn parse(text: &str) -> (Frame, Option<Incoming>) {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return (Frame::Other, None) };
    match v["type"].as_str().unwrap_or("") {
        "hello" => return (Frame::Hello, None),
        "disconnect" => return (Frame::Disconnect(v["reason"].as_str().unwrap_or("").into()), None),
        _ => {}
    }
    let Some(id) = v["envelope_id"].as_str().filter(|s| !s.is_empty()) else { return (Frame::Other, None) };
    (Frame::Envelope(id.into()), incoming(&v))
}

fn incoming(v: &Value) -> Option<Incoming> {
    let p = &v["payload"];
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    match v["type"].as_str()? {
        "events_api" => {
            let e = &p["event"];
            let kind = match e["type"].as_str()? {
                "app_mention" => Kind::Mention,
                // a person's own message only: no bot (the reply Relay posts in #711 comes back as one), no edit or delete;
                // one with an attachment has the subtype file_share
                "message" if e["channel_type"] == "im" && e["bot_id"].is_null() && (e["subtype"].is_null() || e["subtype"] == "file_share") => Kind::DirectMessage,
                // the panel (the DM's Messages tab), not the app's Home tab
                "app_home_opened" if e["tab"] == "messages" => Kind::Opened,
                _ => return None,
            };
            Some(Incoming { kind, channel: s(&e["channel"]), user: s(&e["user"]), payload: p.clone() })
        }
        "interactive" => Some(Incoming { kind: Kind::Interactive, channel: s(&p["channel"]["id"]), user: s(&p["user"]["id"]), payload: p.clone() }),
        _ => None,
    }
}

/// The ack of an envelope.
pub(crate) fn ack(envelope_id: &str) -> String { json!({ "envelope_id": envelope_id }).to_string() }

/// The wait before the next try after `failures` failed ones in a row: 1 s, doubling, at most a minute.
pub(crate) fn backoff(failures: u32) -> Duration { Duration::from_secs(1u64 << failures.saturating_sub(1).min(6)).min(MAX_BACKOFF) }
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// An error no retry fixes: a token that is wrong, revoked or of the wrong kind, Socket Mode switched off for the
/// app. The client stops on it and says so; new tokens start it again.
pub(crate) fn fatal(error: &str) -> bool {
    ["invalid_auth", "not_authed", "token_revoked", "token_expired", "account_inactive", "not_allowed_token_type", "missing_scope", "link_disabled"].contains(&error)
}

#[derive(Debug, PartialEq)]
pub(crate) enum Idle { Wait, Ping, Dead }
const PING_AFTER: Duration = Duration::from_secs(20);
const DEAD_AFTER: Duration = Duration::from_secs(60);
/// What a quiet socket calls for: `quiet` since the last frame, `pinged` since our last ping. A ping each 20 quiet
/// seconds (Slack answers with a pong, which counts as a frame); a minute without anything is a dead link.
pub(crate) fn idle(quiet: Duration, pinged: Duration) -> Idle {
    if quiet >= DEAD_AFTER { Idle::Dead } else if quiet >= PING_AFTER && pinged >= PING_AFTER { Idle::Ping } else { Idle::Wait }
}

/// How a session ended.
#[derive(Debug, PartialEq)]
enum End { Stopped, Refresh, Lost(String), Fatal(String) }

const TICK: Duration = Duration::from_millis(500);

/// A running client. `stop` (or dropping it) closes the socket and ends the thread.
pub struct Client { stop: Arc<AtomicBool>, done: mpsc::Receiver<()> }

impl Client {
    /// Connect with the app-level token and keep connected until stopped. `on` gets every event, on the client's thread.
    pub fn start(app_token: String, on: impl Fn(Event) + Send + 'static) -> Client {
        Client::start_with(move || crate::call(&app_token, "apps.connections.open", &[]).and_then(|v| v["url"].as_str().map(String::from).ok_or_else(|| "no url".into())), on)
    }

    /// `open` gives the URL of a new connection (apps.connections.open, a fake server in the tests).
    pub(crate) fn start_with(open: impl Fn() -> Result<String, String> + Send + 'static, on: impl Fn(Event) + Send + 'static) -> Client {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, done) = mpsc::channel();
        let flag = stop.clone();
        std::thread::spawn(move || {
            run(&open, &on, &flag);
            tx.send(()).ok();
        });
        Client { stop, done }
    }

    /// Close the socket (a close frame to Slack) and wait a moment for the thread to end.
    pub fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        self.done.recv_timeout(Duration::from_secs(2)).ok();
    }
}
impl Drop for Client { fn drop(&mut self) { self.stop.store(true, Ordering::SeqCst); } }

fn run(open: &dyn Fn() -> Result<String, String>, on: &dyn Fn(Event), stop: &AtomicBool) {
    let mut failures = 0u32;
    while !stop.load(Ordering::SeqCst) {
        on(Event::Status(Status::Connecting));
        let end = match open().and_then(|url| connect(&url)) {
            Ok(mut ws) => {
                let (end, hello) = session(&mut ws, stop, on);
                if hello { failures = 0; }
                end
            }
            Err(e) if fatal(&e) => End::Fatal(e),
            Err(e) => End::Lost(e),
        };
        match end {
            End::Stopped => return,
            End::Refresh => {}
            End::Fatal(e) => return on(Event::Status(Status::Error(e))),
            End::Lost(e) => {
                failures += 1;
                on(Event::Status(Status::Error(e)));
                let until = Instant::now() + backoff(failures);
                while Instant::now() < until && !stop.load(Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(100)); }
            }
        }
    }
}

/// A connection's life: ack and hand on what comes, ping when quiet. Also says whether `hello` came.
fn session<S: Read + Write>(ws: &mut WebSocket<S>, stop: &AtomicBool, on: &dyn Fn(Event)) -> (End, bool) {
    let (mut heard, mut pinged, mut hello) = (Instant::now(), Instant::now(), false);
    loop {
        if stop.load(Ordering::SeqCst) {
            ws.close(None).ok();
            ws.flush().ok();
            return (End::Stopped, hello);
        }
        match ws.read() {
            Ok(Message::Text(text)) => {
                heard = Instant::now();
                let (frame, incoming) = parse(text.as_str());
                match frame {
                    Frame::Hello => { hello = true; on(Event::Status(Status::Connected)); }
                    Frame::Disconnect(reason) if reason == "link_disabled" => return (End::Fatal(reason), hello),
                    Frame::Disconnect(_) => { ws.close(None).ok(); return (End::Refresh, hello); }
                    Frame::Envelope(id) => {
                        if let Err(e) = ws.send(Message::text(ack(&id))) { return (End::Lost(e.to_string()), hello); }
                        if let Some(i) = incoming { on(Event::Incoming(i)); }
                    }
                    Frame::Other => {}
                }
            }
            Ok(Message::Close(_)) => return (End::Lost("closed by Slack".into()), hello),
            // pings (answered by tungstenite), pongs, binary
            Ok(_) => heard = Instant::now(),
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                match idle(heard.elapsed(), pinged.elapsed()) {
                    Idle::Wait => {}
                    Idle::Ping => { pinged = Instant::now(); ws.send(Message::Ping(Default::default())).ok(); }
                    Idle::Dead => return (End::Lost("no answer from Slack".into()), hello),
                }
            }
            Err(e) => return (End::Lost(e.to_string()), hello),
        }
    }
}

trait Io: Read + Write + Send {}
impl<T: Read + Write + Send> Io for T {}

/// Open the WebSocket at `url`: `wss` over TLS checked against the OS's roots. Plain `ws` only for the tests' fake
/// server on this machine.
fn connect(url: &str) -> Result<WebSocket<Box<dyn Io>>, String> {
    let (tls, rest) = if let Some(r) = url.strip_prefix("wss://") { (true, r) } else if let Some(r) = url.strip_prefix("ws://").filter(|_| cfg!(test)) { (false, r) } else { return Err("not a wss URL".into()) };
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    let (host, port) = match authority.rsplit_once(':') { Some((h, p)) => (h, p.parse().map_err(|_| "bad port")?), None => (authority, if tls { 443 } else { 80 }) };
    let addr = (host, port).to_socket_addrs().map_err(|e| format!("{host}: {e}"))?.next().ok_or("no address")?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(|e| format!("{host}: {e}"))?;
    let ctl = tcp.try_clone().map_err(|e| e.to_string())?;
    // the handshake may take a while; the session then reads in short ticks
    ctl.set_read_timeout(Some(Duration::from_secs(10))).ok();
    ctl.set_write_timeout(Some(Duration::from_secs(10))).ok();
    let stream: Box<dyn Io> = if tls {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        use rustls_platform_verifier::BuilderVerifierExt;
        let cfg = rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(|e| e.to_string())?
            .with_platform_verifier().map_err(|e| e.to_string())?.with_no_client_auth();
        let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|e| e.to_string())?;
        Box::new(rustls::StreamOwned::new(rustls::ClientConnection::new(Arc::new(cfg), name).map_err(|e| e.to_string())?, tcp))
    } else {
        Box::new(tcp)
    };
    let (ws, _) = tungstenite::client(url, stream).map_err(|e| format!("WebSocket: {e}"))?;
    ctl.set_read_timeout(Some(TICK)).ok();
    Ok(ws)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Mutex;

    #[test]
    fn hello_and_disconnect_are_read() {
        assert_eq!(parse(r#"{"type":"hello","num_connections":1}"#).0, Frame::Hello);
        assert_eq!(parse(r#"{"type":"disconnect","reason":"refresh_requested"}"#).0, Frame::Disconnect("refresh_requested".into()));
        assert_eq!(parse("not json").0, Frame::Other);
    }

    #[test]
    fn a_mention_a_dm_and_a_click_are_handed_on_with_their_channel() {
        let (f, i) = parse(r#"{"envelope_id":"e1","type":"events_api","payload":{"event":{"type":"app_mention","channel":"C1","user":"U1","text":"<@B> hi"}}}"#);
        assert_eq!(f, Frame::Envelope("e1".into()));
        let i = i.unwrap();
        assert_eq!(i.kind, Kind::Mention);
        assert_eq!((i.channel.as_str(), i.user.as_str()), ("C1", "U1"));
        assert_eq!(i.payload["event"]["text"], "<@B> hi");
        let (_, i) = parse(r#"{"envelope_id":"e2","type":"events_api","payload":{"event":{"type":"message","channel_type":"im","channel":"D1","user":"U1"}}}"#);
        assert_eq!(i.unwrap().kind, Kind::DirectMessage);
        let (_, i) = parse(r#"{"envelope_id":"e6","type":"events_api","payload":{"event":{"type":"message","subtype":"file_share","channel_type":"im","channel":"D1","user":"U1","files":[{"name":"error.png"}]}}}"#);
        assert_eq!(i.expect("a DM with a screenshot").kind, Kind::DirectMessage);
        let (_, i) = parse(r#"{"envelope_id":"e4","type":"events_api","payload":{"event":{"type":"app_home_opened","tab":"messages","channel":"D1","user":"U1"}}}"#);
        let i = i.unwrap();
        assert_eq!((i.kind, i.channel.as_str()), (Kind::Opened, "D1"));
        let (_, i) = parse(r#"{"envelope_id":"e5","type":"events_api","payload":{"event":{"type":"app_home_opened","tab":"home","channel":"D1","user":"U1"}}}"#);
        assert!(i.is_none(), "the Home tab is not the panel");
        let (_, i) = parse(r#"{"envelope_id":"e3","type":"interactive","payload":{"type":"block_actions","channel":{"id":"D1"},"user":{"id":"U1"}}}"#);
        let i = i.unwrap();
        assert_eq!((i.kind, i.channel.as_str(), i.user.as_str()), (Kind::Interactive, "D1", "U1"));
    }

    #[test]
    fn a_bots_message_an_edit_and_a_slash_command_are_acked_but_not_handed_on() {
        for text in [
            r#"{"envelope_id":"e","type":"events_api","payload":{"event":{"type":"message","channel_type":"im","channel":"D1","bot_id":"B1"}}}"#,
            r#"{"envelope_id":"e","type":"events_api","payload":{"event":{"type":"message","channel_type":"im","channel":"D1","subtype":"message_changed"}}}"#,
            r#"{"envelope_id":"e","type":"events_api","payload":{"event":{"type":"message","channel_type":"channel","channel":"C1","user":"U1"}}}"#,
            r#"{"envelope_id":"e","type":"slash_commands","payload":{"command":"/relay"}}"#,
        ] {
            let (f, i) = parse(text);
            assert_eq!(f, Frame::Envelope("e".into()));
            assert!(i.is_none(), "{text}");
        }
    }

    #[test]
    fn the_ack_is_the_envelope_id_alone() {
        assert_eq!(serde_json::from_str::<Value>(&ack("57d6a792-4d35")).unwrap(), json!({"envelope_id": "57d6a792-4d35"}));
    }

    #[test]
    fn backoff_doubles_to_a_minute() {
        let s: Vec<u64> = (1..=9).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(s, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(backoff(1000).as_secs(), 60);
    }

    #[test]
    fn a_bad_token_stops_and_a_network_error_retries() {
        assert!(fatal("invalid_auth") && fatal("not_allowed_token_type") && fatal("link_disabled"));
        assert!(!fatal("ratelimited") && !fatal("slack.com: Could not resolve host") && !fatal("closed by Slack"));
    }

    #[test]
    fn a_quiet_socket_is_pinged_then_given_up() {
        let s = Duration::from_secs;
        assert_eq!(idle(s(5), s(5)), Idle::Wait);
        assert_eq!(idle(s(25), s(25)), Idle::Ping);
        assert_eq!(idle(s(25), s(3)), Idle::Wait);
        assert_eq!(idle(s(61), s(1)), Idle::Dead);
    }

    /// A fake Slack on this machine: hello, a mention (whose ack it checks), then `disconnect`; the client opens a new
    /// connection, which says hello too, and stopping closes it.
    #[test]
    fn against_a_fake_socket_mode_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/link", listener.local_addr().unwrap());
        let acks = Arc::new(Mutex::new(Vec::<String>::new()));
        let got = acks.clone();
        let server = std::thread::spawn(move || {
            let mut ws = tungstenite::accept(listener.accept().unwrap().0).unwrap();
            ws.send(Message::text(r#"{"type":"hello","num_connections":1}"#)).unwrap();
            ws.send(Message::text(r#"{"envelope_id":"env-1","type":"events_api","accepts_response_payload":false,"payload":{"event":{"type":"app_mention","channel":"C42","user":"U1","text":"<@B> hi"}}}"#)).unwrap();
            loop {
                if let Message::Text(t) = ws.read().unwrap() { got.lock().unwrap().push(t.to_string()); break; }
            }
            ws.send(Message::text(r#"{"type":"disconnect","reason":"refresh_requested"}"#)).unwrap();
            let mut second = tungstenite::accept(listener.accept().unwrap().0).unwrap();
            second.send(Message::text(r#"{"type":"hello"}"#)).unwrap();
            // until the client closes
            while second.read().is_ok() {}
        });
        let (tx, rx) = mpsc::channel();
        let client = Client::start_with(move || Ok(url.clone()), move |e| { tx.send(e).ok(); });
        let mut seen = vec![];
        while seen.iter().filter(|e| matches!(e, Event::Status(Status::Connected))).count() < 2 {
            seen.push(rx.recv_timeout(Duration::from_secs(10)).expect("events from the client"));
        }
        client.stop();
        server.join().unwrap();
        assert_eq!(acks.lock().unwrap().as_slice(), [ack("env-1")]);
        let summary: Vec<String> = seen.iter().map(|e| match e {
            Event::Status(s) => format!("{s:?}"),
            Event::Incoming(i) => format!("{} {}", i.kind.as_str(), i.channel),
        }).collect();
        assert_eq!(summary, ["Connecting", "Connected", "app_mention C42", "Connecting", "Connected"]);
    }
}

#[cfg(test)]
mod tls_probe {
    #[test]
    #[ignore = "network: TLS to Slack's socket host, refused at the WebSocket step without a ticket"]
    fn tls_reaches_slack() {
        let e = super::connect("wss://wss-primary.slack.com/link/?ticket=none").err().unwrap();
        assert!(e.starts_with("WebSocket: HTTP error"), "{e}");
    }
}
