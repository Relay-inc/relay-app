// The broker as a host of the numbered protocol, beside the line protocol: the real `relay-server --broker` process,
// an agent that is a shell script, and sockets as a client has them.
#![cfg(unix)]
use relay_protocol::{Frame, Outcome};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct Broker { child: Child, sock: std::path::PathBuf, log: std::path::PathBuf }
impl Drop for Broker { fn drop(&mut self) { self.child.kill().ok(); self.child.wait().ok(); for f in [&self.sock, &self.log, &self.sock.with_extension("answer")] { std::fs::remove_file(f).ok(); } } }

// the agent: `say`, `name` (a user message in a session), `ask` (a permission request) and `question` produce output, `flood` 20000 lines, a control response is logged, `quit` exits, `sync` answers once the lines before it are done
fn broker(name: &str) -> Broker { broker_env(name, &[]) }
fn broker_env(name: &str, env: &[(&str, &str)]) -> Broker {
    let base = std::env::temp_dir().join(format!("relay-host-{name}-{}", std::process::id()));
    let (sock, log) = (base.with_extension("sock"), base.with_extension("log"));
    std::fs::remove_file(&sock).ok();
    let script = format!(r#"while IFS= read -r l; do case "$l" in
 say) echo '{{"type":"assistant","message":{{"content":[]}}}}';;
 ask) echo '{{"type":"control_request","request_id":"r1","request":{{"subtype":"can_use_tool","tool_name":"Bash","input":{{"command":"ls"}},"tool_use_id":"toolu_1"}}}}';;
 question) echo '{{"type":"control_request","request_id":"q1","request":{{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"toolu_q","input":{{"questions":[{{"question":"Which color?","options":[{{"label":"Red"}},{{"label":"Blue"}}],"multiSelect":false}}]}}}}}}';;
 name) echo '{{"type":"user","session_id":"ab-12","message":{{"content":"Name me"}}}}';;
 flood) i=0; while [ $i -lt 20000 ]; do echo '{{"type":"system","subtype":"noise","pad":"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"}}'; i=$((i+1)); done;;
 quit) exit 3;;
 sync) echo '{{"type":"system","subtype":"synced"}}';;
 *control_response*) echo "$l" >> {};;
esac; done"#, log.display());
    let spec = json!({"program": "/bin/sh", "args": ["-c", script], "env": [], "cwd": null}).to_string();
    let child = Command::new(env!("CARGO_BIN_EXE_relay-server")).arg("--broker").arg(&sock).arg(spec).envs(env.iter().copied()).spawn().unwrap();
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
    assert_eq!(state(&first[0]), &json!({"turn": "idle", "cards": [], "tasks": null, "sid": null, "title": null, "proto": relay_protocol::VERSION}));
    assert_eq!(s.input("say"), Outcome::Applied);
    let Frame::Event { seq, payload } = s.out("assistant") else { unreachable!() };
    assert_eq!((seq, payload["out"].as_str().unwrap().contains("\"type\":\"assistant\"")), (1, true));
    // one that comes later gets the state as of that event
    let (_s2, first) = Sub::open(&b, "mac", false, None);
    assert!(matches!(&first[0], Frame::State { seq: 1, .. }));
    assert_eq!(state(&first[0])["turn"], "running");
}

#[test]
fn a_conversation_set_to_answer_its_own_questions_does_so_without_a_card() {
    let b = broker("auto");
    let (mut s, _) = Sub::open(&b, "phone", false, None);
    let answers = || std::fs::read_to_string(&b.log).unwrap_or_default();
    assert_eq!(s.cmd("a0", "auto", json!({"mode": "always"})), Outcome::Rejected("unknown mode".into()));
    // a question that already waits is answered the moment it is switched on, and its card closes
    s.input("question");
    assert!(matches!(s.out("AskUserQuestion"), Frame::Event { payload, .. } if payload["state"]["cards"][0]["kind"] == "question"));
    assert_eq!(s.cmd("a1", "auto", json!({"mode": "first"})), Outcome::Applied);
    s.synced();
    assert!(answers().contains(r#""Which color?":"Red""#), "{}", answers());
    // the next one never opens a card; a tool's permission still does
    s.input("question");
    let asked = s.out("AskUserQuestion");
    assert!(matches!(&asked, Frame::Event { payload, .. } if payload["state"]["cards"] == json!([]) && payload["state"]["auto"] == "first"), "{asked:?}");
    s.synced();
    assert_eq!(answers().matches("control_response").count(), 2);
    s.input("ask");
    assert!(matches!(s.out("can_use_tool"), Frame::Event { payload, .. } if payload["state"]["cards"][0]["tool_name"] == "Bash"));
    // kept for the conversation's next agent, until it is switched off
    assert_eq!(std::fs::read_to_string(b.sock.with_extension("answer")).unwrap(), "first");
    assert_eq!(s.cmd("a2", "auto", json!({"mode": ""})), Outcome::Applied);
    assert!(!b.sock.with_extension("answer").exists());
    let (_late, first) = Sub::open(&b, "late", true, None);
    assert!(state(&first[0])["auto"].is_null());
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

// A session and a title said before a subscriber came are in its first state: it reads no agent output to learn them.
#[test]
fn the_state_has_the_session_and_the_title_for_a_subscriber_that_comes_later() {
    let b = broker("sid");
    let (mut a, _) = Sub::open(&b, "phone", false, None);
    a.input("name");
    a.out("Name me");
    let (_late, first) = Sub::open(&b, "late", true, None);
    assert_eq!((state(&first[0])["sid"].as_str(), state(&first[0])["title"].as_str()), (Some("ab-12"), Some("Name me")));
}

// A subscriber that does not read while the agent floods is dropped once its queue is full, the agent and the others go on,
// and it comes back with its cursor. The queue holds more than the host remembers, so the cursor is out of range by then:
// the host says so and sends the state, which is what a returning subscriber needs.
#[test]
fn a_subscriber_whose_queue_is_full_is_dropped_and_comes_back_with_a_reset() {
    let b = broker("full");
    let (mut slow, first) = Sub::open(&b, "slow", false, None);
    let Frame::State { epoch, .. } = first[0] else { panic!() };
    slow.input("flood");
    // the host's own count says when the flood is over, whoever reads
    let t = Instant::now();
    let total = loop {
        let (_p, first) = Sub::open(&b, "probe", true, None);
        if let Frame::State { seq, .. } = first[0] { if seq >= 20000 { break seq; } }
        assert!(t.elapsed() < Duration::from_secs(30), "the flood did not finish");
        std::thread::sleep(Duration::from_millis(100));
    };
    // what it had in its socket comes, then the end
    let mut cursor = 0;
    loop {
        let mut l = String::new();
        if slow.r.read_line(&mut l).expect("the connection ends, it does not stall") == 0 { break; }
        if let Ok(Frame::Event { seq, .. }) = Frame::decode(l.trim_end()) { cursor = seq; }
    }
    assert!(cursor > 0 && cursor < total, "{cursor} of {total}");
    let (mut back, first) = Sub::open(&b, "slow", false, Some((epoch, cursor)));
    assert!(matches!(&first[0], Frame::Reset { reason, .. } if reason == "cursor out of range"), "{first:?}");
    assert!(matches!(back.until(|f| matches!(f, Frame::State { .. })), Frame::State { seq, .. } if seq >= total));
    // the agent was never held up by it (the host's ledger knows `slow-1`: the count goes on, as a subscriber that lives on does)
    back.n = slow.n;
    assert_eq!(back.input("sync"), Outcome::Applied);
    back.out("synced");
}

// A subscriber that sends nothing for two heartbeats is dropped (about 30 to 35 seconds); one that sends something now and
// then stays, whatever it is (a ping is enough).
#[test]
fn a_subscriber_that_stops_answering_heartbeats_is_dropped() {
    let b = broker("mute");
    let (mut mute, _) = Sub::open(&b, "mute", false, None);
    let (mut alive, _) = Sub::open(&b, "alive", false, None);
    mute.r.get_ref().set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let t = Instant::now();
    let mut ts = 0;
    loop {
        assert!(t.elapsed() < Duration::from_secs(60), "still connected");
        let mut l = String::new();
        // the pings that come are not answered; a timeout just means no frame yet
        if let Ok(0) = mute.r.read_line(&mut l) { break; }
        ts += 1;
        writeln!(alive.w, "{}", Frame::Ping { ts }.encode()).unwrap();
    }
    assert!(t.elapsed() > Duration::from_secs(29), "dropped after {:?}, before two silent heartbeats", t.elapsed());
    alive.until(|f| matches!(f, Frame::Pong { ts: x } if *x == ts));
}

// The Mac's way to a conversation of its own: `greet` on the socket, a `Link` over the plain stream (relay_remote::link), and
// after the connection is cut the same link resumes; after an app restart a new link of the same device is given what it missed.
mod mac {
    use super::*;
    use relay_protocol as rp;
    use relay_remote::broker::{greet_at, Greeted};
    use relay_remote::link::{told, Link, Opened, WAIT};
    use std::sync::{mpsc, Arc};

    struct Conn { rx: mpsc::Receiver<rp::Update>, s: UnixStream }
    impl Conn {
        fn cut(&self, link: &Link, gen: u64) { self.s.shutdown(std::net::Shutdown::Both).ok(); link.detach(gen); }
        fn until(&self, f: impl Fn(&rp::Update) -> bool) -> rp::Update {
            loop { let u = self.rx.recv_timeout(Duration::from_secs(10)).expect("an update in time"); if f(&u) { return u; } }
        }
        fn event(&self, has: &str) -> rp::Update { self.until(|u| matches!(u, rp::Update::Event(_, p) if p["out"].as_str().is_some_and(|o| o.contains(has)))) }
    }

    // what `host::dial_local` does: greet, hello, attach, and a thread that feeds the frames to the link
    fn open(b: &Broker, link: &Arc<Link>, gen: u64) -> (Conn, bool) {
        let s = (0..100).find_map(|_| match greet_at(&b.sock) { Ok(Greeted::Numbered(_, s)) => Some(s), _ => { std::thread::sleep(Duration::from_millis(50)); None } }).expect("a numbered broker");
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let (mut r, mut w) = (BufReader::new(s.try_clone().unwrap()), s.try_clone().unwrap());
        let Opened::Host(first) = link.open(&mut r, &mut w).unwrap() else { panic!("old broker") };
        let fresh = first.is_some();
        link.attach(s.try_clone().unwrap(), gen);
        let (tx, rx) = mpsc::channel();
        let l = link.clone();
        std::thread::spawn(move || {
            for line in first.into_iter().chain(r.lines().map_while(Result::ok)) {
                match l.receive(&mut w, &line) { Some(Some(u)) => { if tx.send(u).is_err() { break } } Some(None) => {} None => break }
            }
        });
        (Conn { rx, s }, fresh)
    }

    #[test]
    fn a_link_over_the_plain_stream_follows_answers_writes_resumes_and_is_given_its_backlog() {
        let b = broker("mac");
        let link = Arc::new(Link::resuming("app"));
        let (c, fresh) = open(&b, &link, 1);
        assert!(fresh);
        assert!(matches!(c.until(|u| matches!(u, rp::Update::State(_))), rp::Update::State(s) if s["cards"] == json!([]) && s.get("replay_to").is_none()), "a first subscription is no replay");
        // a card the agent raised is in the state, answered once through the host, a second answer is refused
        assert_eq!(told(link.run(WAIT, "input", json!({"line": "ask"}), true), "no"), Ok(()));
        let rp::Update::Event(_, e) = c.event("can_use_tool") else { unreachable!() };
        let id = e["state"]["cards"][0]["id"].as_str().expect("the card is in the state").to_string();
        let decision = json!({"decision": {"behavior": "allow"}, "id": id});
        assert_eq!(link.run(WAIT, "answer", decision.clone(), false), Some(Outcome::Applied));
        assert_eq!(link.run(WAIT, "answer", decision, false), Some(Outcome::Rejected("answered already".into())));
        // a message reaches the agent: it answers a `sync` after reading everything before it
        assert_eq!(link.run(WAIT, "input", json!({"line": "sync"}), true), Some(Outcome::Applied));
        let cursor_before = match c.event("synced") { rp::Update::Event(n, _) => n, _ => unreachable!() };
        assert_eq!(std::fs::read_to_string(&b.log).unwrap().lines().count(), 1, "the answer was written once");

        // the connection is cut, events come while it is away, the same link resumes from its cursor: events, no state, no reset
        c.cut(&link, 1);
        let (mut other, _) = Sub::open(&b, "phone", false, None);
        other.input("name");
        other.out("Name me");
        let (c2, fresh) = open(&b, &link, 2);
        assert!(!fresh, "the cursor is kept: no state to wait for");
        assert!(matches!(c2.rx.recv_timeout(Duration::from_secs(10)).unwrap(), rp::Update::Event(n, p) if n == cursor_before + 1 && p["out"].as_str().unwrap().contains("Name me")));

        // the app restarts: a new link of the same device is given the state and, after it, what it had not acknowledged
        assert_eq!(link.run(WAIT, "input", json!({"line": "sync"}), true), Some(Outcome::Applied), "every ack before it was read by the host");
        let seen = match c2.until(|u| matches!(u, rp::Update::Event(_, p) if p["out"].as_str().is_some_and(|o| o.contains("synced")))) { rp::Update::Event(n, _) => n, _ => unreachable!() };
        c2.cut(&link, 2);
        other.input("say");
        other.input("say");
        other.until(|f| matches!(f, Frame::Event { seq, .. } if *seq == seen + 2));
        let again = Arc::new(Link::resuming("app"));
        let (c3, fresh) = open(&b, &again, 3);
        assert!(fresh);
        let rp::Update::State(s) = c3.rx.recv_timeout(Duration::from_secs(10)).unwrap() else { panic!("a state first") };
        assert_eq!(s["replay_to"], json!(seen + 2), "the events up to the host's number then are the missed ones");
        let got: Vec<u64> = (0..2).map(|_| match c3.rx.recv_timeout(Duration::from_secs(10)).unwrap() { rp::Update::Event(n, _) => n, u => panic!("{u:?}") }).collect();
        assert_eq!(got, [seen + 1, seen + 2]);
        // a link that does not ask (the phone, the server) is given the state alone
        c3.cut(&again, 3);
        let plain = Arc::new(Link::new("app"));
        let (c4, _) = open(&b, &plain, 4);
        assert!(matches!(c4.rx.recv_timeout(Duration::from_secs(10)).unwrap(), rp::Update::State(s) if s.get("replay_to").is_none()));
    }
}

// the server's replacement of a host from before a protocol change must not cut off a turn that began since it looked
#[test]
fn a_stop_if_idle_leaves_a_busy_host_alone() {
    let b = broker("ifidle");
    let (mut s, _) = Sub::open(&b, "server", true, None);
    assert_eq!(s.input("say"), Outcome::Applied);
    s.out("assistant");
    assert_eq!(s.cmd("stop-1", "stop", json!({"if_idle": true})), Outcome::Rejected("busy".into()));
    // the agent still answers
    s.synced();
    // an idle one stops
    let b2 = broker("ifidle2");
    let (mut idle, _) = Sub::open(&b2, "server", true, None);
    assert_eq!(idle.cmd("stop-1", "stop", json!({"if_idle": true})), Outcome::Applied);
    idle.until(|f| matches!(f, Frame::Event { payload, .. } if payload["exit"].is_number()));
}

/// Under a server (CAP_IDLE) the agent goes once its conversation was idle for the grace, with devices still following;
/// not while a card waits, and not without a server while somebody follows.
#[test]
fn an_idle_agent_goes_under_a_server_whoever_follows() {
    let start = |name: &str| broker_env(name, &[("RELAY_BROKER_GRACE_SECS", "1")]);
    let follow = |b: &Broker| {
        let (mut w, r, _) = connect(b);
        let hello = Frame::Hello { version: 1, caps: vec![relay_protocol::CAP_IDLE.into()], device: "notify".into(), epoch: None, cursor: None, passive: false };
        writeln!(w, "{}", hello.encode()).unwrap();
        (w, r)
    };
    let gone = |b: &mut Broker, within: u64| { let t = Instant::now(); while t.elapsed() < Duration::from_secs(within) { if b.child.try_wait().unwrap().is_some() { return true; } std::thread::sleep(Duration::from_millis(50)); } false };
    let (mut idle, mut asks, mut alone) = (start("idle"), start("idlecard"), start("idlealone"));
    let (mut phone, _) = Sub::open(&idle, "phone", false, None);
    let _server = follow(&idle);
    let (mut p2, _) = Sub::open(&asks, "phone", false, None);
    p2.input("ask");
    p2.out("control_request");
    let _server2 = follow(&asks);
    let (_p3, _) = Sub::open(&alone, "phone", false, None);
    // the phone hears the exit, no user's stop
    assert!(matches!(phone.until(|f| matches!(f, Frame::Event { payload, .. } if payload["exit"].is_number())), Frame::Event { payload, .. } if payload["stopped"].is_null()));
    assert!(gone(&mut idle, 5));
    assert!(!gone(&mut asks, 4), "a card waits");
    assert!(!gone(&mut alone, 1), "no server: a follower keeps it");
}
