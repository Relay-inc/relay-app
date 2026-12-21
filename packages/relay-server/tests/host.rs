// The broker as a host of the numbered protocol, beside the line protocol: the real `relay-server --broker` process,
// an agent that is a shell script, and sockets as a client has them.
#![cfg(unix)]
use relay_protocol::{Frame, Outcome};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command};
use std::time::Duration;

struct Broker { child: Child, sock: std::path::PathBuf, log: std::path::PathBuf }
impl Drop for Broker { fn drop(&mut self) { self.child.kill().ok(); self.child.wait().ok(); std::fs::remove_file(&self.sock).ok(); std::fs::remove_file(&self.log).ok(); } }

// the agent: `say` and `ask` (a permission request) produce output, a control response is logged, `quit` exits, `sync` answers once the lines before it are done
fn broker(name: &str) -> Broker {
    let base = std::env::temp_dir().join(format!("relay-host-{name}-{}", std::process::id()));
    let (sock, log) = (base.with_extension("sock"), base.with_extension("log"));
    std::fs::remove_file(&sock).ok();
    let script = format!(r#"while IFS= read -r l; do case "$l" in
 say) echo '{{"type":"assistant","message":{{"content":[]}}}}';;
 ask) echo '{{"type":"control_request","request_id":"r1","request":{{"subtype":"can_use_tool","tool_name":"Bash","input":{{"command":"ls"}},"tool_use_id":"toolu_1"}}}}';;
 quit) exit 3;;
 sync) echo '{{"type":"system","subtype":"synced"}}';;
 *control_response*) echo "$l" >> {};;
esac; done"#, log.display());
    let spec = json!({"program": "/bin/sh", "args": ["-c", script], "env": [], "cwd": null}).to_string();
    let child = Command::new(env!("CARGO_BIN_EXE_relay-server")).arg("--broker").arg(&sock).arg(spec).spawn().unwrap();
    Broker { child, sock, log }
}

fn connect(b: &Broker) -> (UnixStream, BufReader<UnixStream>, String) {
    for _ in 0..100 {
        if let Ok(s) = UnixStream::connect(&b.sock) {
            s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut hello = String::new();
            r.read_line(&mut hello).unwrap();
            return (s, r, hello.trim_end().to_string());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("no broker socket");
}

struct Sub { w: UnixStream, r: BufReader<UnixStream>, device: String, epoch: u64, n: u32 }
impl Sub {
    // command ids are unique per device (the host keeps one ledger); the first frame after `p <pid> ?` is the hello
    fn open(b: &Broker, device: &str, passive: bool, resume: Option<(u64, u64)>) -> (Sub, Vec<Frame>) {
        let (mut w, r, hello) = connect(b);
        assert!(hello.starts_with("p ") && hello.ends_with(" ?"), "{hello}");
        let hello = Frame::Hello { version: 1, caps: vec![], device: device.into(), epoch: resume.map(|x| x.0), cursor: resume.map(|x| x.1), passive };
        writeln!(w, "{}", hello.encode()).unwrap();
        let mut s = Sub { w, r, device: device.into(), epoch: resume.map_or(0, |x| x.0), n: 0 };
        let first = s.next();
        if let Frame::State { epoch, .. } = first { s.epoch = epoch; }
        (s, vec![first])
    }
    fn next(&mut self) -> Frame {
        let mut l = String::new();
        self.r.read_line(&mut l).expect("a frame in time");
        Frame::decode(l.trim_end()).unwrap_or_else(|e| panic!("{e}: {l}"))
    }
    // frames until one matches (pings and the like are skipped)
    fn until(&mut self, f: impl Fn(&Frame) -> bool) -> Frame { loop { let x = self.next(); if f(&x) { return x; } } }
    fn cmd(&mut self, id: &str, kind: &str, body: Value) -> Outcome {
        let cmd = Frame::Cmd { id: id.into(), kind: kind.into(), body, epoch: self.epoch };
        writeln!(self.w, "{}", cmd.encode()).unwrap();
        match self.until(|f| matches!(f, Frame::Result { id: i, .. } if i == id)) { Frame::Result { outcome, .. } => outcome, _ => unreachable!() }
    }
    fn input(&mut self, line: &str) -> Outcome { self.n += 1; self.cmd(&format!("{}-{}", self.device, self.n), "input", json!({"line": line})) }
    fn out(&mut self, has: &str) -> Frame { self.until(|f| matches!(f, Frame::Event { payload, .. } if payload["out"].as_str().is_some_and(|o| o.contains(has)))) }
    // the agent handles its stdin in order, so when it answers a `sync` everything sent before has been read
    fn synced(&mut self) { assert_eq!(self.input("sync"), Outcome::Applied); self.out("synced"); }
}
fn state(f: &Frame) -> &Value { match f { Frame::State { state, .. } => state, f => panic!("{f:?}") } }

#[test]
fn a_subscriber_gets_the_state_then_the_events() {
    let b = broker("events");
    let (mut s, first) = Sub::open(&b, "phone", false, None);
    assert!(matches!(&first[0], Frame::State { seq: 0, .. }));
    assert_eq!(state(&first[0]), &json!({"turn": "idle", "cards": [], "tasks": null}));
    assert_eq!(s.input("say"), Outcome::Applied);
    let Frame::Event { seq, payload } = s.out("assistant") else { unreachable!() };
    assert_eq!((seq, payload["out"].as_str().unwrap().contains("\"type\":\"assistant\"")), (1, true));
    // one that comes later gets the state as of that event
    let (_s2, first) = Sub::open(&b, "mac", false, None);
    assert!(matches!(&first[0], Frame::State { seq: 1, .. }));
    assert_eq!(state(&first[0])["turn"], "running");
}

#[test]
fn an_answer_is_applied_once_and_closes_the_card_for_everyone() {
    let b = broker("answer");
    let (mut a, _) = Sub::open(&b, "phone", false, None);
    let (mut other, _) = Sub::open(&b, "mac", false, None);
    a.input("ask");
    // the line that opens the card carries the state after it: a subscriber never reads agent output to know what is open
    let opened = a.out("can_use_tool");
    assert!(matches!(&opened, Frame::Event { payload, .. } if payload["state"]["cards"][0]["tool_name"] == "Bash"), "{opened:?}");
    let (mut late, first) = Sub::open(&b, "late", true, None);
    let cards = state(&first[0])["cards"].as_array().unwrap().clone();
    assert_eq!((cards.len(), cards[0]["tool_name"].as_str()), (1, Some("Bash")));
    let id = cards[0]["id"].as_str().unwrap().to_string();
    let decision = json!({"behavior": "allow"});

    assert_eq!(a.cmd("c1", "answer", json!({"id": id, "decision": decision})), Outcome::Applied);
    // the card is closed for the others at once, without another line from the agent
    for s in [&mut other, &mut late] { s.until(|f| matches!(f, Frame::Event { payload, .. } if payload["closed"] == id.as_str() && payload["state"]["cards"] == json!([]))); }
    // the same command again: the same answer, nothing more written; another command for the card: too late
    assert_eq!(a.cmd("c1", "answer", json!({"id": id, "decision": decision})), Outcome::Applied);
    assert_eq!(a.cmd("c2", "answer", json!({"id": id, "decision": json!({"behavior": "deny"})})), Outcome::Rejected("answered already".into()));
    assert_eq!(a.cmd("c3", "nothing", json!({})), Outcome::Rejected("unknown command".into()));
    a.synced();
    let written = std::fs::read_to_string(&b.log).unwrap();
    assert_eq!(written.lines().count(), 1, "{written}");
    let v: Value = serde_json::from_str(written.trim()).unwrap();
    assert_eq!((v["response"]["request_id"].as_str(), v["response"]["response"]["behavior"].as_str()), (Some("r1"), Some("allow")));
    let (_s, first) = Sub::open(&b, "fresh", false, None);
    assert_eq!(state(&first[0])["cards"], json!([]));
}

#[test]
fn a_subscriber_that_returns_gets_what_it_missed_and_no_more() {
    let b = broker("resume");
    let (mut a, first) = Sub::open(&b, "phone", false, None);
    let Frame::State { epoch, .. } = first[0] else { panic!() };
    a.input("say");
    a.until(|f| matches!(f, Frame::Event { seq: 1, .. }));
    drop(a);
    let (mut other, _) = Sub::open(&b, "mac", false, None);
    other.input("say");
    other.input("say");
    other.until(|f| matches!(f, Frame::Event { seq: 3, .. }));
    let (mut a, first) = Sub::open(&b, "phone", false, Some((epoch, 1)));
    // no state: events 2 and 3, then the answer to a ping, which the host sends after them
    let mut got = vec![];
    if let Frame::Event { seq, .. } = first[0] { got.push(seq); }
    writeln!(a.w, "{}", Frame::Ping { ts: 7 }.encode()).unwrap();
    loop {
        match a.next() { Frame::Event { seq, .. } => got.push(seq), Frame::Pong { ts: 7 } => break, f => panic!("{f:?}") }
    }
    assert_eq!(got, [2, 3]);
}

#[test]
fn an_old_client_and_a_subscriber_follow_the_same_conversation() {
    let b = broker("both");
    let (mut w, mut r, hello) = connect(&b);
    assert!(hello.ends_with(" ?"));
    writeln!(w, "i app").unwrap();
    let mut n = String::new();
    r.read_line(&mut n).unwrap();
    assert_eq!(n.trim_end(), "n 0");
    let (mut s, _) = Sub::open(&b, "phone", false, None);
    // a line from the subscriber reaches the old client, one from the old client the subscriber
    s.input("say");
    let mut l = String::new();
    r.read_line(&mut l).unwrap();
    assert!(l.starts_with("o {\"type\":\"assistant\""), "{l}");
    writeln!(w, "say").unwrap();
    s.until(|f| matches!(f, Frame::Event { seq: 2, .. }));
    let mut l = String::new();
    r.read_line(&mut l).unwrap();
    assert!(l.starts_with("o {\"type\":\"assistant\""), "{l}");
}

#[test]
fn the_exit_reaches_the_subscriber_before_the_broker_goes() {
    let b = broker("exit");
    let (mut s, _) = Sub::open(&b, "phone", false, None);
    s.input("quit");
    s.until(|f| matches!(f, Frame::Event { payload, .. } if payload["exit"] == 3));
}
