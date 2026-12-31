// The whole path against the real binary: pair with the printed line, start an agent (a shell loop standing in for
// claude), talk to it, drop the connection, take it back with what it said meanwhile, and the walls around it: an
// unpaired device, another device's conversations, a revoked device, a wrong code.

use relay_remote::broker::{frame, Frame, Meta, Spec};
use relay_remote::client::{self, Client};
use relay_remote::tls::Identity;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Server { child: Child, data: PathBuf, agents: PathBuf, env: Vec<(String, String)> }
impl Drop for Server {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
        std::fs::remove_dir_all(&self.data).ok();
        std::fs::remove_dir_all(&self.agents).ok();
    }
}
fn bin() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_relay-server"));
    c.stdin(Stdio::null());
    c
}
fn start(tag: &str) -> Server { start_on(tag, 0) }
/// On `port`: 0 is any free one, a restart of the process then takes another.
fn start_on(tag: &str, port: u16) -> Server { start_env(tag, port, vec![]) }
/// With `env` on the server's process, kept for a restart.
fn start_env(tag: &str, port: u16, env: Vec<(String, String)>) -> Server { start_bin(bin(), tag, port, env) }
/// The server as `cmd`: one that runs from another place than the build's.
fn start_bin(mut cmd: Command, tag: &str, port: u16, env: Vec<(String, String)>) -> Server {
    let data = std::env::temp_dir().join(format!("relay-e2e-{tag}-{}", std::process::id()));
    // short: a socket path has a 104-byte limit on macOS
    let agents = PathBuf::from(format!("/tmp/rse-{tag}-{}", std::process::id()));
    std::fs::remove_dir_all(&data).ok();
    // the mirror links transcripts into Claude Code's projects folder: a folder of the test's own, except for the real
    // Claude turn, which needs this Mac's login
    if tag != "claude" { cmd.env("CLAUDE_CONFIG_DIR", data.join("claude")); }
    // a stand-in for claude that says how it was started (start_builds_claude_from_the_laptops_profile)
    if tag == "start" || tag == "notify" || tag == "keepsid" || tag == "interrupts" || tag == "forget" || tag == "twostarts" { cmd.env("RELAY_CLAUDE", data.join("fake-claude")); }
    let child = cmd.args(["serve", "--port", &port.to_string(), "--bind", "127.0.0.1"]).env("RELAY_SERVER_DATA", &data).env("RELAY_AGENTS_DIR", &agents)
        // the brokers outlive the test: they go a minute later
        .env("RELAY_BROKER_GRACE_SECS", "60").envs(env.iter().cloned()).stderr(Stdio::null()).spawn().unwrap();
    let t = Instant::now();
    while !data.join("serve.json").exists() { assert!(t.elapsed() < Duration::from_secs(10), "server did not start"); std::thread::sleep(Duration::from_millis(50)); }
    Server { child, data, agents, env }
}
fn pair_line(s: &Server) -> String {
    let out = bin().args(["pair", "--host", "127.0.0.1"]).env("RELAY_SERVER_DATA", &s.data).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().find(|l| l.starts_with("relay://")).unwrap().to_string()
}
fn device(tag: &str) -> Identity {
    // a folder of its own per call: tests in parallel pair devices of the same name, and one removed the other's key
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("relay-e2e-dev-{tag}-{}-{n}", std::process::id()));
    std::fs::remove_dir_all(&d).ok();
    Identity::load_or_create(&d, "id").unwrap()
}
fn paired(s: &Server, tag: &str) -> Client {
    let id = device(tag);
    let (l, info) = client::pair(&pair_line(s), &id, tag).unwrap();
    assert_eq!(info.proto, relay_remote::proto::PROTO);
    assert!(info.account_switch, "a server that moves a conversation at its limit says so");
    Client::new(&l.host, l.port, &l.fp, id)
}
/// A stand-in agent: echoes each line, `later` answers after a second.
fn spec(cwd: &str) -> Spec {
    Spec { program: "/bin/sh".into(), args: vec!["-c".into(), "while IFS= read -r l; do if [ \"$l\" = later ]; then sleep 1; echo late; else echo \"got $l\"; fi; done".into()],
        env: vec![], cwd: Some(cwd.into()) }
}
fn meta(key: &str) -> Meta { Meta { key: key.into(), provider: "claude".into(), model: String::new(), effort: String::new(), tainted: false, pid: 0, account: String::new(), turns: 0, hosted: false } }
fn next(frames: &mut dyn BufRead) -> String {
    let mut l = String::new();
    frames.read_line(&mut l).unwrap();
    match frame(l.trim_end()) { Frame::Out(o) => o, Frame::Err(e) => format!("stderr {e}"), Frame::Exit => "exit".into(), Frame::Other => "other".into() }
}

#[test]
fn pair_launch_reattach_and_walls() {
    let s = start("main");
    let c = paired(&s, "laptop");
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();

    // talk to an agent there
    let mut conn = c.launch(&meta("c:1"), &spec(&tmp)).unwrap();
    let pid0 = conn.agent.id();
    assert!(pid0 > 0);
    writeln!(conn.stdin, "hello").unwrap();
    conn.stdin.flush().unwrap();
    assert_eq!(next(&mut conn.frames), "got hello");

    // gone mid-turn: the answer waits in the broker and comes with the next attach
    writeln!(conn.stdin, "later").unwrap();
    conn.stdin.flush().unwrap();
    drop(conn);
    std::thread::sleep(Duration::from_millis(1600));
    let mut back = c.attach("c:1").unwrap().expect("still running");
    assert_eq!(back.backlog, 1);
    assert_eq!(next(&mut back.frames), "late");
    writeln!(back.stdin, "again").unwrap();
    back.stdin.flush().unwrap();
    assert_eq!(next(&mut back.frames), "got again");
    // a launch for a conversation whose broker still runs takes that one over, it never starts a second agent
    drop(back);
    let mut again = c.launch(&meta("c:1"), &spec(&tmp)).unwrap();
    assert_eq!(again.agent.id(), pid0);
    writeln!(again.stdin, "still").unwrap();
    again.stdin.flush().unwrap();
    assert_eq!(next(&mut again.frames), "got still");
    let mut back = again;
    let list = c.list().unwrap();
    assert_eq!(list.iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), ["c:1"]);
    let pid = list[0].pid;

    // another paired device sees none of it, and cannot take it over or stop it
    let other = paired(&s, "alex");
    assert!(other.list().unwrap().is_empty());
    assert!(other.attach("c:1").unwrap().is_none());
    assert!(other.kill("c:1", pid).is_err());

    // a device that never paired fails in the handshake
    let stranger = Client::new("127.0.0.1", c.addr.rsplit(':').next().unwrap().parse().unwrap(), &c.fp, device("stranger"));
    assert!(stranger.info().is_err());

    // its cards: the permission tool writes them in this device's own pending folder
    let info = c.info().unwrap();
    assert_ne!(info.pending, other.info().unwrap().pending, "a pending folder per device");
    std::fs::create_dir_all(&info.pending).unwrap();
    std::fs::write(PathBuf::from(&info.pending).join("abc123.json"), r#"{"id":"abc123","project":"c:1","tool_name":"Bash","input":{},"at":1.0}"#).unwrap();
    assert_eq!(c.pending().unwrap()[0]["id"], "abc123");
    assert!(other.pending().unwrap().is_empty());
    c.answer("abc123", &serde_json::json!({"behavior": "allow"})).unwrap();
    assert!(PathBuf::from(&info.pending).join("abc123.answer.json").exists());

    // stop it: the frames end with the exit
    c.kill("c:1", pid).unwrap();
    let mut end = String::new();
    for _ in 0..5 { end = next(&mut back.frames); if end == "exit" { break; } }
    assert_eq!(end, "exit");
    assert!(c.attach("c:1").unwrap().is_none());

    // a folder that is not there is refused before anything starts
    let e = c.launch(&meta("c:2"), &spec("/no/such/dir")).err().unwrap();
    assert!(e.contains("does not exist"), "{e}");

    // revoked: an open stream of that device ends within seconds, and the next connection fails
    let mut open = other.launch(&meta("k:1"), &spec(&tmp)).unwrap();
    let out = bin().args(["revoke", "alex"]).env("RELAY_SERVER_DATA", &s.data).output().unwrap();
    assert!(out.status.success());
    let t = Instant::now();
    let mut rest = String::new();
    while open.frames.read_line(&mut rest).map(|n| n > 0).unwrap_or(false) { rest.clear(); }
    assert!(t.elapsed() < Duration::from_secs(5), "the revoked stream took {:?}", t.elapsed());
    assert!(other.info().is_err());
    assert!(c.info().is_ok());
}

#[test]
fn the_server_keeps_its_own_claude_config_dir() {
    let s = start("cfg");
    let c = paired(&s, "laptop");
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    // what the laptop sends: removed for its default account, or a folder of its own
    for (i, env) in [vec![("CLAUDE_CONFIG_DIR".to_string(), None)], vec![("CLAUDE_CONFIG_DIR".to_string(), Some("/Users/me/.claude-work".to_string()))]].into_iter().enumerate() {
        let sp = Spec { program: "/bin/sh".into(), args: vec!["-c".into(), "read -r l; echo \"dir $CLAUDE_CONFIG_DIR\"".into()], env, cwd: Some(tmp.clone()) };
        let mut conn = c.launch(&meta(&format!("cfg:{i}")), &sp).unwrap();
        writeln!(conn.stdin, "x").unwrap();
        conn.stdin.flush().unwrap();
        assert_eq!(next(&mut conn.frames), format!("dir {}", s.data.join("claude").display()));
        assert_eq!(next(&mut conn.frames), "exit");
    }
}

#[test]
fn update_goes_on_in_the_binary_sent() {
    // a fixed port, as on a real machine: the server goes on with the arguments it started with
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let s = start_on("update", port);
    let c = paired(&s, "laptop");
    let me = env!("CARGO_PKG_VERSION");
    // a stand-in that is relay-server of this version: it answers `version` and runs the real binary for the rest
    let real = env!("CARGO_BIN_EXE_relay-server");
    // on Windows, which runs no script, the real binary itself: the new process takes over the old one's lock
    let script = if cfg!(windows) { std::fs::read(real).unwrap() } else { format!("#!/bin/sh\nif [ \"$1\" = version ]; then echo {me}; exit 0; fi\nexec {real} \"$@\"\n").into_bytes() };
    if cfg!(target_os = "macos") {
        assert!(c.update(me, &script, None).unwrap_err().contains("Relay on a Mac"));
        return;
    }
    let kept = relay_server::upgrade::path(&s.data);
    assert!(c.update("9.9.9", &script, None).unwrap_err().contains("not relay-server 9.9.9"), "a binary of another version is refused");
    assert!(!kept.exists());
    std::fs::remove_file(s.data.join("serve.json")).unwrap();
    c.update(me, &script, None).unwrap();
    assert!(kept.exists());
    // it restarted: serve writes serve.json again at its start, and answers on the same connection details
    let t = Instant::now();
    while !s.data.join("serve.json").exists() { assert!(t.elapsed() < Duration::from_secs(10), "no restart"); std::thread::sleep(Duration::from_millis(50)); }
    let t = Instant::now();
    while c.info().is_err() { assert!(t.elapsed() < Duration::from_secs(10), "not back after the update"); std::thread::sleep(Duration::from_millis(100)); }
    assert!(c.info().unwrap().update);
}

// Relay on a Mac as the machine: the server runs from Relay.app, and a phone's update goes to the app, which a socket
// stands in for here
#[cfg(target_os = "macos")]
#[test]
fn relay_on_a_mac_updates_through_its_app_and_not_while_a_conversation_works() {
    use relay_remote::client::Updating;
    let tmp = PathBuf::from(format!("/tmp/rse-app-{}", std::process::id()));
    let (exe, socks) = (tmp.join("Relay.app/Contents/MacOS/relay"), tmp.join("relay-agents"));
    for d in [exe.parent().unwrap(), &socks] { std::fs::create_dir_all(d).unwrap(); }
    std::fs::copy(env!("CARGO_BIN_EXE_relay-server"), &exe).unwrap();
    let app = std::os::unix::net::UnixListener::bind(socks.join("relay.sock")).unwrap();
    let mut cmd = Command::new(&exe);
    cmd.stdin(Stdio::null());
    let s = start_bin(cmd, "macapp", 0, vec![("TMPDIR".into(), tmp.to_string_lossy().into_owned())]);
    let laptop = paired(&s, "laptop");
    let info = laptop.info().unwrap();
    assert_eq!((info.app_update, info.update), (true, false));
    // each call the app gets, answered with the next of these
    let calls = std::thread::spawn(move || [r#"{"ok":true,"result":{"version":"9.9.9"}}"#, r#"{"ok":false,"error":"Relay there is recording a meeting"}"#].map(|answer| {
        let (mut c, _) = app.accept().unwrap();
        let mut line = String::new();
        std::io::BufReader::new(&c).read_line(&mut line).unwrap();
        writeln!(c, "{answer}").unwrap();
        line.trim().to_string()
    }));
    let work = Spec { program: "/bin/sh".into(), args: vec!["-c".into(), "read l; echo '{\"type\":\"assistant\"}'; read l".into()], env: vec![], cwd: Some("/tmp".into()) };
    let mut c = laptop.launch(&meta("c:1"), &work).unwrap();
    writeln!(c.stdin, "go").unwrap();
    c.stdin.flush().unwrap();
    let t = Instant::now();
    while laptop.pending_state().unwrap().1.is_empty() { assert!(t.elapsed() < Duration::from_secs(5), "the turn does not show"); std::thread::sleep(Duration::from_millis(50)); }
    // another device than the one whose conversation works: it hears of it all the same, and the app is not asked
    let phone = linked(&paired(&s, "other"), "phone");
    assert_eq!(phone.update_release("0.0.1", false).unwrap(), Updating::Busy(1));
    assert_eq!(phone.update_release("0.0.1", true).unwrap(), Updating::To("9.9.9".into()), "the version the app goes to, not the one asked");
    assert_eq!(phone.update_release("0.0.1", true).unwrap_err(), "Relay there is recording a meeting");
    assert_eq!(calls.join().unwrap(), [r#"{"cmd":"update"}"#; 2]);
    std::fs::remove_dir_all(&tmp).ok();
}

/// A phone of `parent`: the laptop opens a pairing for it, the phone pairs with that line like with any.
fn linked(parent: &Client, tag: &str) -> Client {
    let code = parent.pair_device().unwrap();
    let (host, port) = parent.addr.rsplit_once(':').unwrap();
    let line = relay_remote::proto::PairLine { host: host.into(), port: port.parse().unwrap(), fp: parent.fp.clone(), code, key: None, link: None, ..Default::default() }.format();
    let id = device(tag);
    let (l, _) = client::pair(&line, &id, tag).unwrap();
    Client::new(&l.host, l.port, &l.fp, id)
}

// the stand-in claude is a shell script
#[cfg(unix)]
#[test]
fn start_builds_claude_from_the_laptops_profile() {
    let s = start("start");
    let fake = s.data.join("fake-claude");
    std::fs::write(&fake, "#!/bin/sh\necho \"args $*\" | tr '\\n' ' '; echo\npwd\nwhile IFS= read -r l; do echo \"in $l\"; done\n").unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let laptop = paired(&s, "laptop");
    let phone = linked(&laptop, "phone");

    // nothing to start from before the laptop sent its profile, and only the laptop sends one
    assert!(phone.start("p:1", "Phone", "", "", "", None).err().unwrap().contains("open Relay on the laptop"));
    let profile = serde_json::json!({"opts": {}, "args": ["--add-dir", "/ctx"], "env": [["CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD", "1"]]});
    assert!(phone.profile_put(&profile).unwrap_err().contains("not allowed from a linked device"));
    laptop.profile_put(&profile).unwrap();
    // the vault there is the mirror's: locked until a key opens it
    assert!(phone.start("p:1", "Phone", "", "", "", None).err().unwrap().contains("locked"));
    phone.unlock(&relay_remote::tls::random_key()).unwrap();

    let mut c = phone.start("p:1", "Phone", "", "", "", None).unwrap();
    let args = next(&mut c.frames);
    assert!(args.starts_with("args ") && args.contains("--add-dir /ctx") && args.contains("stream-json"), "{args}");
    assert!(next(&mut c.frames).ends_with("/vault"));
    assert!(next(&mut c.frames).contains("\"initialize\""));
    writeln!(c.stdin, "hi").unwrap();
    c.stdin.flush().unwrap();
    assert_eq!(next(&mut c.frames), "in hi");
    // the laptop sees the conversation its phone started
    assert_eq!(laptop.list().unwrap().iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), ["p:1"]);

    // voice mode's Desk starts bare: no tools, MCP servers, settings or the laptop's arguments, in a folder of its own
    let mut d = phone.start("c:desk-1", "c:desk-1", "", "haiku", "", None).unwrap();
    let args = next(&mut d.frames);
    assert!(args.contains("--tools  --strict-mcp-config --setting-sources") && !args.contains("--add-dir"), "{args}");
    assert!(args.contains("--model haiku") && args.contains("mcp__claude-in-chrome"), "{args}");
    assert!(next(&mut d.frames).ends_with("/desk"));
}

/// A file the phone shares lands in the mirrored vault, where the conversations' agents start: only on a linked device
/// with the mirror open, under a name that cannot leave `Attachments/Shared`, and not past the size limit.
#[test]
fn a_phone_puts_a_shared_file_in_the_vault() {
    let s = start("attach");
    let laptop = paired(&s, "laptop");
    let phone = linked(&laptop, "phone");
    assert!(phone.attach_put("a.txt", b"hi").unwrap_err().contains("locked"));
    phone.unlock(&relay_remote::tls::random_key()).unwrap();
    let path = phone.attach_put("../../evil name?.pdf", b"%PDF").unwrap();
    assert!(path.contains("/vault/Attachments/Shared/") && path.ends_with("-evil_name_.pdf"), "{path}");
    assert_eq!(std::fs::read(&path).unwrap(), b"%PDF");
    assert!(phone.attach_put("", b"x").unwrap().ends_with("-file"));
    assert!(phone.attach_put("big.bin", &vec![0; (20 << 20) + 1]).is_err());
}

/// The laptop's Today for its phone: the Mac publishes and takes the commands queued meanwhile, the phone reads the
/// snapshot (with its age and the results) and queues commands; the phone cannot publish, and a command is checked.
#[test]
fn a_phone_reads_the_macs_today_and_queues_commands() {
    let s = start("today");
    let laptop = paired(&s, "laptop");
    let phone = linked(&laptop, "phone");
    let none = phone.today_get().unwrap();
    assert!(none["snapshot"].is_null() && none["age"].is_null());

    // the server queues the phone's envelope as it is (the Mac checks the signature, relay_remote::share); the test phone
    // has no pairing link to sign with, and says so
    assert!(phone.today_cmd(&serde_json::json!({"id": "x", "kind": "done"})).unwrap_err().contains("pair it again"));
    let queue = |cmd: &serde_json::Value| phone.call(serde_json::json!({"op": "today_cmd", "cmd": cmd})).map(|_| ());
    let cmd = serde_json::json!({"id": "a1", "pk": "00", "ts": 1, "body": "{}", "sig": "00"});
    queue(&cmd).unwrap();
    assert_eq!(phone.today_get().unwrap()["queued"], serde_json::json!(["a1"]));
    assert!(queue(&serde_json::json!({"body": "{}"})).is_err());
    assert!(queue(&serde_json::json!({"id": "big", "body": "x".repeat(20_000)})).unwrap_err().contains("too big"));
    assert!(phone.today_put(&serde_json::json!({}), &[]).unwrap_err().contains("not allowed from a linked device"));

    // the Mac's publish answers with the waiting commands, once
    let snap = serde_json::json!({"days": [], "reminders": [{"id": "r1"}]});
    assert_eq!(laptop.today_put(&snap, &[]).unwrap(), vec![cmd]);
    assert!(laptop.today_put(&snap, &[serde_json::json!({"id": "a1", "ok": true, "text": "done"})]).unwrap().is_empty());
    let got = phone.today_get().unwrap();
    assert_eq!(got["snapshot"], snap);
    assert!(got["age"].as_u64().unwrap() < 5);
    assert_eq!(got["results"][0]["id"], "a1");
    assert!(got["queued"].as_array().unwrap().is_empty());

    // a queue that nobody empties is bounded
    for n in 0..20 { queue(&serde_json::json!({"id": format!("c{n}")})).unwrap(); }
    assert!(queue(&serde_json::json!({"id": "c21"})).unwrap_err().contains("too many"));
}

/// One HTTP request off a connection: its head and its body.
fn read_http(c: &mut std::net::TcpStream) -> (String, String) {
    use std::io::Read;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = c.read(&mut chunk).unwrap_or(0);
        if n == 0 { return (String::new(), String::new()); }
        buf.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&buf).to_string();
        let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
        let len = head.lines().find_map(|h| h.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
        if body.len() >= len { return (head.to_string(), body[..len].to_string()); }
    }
}
/// A stand-in ntfy server: the headers and the body of each POST it gets.
#[cfg(unix)]
fn fake_ntfy() -> (String, std::sync::mpsc::Receiver<(String, String)>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/relay-topic", l.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || for mut c in l.incoming().map_while(Result::ok) {
        let got = read_http(&mut c);
        c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").ok();
        tx.send(got).ok();
    });
    (url, rx)
}

#[cfg(unix)]
#[test]
fn a_waiting_conversation_nobody_follows_goes_to_ntfy() {
    let s = start("notify");
    let fake = s.data.join("fake-claude");
    std::fs::write(&fake, "#!/bin/sh\nwhile IFS= read -r l; do case \"$l\" in\n *initialize*) echo '{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"0b1e2c3d-0000-4000-8000-000000000001\"}';;\n name) echo '{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":[{\"type\":\"text\",\"text\":\"Check the   portal  redirect\"}]}}';;\n ask) echo '{\"type\":\"control_request\",\"request_id\":\"r1\",\"request\":{\"subtype\":\"can_use_tool\",\"tool_name\":\"Bash\"}}';;\n later) sleep 1; echo '{\"type\":\"result\",\"subtype\":\"success\"}';;\nesac; done\n").unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let (url, posts) = fake_ntfy();
    let laptop = paired(&s, "laptop");
    laptop.unlock(&relay_remote::tls::random_key()).unwrap();
    laptop.profile_put(&serde_json::json!({"opts": {}, "args": [], "env": [], "notify": url})).unwrap();

    // a card while the laptop follows the conversation: it sees it, no notification
    let mut c = laptop.start("n:1", "N", "", "", "", None).unwrap();
    assert!(next(&mut c.frames).contains("session_id"));
    // the server saw the session too: a device that comes later (a phone) gets it with the list
    assert_eq!(laptop.list_sessions().unwrap().1.get("n:1").map(String::as_str), Some("0b1e2c3d-0000-4000-8000-000000000001"));
    // and its first message names it, on one line
    writeln!(c.stdin, "name").unwrap();
    c.stdin.flush().unwrap();
    assert!(next(&mut c.frames).contains("\"user\""));
    let t = Instant::now();
    let title = loop {
        let title = laptop.list_named().unwrap().2.remove("n:1");
        if title.is_some() || t.elapsed() > Duration::from_secs(2) { break title; }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(title.as_deref(), Some("Check the portal redirect"));
    writeln!(c.stdin, "ask").unwrap();
    c.stdin.flush().unwrap();
    assert!(next(&mut c.frames).contains("can_use_tool"));
    assert!(posts.recv_timeout(Duration::from_millis(2500)).is_err());

    // the laptop goes mid-turn: the turn's end is a notification, with nothing of the conversation in it
    writeln!(c.stdin, "later").unwrap();
    c.stdin.flush().unwrap();
    drop(c);
    let (head, body) = posts.recv_timeout(Duration::from_secs(8)).expect("a notification");
    assert!(body.starts_with("Claude finished on "), "{body}");
    // tapped on the phone, it opens the conversation: its key, without the device's namespace
    assert!(head.lines().any(|h| h == "Click: relay://conversation/n%3A1"), "{head}");
}

/// Stopping a conversation ends its agent, not its session: the list still carries the session id, so the next message
/// resumes it (a phone has nothing else to resume from).
#[cfg(unix)]
#[test]
fn a_stopped_conversation_keeps_its_session() {
    let s = start("keepsid");
    let fake = s.data.join("fake-claude");
    let log = s.data.join("args.log");
    std::fs::write(&fake, format!("#!/bin/sh\necho \"$@\" >> {}\nwhile IFS= read -r l; do case \"$l\" in\n *initialize*) echo '{{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"0b1e2c3d-0000-4000-8000-000000000002\"}}';;\nesac; done\n", log.display())).unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let laptop = paired(&s, "laptop");
    laptop.unlock(&relay_remote::tls::random_key()).unwrap();
    laptop.profile_put(&serde_json::json!({"opts": {}, "args": [], "env": []})).unwrap();

    let mut c = laptop.start("k:1", "K", "", "", "", None).unwrap();
    assert!(next(&mut c.frames).contains("session_id"));
    let pid = c.agent.id();
    laptop.kill("k:1", pid).unwrap();
    drop(c);
    // the agent is gone, its session and its place in the list are not
    let deadline = Instant::now() + Duration::from_secs(3);
    while !laptop.list().unwrap().is_empty() && Instant::now() < deadline { std::thread::sleep(Duration::from_millis(50)); }
    let (metas, sids) = laptop.list_sessions().unwrap();
    // still listed for the phone, as stopped: pid 0
    assert_eq!(metas.iter().find(|m| m.key == "k:1").map(|m| m.pid), Some(0));
    assert!(laptop.list().unwrap().is_empty());
    let sid = sids.get("k:1").cloned();
    assert_eq!(sid.as_deref(), Some("0b1e2c3d-0000-4000-8000-000000000002"));
    // the next message starts the agent again on it
    let _c = laptop.start("k:1", "K", "", "", "", sid.as_deref()).unwrap();
    let args = std::fs::read_to_string(&log).unwrap();
    assert!(args.lines().last().unwrap().contains("--resume 0b1e2c3d-0000-4000-8000-000000000002"), "{args}");
}

/// A phone's stop interrupts the turn and kills the agent once it ended: a kill alone loses what the turn wrote so far.
#[cfg(unix)]
#[test]
fn a_stop_interrupts_the_turn_before_the_kill() {
    let s = start("interrupts");
    let fake = s.data.join("fake-claude");
    let log = s.data.join("turn.log");
    // the turn's end is logged a moment after the interrupt: a kill in between would lose it
    std::fs::write(&fake, format!("#!/bin/sh\nwhile IFS= read -r l; do case \"$l\" in\n *initialize*) echo '{{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"0b1e2c3d-0000-4000-8000-000000000004\"}}';;\n *'\"interrupt\"'*) sleep 0.3; echo saved >> {0}; echo '{{\"type\":\"result\",\"subtype\":\"error_during_execution\",\"is_error\":true,\"terminal_reason\":\"aborted_streaming\"}}';;\n *'\"user\"'*) echo '{{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":\"half\"}}]}}}}';;\nesac; done\n", log.display())).unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let laptop = paired(&s, "laptop");
    laptop.unlock(&relay_remote::tls::random_key()).unwrap();
    laptop.profile_put(&serde_json::json!({"opts": {}, "args": [], "env": []})).unwrap();
    let mut c = laptop.start("s:1", "S", "", "", "", None).unwrap();
    assert!(next(&mut c.frames).contains("session_id"));
    writeln!(c.stdin, "{}", serde_json::json!({"type": "user", "message": {"role": "user", "content": "go"}})).unwrap();
    c.stdin.flush().unwrap();
    while !next(&mut c.frames).contains("half") {}
    // the server follows the conversation on a connection of its own: until it saw the turn too
    let deadline = Instant::now() + Duration::from_secs(5);
    while !laptop.pending_state().unwrap().1.iter().any(|k| k == "s:1") { assert!(Instant::now() < deadline, "no turn seen"); std::thread::sleep(Duration::from_millis(20)); }
    laptop.kill("s:1", c.agent.id()).unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap_or_default(), "saved\n");
    let deadline = Instant::now() + Duration::from_secs(3);
    while !laptop.list().unwrap().is_empty() { assert!(Instant::now() < deadline, "still runs"); std::thread::sleep(Duration::from_millis(50)); }
}

/// A conversation idle for the grace ends its agent although a device follows it, and goes on, on the same session, with
/// the next message; the diagnostics say what ran.
#[cfg(unix)]
#[test]
fn an_idle_conversation_ends_its_agent_and_resumes() {
    let fake = std::env::temp_dir().join(format!("relay-idle-claude-{}", std::process::id()));
    let log = fake.with_extension("log");
    std::fs::write(&fake, format!("#!/bin/sh\necho \"$@\" >> {}\nwhile IFS= read -r l; do case \"$l\" in\n *initialize*) echo '{{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"0b1e2c3d-0000-4000-8000-000000000003\"}}';;\nesac; done\n", log.display())).unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let s = start_env("idle", 0, vec![("RELAY_BROKER_IDLE_SECS".into(), "2".into()), ("RELAY_CLAUDE".into(), fake.to_string_lossy().into())]);
    let laptop = paired(&s, "laptop");
    laptop.unlock(&relay_remote::tls::random_key()).unwrap();
    laptop.profile_put(&serde_json::json!({"opts": {}, "args": [], "env": []})).unwrap();
    let mut c = laptop.start("i:1", "I", "", "", "", None).unwrap();
    assert!(next(&mut c.frames).contains("session_id"));
    let deadline = Instant::now() + Duration::from_secs(15);
    while !laptop.list().unwrap().is_empty() { assert!(Instant::now() < deadline, "still runs with a follower"); std::thread::sleep(Duration::from_millis(100)); }
    let sid = laptop.list_sessions().unwrap().1.get("i:1").cloned();
    let _c2 = laptop.start("i:1", "I", "", "", "", sid.as_deref()).unwrap();
    let args = std::fs::read_to_string(&log).unwrap();
    assert!(args.lines().last().unwrap().contains("--resume 0b1e2c3d-0000-4000-8000-000000000003"), "{args}");
    let out = bin().arg("diagnostics").env("RELAY_SERVER_DATA", &s.data).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains(" start "), "{out:?}");
    for f in [&fake, &log] { std::fs::remove_file(f).ok(); }
}

/// A Codex conversation here: the laptop's command runs in this server's own bridge, on a folder of the device's own whose
/// sessions are sealed with the rest and whose login is the server's; what waits, the history, the usage and the list say
/// it is Codex; and it goes on after its agent and its working copy are gone.
#[cfg(unix)]
#[test]
fn codex_runs_here_on_the_servers_login_with_sealed_sessions() {
    use agent_core::{AgentProvider, Env, Launch, Turn};
    use serde_json::json;
    let own = std::env::temp_dir().join(format!("relay-e2e-codexhome-{}", std::process::id()));
    std::fs::remove_dir_all(&own).ok();
    std::fs::create_dir_all(&own).unwrap();
    let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake-codex.py");
    let s = start_env("codex", 0, vec![("CODEX_HOME".into(), own.to_string_lossy().into()), ("RELAY_CODEX".into(), fake.into())]);
    let laptop = paired(&s, "laptop");
    let codex = |c: &Client| c.info().unwrap().agents["codex"].clone();
    assert_eq!((codex(&laptop).bin.as_str(), codex(&laptop).version.as_str(), codex(&laptop).signed_in), (fake, "0.179.0", false));

    // as the app builds it: this machine's paths, the laptop's own program in front
    let command = |c: &Client, resume: Option<&str>| {
        let info = c.info().unwrap();
        let (vault, pending) = (format!("{}/vault", info.work), PathBuf::from(&info.pending));
        let env = Env { home: &info.home, vault: &vault, path: &info.path, bin: fake, pending: &pending, grants: &agent_core::NO_GRANTS, opts: &json!({}) };
        let mut cmd = agent_codex::PROVIDER.command(&env, &Launch { key: "c:1", name: "Roof", model: "m0", effort: "", resume, fork: None, turn: None }).unwrap();
        cmd.current_dir(&vault).env("PATH", &info.path);
        Spec { program: "/Applications/Relay.app/Contents/MacOS/relay".into(), ..Spec::of(&cmd) }
    };
    let meta = |key: &str| Meta { provider: "codex".into(), model: "m0".into(), ..meta(key) };
    let refused = |c: &Client| c.launch(&meta("c:1"), &command(c, None)).err().unwrap();
    assert!(refused(&laptop).contains("is locked"), "{}", refused(&laptop));
    let key = relay_remote::tls::random_key();
    laptop.unlock(&key).unwrap();
    assert!(refused(&laptop).contains("Codex is not signed in on "), "{}", refused(&laptop));
    std::fs::write(own.join("auth.json"), "{}").unwrap();
    assert!(codex(&laptop).signed_in, "seen without a restart");

    let turn = |conn: &mut relay_remote::broker::Conn, text: &str, until: &str| {
        writeln!(conn.stdin, "{}", agent_codex::PROVIDER.input(&Turn { text: text.into(), images: vec![], human: true }).unwrap()).unwrap();
        conn.stdin.flush().unwrap();
        loop { let l = next(&mut conn.frames); if l.contains(until) { return l; } }
    };
    let mut conn = laptop.launch_switch(&meta("c:1"), &command(&laptop, None), relay_remote::proto::Switch { auto: true, retry: true }).unwrap();
    assert!(turn(&mut conn, "Fix the roof", "agentMessage").contains("answer to Fix the roof"));
    // a card, answered through the server
    turn(&mut conn, "ask", "requestApproval");
    let card = loop { if let Some(c) = laptop.pending().unwrap().pop() { break c; } std::thread::sleep(Duration::from_millis(50)); };
    assert_eq!((card["provider"].as_str(), card["project"].as_str()), (Some("codex"), Some("c:1")), "{card}");
    laptop.answer(card["id"].as_str().unwrap(), &json!({"behavior": "allow"})).unwrap();
    loop { if next(&mut conn.frames).contains("told ") { break; } }

    let work = PathBuf::from(laptop.info().unwrap().work);
    assert_eq!(std::fs::canonicalize(work.join("codex/auth.json")).unwrap(), std::fs::canonicalize(own.join("auth.json")).unwrap());
    assert!(!own.join("sessions").exists(), "nothing of the device in the server's own folder");
    let sid = "019a0000-aaaa-7000-8000-000000000001";
    let said = |c: &Client| c.history(sid, 0, &format!("{}/vault", c.info().unwrap().work)).unwrap().0.to_string();
    assert!(said(&laptop).contains("Fix the roof"), "{}", said(&laptop));
    let used = laptop.call(json!({"op": "usage", "provider": "codex", "since": 0})).unwrap();
    assert_eq!((used["records"].as_array().unwrap().len(), used["records"][0]["session"].as_str()), (1, Some(sid)), "{used}");
    assert_eq!(laptop.call(json!({"op": "usage", "since": 0})).unwrap()["records"], json!([]), "Claude's own stay apart");

    // refused for its limit: it waits for the reset on the same login, whatever auto-switch says
    turn(&mut conn, "limit", "turn/completed");
    let t = Instant::now();
    let retry = loop {
        let st: serde_json::Value = std::fs::read_to_string(s.data.join("switch.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if st["retries"][0].is_object() { break st["retries"][0].clone(); }
        assert!(t.elapsed() < Duration::from_secs(20), "no retry: {st}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!((retry["account"].as_str(), retry["text"].as_str()), (Some("codex"), Some(agent_core::account::RESUME)), "{retry}");

    // stopped, the server restarted and its working copy gone with the RAM: listed as Codex, and the sealed session goes on
    laptop.kill("c:1", conn.agent.id()).unwrap();
    drop(conn);
    std::thread::sleep(Duration::from_millis(1500)); // a sealing round
    let plain: Vec<PathBuf> = walk(&s.data).into_iter().filter(|f| !f.canonicalize().unwrap().starts_with(work.canonicalize().unwrap().parent().unwrap()) && std::fs::read(f).is_ok_and(|b| b.windows(12).any(|w| w == b"Fix the roof"))).collect();
    assert!(plain.is_empty(), "sealed on disk: {plain:?}");
    let _s = restart(s);
    laptop.unlock(&key).unwrap();
    let (metas, _) = laptop.list_sessions().unwrap();
    assert_eq!(metas.iter().map(|m| (m.provider.as_str(), m.pid)).collect::<Vec<_>>(), [("codex", 0)]);
    let mut conn = laptop.launch(&meta("c:1"), &command(&laptop, Some(sid))).unwrap();
    assert!(turn(&mut conn, "And the gutter", "agentMessage").contains("answer to And the gutter"));
    assert!(said(&laptop).contains("Fix the roof") && said(&laptop).contains("And the gutter"), "{}", said(&laptop));
    laptop.kill("c:1", conn.agent.id()).unwrap();

    // it moves to the laptop and back: only where the same ChatGPT account is signed in, with what was said in both places
    let unsaid = laptop.session_owner("codex");
    assert!(unsaid.as_ref().is_err_and(|e| e.contains("which ChatGPT account")), "a login that does not say whose it is: {unsaid:?}");
    std::fs::write(own.join("auth.json"), "{\"account\": \"ws-1\"}").unwrap();
    assert_eq!(laptop.session_owner("codex").unwrap().as_deref(), Some("ws-1"));
    assert_eq!(laptop.session_owner("claude").unwrap(), None);
    let left = String::from_utf8(laptop.session_get("codex", sid).unwrap()).unwrap();
    assert!(left.contains("And the gutter"), "{left}");
    assert!(laptop.session_get("claude", sid).unwrap_err().contains("no such session"));
    let more = left.clone() + r#"{"timestamp":"2026-12-23T11:00:00.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Said on the laptop"}]}}"# + "\n";
    let vault = format!("{}/vault", laptop.info().unwrap().work);
    assert!(laptop.session_put("codex", "c:1", sid, &vault, b"{}\n").is_err() && said(&laptop).contains("And the gutter"), "what is no thread leaves the one there alone");
    laptop.session_put("codex", "c:1", sid, &vault, more.as_bytes()).unwrap();
    assert!(said(&laptop).contains("Said on the laptop"), "{}", said(&laptop));
    laptop.session_put("codex", "c:moved", sid, &vault, more.as_bytes()).unwrap();
    let agent_of = |key: &str| laptop.list_sessions().unwrap().0.into_iter().find(|m| m.key == key).map(|m| m.provider);
    assert_eq!(agent_of("c:moved").as_deref(), Some("codex"), "it never ran here, and is not Claude Code's");
    laptop.forget("c:moved").unwrap();
    let files = || walk(&PathBuf::from(laptop.info().unwrap().work)).into_iter().filter(|f| f.to_string_lossy().ends_with(&format!("{sid}.jsonl"))).map(|f| f.canonicalize().unwrap()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(files().len(), 1, "over the older copy: {:?}", files());

    // a phone starts one there from the laptop's profile, once that has Codex in it, and goes on with one by its session
    let phone = linked(&laptop, "phone");
    assert!(!codex(&phone).starts);
    laptop.profile_put(&json!({"opts": {}, "args": ["--add-dir", "/ctx"], "env": []})).unwrap();
    assert!(phone.start("p:1", "Phone", "codex", "", "", None).err().unwrap().contains("switch it on in Relay on the laptop"));
    laptop.profile_put(&json!({"opts": {}, "args": ["--add-dir", "/ctx"], "env": [], "agents": {"codex": {"opts": {}, "grants": {}, "models": [{"id": "m0", "label": "M0"}], "efforts": []}}})).unwrap();
    assert_eq!((codex(&phone).starts, codex(&phone).models), (true, vec![agent_core::Choice::new("m0", "M0")]));
    let mut conn = phone.start("p:1", "Phone", "codex", "m0", "", None).unwrap();
    assert!(turn(&mut conn, "From the phone", "agentMessage").contains("answer to From the phone"));
    let at = |key: &str| laptop.list().unwrap().into_iter().find(|m| m.key == key).unwrap();
    assert_eq!((at("p:1").provider.as_str(), at("p:1").model.as_str()), ("codex", "m0"));
    // named wrongly, or not at all (a phone from before): a session goes on with the agent it is of
    let mut conn = phone.start("c:1", "Roof", "claude", "", "", Some(sid)).unwrap();
    assert!(turn(&mut conn, "And the tiles", "agentMessage").contains("answer to And the tiles"));
    assert_eq!(at("c:1").provider, "codex");
    for key in ["p:1", "c:1"] { laptop.kill(key, at(key).pid).unwrap(); }
    std::fs::remove_dir_all(&own).ok();
}

/// Two devices that start one conversation at once end with one agent: the second finds the first's broker.
#[cfg(unix)]
#[test]
fn two_starts_of_one_conversation_run_one_agent() {
    let s = start("twostarts");
    let fake = s.data.join("fake-claude");
    let log = s.data.join("args.log");
    std::fs::write(&fake, format!("#!/bin/sh\necho \"spawn $$ $*\" | tr \"\\n\" \" \" >> {}; echo >> {}\nwhile IFS= read -r l; do :; done\n", log.display(), log.display())).unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let laptop = paired(&s, "laptop");
    laptop.unlock(&relay_remote::tls::random_key()).unwrap();
    laptop.profile_put(&serde_json::json!({"opts": {}, "args": [], "env": []})).unwrap();
    let barrier = std::sync::Barrier::new(8);
    let conns: Vec<_> = std::thread::scope(|sc| {
        let hs: Vec<_> = (0..8).map(|_| sc.spawn(|| { barrier.wait(); laptop.start("k:1", "K", "", "", "", None).unwrap() })).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    std::thread::sleep(Duration::from_millis(300));
    // (the server also runs `claude --version` now and then)
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().filter(|l| l.contains("--input-format")).count(), 1, "one agent, not two");
    assert_eq!(conns[0].agent.id(), conns[1].agent.id());
}

/// Forgetting a conversation stops its agent and takes its session off the list.
#[cfg(unix)]
#[test]
fn a_forgotten_conversation_is_not_listed() {
    let s = start("forget");
    let fake = s.data.join("fake-claude");
    std::fs::write(&fake, "#!/bin/sh\nwhile IFS= read -r l; do case \"$l\" in\n *initialize*) echo '{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"0b1e2c3d-0000-4000-8000-000000000004\"}';;\nesac; done\n").unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let laptop = paired(&s, "laptop");
    laptop.unlock(&relay_remote::tls::random_key()).unwrap();
    laptop.profile_put(&serde_json::json!({"opts": {}, "args": [], "env": []})).unwrap();
    let mut c = laptop.start("f:1", "F", "", "", "", None).unwrap();
    assert!(next(&mut c.frames).contains("session_id"));
    assert!(laptop.list_sessions().unwrap().1.contains_key("f:1"));
    laptop.forget("f:1").unwrap();
    drop(c);
    let deadline = Instant::now() + Duration::from_secs(3);
    while laptop.list_sessions().unwrap().0.iter().any(|m| m.key == "f:1") && Instant::now() < deadline { std::thread::sleep(Duration::from_millis(50)); }
    let (metas, sids) = laptop.list_sessions().unwrap();
    assert!(!metas.iter().any(|m| m.key == "f:1") && !sids.contains_key("f:1"));
    laptop.forget("nobody:1").unwrap(); // unknown: harmless
}

/// A conversation moved from a Mac to the server arrives with its key: the phone lists it and resumes it from the session.
#[cfg(unix)]
#[test]
fn a_moved_conversation_is_listed_with_its_session() {
    let s = start("moved");
    let laptop = paired(&s, "laptop");
    let sid = "0b1e2c3d-0000-4000-8000-000000000003";
    let cwd = s.data.join("proj");
    std::fs::create_dir_all(&cwd).unwrap();
    laptop.session_put("claude", "m:1", sid, cwd.to_str().unwrap(), b"{}\n").unwrap();
    let (metas, sids) = laptop.list_sessions().unwrap();
    assert_eq!(metas.iter().find(|m| m.key == "m:1").map(|m| m.pid), Some(0));
    assert_eq!(sids.get("m:1").map(String::as_str), Some(sid));
}

/// A phone that has a conversation's first messages downloads only the later ones, and all of them when what it has is
/// not the start of the transcript there.
#[cfg(unix)]
#[test]
fn a_phone_reads_only_what_came_since_it_last_read() {
    let s = start("tail");
    let laptop = paired(&s, "laptop");
    laptop.unlock(&relay_remote::tls::random_key()).unwrap();
    let phone = linked(&laptop, "phone");
    assert_eq!(phone.history_key("m:1", None).unwrap_err(), "no such conversation");
    let vault = format!("{}/vault", laptop.info().unwrap().work);
    std::fs::create_dir_all(&vault).unwrap();
    // as Claude files it: under the folder as it resolves (a Mac's temp folder is a link)
    let vault = std::fs::canonicalize(&vault).unwrap().to_string_lossy().into_owned();
    let sid = "0b1e2c3d-0000-4000-8000-000000000005";
    let said = |text: &str| format!("{}\n", serde_json::json!({"type": "user", "message": {"role": "user", "content": text}}));
    laptop.session_put("claude", "m:1", sid, &vault, (said("one") + &said("two")).as_bytes()).unwrap();
    let file = s.data.join("claude/projects").join(agent_claude::slug(&vault)).join(format!("{sid}.jsonl"));
    let read = |have: Option<(&str, u64)>| {
        let v = phone.history_key("m:1", have).unwrap();
        let texts: Vec<String> = v["items"].as_array().unwrap().iter().filter_map(|e| e["text"].as_str().map(String::from)).collect();
        (texts, v["from"].as_u64().unwrap(), v["next"].as_u64().unwrap(), v["sid"].as_str().unwrap().to_string())
    };
    let (texts, from, next, of) = read(None);
    assert_eq!((texts, from, of.as_str()), (vec!["one".to_string(), "two".into()], 0, sid));
    std::fs::write(&file, std::fs::read_to_string(&file).unwrap() + &said("three")).unwrap();
    let (texts, from, end, _) = read(Some((sid, next)));
    assert_eq!((texts, from), (vec!["three".to_string()], next));
    assert_eq!(read(Some((sid, end))).0, Vec::<String>::new(), "nothing new");
    // another session's offset, and one past the end: everything
    for have in [("0b1e2c3d-0000-4000-8000-000000000006", next), (sid, end + 1)] {
        assert_eq!((read(Some(have)).0.len(), read(Some(have)).1), (3, 0), "{have:?}");
    }
}

/// The server follows each conversation: the cards open in it and its running turn are listed with `pending` for a device
/// that follows nothing (a phone), until the turn ends.
#[cfg(unix)]
#[test]
fn the_server_tracks_open_cards_and_running_turns() {
    let s = start("cards");
    let laptop = paired(&s, "laptop");
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    let script = "while IFS= read -r l; do case \"$l\" in\n ask) echo '{\"type\":\"control_request\",\"request_id\":\"r1\",\"request\":{\"subtype\":\"can_use_tool\",\"tool_name\":\"Bash\"}}';;\n work) echo '{\"type\":\"assistant\"}';;\n done) echo '{\"type\":\"result\"}';;\nesac; done";
    let spec = Spec { program: "/bin/sh".into(), args: vec!["-c".into(), script.into()], env: vec![], cwd: Some(tmp) };
    let mut c = laptop.launch(&meta("c:1"), &spec).unwrap();
    let poll = |want: &dyn Fn(&(Vec<serde_json::Value>, Vec<String>)) -> bool| {
        let t = Instant::now();
        loop {
            let got = laptop.pending_state().unwrap();
            if want(&got) || t.elapsed() > Duration::from_secs(3) { break got; }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    writeln!(c.stdin, "ask").unwrap();
    writeln!(c.stdin, "work").unwrap();
    c.stdin.flush().unwrap();
    let (cards, busy) = poll(&|(c, b)| !c.is_empty() && !b.is_empty());
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!((cards[0]["project"].as_str(), cards[0]["tool_name"].as_str()), (Some("c:1"), Some("Bash")));
    assert_eq!(busy, ["c:1"]);
    // the turn ends: no card, not running
    writeln!(c.stdin, "done").unwrap();
    c.stdin.flush().unwrap();
    let (cards, busy) = poll(&|(c, b)| c.is_empty() && b.is_empty());
    assert!(cards.is_empty() && busy.is_empty(), "{cards:?} {busy:?}");
}

/// A worker the laptop starts here goes on without it, also over a restart of the server: it works in a worktree of the
/// server's clone, reports through this server, and its branch is pushed with a PR once the vault is open again. The
/// laptop gets all of that when it asks.
#[cfg(unix)]
#[test]
fn a_worker_goes_on_with_the_laptop_closed() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("relay-e2e-orchrepos-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();
    let at = |p: &str| dir.join(p).to_string_lossy().into_owned();
    let sh = |cmd: &str| { let o = Command::new("sh").args(["-c", cmd]).current_dir(&dir).output().unwrap(); assert!(o.status.success(), "{cmd}: {}", String::from_utf8_lossy(&o.stderr)); String::from_utf8_lossy(&o.stdout).trim().to_string() };
    // "github.com" is a folder here
    let mut env = git_config(&dir, &format!("[url \"file://{}/\"]\n\tinsteadOf = https://github.com/\n", at("hub")));
    let me = "git -c user.name=Test -c user.email=test@example.com";
    sh(&format!("git init -q -b main seed && cd seed && {me} commit -q --allow-empty -m first && cd .. && git clone -q --bare seed hub/acme/shop.git"));
    // the agent: on its brief it commits in the worktree, and reports once the file `go` is there
    std::fs::write(dir.join("claude"), format!(r#"#!/bin/sh
echo "$*" > {0}/args
while IFS= read -r l; do case "$l" in
*'"type":"user"'*)
  echo "$l" >> {0}/said
  echo '{{"type":"assistant","session_id":"11111111-1111-4111-8111-111111111111","message":{{"role":"assistant","content":[{{"type":"text","text":"On it"}}]}}}}'
  cd {0}/repos/shop-relay-* && echo hi > a.txt && git add a.txt && {me} commit -q -m work
  while [ ! -f {0}/go ]; do sleep 0.1; done
  echo '{{"type":"control_request","request_id":"t1","request":{{"subtype":"mcp_message","server_name":"relay-orch","message":{{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{{"name":"report","arguments":{{"status":"done","summary":"Said \"hi\""}}}}}}}}}}' ;;
*t1*) echo "$l" > {0}/answer; echo '{{"type":"result","subtype":"success","result":"Reported","session_id":"11111111-1111-4111-8111-111111111111"}}' ;;
esac; done
"#, at(""))).unwrap();
    std::fs::set_permissions(dir.join("claude"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let (hub, prs) = fake_github("test-token");
    env.extend([("RELAY_CLAUDE", at("claude")), ("RELAY_SERVER_REPOS", at("repos")), ("RELAY_GITHUB_URL", hub.clone()), ("RELAY_GITHUB_API", hub), ("RELAY_GITHUB_CLIENT_ID", "test-client".into())].map(|(k, v)| (k.to_string(), v)));
    let s = start_env("orch", 0, env);
    let laptop = paired(&s, "laptop");
    let phone = linked(&laptop, "phone");
    let until = |what: &str, f: &dyn Fn() -> bool| { let t = Instant::now(); while !f() { assert!(t.elapsed() < Duration::from_secs(20), "{what}"); std::thread::sleep(Duration::from_millis(50)); } };

    let start = json!({"do": "start", "title": "Say hi", "task": "Add a.txt", "project": "Shop", "repo": "acme/shop", "agent": "claude", "model": null, "origin": {"kind": "you", "ref": null}, "destination": "coordinator"});
    assert!(phone.orch(start.clone()).unwrap_err().contains("not allowed from a linked device"));
    assert!(laptop.orch(start.clone()).unwrap_err().contains("locked"));
    let key = relay_remote::tls::random_key();
    laptop.unlock(&key).unwrap();
    laptop.profile_put(&json!({"opts": {}, "args": [], "env": [], "orch": {"max": 3, "repos": {"acme/shop": "Shop"}, "shared": {"files": [], "dirs": []}}})).unwrap();
    laptop.github_login().unwrap();
    until("signed in to GitHub", &|| laptop.github().unwrap().state == "on");

    let w = laptop.orch(start.clone()).unwrap()["workers"][0].clone();
    let name = w["key"].as_str().unwrap().to_string();
    assert_eq!((w["state"].as_str(), w["project"].as_str()), (Some("running"), Some("Shop")));
    let twice = laptop.orch(start).unwrap_err();
    assert!(twice.contains("already working in"), "one writer per repo: {twice}");
    until("the brief", &|| dir.join("said").exists());
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    assert!(args.contains("\"relay-orch\"") && args.contains("a worker of Relay's orchestrator"), "the worker's tools and its role: {args}");
    assert_eq!(laptop.repos().unwrap().len(), 1, "a worktree is no repo of its own");

    // the laptop is closed, and the worker reports while the server restarts
    let go = dir.join("go");
    std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(300)); std::fs::write(go, "").unwrap(); });
    let s = bounce_after(s, Duration::from_millis(1000));
    // the shell makes the file before it writes to it
    until("the tool's answer", &|| std::fs::read_to_string(dir.join("answer")).is_ok_and(|a| a.ends_with('\n')));
    assert!(std::fs::read_to_string(dir.join("answer")).unwrap().contains("Report received"));
    let now = || laptop.orch(json!({"do": "workers"})).unwrap()["workers"][0].clone();
    let w = now();
    assert_eq!((w["state"].as_str(), w["report"]["summary"].as_str()), (Some("done"), Some("Said \"hi\"")));
    assert!(w["pr"].is_null() && w["pr_error"].as_str().unwrap().contains("locked"), "{w}");

    // the laptop is back: the vault opens, and what waited is pushed
    laptop.unlock(&key).unwrap();
    let pr = prs.recv_timeout(Duration::from_secs(20)).expect("a pull request");
    assert_eq!((pr["path"].as_str(), pr["base"].as_str(), pr["title"].as_str(), pr["auth"].as_bool()), (Some("/repos/acme/shop/pulls"), Some("main"), Some("Say hi"), Some(true)));
    assert!(pr["body"].as_str().unwrap().starts_with("Said \"hi\"") && pr["head"] == w["branch"], "{pr}");
    until("the PR on the worker", &|| now()["pr"] == "https://github.com/acme/shop/pull/7");
    assert!(now()["pr_error"].is_null());
    assert_eq!(sh(&format!("git -C hub/acme/shop.git log -1 --format=%s {}", w["branch"].as_str().unwrap())), "work");

    // a message starts its next round, a stop ends it (before it reports: `go` is gone)
    std::fs::remove_file(dir.join("go")).unwrap();
    laptop.orch(json!({"do": "message", "worker": name, "full": "[Relay] More", "text": "More"})).unwrap();
    until("the message", &|| std::fs::read_to_string(dir.join("said")).unwrap().contains("[Relay] More"));
    assert_eq!(laptop.orch(json!({"do": "stop", "worker": name})).unwrap()["workers"][0]["state"], "stopped");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(now()["state"], "stopped", "its process's end changes nothing");
    drop(s);
    std::fs::remove_dir_all(&dir).ok();
}

/// An automation the laptop gave the server fires there on its own, by the laptop's clock, and its result is there when
/// the laptop asks again. After a restart it waits for the vault. Takes up to a minute and a bit: a schedule's minute.
#[cfg(unix)]
#[test]
fn an_automation_fires_with_the_laptop_closed() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("relay-e2e-autosagent-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();
    std::fs::write(dir.join("claude"), format!(r#"#!/bin/sh
echo "$*" >> {0}/args
while IFS= read -r l; do case "$l" in
*'"type":"user"'*) echo "$l" >> {0}/said
  echo '{{"type":"control_request","request_id":"t1","request":{{"subtype":"mcp_message","server_name":"relay-orch","message":{{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{{"name":"report","arguments":{{"status":"done","summary":"Two things"}}}}}}}}}}' ;;
*t1*) echo '{{"type":"result","subtype":"success","result":"Reported","session_id":"22222222-2222-4222-8222-222222222222"}}' ;;
esac; done
"#, dir.display())).unwrap();
    std::fs::set_permissions(dir.join("claude"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let s = start_env("autos", 0, vec![("RELAY_CLAUDE".into(), dir.join("claude").to_string_lossy().into())]);
    let laptop = paired(&s, "laptop");
    // a wall clock of its own, half an hour past every hour elsewhere
    let set = json!({"do": "automations", "zone": [[0, 1800]], "automations": {"Shop": [{"id": "a1", "name": "Triage", "on": true, "prompt": "A secret prompt", "permissions": "edits", "repo": "",
        "trigger": {"kind": "cron", "cron": "* * * * *"}}]}});
    assert!(laptop.orch(set.clone()).unwrap_err().contains("locked"));
    let key = relay_remote::tls::random_key();
    laptop.unlock(&key).unwrap();
    laptop.profile_put(&json!({"opts": {}, "args": [], "env": [], "orch": {"max": 3, "repos": {}, "shared": {"files": [], "dirs": []}}})).unwrap();
    assert!(linked(&laptop, "phone").orch(set.clone()).is_err(), "not from a phone");
    laptop.orch(set).unwrap();
    // the laptop is closed
    let t = Instant::now();
    while !dir.join("said").exists() { assert!(t.elapsed() < Duration::from_secs(90), "it never fired: {}", laptop.orch(json!({"do": "workers", "since": 0})).unwrap()); std::thread::sleep(Duration::from_millis(200)); }
    std::thread::sleep(Duration::from_millis(1500));
    let said = std::fs::read_to_string(dir.join("said")).unwrap();
    assert!(said.contains("Run by Triage") && said.contains("A secret prompt"), "{said}");
    assert!(std::fs::read_to_string(dir.join("args")).unwrap().contains("acceptEdits"), "its own permissions");
    let back = laptop.orch(json!({"do": "workers", "since": 0})).unwrap();
    let (run, w) = (&back["automations"]["a1"]["runs"][0], &back["workers"][0]);
    assert_eq!((run["result"].as_str(), run["summary"].as_str(), run["worker"] == w["key"]), (Some("found"), Some("Two things"), true), "{back}");
    assert_eq!((w["state"].as_str(), w["destination"].as_str()), (Some("done"), Some("waiting")));
    // its title has the laptop's time, not the server's
    let wall = (run["at"].as_i64().unwrap() / 60_000 + 30) % 1440;
    assert_eq!(w["title"].as_str(), Some(format!("Triage · {:02}:{:02}", wall / 60, wall % 60).as_str()));
    // a prompt is the user's own text: not readable in the server's data folder
    let grep = Command::new("grep").args(["-rl", "A secret prompt"]).arg(s.data.join("mirror")).arg(s.data.join("profiles")).output().unwrap();
    assert!(grep.stdout.is_empty(), "{}", String::from_utf8_lossy(&grep.stdout));
    // switched off (taken back), nothing runs any more
    laptop.orch(json!({"do": "automations", "zone": [], "automations": {}})).unwrap();
    assert!(laptop.orch(json!({"do": "run", "id": "a1"})).unwrap_err().contains("no such automation"));
    drop(s);
    std::fs::remove_dir_all(&dir).ok();
}

/// A plain restart of the server process: its brokers (and their agents) go on, as they do when the server is updated.
#[cfg(unix)]
fn bounce(s: Server) -> Server { bounce_after(s, Duration::ZERO) }
/// The same, with the server down for `down` first.
#[cfg(unix)]
fn bounce_after(mut s: Server, down: Duration) -> Server {
    s.child.kill().ok();
    s.child.wait().ok();
    std::thread::sleep(down);
    let port: u16 = serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(s.data.join("serve.json")).unwrap()).unwrap()["port"].as_u64().unwrap() as u16;
    std::fs::remove_file(s.data.join("serve.json")).ok();
    s.child = bin().args(["serve", "--port", &port.to_string(), "--bind", "127.0.0.1"]).env("RELAY_SERVER_DATA", &s.data).env("RELAY_AGENTS_DIR", &s.agents)
        .env("CLAUDE_CONFIG_DIR", s.data.join("claude")).envs(s.env.iter().cloned()).stderr(Stdio::null()).spawn().unwrap();
    let t = Instant::now();
    while !s.data.join("serve.json").exists() { assert!(t.elapsed() < Duration::from_secs(10)); std::thread::sleep(Duration::from_millis(50)); }
    s
}

// The server asks its brokers' hosts for what waits, so a server that starts again knows it at once, without the agent saying anything new.
#[cfg(unix)]
#[test]
fn a_restarted_server_still_lists_the_cards_that_wait() {
    let s = start("restart");
    let laptop = paired(&s, "laptop");
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    let script = "while IFS= read -r l; do case \"$l\" in\n ask) echo '{\"type\":\"assistant\"}'; echo '{\"type\":\"control_request\",\"request_id\":\"r1\",\"request\":{\"subtype\":\"can_use_tool\",\"tool_name\":\"Bash\",\"tool_use_id\":\"toolu_1\"}}';;\nesac; done";
    let spec = Spec { program: "/bin/sh".into(), args: vec!["-c".into(), script.into()], env: vec![], cwd: Some(tmp) };
    let mut c = laptop.launch(&meta("c:1"), &spec).unwrap();
    writeln!(c.stdin, "ask").unwrap();
    c.stdin.flush().unwrap();
    let poll = |laptop: &Client| {
        let t = Instant::now();
        loop {
            let got = laptop.pending_state().unwrap();
            if !got.0.is_empty() || t.elapsed() > Duration::from_secs(10) { break got; }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let id = agent_core::pending::card_id("c:1", "r1");
    let (cards, busy) = poll(&laptop);
    // the id a device derives itself from the conversation's key, not the host's own idea of one
    assert_eq!((cards.len(), cards[0]["id"].as_str(), busy.as_slice()), (1, Some(id.as_str()), ["c:1".to_string()].as_slice()), "{cards:?}");
    drop(c);
    let s = bounce(s);
    let (cards, busy) = poll(&laptop);
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
    assert_eq!((cards.len(), cards[0]["id"].as_str(), cards[0]["tool_name"].as_str()), (1, Some(id.as_str()), Some("Bash")), "{cards:?}");
    assert_eq!(busy, ["c:1"]);
}

/// A conversation whose agent, once told "ask", raises a permission request after `delay` seconds (and, with `then`, ends its turn `then` seconds later).
#[cfg(unix)]
fn asking(laptop: &Client, delay: u32, then: u32) -> relay_remote::broker::Conn {
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    let script = format!("while IFS= read -r l; do case \"$l\" in\n ask) (sleep {delay}; echo '{{\"type\":\"control_request\",\"request_id\":\"r1\",\"request\":{{\"subtype\":\"can_use_tool\",\"tool_name\":\"Bash\",\"tool_use_id\":\"toolu_1\"}}}}'; if [ {then} -gt 0 ]; then sleep {then}; echo '{{\"type\":\"result\",\"subtype\":\"success\"}}'; fi) &;;\nesac; done");
    let mut c = laptop.launch(&meta("c:1"), &Spec { program: "/bin/sh".into(), args: vec!["-c".into(), script], env: vec![], cwd: Some(tmp) }).unwrap();
    writeln!(c.stdin, "ask").unwrap();
    c.stdin.flush().unwrap();
    c
}

// A card raised while the server is down is in the host's state when it comes back: it is pushed then, with no new output from the agent.
#[cfg(unix)]
#[test]
fn a_card_raised_while_the_server_was_down_is_pushed_when_it_returns() {
    let s = start("pushdown");
    let (url, posts) = fake_ntfy();
    let laptop = paired(&s, "laptop");
    laptop.unlock(&relay_remote::tls::random_key()).unwrap();
    laptop.profile_put(&serde_json::json!({"opts": {}, "args": [], "env": [], "notify": url})).unwrap();
    drop(asking(&laptop, 2, 0));
    // the server hands "ask" on to the agent before it goes
    std::thread::sleep(Duration::from_millis(500));
    let s = bounce_after(s, Duration::from_secs(4));
    let (_, body) = posts.recv_timeout(Duration::from_secs(8)).expect("a push for the card that came while the server was down");
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
    assert!(body.starts_with("Claude is waiting for your answer on "), "{body}");
}

// A card pushed before the restart is not pushed again: the next push is the turn's end, which comes after the restart.
#[cfg(unix)]
#[test]
fn a_card_pushed_before_a_restart_is_not_pushed_again() {
    let s = start("pushonce");
    let (url, posts) = fake_ntfy();
    let laptop = paired(&s, "laptop");
    laptop.unlock(&relay_remote::tls::random_key()).unwrap();
    laptop.profile_put(&serde_json::json!({"opts": {}, "args": [], "env": [], "notify": url})).unwrap();
    drop(asking(&laptop, 1, 8));
    let (_, body) = posts.recv_timeout(Duration::from_secs(6)).expect("a push for the card");
    assert!(body.starts_with("Claude is waiting for your answer on "), "{body}");
    let s = bounce(s);
    let (_, body) = posts.recv_timeout(Duration::from_secs(12)).expect("a push for the turn's end");
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
    assert!(body.starts_with("Claude finished on "), "the card again: {body}");
}

/// A device that follows a conversation with the numbered protocol through the server's relay, as the phone does.
#[cfg(unix)]
struct Numbered { shared: bool, sub: relay_protocol::Subscriber, r: std::io::BufReader<client::HostReader>, w: client::HostWriter, got: Vec<relay_protocol::Update>, done: Vec<(String, relay_protocol::Outcome)>, resets: usize }
#[cfg(unix)]
impl Numbered {
    fn open(c: &Client, key: &str) -> Numbered { Numbered::open_as(c, key, false) }
    /// `shared`: a conversation of the laptop's Mac, followed through the Mac as its phone does, with its own device id there
    fn open_as(c: &Client, key: &str, shared: bool) -> Numbered {
        let (r, w) = Numbered::dial(c, key, shared);
        let device = if shared { c.phone_device().unwrap() } else { "phone".into() };
        let mut n = Numbered { shared, sub: relay_protocol::Subscriber::new(&device, false, 1), r, w, got: vec![], done: vec![], resets: 0 };
        n.hello();
        // a command before the state has no epoch to carry and is rejected
        n.until(|n| !n.got.is_empty());
        n
    }
    fn dial(c: &Client, key: &str, shared: bool) -> (std::io::BufReader<client::HostReader>, client::HostWriter) {
        match if shared { c.attach_shared_host(key) } else { c.attach_host(key) }.unwrap() { client::Host::Numbered { r, w, .. } => (r, w), _ => panic!("no numbered broker") }
    }
    fn hello(&mut self) { for f in self.sub.connect() { self.send(&f); } }
    fn send(&mut self, f: &relay_protocol::Frame) { writeln!(self.w, "{}", f.encode()).unwrap(); }
    /// the connection ends, the subscriber stays
    fn drop_connection(&mut self) { self.w.shutdown(); }
    fn reconnect(&mut self, c: &Client, key: &str) {
        (self.r, self.w) = Numbered::dial(c, key, self.shared);
        (self.got, self.resets) = (vec![], 0);
        self.hello();
    }
    fn command(&mut self, kind: &str, body: serde_json::Value, connected: bool) -> String {
        let (id, f) = self.sub.command(kind, body);
        if connected { self.send(&f); }
        id
    }
    /// frames are read, answered and kept until `f` is true of what came
    fn until(&mut self, f: impl Fn(&Numbered) -> bool) {
        while !f(self) {
            let mut l = String::new();
            assert!(self.r.read_line(&mut l).unwrap() > 0, "the connection ended");
            let frame = relay_protocol::Frame::decode(l.trim_end()).unwrap();
            if matches!(frame, relay_protocol::Frame::Reset { .. }) { self.resets += 1; }
            let step = self.sub.receive(frame);
            // an ack to a stream that has just ended (its last event an exit) cannot go out, as for any client
            for r in &step.reply { writeln!(self.w, "{}", r.encode()).ok(); }
            self.got.extend(step.update);
            self.done.extend(step.done);
        }
    }
    fn applied(&mut self, id: &str) {
        self.until(|n| n.done.iter().any(|(i, _)| i == id));
        assert_eq!(self.done.iter().find(|(i, _)| i == id).unwrap().1, relay_protocol::Outcome::Applied);
    }
    /// the first card of the state the host last said
    fn card(&mut self) -> String {
        self.until(|n| n.got.iter().any(|u| matches!(u, relay_protocol::Update::Event(_, e) if e["state"]["cards"][0]["id"].is_string())));
        self.got.iter().find_map(|u| match u { relay_protocol::Update::Event(_, e) => e["state"]["cards"][0]["id"].as_str().map(String::from), _ => None }).unwrap()
    }
}

/// The agent logs each control response it gets; `sync` answers once everything before it is done.
#[cfg(unix)]
fn answering(laptop: &Client, log: &std::path::Path) -> relay_remote::broker::Conn { answering_as(laptop, "c:1", log) }
/// `answering` for conversation `key`; `flood` makes it say 12 MB at once.
#[cfg(unix)]
fn answering_as(laptop: &Client, key: &str, log: &std::path::Path) -> relay_remote::broker::Conn {
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    let script = format!("while IFS= read -r l; do case \"$l\" in\n flood) yes '{{\"type\":\"assistant\",\"pad\":\"yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy\"}}' | head -n 100000;;\n ask) echo '{{\"type\":\"control_request\",\"request_id\":\"r1\",\"request\":{{\"subtype\":\"can_use_tool\",\"tool_name\":\"Bash\",\"tool_use_id\":\"toolu_1\"}}}}';;\n say) echo '{{\"type\":\"assistant\"}}';;\n sync) echo '{{\"type\":\"system\",\"subtype\":\"synced\"}}';;\n *control_response*) echo \"$l\" >> {};;\nesac; done", log.display());
    laptop.launch(&meta(key), &Spec { program: "/bin/sh".into(), args: vec!["-c".into(), script], env: vec![], cwd: Some(tmp) }).unwrap()
}

// A phone follows a conversation through the server with the numbered protocol: the state first, a card the agent raises
// in the events, its answer a command that is applied once.
#[cfg(unix)]
#[test]
fn a_numbered_subscriber_answers_a_card_through_the_server() {
    use relay_protocol::{Outcome, Update};
    let s = start("numbered");
    let laptop = paired(&s, "laptop");
    let log = s.data.join("responses.log");
    let _c = answering(&laptop, &log);
    let mut n = Numbered::open(&laptop, "c:1");
    assert!(matches!(&n.got[0], Update::State(st) if st["cards"] == serde_json::json!([]) && st["turn"] == "idle"), "{:?}", n.got);
    let ask = n.command("input", serde_json::json!({"line": "ask"}), true);
    n.applied(&ask);
    let id = n.card();
    let decision = serde_json::json!({"behavior": "allow"});
    let a = n.command("answer", serde_json::json!({"id": id, "decision": decision}), true);
    n.applied(&a);
    // a second answer to the card is too late
    let b = n.command("answer", serde_json::json!({"id": id, "decision": decision}), true);
    n.until(|n| n.done.iter().any(|(i, _)| *i == b));
    assert_eq!(n.done.iter().find(|(i, _)| *i == b).unwrap().1, Outcome::Rejected("answered already".into()));
    let sync = n.command("input", serde_json::json!({"line": "sync"}), true);
    n.applied(&sync);
    n.until(|n| n.got.iter().any(|u| matches!(u, Update::Event(_, e) if e["out"].as_str().is_some_and(|o| o.contains("synced")))));
    let written = std::fs::read_to_string(&log).unwrap();
    assert_eq!(written.lines().count(), 1, "{written}");
    assert!(written.contains("\"request_id\":\"r1\""), "{written}");
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
}

// A connection that drops and comes back with the same subscriber gets what it missed, nothing twice and no new state.
#[cfg(unix)]
#[test]
fn a_numbered_subscriber_resumes_with_what_it_missed() {
    use relay_protocol::Update;
    let s = start("numresume");
    let laptop = paired(&s, "laptop");
    let mut c = answering(&laptop, &s.data.join("responses.log"));
    let mut n = Numbered::open(&laptop, "c:1");
    let say = n.command("input", serde_json::json!({"line": "say"}), true);
    n.applied(&say);
    n.until(|n| n.got.iter().any(|u| matches!(u, Update::Event(1, _))));
    n.drop_connection();
    writeln!(c.stdin, "say\nsay\nsync").unwrap();
    c.stdin.flush().unwrap();
    while next(&mut c.frames) != "{\"type\":\"system\",\"subtype\":\"synced\"}" {}
    n.reconnect(&laptop, "c:1");
    n.until(|n| n.sub.cursor() == 4);
    let seqs: Vec<u64> = n.got.iter().map(|u| match u { Update::Event(s, _) => *s, Update::State(_) => 0 }).collect();
    assert_eq!((seqs, n.resets), (vec![2, 3, 4], 0));
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
}

// An answer given while the connection was down waits in the subscriber's outbox and is applied, once, when it is back.
#[cfg(unix)]
#[test]
fn an_answer_given_while_disconnected_is_applied_after_the_reconnect() {
    let s = start("numoutbox");
    let laptop = paired(&s, "laptop");
    let log = s.data.join("responses.log");
    let _c = answering(&laptop, &log);
    let mut n = Numbered::open(&laptop, "c:1");
    let ask = n.command("input", serde_json::json!({"line": "ask"}), true);
    n.applied(&ask);
    let id = n.card();
    n.drop_connection();
    let a = n.command("answer", serde_json::json!({"id": id, "decision": {"behavior": "allow"}}), false);
    assert_eq!(n.sub.pending(), 1);
    n.reconnect(&laptop, "c:1");
    n.applied(&a);
    assert_eq!(n.sub.pending(), 0);
    let sync = n.command("input", serde_json::json!({"line": "sync"}), true);
    n.applied(&sync);
    n.until(|n| n.got.iter().any(|u| matches!(u, relay_protocol::Update::Event(_, e) if e["out"].as_str().is_some_and(|o| o.contains("synced")))));
    let written = std::fs::read_to_string(&log).unwrap();
    assert_eq!(written.lines().count(), 1, "{written}");
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
}

#[test]
fn a_linked_device_shares_its_devices_conversations_and_nothing_more() {
    let s = start("link");
    let laptop = paired(&s, "laptop");
    let other = paired(&s, "other");
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    let mut conn = laptop.launch(&meta("c:1"), &spec(&tmp)).unwrap();
    writeln!(conn.stdin, "one").unwrap();
    conn.stdin.flush().unwrap();
    assert_eq!(next(&mut conn.frames), "got one");
    drop(conn);

    let phone = linked(&laptop, "phone");

    // it sees the laptop's conversation; the other device's walls still stand
    assert_eq!(phone.list().unwrap().iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), ["c:1"]);
    assert!(other.list().unwrap().is_empty());

    // both follow it at once: what either sends, both see, and neither takes it from the other
    let mut lap = laptop.attach("c:1").unwrap().unwrap();
    assert_eq!(lap.backlog, 0);
    let mut ph = phone.attach("c:1").unwrap().unwrap();
    // what came before it joined ("got one") the laptop already had, so it is gone: a phone reads that from `history`
    assert_eq!(ph.backlog, 0);
    writeln!(ph.stdin, "two").unwrap();
    ph.stdin.flush().unwrap();
    assert_eq!(next(&mut ph.frames), "got two");
    assert_eq!(next(&mut lap.frames), "got two");
    writeln!(lap.stdin, "three").unwrap();
    lap.stdin.flush().unwrap();
    assert_eq!(next(&mut lap.frames), "got three");
    assert_eq!(next(&mut ph.frames), "got three");

    // the laptop away while the phone goes on: it gets exactly what it missed, the phone keeps its stream
    drop(lap);
    std::thread::sleep(Duration::from_millis(200));
    writeln!(ph.stdin, "four").unwrap();
    ph.stdin.flush().unwrap();
    assert_eq!(next(&mut ph.frames), "got four");
    let mut lap = laptop.attach("c:1").unwrap().unwrap();
    assert_eq!(lap.backlog, 1);
    assert_eq!(next(&mut lap.frames), "got four");
    writeln!(lap.stdin, "five").unwrap();
    lap.stdin.flush().unwrap();
    assert_eq!(next(&mut ph.frames), "got five");
    drop((lap, ph));

    // conversations only: not the mirror, not the server, no further devices
    for e in [phone.wipe().err(), phone.pair_device().err(), phone.update("0", b"x", None).err()] { assert!(e.unwrap().contains("not allowed from a linked device")); }
    // nor a program of its own choice, on a connection and on a stream of its session
    let sh = || (meta("p:9"), spec(&tmp));
    assert!(phone.launch(&sh().0, &sh().1).err().unwrap().contains("not allowed from a linked device"));
    assert!(phone.launch_host(&sh().0, &sh().1, Default::default()).err().unwrap().contains("not allowed from a linked device"));
    assert!(phone.session_streams().is_some(), "that one went over the session");
    let out = bin().args(["clients"]).env("RELAY_SERVER_DATA", &s.data).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("linked to laptop"));

    // the laptop's mirror: locked after a restart, the phone opens it with the key from its pairing line, for both
    let key = relay_remote::tls::random_key();
    laptop.unlock(&key).unwrap();
    let s = restart(s);
    assert!(!phone.info().unwrap().mirror_open);
    assert!(phone.unlock(&relay_remote::tls::random_key()).unwrap_err().contains("another key"));
    phone.unlock(&key).unwrap();
    assert!(laptop.info().unwrap().mirror_open);

    // the laptop goes, its phone with it
    let out = bin().args(["revoke", "laptop"]).env("RELAY_SERVER_DATA", &s.data).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("Revoked phone"));
    assert!(phone.info().is_err());
    assert!(other.info().is_ok());
}

/// Two connected ends: a socket pair, on Windows (no socket pairs there) a loopback TCP connection.
#[cfg(unix)]
fn pair() -> std::io::Result<(std::os::unix::net::UnixStream, std::os::unix::net::UnixStream)> { std::os::unix::net::UnixStream::pair() }
#[cfg(windows)]
fn pair() -> std::io::Result<(std::net::TcpStream, std::net::TcpStream)> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")?;
    let a = std::net::TcpStream::connect(l.local_addr()?)?;
    Ok((a, l.accept()?.0))
}

/// The laptop's own Mac in the share tests: one stand-in agent per attach that answers `got <line>`, the phones it
/// trusts, and what was stopped and closed.
struct Mac { shared: Vec<String>, sent: String, phones: std::sync::Mutex<relay_remote::share::Phones>, killed: std::sync::Mutex<Vec<String>>, closed: std::sync::Mutex<Vec<String>> }
impl relay_remote::share::Local for Mac {
    fn shared(&self, key: &str) -> bool { self.shared.iter().any(|k| k == key) }
    fn attach(&self, _key: &str) -> Result<relay_remote::broker::Conn, String> {
        let (a, b) = pair().map_err(|e| e.to_string())?;
        std::thread::spawn(move || {
            let mut out = b.try_clone().unwrap();
            for l in std::io::BufReader::new(b).lines().map_while(Result::ok) { if writeln!(out, "o got {l}").is_err() { break; } }
        });
        Ok(relay_remote::broker::Conn { agent: 42.into(), stdin: Box::new(a.try_clone().unwrap()), frames: Box::new(std::io::BufReader::new(a)), backlog: 0 })
    }
    fn kill(&self, key: &str, pid: u32) -> Result<(), String> {
        if pid != 42 { return Err("not that conversation's agent".into()); }
        self.killed.lock().unwrap().push(key.into());
        Ok(())
    }
    fn close(&self, key: &str) -> Result<(), String> { self.closed.lock().unwrap().push(key.into()); Ok(()) }
    fn history(&self, key: &str, _: &serde_json::Value) -> Result<serde_json::Value, String> { Ok(serde_json::json!({"items": [format!("said in {key}"), {"type": "sent_files", "id": "s", "files": [self.sent]}], "next": 7})) }
    fn admit(&self, pk: &str, proof: &str) -> bool { self.phones.lock().unwrap().admit(pk, proof) }
    fn work(&self, cmd: &serde_json::Value) -> Result<serde_json::Value, String> {
        if cmd["op"] == "merge" { return Err("checks are not green".into()); }
        Ok(serde_json::json!({"did": cmd["op"]}))
    }
}

/// The laptop's Mac with a real broker behind its shared conversation: `host` gives the numbered protocol of the broker at
/// `sock`; everything else is `Mac`'s.
#[cfg(unix)]
struct HostedMac { inner: Mac, sock: PathBuf }
#[cfg(unix)]
impl relay_remote::share::Local for HostedMac {
    fn shared(&self, key: &str) -> bool { self.inner.shared(key) }
    fn attach(&self, key: &str) -> Result<relay_remote::broker::Conn, String> { self.inner.attach(key) }
    fn host(&self, _: &str) -> Result<Option<(u32, relay_remote::sock::UnixStream)>, String> { Ok(match relay_remote::broker::greet_at(&self.sock) { Ok(relay_remote::broker::Greeted::Numbered(pid, s)) => Some((pid, s)), _ => None }) }
    fn kill(&self, key: &str, pid: u32) -> Result<(), String> { self.inner.kill(key, pid) }
    fn close(&self, key: &str) -> Result<(), String> { self.inner.close(key) }
    fn history(&self, key: &str, req: &serde_json::Value) -> Result<serde_json::Value, String> { self.inner.history(key, req) }
    fn admit(&self, pk: &str, proof: &str) -> bool { self.inner.admit(pk, proof) }
}

/// The Mac offers `convs` for its phones and serves what they ask, as src-tauri's `hold` does.
fn offering(laptop: &Client, convs: &serde_json::Value, mac: std::sync::Arc<dyn relay_remote::share::Local>) -> relay_remote::tls::Writer {
    let (r, offer) = laptop.share(convs).unwrap();
    let lap = laptop.clone();
    std::thread::spawn(move || for l in r.lines().map_while(Result::ok) {
        let token = serde_json::from_str::<serde_json::Value>(&l).unwrap()["open"].as_str().unwrap().to_string();
        let (lap, m) = (lap.clone(), mac.clone());
        std::thread::spawn(move || { let (r, w) = lap.share_open(&token).unwrap(); relay_remote::share::serve(r, w, m).ok(); });
    });
    offer
}
fn shared_mac(shared: &[&str], links: Vec<String>) -> Mac {
    Mac { shared: shared.iter().map(|k| k.to_string()).collect(), sent: String::new(), phones: std::sync::Mutex::new(relay_remote::share::Phones { keys: vec![], links }), killed: Default::default(), closed: Default::default() }
}

// Two phones follow a conversation shared from the Mac through the server and the Mac, each with its own device on the
// Mac's host: the frames are the phone's own signed ones, an answer is applied once, a second answer from the other phone
// is refused, and a phone that comes back gets what it missed from its own cursor.
#[cfg(unix)]
#[test]
fn two_phones_follow_a_shared_conversation_through_the_macs_host_each_with_its_own_cursor() {
    use relay_protocol::{Outcome, Update};
    let s = start("sharehost");
    let laptop = paired(&s, "laptop");
    let (l1, l2) = (relay_remote::tls::random_key(), relay_remote::tls::random_key());
    let (p1, p2) = (linked(&laptop, "p1").with_link(Some(l1.clone())), linked(&laptop, "p2").with_link(Some(l2.clone())));
    let log = s.data.join("responses.log");
    let b = answering_broker(&s, &log);
    let mac = std::sync::Arc::new(HostedMac { inner: shared_mac(&["c:mac"], vec![l1, l2]), sock: b.sock.clone() });
    let offer = offering(&laptop, &serde_json::json!([{"key": "c:mac", "title": "", "provider": "claude"}, {"key": "c:unshared", "title": "", "provider": "claude"}]), mac.clone());

    assert_ne!(p1.phone_device().unwrap(), p2.phone_device().unwrap());
    let mut a = Numbered::open_as(&p1, "c:mac", true);
    let mut c = Numbered::open_as(&p2, "c:mac", true);
    assert!(matches!(&a.got[0], Update::State(st) if st["turn"] == "idle"), "{:?}", a.got);
    let ask = a.command("input", serde_json::json!({"line": "ask"}), true);
    a.applied(&ask);
    let id = a.card();
    assert_eq!(c.card(), id, "the other phone sees the same card");
    let decision = serde_json::json!({"behavior": "allow"});
    let first = a.command("answer", serde_json::json!({"id": id, "decision": decision}), true);
    a.applied(&first);
    // the other phone's answer comes too late
    let second = c.command("answer", serde_json::json!({"id": id, "decision": decision}), true);
    c.until(|n| n.done.iter().any(|(i, _)| *i == second));
    assert_eq!(c.done.iter().find(|(i, _)| *i == second).unwrap().1, Outcome::Rejected("answered already".into()));
    let sync = a.command("input", serde_json::json!({"line": "sync"}), true);
    a.applied(&sync);
    a.until(|n| n.got.iter().any(|u| matches!(u, Update::Event(_, e) if e["out"].as_str().is_some_and(|o| o.contains("synced")))));
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1, "the agent got the answer once");

    // one phone away while the other goes on: each has its own cursor, so it gets exactly what it missed, no new state
    c.drop_connection();
    let cursor = c.sub.cursor();
    for _ in 0..2 { let say = a.command("input", serde_json::json!({"line": "say"}), true); a.applied(&say); }
    let at = a.sub.cursor();
    c.reconnect(&p2, "c:mac");
    c.until(|n| n.sub.cursor() >= at);
    let seqs: Vec<u64> = c.got.iter().map(|u| match u { Update::Event(s, _) => *s, Update::State(_) => 0 }).collect();
    assert_eq!(c.resets, 0);
    assert!(seqs.first() == Some(&(cursor + 1)) && !seqs.contains(&0), "{seqs:?} after {cursor}");

    // a phone the Mac never paired, and the old way for a phone that does not ask for the numbered protocol
    let stranger = linked(&laptop, "p3").with_link(Some(relay_remote::tls::random_key()));
    assert!(stranger.attach_shared_host("c:mac").err().unwrap().contains("not a phone this Mac paired"));
    assert!(matches!(linked(&laptop, "p4").attach_shared_host("c:mac"), Err(e) if e.contains("pair it again")));
    let mut old = p1.attach("c:mac").unwrap().expect("the line protocol still works");
    writeln!(old.stdin, "hello").unwrap();
    old.stdin.flush().unwrap();
    assert_eq!(next(&mut old.frames), "got hello");
    // what the Mac does not share is not reachable this way either
    assert!(p1.attach_shared_host("c:unshared").err().unwrap().contains("not shared"));
    offer.shutdown();
    drop(b);
}

// The fallbacks: a Mac that does not speak the protocol, a Mac whose conversation has no broker that does, and a broker
// that closes on the first frame all leave the phone following by lines.
#[cfg(unix)]
#[test]
fn a_phone_follows_by_lines_when_the_mac_or_its_broker_does_not_speak_the_numbered_protocol() {
    use relay_remote::share::Phones;
    let s = start("sharefallback");
    let laptop = paired(&s, "laptop");
    let link = relay_remote::tls::random_key();
    let phone = linked(&laptop, "phone").with_link(Some(link.clone()));
    let convs = serde_json::json!([{"key": "c:mac", "title": "", "provider": "claude"}]);

    // a Mac without a broker that greets `p <pid> ?`: `! old`, nothing consumed
    let offer = offering(&laptop, &convs, std::sync::Arc::new(shared_mac(&["c:mac"], vec![link.clone()])));
    assert!(matches!(phone.attach_shared_host("c:mac"), Ok(client::Host::Old)));
    let mut c = phone.attach("c:mac").unwrap().expect("by lines");
    writeln!(c.stdin, "hi").unwrap();
    c.stdin.flush().unwrap();
    assert_eq!(next(&mut c.frames), "got hi");
    offer.shutdown();

    // a Mac from before this protocol: its challenge does not say it forwards it, so the phone does not ask
    let laptop2 = paired(&s, "laptop2");
    let phone2 = linked(&laptop2, "phone2").with_link(Some(link.clone()));
    let (r, offer2) = laptop2.share(&convs).unwrap();
    let lap = laptop2.clone();
    std::thread::spawn(move || for l in r.lines().map_while(Result::ok) {
        let token = serde_json::from_str::<serde_json::Value>(&l).unwrap()["open"].as_str().unwrap().to_string();
        let lap = lap.clone();
        std::thread::spawn(move || {
            let (mut r, mut w) = lap.share_open(&token).unwrap();
            relay_remote::proto::read_json(&mut r, relay_remote::proto::MAX_LINE).unwrap();
            relay_remote::proto::write_json(&mut w, &serde_json::json!({"challenge": "abc"})).unwrap();
            // nothing else is said: a phone that asked for the numbered protocol here would have sent a signed request
            let got = relay_remote::proto::read_json(&mut r, relay_remote::proto::MAX_LINE);
            assert!(got.is_err(), "the phone asked an old Mac for the numbered protocol: {got:?}");
        });
    });
    assert!(matches!(phone2.attach_shared_host("c:mac"), Ok(client::Host::Old)));
    offer2.shutdown();

    // a broker from before the numbered protocol: it greets as the new ones do and closes on the hello it does not know
    let sock = s.data.join("old-broker.sock");
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    std::thread::spawn(move || for c in listener.incoming() {
        let mut c = c.unwrap();
        writeln!(c, "p 7 ?").unwrap();
        let mut l = String::new();
        std::io::BufReader::new(c.try_clone().unwrap()).read_line(&mut l).ok();
        // closed: dropped here
    });
    let laptop3 = paired(&s, "laptop3");
    let phone3 = linked(&laptop3, "phone3").with_link(Some(link.clone()));
    let mac = std::sync::Arc::new(HostedMac { inner: Mac { phones: std::sync::Mutex::new(Phones { keys: vec![], links: vec![link] }), ..shared_mac(&["c:mac"], vec![]) }, sock });
    let offer3 = offering(&laptop3, &convs, mac);
    let client::Host::Numbered { pid, mut r, mut w } = phone3.attach_shared_host("c:mac").unwrap() else { panic!("the Mac forwards it") };
    assert_eq!(pid, 7);
    let sub = relay_protocol::Subscriber::new(&phone3.phone_device().unwrap(), false, 1);
    for f in sub.connect() { writeln!(w, "{}", f.encode()).unwrap(); }
    let mut l = String::new();
    assert_eq!(r.read_line(&mut l).unwrap(), 0, "the broker closed, so does the Mac's connection: `Link::open` says Old");
    offer3.shutdown();
}

/// The agent of the host tests: `say`, `ask` (a permission request), `sync`, and it logs the control responses it gets.
#[cfg(unix)]
struct Broker { child: Child, sock: PathBuf }
#[cfg(unix)]
impl Drop for Broker { fn drop(&mut self) { self.child.kill().ok(); self.child.wait().ok(); std::fs::remove_file(&self.sock).ok(); } }
#[cfg(unix)]
fn answering_broker(s: &Server, log: &std::path::Path) -> Broker {
    let sock = s.data.join("mac-broker.sock");
    let script = format!("while IFS= read -r l; do case \"$l\" in\n ask) echo '{{\"type\":\"control_request\",\"request_id\":\"r1\",\"request\":{{\"subtype\":\"can_use_tool\",\"tool_name\":\"Bash\",\"tool_use_id\":\"toolu_1\"}}}}';;\n say) echo '{{\"type\":\"assistant\"}}';;\n sync) echo '{{\"type\":\"system\",\"subtype\":\"synced\"}}';;\n *control_response*) echo \"$l\" >> {};;\nesac; done", log.display());
    let spec = serde_json::json!({"program": "/bin/sh", "args": ["-c", script], "env": [], "cwd": null}).to_string();
    let child = Command::new(env!("CARGO_BIN_EXE_relay-server")).arg("--broker").arg(&sock).arg(spec).stdin(Stdio::null()).spawn().unwrap();
    for _ in 0..100 { if sock.exists() { break; } std::thread::sleep(Duration::from_millis(50)); }
    Broker { child, sock }
}

/// The board pipelines on the laptop's Mac reach its phone as a snapshot the server keeps (the phone reads it and only
/// asks again for a newer one), and a phone's commands for them go to the Mac signed, never to the server's own code.
#[test]
fn a_phone_reads_the_pipeline_snapshot_and_commands_it_through_the_mac() {
    use relay_remote::share::{self, Phones};
    let s = start("work");
    let laptop = paired(&s, "laptop");
    let link = relay_remote::tls::random_key();
    let phone = linked(&laptop, "phone").with_link(Some(link.clone()));

    // nothing put yet; only the laptop puts, the phone reads
    assert_eq!(phone.work_get(0).unwrap()["work"], serde_json::Value::Null);
    assert!(phone.work_put("{}").unwrap_err().contains("not allowed from a linked device"));
    assert!(laptop.work_put("not json").is_err());
    assert!(laptop.work_put("[1]").is_err());
    assert!(laptop.work_put(&format!("{{\"x\": \"{}\"}}", "a".repeat(2 << 20))).is_err(), "past the size limit");
    laptop.work_put(r#"{"projects": [{"name": "Orchard"}]}"#).unwrap();
    let got = phone.work_get(0).unwrap();
    assert_eq!(got["work"]["projects"][0]["name"], "Orchard");
    // the revision it has: nothing again until the Mac puts a new one
    let rev = got["rev"].as_u64().unwrap();
    assert!(phone.work_get(rev).unwrap().get("work").is_none());
    std::thread::sleep(Duration::from_millis(5));
    laptop.work_put(r#"{"projects": []}"#).unwrap();
    assert_eq!(phone.work_get(rev).unwrap()["work"]["projects"], serde_json::json!([]));
    // another laptop's phone never sees it
    let other = paired(&s, "laptop2");
    assert_eq!(linked(&other, "phone2").work_get(0).unwrap()["work"], serde_json::Value::Null);

    // no Mac connected: the command says so instead of waiting
    assert!(phone.work_cmd(&serde_json::json!({"op": "pause"})).unwrap_err().contains("does not answer"));

    // the Mac, offering nothing to share but there: the command reaches it signed, and its answer comes back
    let mac = std::sync::Arc::new(Mac { shared: vec![], sent: String::new(), phones: std::sync::Mutex::new(Phones { keys: vec![], links: vec![link] }), killed: Default::default(), closed: Default::default() });
    let (r, offer) = laptop.share(&serde_json::json!([])).unwrap();
    let (lap, m2) = (laptop.clone(), mac.clone());
    std::thread::spawn(move || for l in r.lines().map_while(Result::ok) {
        let token = serde_json::from_str::<serde_json::Value>(&l).unwrap()["open"].as_str().unwrap().to_string();
        let (lap, m) = (lap.clone(), m2.clone());
        std::thread::spawn(move || { let (r, w) = lap.share_open(&token).unwrap(); share::serve(r, w, m).ok(); });
    });
    assert_eq!(phone.work_cmd(&serde_json::json!({"op": "pause", "paused": true})).unwrap()["did"], "pause");
    // the Mac's refusal is the phone's error
    assert!(phone.work_cmd(&serde_json::json!({"op": "merge"})).unwrap_err().contains("checks are not green"));
    // a phone the Mac never paired, or none with a link at all, gets nothing done
    let stranger = linked(&laptop, "phone3").with_link(Some(relay_remote::tls::random_key()));
    assert!(stranger.work_cmd(&serde_json::json!({"op": "pause"})).unwrap_err().contains("not a phone this Mac paired"));
    assert!(linked(&laptop, "phone4").work_cmd(&serde_json::json!({"op": "pause"})).unwrap_err().contains("pair it again"));
    // the laptop itself is no phone: it has nothing to command
    assert!(laptop.work_cmd(&serde_json::json!({"op": "pause"})).unwrap_err().contains("unknown request"));
    offer.shutdown();
}

#[test]
fn a_phone_continues_a_conversation_shared_from_the_mac_and_only_that() {
    use relay_remote::share::{self, Phones};
    let s = start("share");
    let laptop = paired(&s, "laptop");
    let link = relay_remote::tls::random_key();
    let phone = linked(&laptop, "phone").with_link(Some(link.clone()));

    // the Mac offers c:mac (and the server is told about c:unshared too, which the Mac itself does not share)
    let sent = std::env::temp_dir().join(format!("relay-e2e-sent-{}.txt", std::process::id()));
    std::fs::write(&sent, b"the chart").unwrap();
    let sent = sent.to_string_lossy().into_owned();
    let mac = std::sync::Arc::new(Mac { shared: vec!["c:mac".into()], sent: sent.clone(), phones: std::sync::Mutex::new(Phones { keys: vec![], links: vec![link] }), killed: Default::default(), closed: Default::default() });
    let convs = serde_json::json!([{"key": "c:mac", "title": "On the Mac", "provider": "claude"}, {"key": "c:unshared", "title": "", "provider": "claude"}]);
    let (r, offer) = laptop.share(&convs).unwrap();
    let (lap, m2) = (laptop.clone(), mac.clone());
    std::thread::spawn(move || for l in r.lines().map_while(Result::ok) {
        let token = serde_json::from_str::<serde_json::Value>(&l).unwrap()["open"].as_str().unwrap().to_string();
        let (lap, m) = (lap.clone(), m2.clone());
        std::thread::spawn(move || { let (r, w) = lap.share_open(&token).unwrap(); share::serve(r, w, m).ok(); });
    });

    // the phone lists it, with its title; the laptop's own list does not
    let (metas, _, titles, shared) = phone.listing().unwrap();
    assert!(metas.iter().any(|m| m.key == "c:mac"));
    assert_eq!(titles["c:mac"], "On the Mac");
    assert_eq!(shared, ["c:mac", "c:unshared"]);
    assert!(laptop.listing().unwrap().0.is_empty());

    // it follows it and writes to it: signed on the phone, checked on the Mac, the first request pins the phone's key
    let mut c = phone.attach("c:mac").unwrap().expect("the Mac's agent");
    assert_eq!(c.agent.id(), 42);
    writeln!(c.stdin, "hello").unwrap();
    c.stdin.flush().unwrap();
    assert_eq!(next(&mut c.frames), "got hello");
    assert_eq!(mac.phones.lock().unwrap().links.len(), 0, "the link is used up, the key pinned");
    assert_eq!(phone.history_key("c:mac", None).unwrap()["items"][0], "said in c:mac");
    // a file the conversation sent comes from the Mac; a path it never named does not
    assert_eq!(phone.file_get(Some("c:mac"), "", "", &sent).unwrap(), b"the chart");
    assert!(phone.file_get(Some("c:mac"), "", "", "/etc/hosts").unwrap_err().contains("not a file of this conversation"));
    phone.kill("c:mac", 42).unwrap();
    assert_eq!(*mac.killed.lock().unwrap(), ["c:mac"]);
    // closed from the phone's list: closed on the Mac, through the same signed connection
    phone.close("c:mac").unwrap();
    assert_eq!(*mac.closed.lock().unwrap(), ["c:mac"]);
    // the phone never forks it onto the server
    assert!(phone.start("c:mac", "x", "", "", "", None).err().unwrap().contains("runs on the Mac"));

    // what the Mac does not share is not reachable, also when the server forwards it
    assert_eq!(phone.attach("c:unshared").err().unwrap(), "not shared with the phone");
    assert!(phone.history_key("c:unshared", None).unwrap_err().contains("not shared"));
    assert!(phone.close("c:unshared").unwrap_err().contains("not shared"));
    assert!(phone.file_get(Some("c:unshared"), "", "", &sent).unwrap_err().contains("not shared"));
    assert_eq!(*mac.closed.lock().unwrap(), ["c:mac"]);
    // and what nobody shares goes nowhere near the Mac
    assert!(phone.attach("c:other").unwrap().is_none());

    // another phone of the same laptop, with a link the Mac never made, or with none at all
    let stranger = linked(&laptop, "phone2").with_link(Some(relay_remote::tls::random_key()));
    assert!(stranger.attach("c:mac").err().unwrap().contains("not a phone this Mac paired"));
    assert!(linked(&laptop, "phone3").attach("c:mac").err().unwrap().contains("pair it again"));

    // the Mac gone: the phone hears so instead of waiting forever
    offer.shutdown();
    std::thread::sleep(Duration::from_millis(300));
    assert!(phone.attach("c:mac").unwrap().is_none());
    // its files too: the server no longer knows the conversation (the phone, which does, says the Mac is offline)
    assert_eq!(phone.file_get(Some("c:mac"), "", "", &sent).unwrap_err(), "no such conversation");
    std::fs::remove_file(&sent).ok();
}

#[test]
fn a_wrong_code_closes_the_pairing_after_five_tries() {
    let s = start("code");
    let line = pair_line(&s);
    let wrong = format!("{}{}", &line[..line.len() - 32], "0".repeat(32));
    for _ in 0..5 { assert!(client::pair(&wrong, &device("guess"), "x").is_err()); }
    // the right code no longer works either: a new one is needed
    let e = client::pair(&line, &device("late"), "x").err().unwrap();
    assert!(!e.is_empty());
    assert!(client::pair(&pair_line(&s), &device("fresh"), "x").is_ok());
}


/// The real thing, on this Mac's own Claude login: `claude -p` through the server, the way the app builds it, with a
/// permission card answered over the network and the transcript read back through `history`. Costs one small Haiku
/// turn, so it only runs on request: `cargo test -p relay-server -- --ignored`.
#[test]
#[ignore]
fn real_claude_through_the_server() {
    use agent_core::{AgentProvider, Env, Launch, Turn};
    use serde_json::{json, Value};
    let s = start("claude");
    let c = paired(&s, "laptop");
    let info = c.info().unwrap();
    let cwd = std::env::temp_dir().join(format!("relay-e2e-claude-{}", std::process::id()));
    std::fs::create_dir_all(&cwd).unwrap();
    let cwd = std::fs::canonicalize(&cwd).unwrap().to_string_lossy().into_owned();
    let pending = PathBuf::from(&info.pending);
    let opts = json!({});
    let env = Env { home: &info.home, vault: &cwd, path: &info.path, bin: &info.claude, pending: &pending, grants: &agent_core::NO_GRANTS, opts: &opts };
    let l = Launch { key: "c:claude", name: "relay e2e", model: "haiku", effort: "", resume: None, fork: None, turn: None };
    let mut cmd = agent_claude::PROVIDER.command(&env, &l).unwrap();
    cmd.current_dir(&cwd).env("PATH", &info.path);
    let mut conn = c.launch(&meta("c:claude"), &Spec::of(&cmd)).unwrap();
    let send = |w: &mut Box<dyn Write + Send>, v: Value| { writeln!(w, "{v}").unwrap(); w.flush().unwrap(); };
    send(&mut conn.stdin, json!({"type": "control_request", "request_id": "init", "request": {"subtype": "initialize", "sdkMcpServers": []}}));
    // default mode, so the Write below asks first, whatever this Mac's own settings allow
    send(&mut conn.stdin, json!({"type": "control_request", "request_id": "mode", "request": {"subtype": "set_permission_mode", "mode": "default"}}));
    let text = "Use the Write tool to create the file note.txt in the current directory, containing the single word relay. Then answer with only: done";
    send(&mut conn.stdin, agent_claude::stream::user_message(&Turn { text: text.into(), images: vec![], human: false }));

    // the card: the request comes over the pipe, answered through the provider as the app does
    let (mut result, mut sid, mut tool) = (Value::Null, String::new(), None::<String>);
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(150) {
        let mut line = String::new();
        if conn.frames.read_line(&mut line).unwrap() == 0 { break; }
        let Frame::Out(o) = frame(line.trim_end()) else { continue };
        let v: Value = serde_json::from_str(&o).unwrap_or_default();
        if v["type"] == "system" && v["session_id"].is_string() { sid = v["session_id"].as_str().unwrap().into(); }
        if let Some(r) = agent_claude::permission::card("c:claude", &v) {
            tool = Some(r.tool_name.clone());
            let line = agent_claude::PROVIDER.respond(&r, &json!({"behavior": "allow", "updatedInput": r.input})).unwrap();
            writeln!(conn.stdin, "{line}").unwrap();
            conn.stdin.flush().unwrap();
        }
        if v["type"] == "result" { result = v; break; }
    }
    assert_eq!(result["subtype"], "success", "{result}");
    assert_eq!(tool.as_deref(), Some("Write"), "the Write call went through a card");
    assert_eq!(std::fs::read_to_string(PathBuf::from(&cwd).join("note.txt")).unwrap().trim(), "relay");
    let (items, next) = c.history(&sid, 0, &cwd).unwrap();
    assert!(next > 0 && items.as_array().unwrap().iter().any(|e| e["type"] == "user"), "{items}");

    let pid = c.list().unwrap()[0].pid;
    c.kill("c:claude", pid).unwrap();
    std::fs::remove_dir_all(&cwd).ok();
    std::fs::remove_dir_all(format!("{}/.claude/projects/{}", info.home, agent_claude::slug(&cwd))).ok();
}

/// A real Codex through the server, on the login of `CODEX_HOME` (else ~/.codex), as the app starts it: a command that
/// writes in the vault, and the same thread again once the server's working copy, with codex's index in it, is gone.
#[cfg(unix)]
#[test]
#[ignore]
fn real_codex_through_the_server() {
    use agent_core::{AgentProvider, Env, Launch, Turn};
    use serde_json::json;
    let model = std::env::var("CODEX_MODEL").unwrap_or("gpt-6-luna".into());
    let s = start("realcodex");
    let c = paired(&s, "laptop");
    let key = relay_remote::tls::random_key();
    c.unlock(&key).unwrap();
    let info = c.info().unwrap();
    let vault = format!("{}/vault", info.work);
    let ask = |resume: Option<&str>, text: &str| {
        let pending = PathBuf::from(&info.pending);
        let grants = agent_core::Grants { machine: true, ..Default::default() };
        let env = Env { home: &info.home, vault: &vault, path: &info.path, bin: &info.agents["codex"].bin, pending: &pending, grants: &grants, opts: &json!({}) };
        let mut cmd = agent_codex::PROVIDER.command(&env, &Launch { key: "c:codex", name: "e2e", model: &model, effort: "low", resume, fork: None, turn: None }).unwrap();
        cmd.current_dir(&vault).env("PATH", &info.path);
        let mut conn = c.launch(&Meta { provider: "codex".into(), ..meta("c:codex") }, &Spec::of(&cmd)).unwrap();
        writeln!(conn.stdin, "{}", agent_codex::PROVIDER.input(&Turn { text: text.into(), images: vec![], human: true }).unwrap()).unwrap();
        conn.stdin.flush().unwrap();
        let (mut parse, mut said, mut sid, mut asked) = (agent_codex::PROVIDER.parser(), String::new(), String::new(), 0);
        loop {
            let mut l = String::new();
            if conn.frames.read_line(&mut l).unwrap() == 0 { panic!("codex went: {said}"); }
            let Frame::Out(o) = frame(l.trim_end()) else { continue };
            for e in parse(&o) {
                match e {
                    agent_core::Event::Session { id } => sid = id,
                    agent_core::Event::Text { text, .. } => said += &text,
                    agent_core::Event::TurnEnd { ok, error, .. } => { assert!(ok, "{error:?}"); c.kill("c:codex", conn.agent.id()).unwrap(); return (sid, said, asked) }
                    agent_core::Event::Permission { request } => {
                        asked += 1;
                        writeln!(conn.stdin, "{}", agent_codex::PROVIDER.respond(&request, &json!({"behavior": "allow"})).unwrap()).unwrap();
                        conn.stdin.flush().unwrap();
                    }
                    _ => {}
                }
            }
        }
    };
    let (sid, _, asked) = ask(None, "Run this command, nothing else, then answer with one word: WRITE echo relay-orchard > note.txt END");
    assert_eq!(std::fs::read_to_string(PathBuf::from(&vault).join("note.txt")).unwrap().trim(), "relay-orchard");
    // where its sandbox does not work (a container with the default seccomp profile) it asked before the command
    assert_eq!(asked, i32::from(!info.agents["codex"].sandbox));
    std::thread::sleep(Duration::from_secs(2)); // a sealing round
    let _s = restart(s);
    c.unlock(&key).unwrap();
    let (again, said, _) = ask(Some(&sid), "What word went into the file note.txt? One word.");
    assert_eq!(again, sid, "the same thread");
    assert!(said.contains("orchard"), "{said}");
}

/// The mirror: sealed on disk, open only with this device's key, gone after a restart until the key comes back, a
/// sync round both ways, and a wipe.
#[test]
fn mirror_sealed_locked_and_synced() {
    use relay_remote::sync::{self, Filter, Mode, Remote, Walker};
    let mut s = start("mirror");
    let c = paired(&s, "laptop");
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    let _live = c.launch(&meta("c:before-restart"), &spec(&tmp)).unwrap();
    let key = relay_remote::tls::random_key();
    let vault = c.root("vault");
    assert!(vault.manifest().unwrap_err().contains("locked"), "no key, no mirror");
    c.unlock(&key).unwrap();

    // a sync round from a local folder
    let local = std::env::temp_dir().join(format!("relay-e2e-mirror-local-{}", std::process::id()));
    std::fs::remove_dir_all(&local).ok();
    std::fs::create_dir_all(local.join("Notes")).unwrap();
    std::fs::write(local.join("Notes/Klant.md"), "geheime klantnotitie").unwrap();
    std::fs::write(local.join("MEMORY.md"), "- [a](a.md)\n").unwrap();
    let mut w = Walker::default();
    let copy = |p: &str| sync::conflict_copy(p, "server", "2026-10-02 1200");
    let merge = |p: &str| p.ends_with("MEMORY.md");
    let guard = sync::Guard { allow_deletes: false, allowed: &[], moved: &[], keep: &|_, _| Ok(()) };
    let (base, r) = sync::run(Mode::TwoWay, &local, &Default::default(), &mut w, &Filter::default(), &vault, &copy, &merge, &guard, &|_, _| {});
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.pushed.len(), 2);
    assert_eq!(vault.get("Notes/Klant.md").unwrap(), b"geheime klantnotitie");

    // on the server's disk: ciphertext only, no file names either
    let store = s.data.join("mirror");
    let mut plain = false;
    for e in walk(&store) {
        let b = std::fs::read(&e).unwrap();
        if b.windows(8).any(|x| x == b"geheime ") || e.to_string_lossy().contains("Klant") { plain = true; }
    }
    assert!(!plain, "plaintext or a file name in the store");

    // an agent there writes: the next round brings it here
    let info = c.info().unwrap();
    std::fs::write(PathBuf::from(&info.work).join("vault/Notes/Nieuw.md"), "van de server").unwrap();
    let (base, r) = sync::run(Mode::TwoWay, &local, &base, &mut w, &Filter::default(), &vault, &copy, &merge, &guard, &|_, _| {});
    assert_eq!(r.pulled, vec!["Notes/Nieuw.md".to_string()], "{r:?}");
    assert_eq!(std::fs::read_to_string(local.join("Notes/Nieuw.md")).unwrap(), "van de server");

    // asked with the revision it has: the same until something changes, an older app (no revision) gets the manifest
    let now = c.root("vault");
    now.manifest().unwrap();
    let rev = now.rev().unwrap();
    assert!(c.root_since("vault", Some(rev.clone())).manifest_unless_same().unwrap().is_none(), "nothing changed");
    assert!(c.root("vault").manifest().unwrap().contains_key("Notes/Nieuw.md"));
    let mem = c.root("memory");
    mem.manifest().unwrap();
    let mem_rev = mem.rev().expect("a server of this version numbers its manifests");
    assert!(c.root_since("memory", Some(mem_rev.clone())).manifest_unless_same().unwrap().is_none());
    std::fs::write(PathBuf::from(&info.work).join("memory/m.md"), "an agent's note").unwrap();
    assert!(c.root_since("memory", Some(mem_rev)).manifest_unless_same().unwrap().is_some(), "an agent's write is a change");

    // the server restarts: locked, the working copy is not trusted, a wrong key is refused, the right one opens it
    std::thread::sleep(Duration::from_secs(6)); // a flush round seals the agent's file
    s = restart(s);
    assert!(c.root("vault").manifest().unwrap_err().contains("locked"));
    assert!(c.unlock(&relay_remote::tls::random_key()).unwrap_err().contains("another key"));
    c.unlock(&key).unwrap();
    assert!(c.root_since("vault", Some(rev)).manifest_unless_same().unwrap().is_some(), "after a restart the first round is a full one");
    let m = c.root("vault").manifest().unwrap();
    assert!(m.contains_key("Notes/Klant.md") && m.contains_key("Notes/Nieuw.md"), "{:?}", m.keys());
    let (_, r) = sync::run(Mode::TwoWay, &local, &base, &mut w, &Filter::default(), &c.root("vault"), &copy, &merge, &guard, &|_, _| {});
    assert!(r.pushed.is_empty() && r.pulled.is_empty() && r.errors.is_empty(), "nothing to do after the restart: {r:?}");

    // another device has no access to it
    let other = paired(&s, "alex");
    assert!(other.root("vault").manifest().unwrap_err().contains("locked"));
    // a conversation's broker that died with the server is not listed as running after the restart
    assert!(c.list().unwrap().is_empty(), "stale brokers listed after a restart");

    // wipe: gone there, also after a new unlock
    c.wipe().unwrap();
    c.unlock(&relay_remote::tls::random_key()).unwrap();
    assert!(c.root("vault").manifest().unwrap().is_empty());
    std::fs::remove_dir_all(&local).ok();
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { out.extend(walk(&p)); } else { out.push(p); }
    }
    out
}
/// Stop the server and start it again on the same data and port, as a reboot would (the working copy is wiped too,
/// like a RAM disk).
fn restart(mut s: Server) -> Server {
    s.child.kill().ok();
    s.child.wait().ok();
    // a reboot takes the brokers along (a plain process restart would not): their sockets stay behind, stale
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
    std::thread::sleep(Duration::from_millis(300));
    let port: u16 = serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(s.data.join("serve.json")).unwrap()).unwrap()["port"].as_u64().unwrap() as u16;
    std::fs::remove_dir_all(s.data.join("work")).ok();
    std::fs::remove_file(s.data.join("serve.json")).ok();
    s.child = bin().args(["serve", "--port", &port.to_string(), "--bind", "127.0.0.1"]).env("RELAY_SERVER_DATA", &s.data).env("RELAY_AGENTS_DIR", &s.agents)
        .env("CLAUDE_CONFIG_DIR", s.data.join("claude")).envs(s.env.iter().cloned())
        .stderr(Stdio::null()).spawn().unwrap();
    let t = Instant::now();
    while !s.data.join("serve.json").exists() { assert!(t.elapsed() < Duration::from_secs(10)); std::thread::sleep(Duration::from_millis(50)); }
    s
}

/// A stand-in GitHub: the device flow (one `authorization_pending`, then the token), `/user` for that token, and pull
/// request 7 for each one asked for, whose request comes out of the channel.
fn fake_github(token: &'static str) -> (String, std::sync::mpsc::Receiver<serde_json::Value>) {
    let (tx, prs) = std::sync::mpsc::channel();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut polls = 0;
        for mut c in l.incoming().map_while(Result::ok) {
            let (head, body) = read_http(&mut c);
            let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
            let answer = match path.as_str() {
                "/login/device/code" if body.contains("client_id=test-client") => serde_json::json!({"device_code": "dc-1", "user_code": "WDJB-MJHT",
                    "verification_uri": "https://github.com/login/device", "expires_in": 900, "interval": 1}),
                "/login/oauth/access_token" if body.contains("device_code=dc-1") => {
                    polls += 1;
                    if polls == 1 { serde_json::json!({"error": "authorization_pending"}) } else { serde_json::json!({"access_token": token, "token_type": "bearer", "scope": "repo,read:user"}) }
                }
                "/user" if head.lines().any(|h| h == format!("Authorization: Bearer {token}")) => serde_json::json!({"login": "octo-test"}),
                p if p.ends_with("/pulls") => {
                    let mut pr: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                    pr["auth"] = head.lines().any(|h| h == format!("Authorization: Bearer {token}")).into();
                    pr["path"] = path.clone().into();
                    tx.send(pr).ok();
                    serde_json::json!({"html_url": "https://github.com/acme/shop/pull/7"})
                }
                _ => serde_json::json!({"error": "not_found", "path": path}),
            }.to_string();
            write!(c, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).ok();
        }
    });
    (url, prs)
}
/// A git config of the test's own for the server (none of this Mac's helpers or settings), with `extra` in it.
fn git_config(dir: &std::path::Path, extra: &str) -> Vec<(String, String)> {
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join("gitconfig");
    std::fs::write(&f, format!("[init]\n\tdefaultBranch = main\n[user]\n\tname = Test\n\temail = test@example.com\n{extra}")).unwrap();
    vec![("GIT_CONFIG_GLOBAL".into(), f.to_string_lossy().into()), ("GIT_CONFIG_NOSYSTEM".into(), "1".into())]
}

/// GitHub there: the device flow against a stand-in, the token sealed (not readable in the data folder), locked after
/// a restart and back after the unlock, an agent that gets the helper and the identity but not the token, a logout,
/// and a phone that may do none of it.
#[test]
fn github_device_flow_sealed_token_and_agent_git() {
    const TOKEN: &str = "gho_e2eTokenValue0123456789abcdef";
    let tmp = std::env::temp_dir().join(format!("relay-e2e-ghcfg-{}", std::process::id()));
    std::fs::remove_dir_all(&tmp).ok();
    let mut env = git_config(&tmp, "");
    let (gh, _prs) = fake_github(TOKEN);
    env.extend([("RELAY_GITHUB_URL".into(), gh.clone()), ("RELAY_GITHUB_API".into(), gh), ("RELAY_GITHUB_CLIENT_ID".into(), "test-client".into())]);
    let s = start_env("github", 0, env);
    let c = paired(&s, "laptop");

    assert_eq!(c.github().unwrap().state, "off");
    assert_eq!(c.github_login().unwrap_err(), "locked: opens when Relay on the laptop connects");
    let key = relay_remote::tls::random_key();
    c.unlock(&key).unwrap();
    let dc = c.github_login().unwrap();
    assert_eq!((dc.user_code.as_str(), dc.interval), ("WDJB-MJHT", 1));
    assert_eq!(c.github_poll().unwrap().state, "pending");
    let t = Instant::now();
    let on = loop {
        let g = c.github_poll().unwrap();
        if g.state != "pending" { break g; }
        assert!(t.elapsed() < Duration::from_secs(10), "no token after {:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!((on.state.as_str(), on.login.as_str(), on.email.as_str()), ("on", "octo-test", "octo-test@users.noreply.github.com"), "{on:?}");
    assert!(on.name.starts_with("Relay (") && on.since.len() == 10, "{on:?}");
    assert_eq!(c.github().unwrap(), on);

    // on the data volume the token is nowhere readable; the working copy (a RAM disk on a real machine) has the copy
    // for the helper
    let in_ram = s.data.join("work");
    for f in walk(&s.data).into_iter().filter(|f| !f.starts_with(&in_ram)) {
        assert!(!std::fs::read(&f).unwrap().windows(TOKEN.len()).any(|w| w == TOKEN.as_bytes()), "the token in plaintext in {}", f.display());
    }

    // an agent of this device: the helper and the identity in its git, the token in no variable
    let sp = Spec { program: "/bin/sh".into(), args: vec!["-c".into(),
        "read -r l; env; echo \"name $(git config user.name)\"; printf 'protocol=https\\nhost=github.com\\n\\n' | git credential fill; echo end".into()],
        env: vec![], cwd: Some(std::env::temp_dir().to_string_lossy().into()) };
    let mut conn = c.launch(&meta("gh:1"), &sp).unwrap();
    writeln!(conn.stdin, "go").unwrap();
    conn.stdin.flush().unwrap();
    let mut out = vec![];
    loop { let l = next(&mut conn.frames); if l == "end" || l == "exit" { break; } out.push(l); }
    let name_at = out.iter().position(|l| l.starts_with("name ")).expect("git config ran");
    assert_eq!(out[name_at], format!("name {}", on.name));
    assert!(out[..name_at].iter().all(|l| !l.contains(TOKEN)), "the token in the agent's environment");
    assert!(out[..name_at].iter().any(|l| l.starts_with("GIT_CONFIG_VALUE_1=!") && l.contains("git-credential")), "{out:?}");
    assert!(out[name_at..].iter().any(|l| l == &format!("password={TOKEN}")), "the helper did not answer: {out:?}");

    // a restart (the RAM disk goes too): locked until the laptop's key comes, then on again
    drop(conn);
    let _s = restart(s);
    assert_eq!(c.github().unwrap().state, "locked");
    assert!(!PathBuf::from(c.info().unwrap().work).join(".github").exists());
    c.unlock(&key).unwrap();
    assert_eq!(c.github().unwrap(), on);
    assert!(PathBuf::from(c.info().unwrap().work).join(".github").exists(), "the helper's copy is back after the unlock");

    // a phone of the laptop may do none of it
    let phone = linked(&c, "phone");
    for e in [phone.github().err(), phone.github_login().err(), phone.github_logout().err(), phone.repos().err(), phone.repo_ensure("acme/shop").err(),
              phone.repo_push("shop").err(), phone.repo_snapshot("shop", "relay/x").err()] {
        assert!(e.unwrap().contains("not allowed from a linked device"));
    }

    c.github_logout().unwrap();
    assert_eq!(c.github().unwrap().state, "off");
    assert_eq!(c.github_poll().unwrap().state, "off");
    std::fs::remove_dir_all(&tmp).ok();
}

/// The repos folder: a clone from "GitHub" (a local bare repo behind url.insteadOf), its state with a change, a new
/// file and a commit not pushed, a snapshot that leaves the working tree and index alone, a push, and the walls.
#[test]
fn repos_clone_snapshot_and_push() {
    let tmp = std::env::temp_dir().join(format!("relay-e2e-git-{}", std::process::id()));
    std::fs::remove_dir_all(&tmp).ok();
    let origin = tmp.join("origin");
    let env = git_config(&tmp, &format!("[url \"file://{}/\"]\n\tinsteadOf = https://github.com/\n", origin.display()));
    let git = |dir: &std::path::Path, args: &[&str]| -> String {
        let o = Command::new("git").args(args).current_dir(dir).envs(env.iter().cloned()).output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    // acme/shop with one commit, acme/empty without any
    std::fs::create_dir_all(origin.join("acme")).unwrap();
    git(&origin.join("acme"), &["init", "-q", "--bare", "shop.git"]);
    git(&origin.join("acme"), &["init", "-q", "--bare", "empty.git"]);
    let seed = tmp.join("seed");
    git(&tmp, &["clone", "-q", "https://github.com/acme/shop.git", "seed"]);
    std::fs::write(seed.join("a.txt"), "one\n").unwrap();
    std::fs::write(seed.join(".gitignore"), "secret.env\n").unwrap();
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-qm", "first"]);
    git(&seed, &["push", "-q", "origin", "main"]);

    let repos = tmp.join("repos");
    let mut env2 = env.clone();
    env2.push(("RELAY_SERVER_REPOS".into(), repos.to_string_lossy().into()));
    let s = start_env("repos", 0, env2);
    let c = paired(&s, "laptop");
    assert_eq!(c.info().unwrap().repos, repos.to_string_lossy());
    assert!(c.repos().unwrap().is_empty(), "no folder yet");
    c.unlock(&relay_remote::tls::random_key()).unwrap();

    let shop = c.repo_ensure("acme/shop").unwrap();
    assert_eq!((shop.name.as_str(), shop.repo.as_str(), shop.branch.as_str(), shop.dirty, shop.unpushed), ("shop", "acme/shop", "main", false, 0), "{shop:?}");
    assert_eq!(c.repo_ensure("acme/shop").unwrap(), shop, "a second time is a fetch");
    let clone = repos.join("shop");

    // the walls: names, branches, a folder with another origin, a repo GitHub does not have
    for bad in ["../x", "acme/.hidden", "acme", "acme/a/b"] { assert!(c.repo_ensure(bad).unwrap_err().contains("not a GitHub repo"), "{bad}"); }
    assert!(c.repo_push("../shop").is_err() && c.repo_push("nope").is_err());
    for b in ["main", "relay/bad..name", "relay/x y", "refs/heads/relay/x"] { assert!(c.repo_snapshot("shop", b).unwrap_err().contains("not a snapshot branch"), "{b}"); }
    git(&tmp, &["init", "-q", "repos/other"]);
    git(&repos.join("other"), &["remote", "add", "origin", "https://github.com/acme/else.git"]);
    assert!(c.repo_ensure("acme/other").unwrap_err().contains("another origin (acme/else)"));
    assert!(c.repo_ensure("acme/missing").unwrap_err().contains("connect this machine to GitHub first"));

    // a commit not pushed, a change, a new file and an ignored one
    std::fs::write(clone.join("b.txt"), "two\n").unwrap();
    git(&clone, &["add", "b.txt"]);
    git(&clone, &["commit", "-qm", "second"]);
    std::fs::write(clone.join("a.txt"), "one, changed\n").unwrap();
    std::fs::write(clone.join("new.txt"), "new\n").unwrap();
    std::fs::write(clone.join("secret.env"), "KEY=1\n").unwrap();
    let list = c.repos().unwrap();
    assert_eq!(list.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["other", "shop"]);
    assert!(list[1].dirty && list[1].unpushed == 1, "{:?}", list[1]);

    let before = (git(&clone, &["status", "--porcelain"]), git(&clone, &["ls-files", "-s"]));
    let snap = c.repo_snapshot("shop", "relay/test").unwrap();
    assert_eq!(before, (git(&clone, &["status", "--porcelain"]), git(&clone, &["ls-files", "-s"])), "the working tree or index changed");
    let bare = origin.join("acme/shop.git");
    assert_eq!(git(&bare, &["rev-parse", "relay/test"]).trim(), snap.commit);
    assert_eq!(git(&bare, &["show", "relay/test:a.txt"]), "one, changed\n");
    assert_eq!(git(&bare, &["show", "relay/test:new.txt"]), "new\n");
    assert_eq!(git(&bare, &["show", "relay/test:b.txt"]), "two\n");
    assert!(!git(&bare, &["ls-tree", "--name-only", "relay/test"]).contains("secret.env"), "an ignored file went along");
    assert_eq!(git(&bare, &["rev-parse", "relay/test^"]).trim(), git(&clone, &["rev-parse", "HEAD"]).trim());
    assert!(git(&bare, &["log", "-1", "--format=%s", "relay/test"]).starts_with("Relay snapshot "));
    // the snapshot branch does not count as pushed
    assert_eq!(c.repos().unwrap()[1].unpushed, 1);
    let pushed = c.repo_push("shop").unwrap();
    assert_eq!((pushed.unpushed, pushed.dirty), (0, true));
    assert_eq!(git(&bare, &["rev-parse", "main"]), git(&clone, &["rev-parse", "HEAD"]));

    // a repo without commits: a snapshot without a parent, and a push that sets the upstream
    let empty = c.repo_ensure("acme/empty").unwrap();
    assert_eq!((empty.branch.as_str(), empty.unpushed, empty.dirty), ("main", 0, false), "{empty:?}");
    std::fs::write(repos.join("empty/first.txt"), "hi\n").unwrap();
    let snap = c.repo_snapshot("empty", "relay/test").unwrap();
    let bare = origin.join("acme/empty.git");
    assert_eq!(git(&bare, &["rev-list", "--count", "relay/test"]).trim(), "1");
    assert_eq!(git(&bare, &["rev-parse", "relay/test"]).trim(), snap.commit);
    git(&repos.join("empty"), &["add", "-A"]);
    git(&repos.join("empty"), &["commit", "-qm", "first"]);
    assert_eq!(c.repo_push("empty").unwrap().unpushed, 0);
    assert!(git(&repos.join("empty"), &["rev-parse", "--abbrev-ref", "@{u}"]).trim() == "origin/main");
    std::fs::remove_dir_all(&tmp).ok();
}

/// The walls around a shared vault on the real binary: the handshake while an invite is open, a vault-only device,
/// a linked one, and the CLI. What the records do over the wire is `two_macs_share_a_vault_through_the_server`.
#[test]
fn a_shared_vault_invite_join_and_walls() {
    use serde_json::json;
    let s = start("vaults");
    // identities of this test's own: the other tests make their own "laptop" and "stranger" at the same time
    let lid = device("vault-laptop");
    let (l, _) = client::pair(&pair_line(&s), &lid, "laptop").unwrap();
    let laptop = Client::new(&l.host, l.port, &l.fp, lid);
    let port: u16 = laptop.addr.rsplit(':').next().unwrap().parse().unwrap();
    let id = laptop.call(json!({"op": "vault_create", "name": "Team"})).unwrap()["vault"]["id"].as_str().unwrap().to_string();
    let inv = laptop.call(json!({"op": "vault_invite", "vault": id, "role": "member", "wrapped": "ab".repeat(32)})).unwrap();
    let (invite, code) = (inv["invite"]["id"].as_str().unwrap(), inv["invite"]["code"].as_str().unwrap());

    // a stranger with a wrong code gets through the handshake (an invite is open) and no further
    let sid = device("vault-stranger");
    let stranger = Client::new("127.0.0.1", port, &laptop.fp, sid.clone());
    let wrong = relay_remote::tls::proof(&"0".repeat(32), &sid.fingerprint(), &laptop.fp);
    assert!(stranger.call(json!({"op": "vault_join", "vault": id, "invite": invite, "name": "stranger", "proof": wrong})).unwrap_err().contains("wrong invite code"));
    assert!(stranger.call(json!({"op": "vault_info", "vault": id})).unwrap_err().contains("not paired"));

    // the colleague joins with the link's code and becomes a vault-only client
    let cid = device("vault-colleague");
    let colleague = Client::new("127.0.0.1", port, &laptop.fp, cid.clone());
    let proof = relay_remote::tls::proof(code, &cid.fingerprint(), &laptop.fp);
    let j = colleague.call(json!({"op": "vault_join", "vault": id, "invite": invite, "name": "colleague", "proof": proof})).unwrap();
    assert_eq!((j["role"].as_str(), j["wrapped"].as_str()), (Some("member"), Some("ab".repeat(32).as_str())));
    let out = bin().arg("clients").env("RELAY_SERVER_DATA", &s.data).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("colleague"));

    // a vault-only device: nothing else here, and no vaults of its own
    for op in ["list", "sync_manifest", "launch", "pair_device", "vault_create"] {
        assert!(colleague.call(json!({"op": op, "name": "Mine"})).unwrap_err().contains("not allowed"), "{op}");
    }
    assert!(colleague.info_any().unwrap_err().contains("not allowed"), "a member does not see the server");
    // made admin with a second link: it keeps the server now, it sees and could update it, and still runs nothing here
    let inv2 = laptop.call(json!({"op": "vault_invite", "vault": id, "role": "admin", "wrapped": "ab".repeat(32)})).unwrap();
    let proof2 = relay_remote::tls::proof(inv2["invite"]["code"].as_str().unwrap(), &cid.fingerprint(), &laptop.fp);
    colleague.call(json!({"op": "vault_join", "vault": id, "invite": inv2["invite"]["id"], "name": "colleague", "proof": proof2})).unwrap();
    assert_eq!(colleague.info().unwrap().version, laptop.info().unwrap().version);
    // past the wall, but only to an official release: unsigned or badly signed is refused before anything is written or run
    assert!(colleague.update("0.0.0", b"no binary", None).unwrap_err().contains("not signed"));
    assert!(colleague.update("0.0.0", b"no binary", Some("bm90IGEgc2lnbmF0dXJl")).unwrap_err().contains("does not check out"));
    assert!(!s.data.join("bin").exists());
    for op in ["list", "sync_manifest", "launch", "pair_device", "vault_create", "github_status"] {
        assert!(colleague.call(json!({"op": op, "name": "Mine"})).unwrap_err().contains("not allowed"), "{op}");
    }
    // the invite is used up: a third device with the right code is refused, and fails in the handshake now
    let tid = device("vault-third");
    let third = Client::new("127.0.0.1", port, &laptop.fp, tid.clone());
    assert!(third.call(json!({"op": "vault_join", "vault": id, "invite": invite, "name": "third", "proof": relay_remote::tls::proof(code, &tid.fingerprint(), &laptop.fp)})).is_err());
    // another paired laptop is no member, a phone gets no vault ops
    let other = paired(&s, "vault-other");
    assert_eq!(other.call(json!({"op": "vault_info", "vault": id})).unwrap_err(), "no such vault");
    assert!(linked(&laptop, "vault-phone").call(json!({"op": "vault_info", "vault": id})).unwrap_err().contains("not allowed from a linked device"));

    let out = String::from_utf8_lossy(&bin().arg("vaults").env("RELAY_SERVER_DATA", &s.data).output().unwrap().stdout).into_owned();
    assert!(out.contains("Team") && out.contains("laptop  admin") && out.contains("colleague  admin"), "{out}");
    // revoked: out of the vault, and the next connection fails
    assert!(bin().args(["revoke", "colleague"]).env("RELAY_SERVER_DATA", &s.data).output().unwrap().status.success());
    assert_eq!(laptop.call(json!({"op": "vault_info", "vault": id})).unwrap()["vault"]["members"].as_array().unwrap().len(), 1);
    assert!(colleague.call(json!({"op": "vault_info", "vault": id})).is_err());
}

/// The whole way a team shares a vault, with the app's own calls against the real binary: the laptop makes a vault
/// and an invite link, a colleague joins with the link alone, and two folders stay the same through the server, which
/// holds only ciphertext. Then the colleague is removed and syncs no more.
#[test]
fn two_macs_share_a_vault_through_the_server() {
    use relay_remote::sync::{self, Filter, Guard, Mode, Walker};
    use relay_remote::vault::{Keys, VaultKey};
    let s = start("vaultsync");
    let lid = device("share-laptop");
    let (l, _) = client::pair(&pair_line(&s), &lid, "laptop").unwrap();
    let laptop = Client::new(&l.host, l.port, &l.fp, lid);
    let vault = laptop.vault_create("Team").unwrap().id;
    let key = Keys::from(VaultKey::generate());
    let (link, _) = laptop.vault_invite(&vault, "member", &key, &l.host, l.port).unwrap();
    let cid = device("share-colleague");
    let (line, joined, theirs) = client::vault_join(&link, &cid, "colleague").unwrap();
    assert_eq!((joined.id.as_str(), joined.role.as_str(), theirs.recovery()), (vault.as_str(), "member", key.recovery()));
    let colleague = Client::new(&line.host, line.port, &line.fp, cid.clone());
    assert!(client::vault_join(&link, &device("share-late"), "late").is_err(), "a link works once");

    let dir = |t: &str| { let d = std::env::temp_dir().join(format!("relay-share-{t}-{}", std::process::id())); std::fs::remove_dir_all(&d).ok(); std::fs::create_dir_all(&d).unwrap(); d };
    let (a, b) = (dir("a"), dir("b"));
    let keep = |_: &str, _: &[u8]| Ok(());
    let guard = Guard { allow_deletes: false, allowed: &[], moved: &[], keep: &keep };
    let round = |c: &Client, k: &Keys, root: &std::path::Path, base: &mut sync::Manifest, w: &mut Walker| {
        let (next, r) = sync::run(Mode::TwoWay, root, base, w, &Filter::vault_default(), &c.sealed(&vault, k.clone()), &|p| sync::conflict_copy(p, "mac", "now"), &|_| false, &guard, &|_, _| {});
        *base = next;
        r
    };
    let (mut ba, mut bb, mut wa, mut wb) = (sync::Manifest::new(), sync::Manifest::new(), Walker::default(), Walker::default());
    std::fs::create_dir_all(a.join("Projects")).unwrap();
    std::fs::write(a.join("Projects/Acme.md"), "secret plan").unwrap();
    assert_eq!(round(&laptop, &key, &a, &mut ba, &mut wa).pushed, vec!["Projects/Acme.md"]);
    // on the server's disk: neither the path nor the content
    for e in std::fs::read_dir(s.data.join("vaults").join(&vault).join("blobs")).unwrap().flatten() {
        let b = std::fs::read(e.path()).unwrap();
        assert!(!String::from_utf8_lossy(&b).contains("secret") && !String::from_utf8_lossy(&b).contains("Acme"));
    }
    assert_eq!(round(&colleague, &theirs, &b, &mut bb, &mut wb).pulled, vec!["Projects/Acme.md"]);
    assert_eq!(std::fs::read_to_string(b.join("Projects/Acme.md")).unwrap(), "secret plan");
    // both edit the same note: both versions stay, on both Macs
    std::fs::write(a.join("Projects/Acme.md"), "laptop's version").unwrap();
    std::fs::write(b.join("Projects/Acme.md"), "colleague's version").unwrap();
    round(&laptop, &key, &a, &mut ba, &mut wa);
    let r = round(&colleague, &theirs, &b, &mut bb, &mut wb);
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    // the laptop gets both, deletes the copy, and the delete reaches the colleague
    let copy = r.conflicts[0].clone();
    assert_eq!(round(&laptop, &key, &a, &mut ba, &mut wa).pulled.len(), 2);
    std::fs::remove_file(a.join(&copy)).unwrap();
    assert_eq!(round(&laptop, &key, &a, &mut ba, &mut wa).deleted_remote, vec![copy.clone()]);
    assert_eq!(round(&colleague, &theirs, &b, &mut bb, &mut wb).deleted_local, vec![copy]);
    // the server breaks a record both Macs have: it still lists it, and no Mac deletes the note
    std::fs::write(s.data.join("vaults").join(&vault).join("blobs").join(key.name("Projects/Acme.md")), b"garbage").unwrap();
    let (ra, rb) = (round(&laptop, &key, &a, &mut ba, &mut wa), round(&colleague, &theirs, &b, &mut bb, &mut wb));
    assert!([&ra, &rb].iter().all(|r| r.deleted_local.is_empty() && r.deleted_remote.is_empty()), "{ra:?} {rb:?}");
    assert!(a.join("Projects/Acme.md").is_file() && b.join("Projects/Acme.md").is_file());

    // removed: the server refuses the colleague's next round, their folder stays as it was
    laptop.vault_remove(&vault, &cid.fingerprint()).unwrap();
    let r = round(&colleague, &theirs, &b, &mut bb, &mut wb);
    assert!(!r.errors.is_empty(), "{r:?}");
    assert!(b.join("Projects/Acme.md").is_file());
    std::fs::remove_dir_all(&a).ok();
    std::fs::remove_dir_all(&b).ok();
}

/// Tidy structure in a shared workspace (src-tauri/src/tidy.rs): 40 notes leave the flat Calendar/ for their homes in
/// one go, far over the delete brake. With the moves passed as allowances (path and hash, as `Hub::let_through` keeps
/// them) the next round is the only one: 40 pushed, the 40 old paths deleted on the server, nothing held, and the other
/// Mac gets all of it in its next (the brake itself: sync.rs `moved_files_pass_the_brake…`).
#[test]
fn a_tidy_of_many_notes_is_one_round_through_the_server() {
    use relay_remote::sync::{self, Filter, Guard, Mode, Walker};
    use relay_remote::vault::{Keys, VaultKey};
    let s = start("tidy");
    let lid = device("tidy-laptop");
    let (l, _) = client::pair(&pair_line(&s), &lid, "laptop").unwrap();
    let laptop = Client::new(&l.host, l.port, &l.fp, lid);
    let vault = laptop.vault_create("Team").unwrap().id;
    let key = Keys::from(VaultKey::generate());
    let (link, _) = laptop.vault_invite(&vault, "member", &key, &l.host, l.port).unwrap();
    let cid = device("tidy-colleague");
    let (line, _, theirs) = client::vault_join(&link, &cid, "colleague").unwrap();
    let colleague = Client::new(&line.host, line.port, &line.fp, cid);
    let dir = |t: &str| { let d = std::env::temp_dir().join(format!("relay-tidy-{t}-{}", std::process::id())); std::fs::remove_dir_all(&d).ok(); std::fs::create_dir_all(&d).unwrap(); d };
    let (a, b) = (dir("a"), dir("b"));
    let keep = |_: &str, _: &[u8]| Ok(());
    let round = |c: &Client, k: &Keys, root: &std::path::Path, base: &mut sync::Manifest, w: &mut Walker, moved: &[(String, String)], allowed: &[String]| {
        let guard = Guard { allow_deletes: false, allowed, moved, keep: &keep };
        let (next, r) = sync::run(Mode::TwoWay, root, base, w, &Filter::vault_default(), &c.sealed(&vault, k.clone()), &|p| sync::conflict_copy(p, "mac", "now"), &|_| false, &guard, &|_, _| {});
        *base = next;
        r
    };
    let (mut ba, mut bb, mut wa, mut wb) = (sync::Manifest::new(), sync::Manifest::new(), Walker::default(), Walker::default());
    std::fs::create_dir_all(a.join("Calendar")).unwrap();
    let names: Vec<String> = (0..40).map(|i| format!("2026-10-{:02} Sync {i}.md", i % 28 + 1)).collect();
    for n in &names { std::fs::write(a.join("Calendar").join(n), format!("---\ntype: Meeting\n---\n{n}\n")).unwrap(); }
    assert_eq!(round(&laptop, &key, &a, &mut ba, &mut wa, &[], &[]).pushed.len(), 40);
    assert_eq!(round(&colleague, &theirs, &b, &mut bb, &mut wb, &[], &[]).pulled.len(), 40);

    // the move on disk, and what the app keeps of it: the old path with the hash its content had
    std::fs::create_dir_all(a.join("Calendar/Meetings/2026")).unwrap();
    let moved: Vec<(String, String)> = names.iter().map(|n| {
        let from = format!("Calendar/{n}");
        let hash = sync::sha256_hex(&std::fs::read(a.join(&from)).unwrap());
        std::fs::rename(a.join(&from), a.join("Calendar/Meetings/2026").join(n)).unwrap();
        (from, hash)
    }).collect();
    let r = round(&laptop, &key, &a, &mut ba, &mut wa, &moved, &[]);
    assert_eq!((r.pushed.len(), r.deleted_remote.len(), r.held.len(), r.errors.len()), (40, 40, 0, 0), "{r:?}");
    // the other Mac sees the same content arrive at the new paths in that round: moves, not held deletes
    let r = round(&colleague, &theirs, &b, &mut bb, &mut wb, &[], &[]);
    assert_eq!((r.pulled.len(), r.deleted_local.len(), r.held.len()), (40, 40, 0), "{r:?}");
    assert!(names.iter().all(|n| b.join("Calendar/Meetings/2026").join(n).is_file() && !b.join("Calendar").join(n).exists()));
    std::fs::remove_dir_all(&a).ok();
    std::fs::remove_dir_all(&b).ok();
}

/// Filing the Inbox in a shared workspace (src-tauri/src/inbox.rs `accept`): each note gets its frontmatter written and is
/// moved to its folder, 40 of them with Accept all, far over the delete brake. The allowance is the hash the note had
/// before it was written (what `pagefiles::plan` keeps in `gone`, which the server still holds): one round pushes the
/// 40 new notes and deletes the 40 old paths, and the member's Mac gets moves, with 0 held. The frontmatter is written
/// after the move, because a member's Mac only reads a delete as a move while the content that arrives is the content that
/// left (a note edited in the same round would be held there).
#[test]
fn filing_the_inbox_of_a_shared_workspace_holds_nothing_on_a_members_mac() {
    use relay_remote::sync::{self, Filter, Guard, Mode, Walker};
    use relay_remote::vault::{Keys, VaultKey};
    let s = start("inbox");
    let lid = device("inbox-laptop");
    let (l, _) = client::pair(&pair_line(&s), &lid, "laptop").unwrap();
    let laptop = Client::new(&l.host, l.port, &l.fp, lid);
    let vault = laptop.vault_create("Team").unwrap().id;
    let key = Keys::from(VaultKey::generate());
    let (link, _) = laptop.vault_invite(&vault, "member", &key, &l.host, l.port).unwrap();
    let cid = device("inbox-colleague");
    let (line, _, theirs) = client::vault_join(&link, &cid, "colleague").unwrap();
    let colleague = Client::new(&line.host, line.port, &line.fp, cid);
    let dir = |t: &str| { let d = std::env::temp_dir().join(format!("relay-inbox-{t}-{}", std::process::id())); std::fs::remove_dir_all(&d).ok(); std::fs::create_dir_all(&d).unwrap(); d };
    let (a, b) = (dir("a"), dir("b"));
    let keep = |_: &str, _: &[u8]| Ok(());
    let round = |c: &Client, k: &Keys, root: &std::path::Path, base: &mut sync::Manifest, w: &mut Walker, moved: &[(String, String)]| {
        let guard = Guard { allow_deletes: false, allowed: &[], moved, keep: &keep };
        let (next, r) = sync::run(Mode::TwoWay, root, base, w, &Filter::vault_default(), &c.sealed(&vault, k.clone()), &|p| sync::conflict_copy(p, "mac", "now"), &|_| false, &guard, &|_, _| {});
        *base = next;
        r
    };
    let (mut ba, mut bb, mut wa, mut wb) = (sync::Manifest::new(), sync::Manifest::new(), Walker::default(), Walker::default());
    std::fs::create_dir_all(a.join("Inbox")).unwrap();
    let names: Vec<String> = (0..40).map(|i| format!("2026-10-{:02} {:04}.md", i % 28 + 1, 900 + i)).collect();
    for n in &names { std::fs::write(a.join("Inbox").join(n), format!("capture {n}\n")).unwrap(); }
    assert_eq!(round(&laptop, &key, &a, &mut ba, &mut wa, &[]).pushed.len(), 40);
    assert_eq!(round(&colleague, &theirs, &b, &mut bb, &mut wb, &[]).pulled.len(), 40);

    // the filing in a shared workspace (inbox.rs `accept` with `defer`): the note moves as it is, its old path let through
    // with the hash it had; the frontmatter is written in a round after (`finish`)
    std::fs::create_dir_all(a.join("Contexts/Agency/Documents")).unwrap();
    let moved: Vec<(String, String)> = names.iter().enumerate().map(|(i, n)| {
        let from = format!("Inbox/{n}");
        let hash = sync::sha256_hex(&std::fs::read(a.join(&from)).unwrap());
        std::fs::rename(a.join(&from), a.join(format!("Contexts/Agency/Documents/Note {i}.md"))).unwrap();
        (from, hash)
    }).collect();
    let r = round(&laptop, &key, &a, &mut ba, &mut wa, &moved);
    assert_eq!((r.pushed.len(), r.deleted_remote.len(), r.held.len(), r.errors.len()), (40, 40, 0, 0), "{r:?}");
    // the member's Mac sees the same content arrive at the new paths: moves, not held deletes
    let r = round(&colleague, &theirs, &b, &mut bb, &mut wb, &[]);
    assert_eq!((r.pulled.len(), r.deleted_local.len(), r.held.len()), (40, 40, 0), "{r:?}");
    // then the frontmatter, an edit like any other
    for i in 0..40 {
        let p = a.join(format!("Contexts/Agency/Documents/Note {i}.md"));
        let old = std::fs::read_to_string(&p).unwrap();
        std::fs::write(&p, format!("---\ntype: Document\nabout: \"[[Northwind Portal]]\"\n---\n\n{old}")).unwrap();
    }
    let r = round(&laptop, &key, &a, &mut ba, &mut wa, &[]);
    assert_eq!((r.pushed.len(), r.held.len(), r.errors.len()), (40, 0, 0), "{r:?}");
    let r = round(&colleague, &theirs, &b, &mut bb, &mut wb, &[]);
    assert_eq!((r.pulled.len(), r.held.len()), (40, 0), "{r:?}");
    assert!((0..40).all(|i| std::fs::read_to_string(b.join(format!("Contexts/Agency/Documents/Note {i}.md"))).is_ok_and(|t| t.starts_with("---\ntype: Document"))));
    assert!(std::fs::read_dir(b.join("Inbox")).map_or(true, |d| d.count() == 0));
    std::fs::remove_dir_all(&a).ok();
    std::fs::remove_dir_all(&b).ok();
}

/// A shared vault's live channel against the real binary (docs/workspaces.md, Live channel): two members get each
/// other's sealed frames within moments, a short drop resumes from where it was, a restart of the server starts over
/// and the rounds catch up, the walls hold (an outsider, another version, a frame too big), and a member removed loses
/// its stream at once.
#[test]
fn a_shared_vaults_live_channel() {
    use relay_remote::channel::{Channel, Event};
    use relay_remote::vault::{Keys, VaultKey};
    use serde_json::json;
    use std::sync::mpsc;
    let s = start("channel");
    let lid = device("chan-laptop");
    let (l, _) = client::pair(&pair_line(&s), &lid, "laptop").unwrap();
    let laptop = Client::new(&l.host, l.port, &l.fp, lid.clone());
    let vault = laptop.vault_create("Team").unwrap().id;
    let key = Keys::from(VaultKey::generate());
    let (link, _) = laptop.vault_invite(&vault, "member", &key, &l.host, l.port).unwrap();
    let cid = device("chan-colleague");
    let (line, _, theirs) = client::vault_join(&link, &cid, "colleague").unwrap();
    let colleague = Client::new(&line.host, line.port, &line.fp, cid.clone());
    let doc = key.name("Projects/Acme.md");

    // the walls: another paired device is no member, a stranger gets no further than the handshake, another version
    // of the stream is refused
    assert_eq!(paired(&s, "chan-other").vault_stream(&vault, 0, "").err().unwrap(), "no such vault");
    assert!(laptop.call(json!({"op": "vault_stream", "vault": vault, "v": 2})).unwrap_err().contains("version"));
    // a phone (a linked device) gets no vault ops at all
    assert!(linked(&laptop, "chan-phone").vault_stream(&vault, 0, "").err().unwrap().contains("not allowed"));

    // a raw stream read below never waits forever: shut after 10 s, the read returns and the test fails instead
    let deadline = |w: &relay_remote::tls::Writer| { let w = w.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(10)); w.shutdown(); }); };
    let chan = |c: &Client, k: &Keys| {
        let (tx, rx) = mpsc::channel();
        let ch = Channel::start(c.clone(), &vault, k.clone(), move |e| { tx.send(e).ok(); });
        (ch, rx)
    };
    let wait = |rx: &mpsc::Receiver<Event>, f: &dyn Fn(&Event) -> bool, secs: u64| -> Event {
        let until = Instant::now() + Duration::from_secs(secs);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let e = rx.recv_timeout(left).unwrap_or_else(|_| panic!("nothing within {secs} s"));
            if f(&e) { return e; }
        }
    };
    let live = |e: &Event| matches!(e, Event::Live { .. });
    let (a, ra) = chan(&laptop, &key);
    let (b, rb) = chan(&colleague, &theirs);
    wait(&ra, &live, 10);
    wait(&rb, &live, 10);

    // an update from the laptop reaches the colleague, opened, within a moment; the laptop does not get its own back
    let t = Instant::now();
    a.send("update", &doc, b"first edit").unwrap();
    let Event::Frame(f) = wait(&rb, &|e| matches!(e, Event::Frame(_)), 5) else { unreachable!() };
    assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
    assert_eq!((f.kind.as_str(), f.doc.as_str(), f.body.as_slice(), f.seq, f.from.as_str()), ("update", doc.as_str(), &b"first edit"[..], 1, &lid.fingerprint()[..16]));
    b.send("awareness", &doc, b"cursor 12").unwrap();
    let Event::Frame(f) = wait(&ra, &|e| matches!(e, Event::Frame(_)), 5) else { unreachable!() };
    assert_eq!((f.kind.as_str(), f.seq, f.body.as_slice()), ("awareness", 0, &b"cursor 12"[..]));
    assert!(ra.try_recv().is_err(), "nothing else, and never its own frame");
    // the server keeps none of it on disk
    let on_disk = |needle: &str| walk(&s.data).iter().any(|p| std::fs::read(p).is_ok_and(|b| String::from_utf8_lossy(&b).contains(needle)));
    assert!(!on_disk("first edit") && !on_disk(&doc), "frames are never stored");
    // the one-request mode goes on next to a stream: a round's manifest still answers
    colleague.call(json!({"op": "vault_manifest", "vault": vault})).unwrap();

    // a short drop: a stream opened again with what it saw last gets what it missed, in order
    let (hello, _r, w) = colleague.vault_stream(&vault, 0, "").unwrap();
    let (seq, epoch) = (hello["seq"].as_u64().unwrap(), hello["epoch"].as_str().unwrap().to_string());
    w.shutdown();
    a.send("update", &doc, b"second").unwrap();
    a.send("update", &doc, b"third").unwrap();
    let (hello, mut r, w) = colleague.vault_stream(&vault, seq, &epoch).unwrap();
    deadline(&w);
    assert_eq!(hello["resumed"], true);
    let mut got = vec![];
    for _ in 0..2 { let mut l = String::new(); r.read_line(&mut l).unwrap(); let v: serde_json::Value = serde_json::from_str(&l).expect("a missed frame within 10 s"); got.push(v["seq"].as_u64().unwrap()); }
    assert_eq!(got, vec![seq + 1, seq + 2]);
    w.shutdown();
    // another epoch (a server restarted since) does not resume
    assert_eq!(colleague.vault_stream(&vault, seq, "0000000000000000").unwrap().0["resumed"], false);

    // a frame over the limit closes that stream with the reason, the others go on
    let (_, mut r, mut w) = colleague.vault_stream(&vault, 0, "").unwrap();
    deadline(&w);
    w.write_all(format!("{}\n", json!({"t": "frame", "kind": "update", "doc": doc, "n": 1, "body": "ab".repeat(relay_remote::channel::MAX_BODY + 1)})).as_bytes()).unwrap();
    let mut l = String::new();
    while r.read_line(&mut l).is_ok_and(|n| n > 0) && !l.contains("bye") { l.clear(); }
    assert!(l.contains("too big"), "{l}");
    a.send("update", &doc, b"still live").unwrap();
    wait(&rb, &|e| matches!(e, Event::Frame(f) if f.body == b"still live"), 5);

    // the server restarts: both come back by themselves, told some may be missing, and frames flow again
    let s = restart(s);
    wait(&ra, &|e| matches!(e, Event::Live { resumed: false }), 30);
    wait(&rb, &|e| matches!(e, Event::Live { resumed: false }), 30);
    a.send("update", &doc, b"after restart").unwrap();
    wait(&rb, &|e| matches!(e, Event::Frame(f) if f.body == b"after restart" && f.seq == 1), 5);

    // removed: the colleague's stream ends at once, and a new one is refused
    laptop.vault_remove(&vault, &cid.fingerprint()).unwrap();
    let Event::Down(why) = wait(&rb, &|e| matches!(e, Event::Down(_)), 5) else { unreachable!() };
    assert!(why.contains("no longer a member"), "{why}");
    // (a device that only came in for this vault is not paired here any more at all)
    assert!(colleague.vault_stream(&vault, 0, "").is_err());
    assert!(a.live());
    a.stop();
    b.stop();
    drop(s);
}


/// One member's Mac for the key rotation tests: its client and its key file (what `keep_keys` saved last).
struct Member { c: Client, fp: String, file: std::sync::Arc<std::sync::Mutex<String>> }
impl Member {
    fn new(c: &Client, id: &Identity, keys: &relay_remote::vault::Keys) -> Member {
        let mut k = keys.clone();
        k.ensure();
        Member { c: c.clone(), fp: id.fingerprint(), file: std::sync::Arc::new(std::sync::Mutex::new(k.format())) }
    }
    fn keys(&self) -> relay_remote::vault::Keys { relay_remote::vault::Keys::parse(&self.file.lock().unwrap()).unwrap() }
    fn remote(&self, vault: &str) -> relay_remote::vault::SealedRemote { self.c.sealed(vault, self.keys()) }
    fn save(&self) -> impl Fn(&relay_remote::vault::Keys) -> Result<(), String> { let f = self.file.clone(); move |k| { *f.lock().unwrap() = k.format(); Ok(()) } }
    /// A round's key step, saving as the app does.
    fn step(&self, vault: &str) -> relay_remote::vault::KeyStep { self.remote(vault).keep_keys(&self.save()).unwrap() }
    /// An invite this Mac makes, remembered in its key file as the app does.
    fn invite(&self, t: &Team, role: &str) -> String {
        let keys = self.keys();
        let (link, inv) = self.c.vault_invite(&t.vault, role, &keys, &t.host, t.port).unwrap();
        let mut k = self.keys();
        k.invites.push(relay_remote::vault::Invited { id: inv.id, secret: relay_remote::proto::PairLine::parse(&link).unwrap().secret.unwrap(), role: role.into(), epoch: keys.epoch(), expires: inv.expires });
        *self.file.lock().unwrap() = k.format();
        link
    }
}
fn join(link: &str, tag: &str) -> (Member, Identity) {
    let id = device(tag);
    let (line, _, k) = client::vault_join(link, &id, tag).unwrap();
    (Member::new(&Client::new(&line.host, line.port, &line.fp, id.clone()), &id, &k), id)
}
fn rounds(t: &Team, ms: &[&Member], n: usize) { for _ in 0..n { for m in ms { m.step(&t.vault); } } }
fn vault_json(t: &Team) -> PathBuf { t.s.data.join("vaults").join(&t.vault).join("vault.json") }
fn edit_vault(t: &Team, f: impl FnOnce(&mut serde_json::Value)) {
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(vault_json(t)).unwrap()).unwrap();
    f(&mut v);
    std::fs::write(vault_json(t), v.to_string()).unwrap();
}
fn list_of(t: &Team, m: &Member) -> relay_remote::members::List {
    let entries: Vec<relay_remote::members::Entry> = serde_json::from_value(m.c.call(serde_json::json!({"op": "vault_log", "vault": t.vault})).unwrap()["entries"].clone()).unwrap();
    relay_remote::members::check(&t.vault, &entries, None).unwrap().0
}
/// A team of three on the member list: the laptop (admin, its creator), the colleague (`b_role`) and a third member,
/// each invited with a link that names the creator and the list's head, each added by the laptop.
fn trio(tag: &str, b_role: &str) -> (Team, Member, Member, Member) {
    let t = team(tag);
    let a = Member::new(&t.laptop, &t.lid, &t.key);
    // as the app does right after making a workspace: the member list first
    a.remote(&t.vault).start(&a.save()).unwrap();
    rounds(&t, &[&a], 1);
    let (b, _) = join(&a.invite(&t, b_role), &format!("{tag}-b"));
    rounds(&t, &[&b, &a], 1);
    let (c, _) = join(&a.invite(&t, "member"), &format!("{tag}-c"));
    rounds(&t, &[&c, &a, &b, &c], 2);
    let l = list_of(&t, &a);
    assert_eq!((l.members.len(), l.admin(&b.fp), b.keys().head.unwrap().0, c.keys().joined.is_none()), (3, b_role == "admin", l.len, true));
    (t, a, b, c)
}

/// A file put or deleted on the server tells the other members' live streams, so their Relay runs a round at once;
/// the member who wrote it hears nothing.
#[test]
fn a_file_written_wakes_the_other_members_rounds() {
    use relay_remote::channel::Event;
    use relay_remote::sync::Remote;
    let (t, a, b, _c) = trio("files", "member");
    let (_ca, ra) = events(&t.laptop, &t.vault, &a.keys());
    let (_cb, rb) = events(&b.c, &t.vault, &b.keys());
    wait_for(&ra, 10, |e| matches!(e, Event::Live { .. }));
    wait_for(&rb, 10, |e| matches!(e, Event::Live { .. }));
    let r = a.remote(&t.vault);
    r.manifest().unwrap();
    r.put("Projects/Plan.md", b"one", 1, "").unwrap();
    wait_for(&rb, 5, |e| *e == Event::Files);
    let etag = r.manifest().unwrap()["Projects/Plan.md"].hash.clone();
    r.delete("Projects/Plan.md", &etag).unwrap();
    wait_for(&rb, 5, |e| *e == Event::Files);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!ra.try_iter().any(|e| e == Event::Files), "never its own");
}

/// Key rotation on the member list, with the app's own calls against the real binary (docs/workspaces.md): the third
/// member is removed (a signed entry), the admin's round rotates for exactly the members the list has, the colleague
/// (offline meanwhile) is refused with the old key, takes the new one and goes on. The removed member cannot open what
/// is written after, from the server (refused) or its disk.
#[test]
fn a_removed_member_reads_nothing_written_after_the_key_changes() {
    use relay_remote::sync::Remote;
    let (t, a, b, c) = trio("rotate", "member");
    a.remote(&t.vault).remove(&c.fp, &a.save()).unwrap();
    assert!(list_of(&t, &a).pending.is_some());
    let st = a.step(&t.vault);
    assert_eq!((st.errors.len(), a.keys().epoch()), (0, 1), "{st:?}");
    let ra = a.remote(&t.vault);
    ra.manifest().unwrap();
    ra.put("Projects/Plan.md", b"after the key changed", 5, "").unwrap();
    let rb = b.remote(&t.vault);
    rb.manifest().unwrap();
    assert_eq!(rb.put("notes.md", b"from b", 6, "").unwrap_err(), "key changed");
    assert!(b.step(&t.vault).errors.is_empty());
    let rb = b.remote(&t.vault);
    assert_eq!(rb.manifest().unwrap().keys().collect::<Vec<_>>(), ["Projects/Plan.md"]);
    assert_eq!(rb.get("Projects/Plan.md").unwrap(), b"after the key changed");
    rb.put("notes.md", b"from b", 6, "").unwrap();
    assert!(c.remote(&t.vault).manifest().is_err());
    let blob = std::fs::read(t.s.data.join("vaults").join(&t.vault).join("blobs").join(a.keys().name("Projects/Plan.md"))).unwrap();
    assert!(c.keys().open_data(&a.keys().name("Projects/Plan.md"), &blob).unwrap_err().contains("not on this Mac"));
    let (ca, _) = events(&t.laptop, &t.vault, &a.keys());
    let (_cb, rx) = events(&b.c, &t.vault, &b.keys());
    wait_for(&rx, 10, |e| matches!(e, relay_remote::channel::Event::Live { .. }));
    std::thread::sleep(Duration::from_millis(300));
    ca.send("update", &"d".repeat(64), b"new epoch").unwrap();
    let len = list_of(&t, &a).len;
    match wait_for(&rx, 10, |e| matches!(e, relay_remote::channel::Event::Frame(_))) {
        relay_remote::channel::Event::Frame(f) => assert_eq!((f.body.as_slice(), f.list.starts_with(&format!("{len}:"))), (&b"new epoch"[..], true)),
        _ => unreachable!(),
    }
    ca.stop();
}

/// The server alone makes epoch 1 with a key of its own: the list names no such key, so no member takes it, and
/// nothing goes out under any key meanwhile.
#[test]
fn a_server_that_seals_its_own_key_is_refused() {
    use relay_remote::sync::Remote;
    let (t, _a, b, _c) = trio("rotate-forged", "member");
    let evil = relay_remote::vault::VaultKey::generate();
    let pk = b.keys().public();
    let sealed = relay_remote::vault::seal_for(&pk, &t.vault, 1, &b.fp, &relay_remote::tls::unhex(&evil.to_hex()).unwrap()).unwrap();
    edit_vault(&t, |v| { v["epoch"] = serde_json::json!(1); v["keys"] = serde_json::json!({"1": {b.fp.clone(): sealed}}); });
    b.step(&t.vault);
    assert_eq!(b.keys().epoch(), 0);
    let r = b.remote(&t.vault);
    r.manifest().unwrap();
    assert_eq!(r.put("x.md", b"x", 1, "").unwrap_err(), "key changed", "nothing goes out under any key");
}

/// An entry the server writes itself (it has no member's identity) breaks the list for every Mac: they warn and take
/// nothing. A member cannot append one either: the server takes only entries that check.
#[test]
fn a_forged_member_list_entry_is_refused() {
    let (t, a, b, c) = trio("rotate-forged-entry", "member");
    let head = b.keys().head.clone();
    let l = list_of(&t, &a);
    let forged = relay_remote::members::Entry { seq: l.len, prev: l.head.clone(), kind: "promote".into(), fp: c.fp.clone(), by: a.fp.clone(), sig: "0".repeat(128), ..Default::default() };
    assert!(c.c.call(serde_json::json!({"op": "vault_append", "vault": t.vault, "entry": forged})).is_err(), "by someone else");
    edit_vault(&t, |v| v["log"].as_array_mut().unwrap().push(serde_json::to_value(&forged).unwrap()));
    let st = b.step(&t.vault);
    assert!(st.warnings.iter().any(|w| w.contains("not signed")), "{st:?}");
    assert_eq!(b.keys().head, head, "nothing taken");
}

/// The server holds the newest entries back from one member: that member notices from another member's record, which
/// names a longer list. A fork (another entry at a length already seen) stops the member that saw the first one.
#[test]
fn a_withheld_tail_and_a_fork_are_noticed() {
    use relay_remote::sync::Remote;
    let (t, a, b, c) = trio("rotate-withheld", "member");
    let l = list_of(&t, &a);
    let ka = a.keys();
    let x1 = ka.sign_entry(&t.vault, &l, &a.fp, relay_remote::members::Entry { kind: "promote".into(), fp: c.fp.clone(), ..Default::default() });
    let x2 = ka.sign_entry(&t.vault, &l, &a.fp, relay_remote::members::Entry { kind: "promote".into(), fp: b.fp.clone(), ..Default::default() });
    a.c.call(serde_json::json!({"op": "vault_append", "vault": t.vault, "entry": x1})).unwrap();
    a.step(&t.vault);
    let ra = a.remote(&t.vault);
    ra.manifest().unwrap();
    ra.put("after.md", b"written with the longer list", 1, "").unwrap();
    // the server drops the entry again for b
    edit_vault(&t, |v| { v["log"].as_array_mut().unwrap().pop(); });
    let rb = b.remote(&t.vault);
    rb.keep_keys(&b.save()).unwrap();
    rb.manifest().unwrap();
    assert!(rb.list_warnings().iter().any(|w| w.contains("newer member list")), "{:?}", rb.list_warnings());
    // a fork: c sees one entry at that length, then the server shows it another one
    edit_vault(&t, |v| v["log"].as_array_mut().unwrap().push(serde_json::to_value(&x1).unwrap()));
    c.step(&t.vault);
    edit_vault(&t, |v| { let log = v["log"].as_array_mut().unwrap(); log.pop(); log.push(serde_json::to_value(&x2).unwrap()); });
    // the next entry, on the other history: c sees it does not follow what it checked
    let l2 = list_of(&t, &a);
    let x3 = ka.sign_entry(&t.vault, &l2, &a.fp, relay_remote::members::Entry { kind: "demote".into(), fp: b.fp.clone(), ..Default::default() });
    edit_vault(&t, |v| v["log"].as_array_mut().unwrap().push(serde_json::to_value(&x3).unwrap()));
    let st = c.step(&t.vault);
    assert!(st.warnings.iter().any(|w| w.contains("fork")), "{st:?}");
}

/// A removed admin, with the server's help (it lists them as admin again), signs a key change: the server's own check
/// refuses it, and a member that gets it anyway takes nothing.
#[test]
fn a_removed_admin_and_the_server_cannot_change_the_key() {
    let (t, a, b, c) = trio("rotate-removed-admin", "admin");
    a.remote(&t.vault).remove(&b.fp, &a.save()).unwrap();
    let l = list_of(&t, &a);
    let entry = b.keys().sign_entry(&t.vault, &l, &b.fp, relay_remote::members::Entry { kind: "rekey".into(), epoch: 1, h: "9".repeat(64), ..Default::default() });
    edit_vault(&t, |v| v["members"].as_array_mut().unwrap().push(serde_json::json!({"fp": b.fp, "name": "b", "role": "admin", "added": 0})));
    assert!(b.c.call(serde_json::json!({"op": "vault_rotate", "vault": t.vault, "epoch": 1, "keys": {}, "entry": entry})).is_err());
    edit_vault(&t, |v| v["log"].as_array_mut().unwrap().push(serde_json::to_value(&entry).unwrap()));
    let st = c.step(&t.vault);
    assert!(st.warnings.iter().any(|w| w.contains("no member")) && c.keys().epoch() == 0, "{st:?}");
}

/// Someone joins while a removal waits for its key change: the inviter adds them, the new key is made for exactly the
/// members the list has, and the joiner gets it.
#[test]
fn a_joiner_during_a_key_change_is_added_and_gets_the_new_key() {
    use relay_remote::sync::Remote;
    let (t, a, b, c) = trio("rotate-joiner", "member");
    let link = a.invite(&t, "member");
    a.remote(&t.vault).remove(&c.fp, &a.save()).unwrap();
    let (d, _) = join(&link, "rotate-joiner-d");
    rounds(&t, &[&d, &a, &b, &d, &a, &d, &b], 1);
    let l = list_of(&t, &a);
    assert!(l.members.contains_key(&d.fp) && l.pending.is_none() && l.epoch == 1, "{l:?}");
    assert_eq!((d.keys().epoch(), b.keys().epoch()), (1, 1));
    let ra = a.remote(&t.vault);
    ra.manifest().unwrap();
    ra.put("hi.md", b"hello", 1, "").unwrap();
    assert_eq!(d.remote(&t.vault).manifest().unwrap().keys().collect::<Vec<_>>(), ["hi.md"]);
}

/// The server makes a member admin in its own list: the member list does not follow, so that member makes no key
/// change, and the server refuses a key change it signs.
#[test]
fn a_promotion_by_the_server_alone_is_ignored() {
    let (t, a, b, c) = trio("rotate-promote", "member");
    edit_vault(&t, |v| { for m in v["members"].as_array_mut().unwrap() { if m["fp"] == b.fp.as_str() { m["role"] = serde_json::json!("admin"); } } });
    a.remote(&t.vault).remove(&c.fp, &a.save()).unwrap();
    b.step(&t.vault);
    assert_eq!((b.keys().epoch(), list_of(&t, &a).epoch), (0, 0));
    let l = list_of(&t, &a);
    let entry = b.keys().sign_entry(&t.vault, &l, &b.fp, relay_remote::members::Entry { kind: "rekey".into(), epoch: 1, h: "9".repeat(64), ..Default::default() });
    assert!(b.c.call(serde_json::json!({"op": "vault_rotate", "vault": t.vault, "epoch": 1, "keys": {}, "entry": entry})).unwrap_err().contains("not signed by an admin"));
}

/// Trusting a member's new keys while a removal waits for its key change: refused (they could be the removed one's).
#[test]
fn trusting_a_new_device_during_an_unfinished_removal_is_refused() {
    let (t, a, b, c) = trio("rotate-trust-pending", "member");
    a.remote(&t.vault).remove(&c.fp, &a.save()).unwrap();
    assert!(a.remote(&t.vault).trust(&b.fp, &a.save()).unwrap_err().contains("key has not changed"));
}

/// A member set up Relay again (new keys, still holding the vault key): an admin trusts it with a `device` entry, and
/// every other Mac follows the list. A key the server swapped in cannot be trusted.
#[test]
fn a_member_who_set_up_relay_again_is_trusted_by_hand() {
    let (t, a, b, c) = trio("rotate-trust", "member");
    let mut fresh = b.keys();
    (fresh.secret, fresh.sign) = (None, None);
    fresh.ensure();
    *b.file.lock().unwrap() = fresh.format();
    b.step(&t.vault);
    a.remote(&t.vault).trust(&b.fp, &a.save()).unwrap();
    c.step(&t.vault);
    assert_eq!(list_of(&t, &c).members[&b.fp].pk, fresh.public());
    let other = { let mut k = relay_remote::vault::Keys::from(relay_remote::vault::VaultKey::generate()); k.ensure(); k.public() };
    edit_vault(&t, |v| { for m in v["members"].as_array_mut().unwrap() { if m["fp"] == b.fp.as_str() { m["pk"] = serde_json::json!(other); } } });
    assert!(a.remote(&t.vault).trust(&b.fp, &a.save()).unwrap_err().contains("not signed by it"));
}

/// Two admins rotate at once: the server takes one, the other's round takes that key, they end on the same key.
#[test]
fn two_admins_rotating_at_once_end_on_one_key() {
    let (t, a, b, c) = trio("rotate-two", "admin");
    a.remote(&t.vault).remove(&c.fp, &a.save()).unwrap();
    std::thread::scope(|s| { s.spawn(|| a.step(&t.vault)); s.spawn(|| b.step(&t.vault)); });
    rounds(&t, &[&a, &b], 2);
    assert_eq!((a.keys().epoch(), b.keys().epoch()), (1, 1));
    assert_eq!(a.keys().get(1).unwrap().to_hex(), b.keys().get(1).unwrap().to_hex());
}

/// The admin stops after the server took its key change, before it saved the key: its next round takes it from the
/// list, sealed to itself. The secrets were saved before the server heard of them.
#[test]
fn a_lost_answer_before_saving_loses_nothing() {
    let (t, a, b, c) = trio("rotate-lost", "member");
    let info = t.laptop.call(serde_json::json!({"op": "vault_info", "vault": t.vault})).unwrap();
    let on_server = info["vault"]["members"].as_array().unwrap().iter().find(|m| m["fp"] == a.fp.as_str()).unwrap().clone();
    assert_eq!(on_server["pk"].as_str(), Some(a.keys().public().as_str()), "what the server has is what was saved");
    a.remote(&t.vault).remove(&c.fp, &a.save()).unwrap();
    assert!(a.remote(&t.vault).keep_keys(&|k| if k.epoch() == 1 { Err("stopped".into()) } else { Ok(()) }).is_err());
    assert_eq!(a.keys().epoch(), 0);
    rounds(&t, &[&a, &b], 1);
    assert_eq!((a.keys().epoch(), a.keys().get(1).unwrap().to_hex()), (1, b.keys().get(1).unwrap().to_hex()));
}

/// An admin still on the old key invites: refused; with the new key it works, and the joiner is added and reads all.
#[test]
fn an_invite_from_an_admin_still_on_the_old_key_is_refused() {
    use relay_remote::sync::Remote;
    let (t, a, b, c) = trio("rotate-invite", "member");
    a.remote(&t.vault).remove(&c.fp, &a.save()).unwrap();
    let old = a.keys();
    a.step(&t.vault);
    assert_eq!(t.laptop.vault_invite(&t.vault, "member", &old, &t.host, t.port).unwrap_err(), "key changed");
    let (n, _) = join(&a.invite(&t, "member"), "rotate-invite-new");
    assert_eq!(n.keys().epoch(), 1, "every key");
    rounds(&t, &[&n, &a, &b, &n], 1);
    let rb = b.remote(&t.vault);
    rb.manifest().unwrap();
    rb.put("x.md", b"x", 1, "").unwrap();
    assert_eq!(n.remote(&t.vault).manifest().unwrap().keys().collect::<Vec<_>>(), ["x.md"]);
}

/// After the key change the server (or a removed member through it) puts an epoch-0 record in: no member takes it.
#[test]
fn an_old_key_record_after_the_rotation_is_refused() {
    use relay_remote::sync::Remote;
    let (t, a, b, c) = trio("rotate-old", "member");
    a.remote(&t.vault).remove(&c.fp, &a.save()).unwrap();
    rounds(&t, &[&a, &b], 1);
    let k0 = t.key.get(0).unwrap();
    std::fs::write(t.s.data.join("vaults").join(&t.vault).join("blobs").join(k0.name("Planted.md")), k0.record("Planted.md", b"from the removed member", 1).unwrap()).unwrap();
    let r = b.remote(&t.vault);
    assert!(r.manifest().unwrap().get("Planted.md").is_none());
    assert!(r.bad().iter().any(|x| x.contains("old key")), "{:?}", r.bad());
}

/// A workspace from before the member list: its first admin on this version starts the list in one round, adding the
/// members whose keys are vouched for under the key then (trust on upgrade), as members. They take the list (its first
/// entry vouched for under epoch 0's key). Later rounds add nobody that way.
#[test]
fn an_existing_workspace_gets_a_member_list() {
    let t = team("rotate-migrate");
    let (a, b) = (Member::new(&t.laptop, &t.lid, &t.key), Member::new(&t.colleague, &t.cid, &t.key));
    rounds(&t, &[&b, &a, &b], 1);
    let l = list_of(&t, &a);
    assert_eq!((l.members.len(), l.admin(&a.fp), l.admin(&b.fp), b.keys().creator, b.keys().head.map(|h| h.0)), (2, true, false, Some(a.keys().identity()), Some(l.len)));
    // the server's own removal is refused now: the list decides; and the only admin cannot leave
    assert!(t.laptop.vault_remove(&t.vault, &b.fp).unwrap_err().contains("member list"));
    assert!(a.remote(&t.vault).remove(&a.fp, &a.save()).unwrap_err().contains("no admin left"));
}

/// An admin on the server before the list, whom another admin's upgrade added as a member (trust on upgrade): only an
/// admin of the list makes it an admin again, and the server's role follows. The last admin is never demoted.
#[test]
fn an_admin_of_the_list_makes_a_member_admin() {
    let t = team("rotate-promote");
    let (a, b) = (Member::new(&t.laptop, &t.lid, &t.key), Member::new(&t.colleague, &t.cid, &t.key));
    // b publishes its keys first, then is made admin on the server; a's round starts the list
    b.step(&t.vault);
    edit_vault(&t, |v| { for m in v["members"].as_array_mut().unwrap() { m["role"] = serde_json::json!("admin"); } });
    rounds(&t, &[&a, &b], 1);
    let role = |fp: &str| t.laptop.vault_info(&t.vault).unwrap().members.into_iter().find(|m| m.fp == fp).unwrap().role;
    assert!(!list_of(&t, &a).admin(&b.fp));
    assert_eq!(role(&b.fp), "member", "the server followed the list");
    assert!(b.remote(&t.vault).set_admin(&b.fp, true, &b.save()).unwrap_err().contains("only an admin"));
    a.remote(&t.vault).set_admin(&b.fp, true, &a.save()).unwrap();
    assert!(list_of(&t, &b).admin(&b.fp));
    assert_eq!(role(&b.fp), "admin");
    // b's own round sees it, and b may now demote a; demoting the last admin is refused
    assert!(b.step(&t.vault).admin);
    b.remote(&t.vault).set_admin(&a.fp, false, &b.save()).unwrap();
    assert_eq!(role(&a.fp), "member");
    assert!(b.remote(&t.vault).set_admin(&b.fp, false, &b.save()).unwrap_err().contains("no admin left"));
}

/// A member whose Relay publishes its keys only after an admin's upgrade made the list: trust on upgrade skipped it, so
/// it has no role on the list until an admin adds it, on the same proof (its keys vouched for under the newest key).
#[test]
fn an_admin_adds_a_member_that_upgraded_after_the_list() {
    let t = team("rotate-late");
    let (a, b) = (Member::new(&t.laptop, &t.lid, &t.key), Member::new(&t.colleague, &t.cid, &t.key));
    rounds(&t, &[&a], 1);
    b.step(&t.vault);
    assert!(!list_of(&t, &a).members.contains_key(&b.fp));
    assert_eq!(a.step(&t.vault).listed.map(|l| l.contains(&b.fp)), Some(false));
    assert!(a.remote(&t.vault).set_admin(&b.fp, true, &a.save()).unwrap_err().contains("not on this workspace's member list"));
    assert!(b.remote(&t.vault).add_listed(&b.fp, &b.save()).unwrap_err().contains("only an admin"));
    a.remote(&t.vault).add_listed(&b.fp, &a.save()).unwrap();
    let l = list_of(&t, &b);
    assert!(l.members.contains_key(&b.fp) && !l.admin(&b.fp));
    a.remote(&t.vault).set_admin(&b.fp, true, &a.save()).unwrap();
    assert!(b.step(&t.vault).admin);
}

/// Two admins upgrade at once: one list wins, the other admin drops its own attempt and takes the winner's.
#[test]
fn two_admins_upgrading_at_once_end_on_one_list() {
    let t = team("rotate-migrate-two");
    edit_vault(&t, |v| { for m in v["members"].as_array_mut().unwrap() { m["role"] = serde_json::json!("admin"); } });
    let (a, b) = (Member::new(&t.laptop, &t.lid, &t.key), Member::new(&t.colleague, &t.cid, &t.key));
    std::thread::scope(|s| { s.spawn(|| a.step(&t.vault)); s.spawn(|| b.step(&t.vault)); });
    rounds(&t, &[&a, &b], 2);
    let (ka, kb) = (a.keys(), b.keys());
    assert_eq!(ka.creator, kb.creator, "one creator");
    assert_eq!(ka.head, kb.head);
}

/// A Mac that knows no creator (a workspace from before the list) is served a list the server made itself: a create,
/// adds and a key change of its own. Refused: its first entry is not vouched for under epoch 0's key.
#[test]
fn a_list_the_server_starts_itself_is_refused() {
    let t = team("rotate-server-list");
    let b = Member::new(&t.colleague, &t.cid, &t.key);
    let mut evil = relay_remote::vault::Keys::from(relay_remote::vault::VaultKey::generate());
    evil.ensure();
    let efp = "e".repeat(64);
    let create = evil.creation(&t.vault, &efp);
    let l0 = relay_remote::members::check(&t.vault, std::slice::from_ref(&create), None).unwrap().0;
    let rekey = evil.sign_entry(&t.vault, &l0, &efp, relay_remote::members::Entry { kind: "rekey".into(), epoch: 1, h: "9".repeat(64), ..Default::default() });
    edit_vault(&t, |v| { v["log"] = serde_json::json!([create, rekey]); v["epoch"] = serde_json::json!(1); });
    let st = b.step(&t.vault);
    assert!(st.warnings.iter().any(|w| w.contains("not started by a member")) && b.keys().creator.is_none() && b.keys().epoch() == 0, "{st:?}");
}

/// The server drops the remover's own `remove` again: that admin saw it (its head moved on), so it warns and counts the
/// key as changing. An empty list after one was seen: the same.
#[test]
fn a_dropped_own_entry_or_an_emptied_list_is_held_back() {
    let (t, a, b, c) = trio("rotate-dropped", "member");
    a.remote(&t.vault).remove(&c.fp, &a.save()).unwrap();
    edit_vault(&t, |v| { v["log"].as_array_mut().unwrap().pop(); });
    let st = a.step(&t.vault);
    assert!(st.rekeying && st.warnings.iter().any(|w| w.contains("held back")) && a.keys().epoch() == 0, "{st:?}");
    edit_vault(&t, |v| v["log"] = serde_json::json!([]));
    let st = b.step(&t.vault);
    assert!(st.rekeying && st.warnings.iter().any(|w| w.contains("held back")), "{st:?}");
}

/// An older Relay (no key step) against a rotated workspace: its writes are refused, it pulls nothing it cannot open
/// and deletes nothing.
#[test]
fn an_old_relay_against_a_rotated_workspace_deletes_nothing() {
    use relay_remote::sync::{self, Filter, Guard, Mode, Remote, Walker};
    let (t, a, b, c) = trio("rotate-oldapp", "member");
    let dir = std::env::temp_dir().join(format!("relay-rotate-oldapp-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let keep = |_: &str, _: &[u8]| Ok(());
    let guard = Guard { allow_deletes: false, allowed: &[], moved: &[], keep: &keep };
    let old = relay_remote::vault::Keys::from(t.key.get(0).unwrap().clone());
    let (mut base, mut w) = (sync::Manifest::new(), Walker::default());
    let mut round = || { let (n, r) = sync::run(Mode::TwoWay, &dir, &base, &mut w, &Filter::vault_default(), &b.c.sealed(&t.vault, old.clone()), &|p| sync::conflict_copy(p, "mac", "now"), &|_| false, &guard, &|_, _| {}); base = n; r };
    std::fs::write(dir.join("mine.md"), "before").unwrap();
    assert_eq!(round().pushed, vec!["mine.md"]);
    a.remote(&t.vault).remove(&c.fp, &a.save()).unwrap();
    a.step(&t.vault);
    let ra = a.remote(&t.vault);
    ra.manifest().unwrap();
    ra.put("new.md", b"under key 1", 2, "").unwrap();
    std::fs::write(dir.join("mine.md"), "after").unwrap();
    let r = round();
    assert!(r.pushed.is_empty() && r.pulled.is_empty() && r.deleted_local.is_empty() && !r.errors.is_empty(), "{r:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A team for the live channel tests: the laptop (admin) and a colleague who joined with a link, and the vault key.
struct Team { s: Server, laptop: Client, lid: Identity, colleague: Client, cid: Identity, vault: String, key: relay_remote::vault::Keys, host: String, port: u16 }
fn team(tag: &str) -> Team {
    use relay_remote::vault::{Keys, VaultKey};
    let s = start(tag);
    let lid = device(&format!("{tag}-laptop"));
    let (l, _) = client::pair(&pair_line(&s), &lid, "laptop").unwrap();
    let laptop = Client::new(&l.host, l.port, &l.fp, lid.clone());
    let vault = laptop.vault_create("Team").unwrap().id;
    let key = Keys::from(VaultKey::generate());
    let (link, _) = laptop.vault_invite(&vault, "member", &key, &l.host, l.port).unwrap();
    let cid = device(&format!("{tag}-colleague"));
    let (line, _, _) = client::vault_join(&link, &cid, "colleague").unwrap();
    let colleague = Client::new(&line.host, line.port, &line.fp, cid.clone());
    Team { s, laptop, lid, colleague, cid, vault, key, host: l.host.clone(), port: l.port }
}
/// A raw stream's connection is shut after `secs`: a read on it never waits longer, the test fails instead of hanging.
fn deadline(w: &relay_remote::tls::Writer, secs: u64) { let w = w.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(secs)); w.shutdown(); }); }
/// Lines of a raw stream until it ends: (frames read, the bye's reason if one came).
fn drain(r: &mut impl BufRead) -> (usize, String) {
    let (mut frames, mut l) = (0, String::new());
    loop {
        l.clear();
        if !r.read_line(&mut l).is_ok_and(|n| n > 0) { return (frames, String::new()); }
        let v: serde_json::Value = serde_json::from_str(&l).unwrap_or_default();
        match v["t"].as_str() { Some("frame") => frames += 1, Some("bye") => return (frames, v["why"].as_str().unwrap_or("").into()), _ => {} }
    }
}
fn events(c: &Client, vault: &str, key: &relay_remote::vault::Keys) -> (relay_remote::channel::Channel, std::sync::mpsc::Receiver<relay_remote::channel::Event>) {
    let (tx, rx) = std::sync::mpsc::channel();
    (relay_remote::channel::Channel::start(c.clone(), vault, key.clone(), move |e| { tx.send(e).ok(); }), rx)
}
fn wait_for(rx: &std::sync::mpsc::Receiver<relay_remote::channel::Event>, secs: u64, f: impl Fn(&relay_remote::channel::Event) -> bool) -> relay_remote::channel::Event {
    let until = Instant::now() + Duration::from_secs(secs);
    loop {
        let e = rx.recv_timeout(until.saturating_duration_since(Instant::now())).unwrap_or_else(|_| panic!("nothing within {secs} s"));
        if f(&e) { return e; }
    }
}

/// A member whose Relay stops reading while another sends a lot: it loses its stream (its queue is bounded in bytes),
/// the others keep getting every frame, and the server stays responsive (a removal answers at once).
#[test]
fn a_live_channel_survives_a_member_that_stops_reading() {
    use relay_remote::channel::Event;
    let t = team("stall");
    let doc = t.key.name("Big.md");
    // the colleague's second stream: opened, never read
    let (_, mut stalled, sw) = t.colleague.vault_stream(&t.vault, 0, "").unwrap();
    deadline(&sw, 60);
    let (b, rb) = events(&t.colleague, &t.vault, &t.key);
    let (a, ra) = events(&t.laptop, &t.vault, &t.key);
    wait_for(&rb, 10, |e| matches!(e, Event::Live { .. }));
    wait_for(&ra, 10, |e| matches!(e, Event::Live { .. }));
    // 250 frames of 200 KB: some 100 MB in hex, far past what a socket and the queue of the stream nobody reads hold
    let big = vec![7u8; 200 << 10];
    // five at a time: sent all at once, a slow machine's reader falls a whole queue behind and is dropped as well
    for _ in 0..50 {
        for _ in 0..5 { a.send("update", &doc, &big).unwrap(); }
        for _ in 0..5 { if let Event::Frame(f) = wait_for(&rb, 60, |e| matches!(e, Event::Frame(_))) { assert_eq!(f.body.len(), big.len()); } }
    }
    // the stalled stream was dropped: what was in flight, then the end, well before its own deadline
    let t0 = Instant::now();
    let (frames, _) = drain(&mut stalled);
    assert!(frames < 250 && t0.elapsed() < Duration::from_secs(30), "{frames} frames, {:?}", t0.elapsed());
    // and the server answers at once
    let t0 = Instant::now();
    t.laptop.vault_remove(&t.vault, &t.cid.fingerprint()).unwrap();
    assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
    wait_for(&rb, 5, |e| matches!(e, Event::Down(why) if why.contains("no longer a member")));
    a.stop();
    b.stop();
}

/// The walls of the live channel: a few streams per device, a rate limit, no stream before joining, a frame played
/// again or reflected is not passed on twice, and a revoke by the CLI (another process) closes a stream within seconds.
#[test]
fn a_live_channel_walls() {
    use relay_remote::channel::Event;
    use relay_remote::tls::hex;
    use serde_json::json;
    let t = team("chanwall");
    let doc = t.key.name("Notes.md");
    let port: u16 = t.laptop.addr.rsplit(':').next().unwrap().parse().unwrap();

    // a fifth stream of one device closes its first
    let mut first = t.colleague.vault_stream(&t.vault, 0, "").unwrap();
    deadline(&first.2, 20);
    let rest: Vec<_> = (0..4).map(|_| t.colleague.vault_stream(&t.vault, 0, "").unwrap()).collect();
    assert_eq!(drain(&mut first.1).1, "too many streams");
    for (_, _, w) in &rest { w.shutdown(); }

    // more lines than the rate allows (pings count too): closed with the reason
    let (_, mut r, mut w) = t.colleague.vault_stream(&t.vault, 0, "").unwrap();
    deadline(&w, 20);
    for _ in 0..400 { if w.write_all(b"{\"t\":\"ping\"}\n").is_err() { break; } }
    assert_eq!(drain(&mut r).1, "too many frames");

    // a device let through the handshake by an open invite, that has not joined: no stream
    let (_, _) = t.laptop.vault_invite(&t.vault, "member", &t.key, "127.0.0.1", port).unwrap();
    let sid = device("chanwall-stranger");
    let stranger = Client::new("127.0.0.1", port, &t.laptop.fp, sid);
    assert!(stranger.vault_stream(&t.vault, 0, "").err().unwrap().contains("not paired"));

    // played again (same n) or reflected (this device's own): passed on once, and never to itself
    let (a, ra) = events(&t.laptop, &t.vault, &t.key);
    wait_for(&ra, 10, |e| matches!(e, Event::Live { .. }));
    let (_, _r2, mut w2) = t.colleague.vault_stream(&t.vault, 0, "").unwrap();
    let me = &t.cid.fingerprint()[..16];
    let frame = |n: u64, body: &[u8], from: &str| format!("{}\n", json!({"t": "frame", "kind": "update", "doc": doc, "n": n, "body": hex(&t.key.seal_frame(&t.vault, "update", &doc, from, n, body).unwrap().2)}));
    w2.write_all(frame(5, b"once", me).as_bytes()).unwrap();
    w2.write_all(frame(5, b"once", me).as_bytes()).unwrap();
    w2.write_all(frame(4, b"older", me).as_bytes()).unwrap();
    w2.write_all(frame(6, b"next", me).as_bytes()).unwrap();
    let Event::Frame(f) = wait_for(&ra, 5, |e| matches!(e, Event::Frame(_))) else { unreachable!() };
    assert_eq!((f.n, f.body.as_slice()), (5, &b"once"[..]));
    let Event::Frame(f) = wait_for(&ra, 5, |e| matches!(e, Event::Frame(_))) else { unreachable!() };
    assert_eq!((f.n, f.body.as_slice()), (6, &b"next"[..]), "the repeat and the older one were dropped");
    // a second stream of the laptop's own device sends: the laptop's channel does not take it as another member's
    let (_, _r3, mut w3) = t.laptop.vault_stream(&t.vault, 0, "").unwrap();
    w3.write_all(frame(9, b"mine", &t.lid.fingerprint()[..16]).as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!ra.try_iter().any(|e| matches!(e, Event::Frame(_))), "its own frame came back");
    w2.shutdown();
    w3.shutdown();

    // revoked by the CLI, another process: the colleague's stream closes within a few seconds
    let (b, rb) = events(&t.colleague, &t.vault, &t.key);
    wait_for(&rb, 10, |e| matches!(e, Event::Live { .. }));
    let t0 = Instant::now();
    assert!(bin().args(["revoke", "colleague"]).env("RELAY_SERVER_DATA", &t.s.data).output().unwrap().status.success());
    wait_for(&rb, 10, |e| matches!(e, Event::Down(why) if why.contains("no longer a member")));
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    a.stop();
    b.stop();
}

/// A shared vault's documents (docs/workspaces.md, Documents): a note made a document on one Mac reaches another
/// through the log; edits made on both while apart end as one text; a live update arrives within a moment; a long log
/// is read a page at a time by a Mac starting from nothing; a rename keeps the document; a sidecar is a
/// document too; a removed member pulls nothing; the server stores only sealed parts, and only under the current key.
#[test]
fn a_shared_vaults_documents() {
    use relay_remote::channel::{Channel, Event};
    use relay_remote::docs::{listing, MANIFEST};
    use relay_remote::vault::{Keys, VaultKey};
    use serde_json::json;
    use std::sync::mpsc;
    use yrs::updates::decoder::Decode;
    use yrs::{ReadTxn, StateVector, Text, Transact, Update};
    let s = start("docs");
    let lid = device("docs-laptop");
    let (l, _) = client::pair(&pair_line(&s), &lid, "laptop").unwrap();
    let laptop = Client::new(&l.host, l.port, &l.fp, lid.clone());
    let vault = laptop.vault_create("Team").unwrap().id;
    let key = Keys::from(VaultKey::generate());
    let (link, _) = laptop.vault_invite(&vault, "member", &key, &l.host, l.port).unwrap();
    let cid = device("docs-colleague");
    let (line, _, theirs) = client::vault_join(&link, &cid, "colleague").unwrap();
    let colleague = Client::new(&line.host, line.port, &line.fp, cid.clone());
    let dirs = std::env::temp_dir().join(format!("relay-e2e-docs-{}", std::process::id()));
    let a = laptop.docs(&vault, key.clone(), &dirs.join("a"), &lid.fingerprint());
    let b = colleague.docs(&vault, theirs.clone(), &dirs.join("b"), &cid.fingerprint());
    // an edit as an editor makes it: the document's state into a Y.Doc, a change, the change as one update
    let edit = |d: &relay_remote::docs::Docs, id: &str, f: &dyn Fn(&yrs::TextRef, &mut yrs::TransactionMut)| {
        let doc = yrs::Doc::new();
        doc.transact_mut().apply_update(Update::decode_v1(&d.diff(id, &StateVector::default().encode_v1()).unwrap()).unwrap()).unwrap();
        let before = doc.transact().state_vector();
        let t = doc.get_or_insert_text("md");
        f(&t, &mut doc.transact_mut());
        let u = doc.transact().encode_state_as_update_v1(&before);
        d.apply_local(id, &u).unwrap();
    };
    use yrs::updates::encoder::Encode;

    // made on the laptop, there on the colleague's Mac after a sync: the manifest names it, the text is the same
    let id = a.create("Projects/Plan.md", "# Plan\n").unwrap();
    let changed = b.sync().unwrap();
    assert!(changed.contains(&MANIFEST.to_string()) && changed.contains(&id), "{changed:?}");
    assert_eq!((b.paths().get("Projects/Plan.md"), b.text(&id).as_str()), (Some(&id), "# Plan\n"));
    assert!(a.create("Projects/Plan.md", "again").is_err(), "a path is one document");

    // both edit while apart: each sync brings the other's, the text ends the same on both, with both edits in it
    edit(&a, &id, &|t, txn| t.insert(txn, 0, "A "));
    edit(&b, &id, &|t, txn| { let n = t.len(txn); t.insert(txn, n, "B\n"); });
    b.sync().unwrap();
    a.sync().unwrap();
    assert_eq!(a.text(&id), b.text(&id));
    assert!(a.text(&id).starts_with("A # Plan") && a.text(&id).ends_with("B\n"), "{}", a.text(&id));

    // live: the colleague's stream gets the laptop's update within a moment, and takes it
    let (tx, rx) = mpsc::channel();
    let ch = Channel::start(colleague.clone(), &vault, theirs.clone(), move |e| { tx.send(e).ok(); });
    let until = Instant::now() + Duration::from_secs(10);
    while !matches!(rx.recv_timeout(until.saturating_duration_since(Instant::now())), Ok(Event::Live { .. })) { assert!(Instant::now() < until, "not live"); }
    let t0 = Instant::now();
    edit(&a, &id, &|t, txn| t.insert(txn, 0, "L "));
    let (doc, seq, from, body) = loop {
        match rx.recv_timeout(Duration::from_secs(5)).expect("no live update") { Event::Doc { doc, seq, from, body } => break (doc, seq, from, body), _ => continue }
    };
    assert_eq!(from, &lid.fingerprint()[..16], "the server says who pushed it");
    assert!(t0.elapsed() < Duration::from_millis(500), "{:?}", t0.elapsed());
    let got = std::sync::Arc::new(std::sync::Mutex::new(0));
    { let g = got.clone(); b.subscribe(move |_, _| *g.lock().unwrap() += 1); }
    assert_eq!(b.take_live(&doc, seq, &from, &body).unwrap().as_deref(), Some(id.as_str()));
    assert!(b.text(&id).starts_with("L A "), "{}", b.text(&id));
    assert_eq!(*got.lock().unwrap(), 1, "the editor hears of it");
    ch.stop();

    // a long log: a Mac starting from nothing reads it a page at a time (no snapshot is written or read)
    for i in 0..1001 { edit(&a, &id, &|t, txn| { let n = t.len(txn); t.insert(txn, n, &format!("{i},")); }); }
    let list = listing(&laptop.call(json!({"op": "doc_list", "vault": vault})).unwrap());
    assert_eq!(list[&a.name(&id)], (1005, 0), "every update in the log, no snapshot");
    let page = colleague.call(json!({"op": "doc_pull", "vault": vault, "doc": a.name(&id), "since": 0, "limit": 10})).unwrap();
    assert_eq!((page["updates"].as_array().unwrap().len(), page["more"].as_bool()), (10, Some(true)));
    let fresh = colleague.docs(&vault, theirs.clone(), &dirs.join("c"), &cid.fingerprint());
    fresh.sync().unwrap();
    assert_eq!(fresh.text(&id), a.text(&id));

    // a rename changes the manifest only: same document, same history
    a.rename("Projects/Plan.md", "Projects/Plan 2.md").unwrap();
    b.sync().unwrap();
    assert_eq!((b.paths().get("Projects/Plan 2.md"), b.paths().contains_key("Projects/Plan.md")), (Some(&id), false));

    // a sidecar (comments, ticket 11) is a document of its own name
    let side = format!("{id}#comments");
    edit(&a, &side, &|t, txn| t.insert(txn, 0, "a comment"));
    b.sync().unwrap();
    assert_eq!(b.text(&side), "a comment");

    // export: the note written whole, once; a second export writes nothing
    let root = dirs.join("folder");
    let f = relay_remote::sync::Filter::vault_default();
    let (wrote, errors) = b.export(&root, &f, &|_, _| {});
    assert_eq!((wrote, errors), (vec!["Projects/Plan 2.md".to_string()], vec![]));
    assert_eq!(std::fs::read_to_string(root.join("Projects/Plan 2.md")).unwrap(), b.text(&id));
    assert!(b.export(&root, &f, &|_, _| {}).0.is_empty(), "unchanged: not written again");

    // on the server: nothing readable, and nothing under another key than the vault's
    let stored = s.data.join("vaults").join(&vault).join("docs").join(a.name(&id)).join("log").join(format!("{:012}", 1));
    assert!(!String::from_utf8_lossy(&std::fs::read(stored).unwrap()).contains("Plan"));
    // (a part under another key than the vault's is refused: docs.rs's unit test, a push needs its body after the line)

    // the colleague removed: no pull, no push, no list
    laptop.vault_remove(&vault, &cid.fingerprint()).unwrap();
    // (a device in no vault any more is not paired either: refused at the handshake, not with "no such vault")
    assert!(b.pull(&id).is_err());
    assert!(colleague.call(json!({"op": "doc_list", "vault": vault})).is_err());
    std::fs::remove_dir_all(&dirs).ok();
}

#[test]
fn health_answers_with_the_servers_own_certificate_only_that() {
    let s = start("health");
    let out = bin().arg("health").env("RELAY_SERVER_DATA", &s.data).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with(&format!("ok {}", env!("CARGO_PKG_VERSION"))));
    // the server's own certificate gets nothing else
    let port = serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(s.data.join("serve.json")).unwrap()).unwrap()["port"].as_u64().unwrap() as u16;
    let own = Identity::load_or_create(&s.data, "identity").unwrap();
    let as_server = Client::new("127.0.0.1", port, &own.fingerprint(), own);
    assert!(as_server.info().unwrap_err().contains("only health"));
    // a stranger does not get through the handshake
    assert!(Client::new("127.0.0.1", port, &as_server.fp, device("stranger")).call(serde_json::json!({"op": "health"})).is_err());
    // not serving: fails
    let gone = std::env::temp_dir().join(format!("relay-e2e-health-none-{}", std::process::id()));
    assert!(!bin().arg("health").env("RELAY_SERVER_DATA", &gone).output().unwrap().status.success());
    std::fs::remove_dir_all(&gone).ok();
}

// ---------- the team role (docs/workspaces.md, Teams)

/// `relay-server team <email>` on `s`: its invite link.
fn team_link(s: &Server, email: &str) -> relay_remote::team::Link {
    let out = bin().args(["team", email, "--host", "127.0.0.1"]).env("RELAY_SERVER_DATA", &s.data).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    relay_remote::team::Link::parse(String::from_utf8_lossy(&out.stdout).lines().find(|l| l.starts_with("relay://")).unwrap()).unwrap()
}
/// A device that logs in with the invite in `l`, as the app does.
fn team_login(l: &relay_remote::team::Link, tag: &str) -> Result<Client, String> {
    let id = device(tag);
    let c = Client::new(&l.host, l.port, &l.fp, id.clone());
    let (inv, code) = l.invite.clone().unwrap();
    c.call(serde_json::json!({"op": "team_login", "invite": inv, "proof": relay_remote::tls::proof(&code, &id.fingerprint(), &l.fp), "name": tag}))?;
    Ok(c)
}
/// The link for an invite `team_invite` answered.
fn invited(l: &relay_remote::team::Link, v: &serde_json::Value) -> relay_remote::team::Link {
    relay_remote::team::Link { invite: Some((v["invite"].as_str().unwrap().into(), v["code"].as_str().unwrap().into())), ..l.clone() }
}

/// A team server: the owner logs in with the link `relay-server team` printed (once), makes a workspace and invites a
/// member and a reader by email; the member gets the key from the server and writes, the reader reads and is refused
/// every write. A workspace admin gets no link for an account that is there already. Turned off, an account's device
/// connects no more. The end-to-end ops of a personal server are refused here.
#[test]
fn a_team_server_logs_in_with_invites_and_keeps_roles() {
    use relay_remote::sync::Remote;
    use relay_remote::vault::{Keys, VaultKey};
    use serde_json::json;
    let s = start("team");
    let link = team_link(&s, "Owner@Example.com");
    let owner = team_login(&link, "team-owner").unwrap();
    // the invite used and none open, no sign-in set: an unknown device is refused inside the handshake, with the alert
    // the app turns into words (servers.ts `refusedLogin`)
    let again = team_login(&link, "team-again").err().expect("an invite works once");
    assert!(again.contains("CertificateUnknown"), "{again}");
    let bare = relay_remote::team::Link { invite: None, ..link.clone() };
    let peek = Client::new(&bare.host, bare.port, &bare.fp, device("team-signin")).call(json!({"op": "team_info"})).unwrap_err();
    assert!(peek.contains("CertificateUnknown"), "{peek}");
    let me = owner.call(json!({"op": "team_me"})).unwrap();
    assert_eq!((me["email"].as_str(), me["admin"].as_bool()), (Some("owner@example.com"), Some(true)));
    // a team server is no personal one: no pairing, no end-to-end workspace
    for op in ["vault_create", "vault_invite", "pair"] { assert!(owner.call(json!({"op": op, "name": "x"})).unwrap_err().contains("not for a team server"), "{op}"); }
    assert!(owner.call(json!({"op": "list"})).unwrap_err().contains("not allowed"), "no conversations");

    let ws = owner.call(json!({"op": "team_create", "name": "Notes"})).unwrap();
    let (id, key) = (ws["id"].as_str().unwrap().to_string(), ws["key"].as_str().unwrap().to_string());
    let ann = team_login(&invited(&link, &owner.call(json!({"op": "team_invite", "email": "ann@example.com", "vault": id, "role": "member"})).unwrap()), "team-ann").unwrap();
    let bob = team_login(&invited(&link, &owner.call(json!({"op": "team_invite", "email": "bob@example.com", "vault": id, "role": "reader"})).unwrap()), "team-bob").unwrap();
    // each gets the key from the server, and the server says who is in by email
    let theirs = ann.call(json!({"op": "team_me"})).unwrap()["workspaces"][0].clone();
    assert_eq!((theirs["id"].as_str(), theirs["key"].as_str(), theirs["role"].as_str()), (Some(id.as_str()), Some(key.as_str()), Some("member")));
    let info = bob.vault_info(&id).unwrap();
    assert_eq!((info.role.as_str(), info.team, info.accounts.len()), ("reader", true, 3));
    let keys = || Keys::from(VaultKey::from_hex(&key).unwrap());
    ann.sealed(&id, keys()).put("Notes/a.md", b"hello", 1, "").unwrap();
    let theirs = bob.sealed(&id, keys());
    assert!(theirs.manifest().unwrap().contains_key("Notes/a.md"));
    assert_eq!(theirs.get("Notes/a.md").unwrap(), b"hello");
    assert_eq!(bob.sealed(&id, keys()).put("Notes/b.md", b"mine", 1, "").unwrap_err(), relay_remote::docs::READ_ONLY);
    assert!(bob.call(json!({"op": "team_overview"})).unwrap_err().contains("organisation admin"));
    // made a member, the reader writes
    owner.call(json!({"op": "team_member", "vault": id, "email": "bob@example.com", "role": "member"})).unwrap();
    bob.sealed(&id, keys()).put("Notes/b.md", b"mine", 1, "").unwrap();
    // a workspace admin: a link for an address it adds now, none for an account that is there (it would log in as them)
    let w2 = ann.call(json!({"op": "team_create", "name": "Ann's"})).unwrap()["id"].as_str().unwrap().to_string();
    let added = ann.call(json!({"op": "team_invite", "email": "owner@example.com", "vault": w2, "role": "member"})).unwrap();
    assert!(added["code"].is_null() && added["added"] == true, "{added}");
    assert!(ann.call(json!({"op": "team_invite", "email": "cy@example.com", "vault": w2, "role": "reader"})).unwrap()["code"].is_string());
    assert!(ann.call(json!({"op": "team_invite", "email": "cy@example.com"})).unwrap_err().contains("organisation admin"));
    // an invite of someone who is a member already takes no rights away: the only admin stays admin
    ann.call(json!({"op": "team_invite", "email": "ann@example.com", "vault": w2, "role": "reader"})).unwrap();
    // the last admin stays
    assert!(ann.call(json!({"op": "team_member", "vault": w2, "email": "ann@example.com", "role": "member"})).unwrap_err().contains("without an admin"));
    // turned off: every device of the account is out at once
    owner.call(json!({"op": "team_account", "email": "ann@example.com", "off": true})).unwrap();
    assert!(ann.call(json!({"op": "team_me"})).is_err());
    assert!(owner.call(json!({"op": "team_account", "email": "owner@example.com", "off": true})).unwrap_err().contains("without an organisation admin"));
    let o = owner.call(json!({"op": "team_overview"})).unwrap();
    let a = o["accounts"].as_array().unwrap().iter().find(|a| a["email"] == "ann@example.com").unwrap().clone();
    assert_eq!((a["off"].as_bool(), a["devices"].as_u64()), (Some(true), Some(0)));
    // the data is plain files in the data folder, so the backup recipe covers it
    assert!(s.data.join("team.json").is_file());
}

/// A team workspace without history: the server lists no devices to its members, so no author gets a name.
#[test]
fn without_history_a_team_workspace_lists_no_devices() {
    use serde_json::json;
    let s = start("team-nohist");
    let owner = team_login(&team_link(&s, "owner@example.com"), "nohist-owner").unwrap();
    let plain = owner.call(json!({"op": "team_create", "name": "Plain"})).unwrap()["id"].as_str().unwrap().to_string();
    let quiet = owner.call(json!({"op": "team_create", "name": "Quiet", "nohistory": true})).unwrap()["id"].as_str().unwrap().to_string();
    let (p, q) = (owner.vault_info(&plain).unwrap(), owner.vault_info(&quiet).unwrap());
    assert_eq!((p.members.len(), p.members[0].name.as_str(), p.nohistory), (1, "owner@example.com", false));
    assert!(q.members.is_empty() && q.nohistory && q.accounts.len() == 1);
}

/// A personal server stays as on main: no team ops, and it does not become a team server once devices are paired.
#[test]
fn a_personal_server_takes_no_team_ops() {
    let s = start("personal");
    let laptop = paired(&s, "personal-laptop");
    assert!(laptop.call(serde_json::json!({"op": "team_me"})).unwrap_err().contains("not a team server"));
    let out = bin().args(["team", "owner@example.com", "--host", "127.0.0.1"]).env("RELAY_SERVER_DATA", &s.data).output().unwrap();
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("paired devices"));
    assert!(laptop.vault_create("Mine").is_ok(), "its shared vaults as before");
}

// The op `answer` goes to the host that has the card open: one answer is applied, the next device gets "answered already".
#[cfg(unix)]
#[test]
fn an_answer_goes_through_the_host_and_a_second_one_is_refused() {
    let s = start("answerop");
    let laptop = paired(&s, "laptop");
    let log = s.data.join("responses.log");
    let mut c = answering(&laptop, &log);
    writeln!(c.stdin, "ask").unwrap();
    c.stdin.flush().unwrap();
    let t = Instant::now();
    let id = loop {
        if let Some(id) = laptop.pending_state().unwrap().0.first().and_then(|c| c["id"].as_str().map(String::from)) { break id; }
        assert!(t.elapsed() < Duration::from_secs(10), "the card never came");
        std::thread::sleep(Duration::from_millis(50));
    };
    let decision = serde_json::json!({"behavior": "allow"});
    laptop.answer(&id, &decision).unwrap();
    let again = laptop.answer(&id, &decision).unwrap_err();
    assert!(again.contains("answered already"), "{again}");
    // no file for a card the host had: the agent got one control response, and nothing waits in the folder
    assert!(!PathBuf::from(laptop.info().unwrap().pending).join(format!("{id}.answer.json")).exists());
    writeln!(c.stdin, "sync").unwrap();
    c.stdin.flush().unwrap();
    while next(&mut c.frames) != "{\"type\":\"system\",\"subtype\":\"synced\"}" {}
    let written = std::fs::read_to_string(&log).unwrap();
    assert_eq!(written.lines().count(), 1, "{written}");
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
}

// A session and a title first said while the server was down are in the state its host sends when it is back.
#[cfg(unix)]
#[test]
fn a_session_and_a_title_said_while_the_server_was_down_are_known_after_it_returns() {
    use std::os::unix::net::UnixStream;
    let mut s = start("namedown");
    let laptop = paired(&s, "laptop");
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    let script = "while IFS= read -r l; do case \"$l\" in\n name) echo '{\"type\":\"user\",\"session_id\":\"ab-12\",\"message\":{\"content\":\"Name me\"}}';;\nesac; done";
    let c = laptop.launch(&meta("c:1"), &Spec { program: "/bin/sh".into(), args: vec!["-c".into(), script.into()], env: vec![], cwd: Some(tmp) }).unwrap();
    drop(c);
    s.child.kill().ok();
    s.child.wait().ok();
    // the broker's line protocol, as a client of its own: the first line it says, `i <id>`, the count, then a line for the agent
    let sock = std::fs::read_dir(&s.agents).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "sock")).unwrap();
    let u = UnixStream::connect(sock).unwrap();
    let mut r = std::io::BufReader::new(u.try_clone().unwrap());
    let mut w = u;
    let mut l = String::new();
    r.read_line(&mut l).unwrap();
    writeln!(w, "i probe").unwrap();
    r.read_line(&mut l).unwrap();
    writeln!(w, "name").unwrap();
    l.clear();
    while !l.contains("Name me") { l.clear(); r.read_line(&mut l).unwrap(); }
    let s = bounce(s);
    let t = Instant::now();
    let (_, sids, titles, _) = loop {
        let got = laptop.listing().unwrap();
        if got.2.contains_key("c:1") || t.elapsed() > Duration::from_secs(10) { break got; }
        std::thread::sleep(Duration::from_millis(50));
    };
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
    assert_eq!((sids.get("c:1").map(String::as_str), titles.get("c:1").map(String::as_str)), (Some("ab-12"), Some("Name me")));
}

fn synced(u: &relay_protocol::Update) -> bool { matches!(u, relay_protocol::Update::Event(_, e) if e["out"].as_str().is_some_and(|o| o.contains("synced"))) }
fn said(u: &relay_protocol::Update) -> bool { matches!(u, relay_protocol::Update::Event(_, e) if e["out"].as_str().is_some_and(|o| o.contains("assistant"))) }

// Two conversations followed over one session: each its own state, events and command results, and a standalone attach of
// the old kind goes on beside them.
#[cfg(unix)]
#[test]
fn two_conversations_are_followed_over_one_session() {
    let s = start("session");
    let laptop = paired(&s, "laptop");
    let (_a, _b) = (answering_as(&laptop, "c:1", &s.data.join("a.log")), answering_as(&laptop, "c:2", &s.data.join("b.log")));
    let mut n1 = Numbered::open(&laptop, "c:1");
    let mut n2 = Numbered::open(&laptop, "c:2");
    assert_eq!(laptop.session_streams(), Some(2), "one session with both streams");
    let say = n1.command("input", serde_json::json!({"line": "say"}), true);
    n1.applied(&say);
    n1.until(|n| n.got.iter().any(said));
    // the other conversation heard none of it
    let sync = n2.command("input", serde_json::json!({"line": "sync"}), true);
    n2.applied(&sync);
    n2.until(|n| n.got.iter().any(synced));
    assert!(!n2.got.iter().any(said) && !n1.got.iter().any(synced));
    // an older app's connection of its own to the same conversation, beside the session
    let mut old = laptop.attach("c:1").unwrap().expect("running");
    writeln!(old.stdin, "sync").unwrap();
    old.stdin.flush().unwrap();
    n1.until(|n| n.got.iter().any(synced));
    assert_eq!(laptop.session_streams(), Some(2));
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
}

// A stream nobody reads is closed once its queue is full; the other stream and the session go on.
#[cfg(unix)]
#[test]
fn a_stream_that_is_not_read_is_closed_and_the_other_goes_on() {
    let s = start("sessionfull");
    let laptop = paired(&s, "laptop");
    // the launching connections are let go: an old-style one nobody reads would hold the agent's output back
    drop(answering_as(&laptop, "c:1", &s.data.join("a.log")));
    drop(answering_as(&laptop, "c:2", &s.data.join("b.log")));
    let mut calm = Numbered::open(&laptop, "c:1");
    let mut slow = Numbered::open(&laptop, "c:2");
    slow.command("input", serde_json::json!({"line": "flood"}), true);
    // `slow` reads nothing while 12 MB come for it
    let t = Instant::now();
    while !slow.w.is_closed() { assert!(t.elapsed() < Duration::from_secs(60), "its queue never filled"); std::thread::sleep(Duration::from_millis(50)); }
    let say = calm.command("input", serde_json::json!({"line": "say"}), true);
    calm.applied(&say);
    calm.until(|n| n.got.iter().any(said));
    assert_eq!(laptop.session_streams(), Some(1));
    // the closed stream resumes from its cursor on the same session, no reset
    slow.reconnect(&laptop, "c:2");
    let sync = slow.command("input", serde_json::json!({"line": "sync"}), true);
    slow.applied(&sync);
    assert_eq!(laptop.session_streams(), Some(2));
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
}

// The session dropping ends both streams; a new session takes each from its cursor, nothing twice and no reset.
#[cfg(unix)]
#[test]
fn a_session_that_drops_ends_its_streams_and_a_new_one_resumes_them() {
    use relay_protocol::Update;
    let s = start("sessiondrop");
    let laptop = paired(&s, "laptop");
    let (mut a, mut b) = (answering_as(&laptop, "c:1", &s.data.join("a.log")), answering_as(&laptop, "c:2", &s.data.join("b.log")));
    let (mut n1, mut n2) = (Numbered::open(&laptop, "c:1"), Numbered::open(&laptop, "c:2"));
    for n in [&mut n1, &mut n2] { let c = n.command("input", serde_json::json!({"line": "say"}), true); n.applied(&c); n.until(|n| n.sub.cursor() == 1); }
    laptop.close_session();
    for n in [&mut n1, &mut n2] { let mut l = String::new(); assert_eq!(n.r.read_line(&mut l).unwrap(), 0, "the stream ends with the session"); }
    assert_eq!(laptop.session_streams(), None);
    // said while no one followed
    for c in [&mut a, &mut b] { writeln!(c.stdin, "say\nsync").unwrap(); c.stdin.flush().unwrap(); }
    n1.reconnect(&laptop, "c:1");
    n2.reconnect(&laptop, "c:2");
    for n in [&mut n1, &mut n2] {
        n.until(|n| n.sub.cursor() == 3);
        let seqs: Vec<u64> = n.got.iter().map(|u| match u { Update::Event(s, _) => *s, Update::State(_) => 0 }).collect();
        assert_eq!((seqs, n.resets), (vec![2, 3], 0));
    }
    assert_eq!(laptop.session_streams(), Some(2));
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
}

// A revoked device's session closes within seconds, and with it its streams.
#[cfg(unix)]
#[test]
fn a_revoked_devices_session_closes() {
    let s = start("sessionrevoke");
    let laptop = paired(&s, "laptop");
    let alex = paired(&s, "alex");
    let _a = answering_as(&alex, "c:1", &s.data.join("a.log"));
    let mut n = Numbered::open(&alex, "c:1");
    assert_eq!(alex.session_streams(), Some(1));
    assert!(bin().args(["revoke", "alex"]).env("RELAY_SERVER_DATA", &s.data).output().unwrap().status.success());
    let t = Instant::now();
    let mut l = String::new();
    while n.r.read_line(&mut l).map(|k| k > 0).unwrap_or(false) { l.clear(); }
    assert!(t.elapsed() < Duration::from_secs(8), "the revoked session took {:?}", t.elapsed());
    assert!(alex.attach_host("c:1").is_err());
    assert!(laptop.list().is_ok());
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
}

// A server that has no sessions (stood in for here: it refuses every request it does not know and answers `attach` with
// `! gone`) is asked once; every stream after that goes on a connection of its own at once.
#[test]
fn a_server_without_sessions_is_asked_once_and_streams_fall_back() {
    use relay_remote::{proto, tls};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let (server, mine) = (device("oldsrv"), device("oldcli"));
    let server_fp = server.fingerprint();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sessions, attaches) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (s2, a2) = (sessions.clone(), attaches.clone());
    std::thread::spawn(move || {
        let acceptor = tls::Acceptor::new(&server);
        for tcp in listener.incoming().flatten() {
            let Ok((d, _)) = acceptor.accept(tcp, Duration::from_secs(5), Arc::new(|_: &str| true)) else { continue };
            let (r, mut w) = d.split();
            let req = proto::read_json(&mut std::io::BufReader::new(r), proto::MAX_LINE).unwrap_or_default();
            match req["op"].as_str() {
                Some("attach") => { a2.fetch_add(1, Ordering::SeqCst); writeln!(w, "! gone").unwrap(); }
                Some(op) => { if op == "session" { s2.fetch_add(1, Ordering::SeqCst); } proto::write_json(&mut w, &serde_json::json!({"ok": false, "error": "no such request"})).unwrap(); }
                None => {}
            }
            w.shutdown();
        }
    });
    let c = Client::new("127.0.0.1", port, &server_fp, mine);
    for _ in 0..3 { assert!(matches!(c.attach_host("k").unwrap(), client::Host::Gone)); }
    assert_eq!((sessions.load(Ordering::SeqCst), attaches.load(Ordering::SeqCst)), (1, 3));
    assert_eq!(c.session_streams(), None);
}

#[cfg(unix)]
fn alive(pid: u32) -> bool { unsafe { libc::kill(pid as libc::pid_t, 0) == 0 } }
#[cfg(unix)]
fn wait_until(secs: u64, f: impl Fn() -> bool) -> bool {
    let t = Instant::now();
    while !f() { if t.elapsed() > Duration::from_secs(secs) { return false; } std::thread::sleep(Duration::from_millis(50)); }
    true
}

/// A revoked device's agents stop within the server's next look at its devices; another device's go on.
#[cfg(unix)]
#[test]
fn a_revoked_devices_agents_stop_and_another_devices_go_on() {
    let s = start("revoke");
    let (gone, kept) = (paired(&s, "gone"), paired(&s, "kept"));
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    let a = gone.launch(&meta("c:1"), &spec(&tmp)).unwrap();
    let mut b = kept.launch(&meta("c:1"), &spec(&tmp)).unwrap();
    let (pa, pb) = (a.agent.id(), b.agent.id());
    assert!(alive(pa) && alive(pb));
    let out = bin().args(["revoke", "gone"]).env("RELAY_SERVER_DATA", &s.data).output().unwrap();
    assert!(out.status.success());
    assert!(wait_until(20, || !alive(pa)), "the revoked device's agent is still running");
    drop(a);
    // the other device's answers as before
    writeln!(b.stdin, "still here").unwrap();
    b.stdin.flush().unwrap();
    assert_eq!(next(&mut b.frames), "got still here");
    assert!(alive(pb));
    assert_eq!(kept.list().unwrap().iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), ["c:1"]);
}

/// A start and a forget of one conversation at once end in one state: nothing running and nothing listed, or one agent
/// that is listed. Never an agent no list knows of.
#[cfg(unix)]
#[test]
fn a_forget_during_a_start_ends_in_a_defined_state() {
    let s = start("startforget");
    let laptop = paired(&s, "laptop");
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    for round in 0..5 {
        let key = format!("r:{round}");
        let pid = std::thread::scope(|sc| {
            let h = sc.spawn(|| laptop.launch(&meta(&key), &spec(&tmp)).map(|c| c.agent.id()));
            std::thread::sleep(Duration::from_millis(round * 20));
            laptop.forget(&key).unwrap();
            h.join().unwrap().ok()
        });
        let listed = laptop.list().unwrap().iter().any(|m| m.key == key);
        match pid {
            // the forget came first and the start after it, or the other way round: either way it is one or none
            Some(pid) if listed => assert!(alive(pid), "listed, so running"),
            Some(pid) => assert!(wait_until(10, || !alive(pid)), "not listed, so stopped"),
            None => assert!(!listed),
        }
        laptop.forget(&key).unwrap();
        assert!(!laptop.list().unwrap().iter().any(|m| m.key == key));
    }
}

/// A host that predates a protocol change is stopped once idle, and only then: not in a turn, not with a card open, not
/// when it is current. The host here is a stand-in that reports what it is told to and notes the commands it gets.
#[cfg(unix)]
#[test]
fn an_idle_host_of_an_older_protocol_is_replaced() {
    use relay_protocol as rp;
    use std::os::unix::net::UnixListener;
    let s = start("oldhost");
    let _laptop = paired(&s, "laptop");
    let ns = serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(s.data.join("clients.json")).unwrap()).unwrap()[0]["fp"].as_str().unwrap()[..16].to_string();
    let (tx, rx) = std::sync::mpsc::channel::<(String, serde_json::Value)>();
    let mut metas = vec![];
    for (name, state) in [
        ("idle-old", serde_json::json!({"turn": "idle", "cards": [], "tasks": null, "sid": null, "title": null, "proto": 0})),
        ("busy-old", serde_json::json!({"turn": "running", "cards": [], "tasks": null, "sid": null, "title": null, "proto": 0})),
        ("idle-new", serde_json::json!({"turn": "idle", "cards": [], "tasks": null, "sid": null, "title": null, "proto": rp::VERSION})),
    ] {
        let key = format!("{ns}:{name}");
        let base = s.agents.join(&ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, key.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>()[..12]);
        std::fs::create_dir_all(&s.agents).unwrap();
        let l = UnixListener::bind(base.with_extension("sock")).unwrap();
        // a pid no machine has: nothing may signal it
        let m = Meta { pid: 4_000_000, ..meta(&key) };
        std::fs::write(base.with_extension("json"), serde_json::to_string(&m).unwrap()).unwrap();
        metas.push(base.with_extension("json"));
        let tx = tx.clone();
        std::thread::spawn(move || for c in l.incoming().flatten() {
            let (tx, state) = (tx.clone(), state.clone());
            std::thread::spawn(move || {
                let (mut w, r) = (c.try_clone().unwrap(), std::io::BufReader::new(c));
                writeln!(w, "p 4000000 ?").unwrap();
                let mut host = rp::Host::new(7, state, 8);
                for l in r.lines().map_while(Result::ok) {
                    for f in host.receive("d", rp::Frame::decode(&l).unwrap(), 0, |k, b| { tx.send((format!("{k}"), b.clone())).ok(); rp::Outcome::Applied }) { if writeln!(w, "{}", f.encode()).is_err() { return; } }
                }
            });
        });
    }
    // the stop comes from the idle old host alone, and asks to be refused if a turn has begun
    let got = rx.recv_timeout(Duration::from_secs(15)).expect("the idle old host is stopped");
    assert_eq!(got, ("stop".to_string(), serde_json::json!({"if_idle": true})));
    assert!(wait_until(5, || !metas[0].exists()), "its conversation is stopped");
    assert!(rx.recv_timeout(Duration::from_secs(3)).is_err(), "nothing else was stopped");
    assert!(metas[1].exists() && metas[2].exists());
}

/// A clients.json that is damaged, half written or gone is no revoke of everyone: nothing of an open device is stopped or wiped.
#[cfg(unix)]
#[test]
fn an_unreadable_device_list_sweeps_nothing() {
    let s = start("badlist");
    let c = paired(&s, "laptop");
    c.unlock(&relay_remote::tls::random_key()).unwrap();
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    let mut conn = c.launch(&meta("c:1"), &spec(&tmp)).unwrap();
    let pid = conn.agent.id();
    let work = std::path::PathBuf::from(c.info().unwrap().work);
    let list = s.data.join("clients.json");
    let good = std::fs::read_to_string(&list).unwrap();
    let ns = serde_json::from_str::<serde_json::Value>(&good).unwrap()[0]["fp"].as_str().unwrap()[..16].to_string();
    let intact = |what: &str| {
        assert!(alive(pid), "{what}: the agent was stopped");
        assert!(s.data.join("mirror").join(&ns).is_dir(), "{what}: the sealed store went");
        assert!(work.is_dir(), "{what}: the working copy went");
        assert!(std::fs::read_dir(&s.agents).unwrap().flatten().any(|e| e.path().extension().is_some_and(|x| x == "json")), "{what}: its meta went");
    };
    for (what, content) in [("damaged", Some("not json at all".to_string())), ("half written", Some(good[..good.len() / 2].to_string())), ("missing", None)] {
        match &content { Some(t) => std::fs::write(&list, t).unwrap(), None => std::fs::remove_file(&list).unwrap() }
        std::thread::sleep(Duration::from_secs(6)); // more than one look
        intact(what);
        std::fs::write(&list, &good).unwrap();
    }
    std::thread::sleep(Duration::from_secs(6));
    intact("restored");
    writeln!(conn.stdin, "alive").unwrap();
    conn.stdin.flush().unwrap();
    assert_eq!(next(&mut conn.frames), "got alive");
}

// A turn refused for a usage limit: the server moves the conversation to its next login and sends the turn again, the
// app asking for the login it left does not move it back, and with no login free the turn waits for the reset (kept
// in switch.json, so a restart of the server sends it then).
/// The stand-in agent of the limit tests: on the login whose folder ends in `second` a turn works, on any other it is
/// refused with a reset far ahead. Logs `<login>|<what was said>|<its arguments>` for each turn it is sent.
#[cfg(unix)]
fn limited_agent(log: &std::path::Path) -> Spec {
    let script = format!(r#"while IFS= read -r l; do case "$l" in
 *'"type":"user"'*)
  echo '{{"type":"system","subtype":"init","session_id":"0b1e2c3d-0000-4000-8000-0000000000aa"}}'
  t=$(printf '%s' "$l" | sed 's/.*"text":"\([^"]*\)".*/\1/')
  echo "$CLAUDE_CONFIG_DIR|$t|$*" >> {}
  echo "{{\"type\":\"user\",\"isReplay\":true,\"message\":{{\"role\":\"user\",\"content\":\"$t\"}}}}"
  case "$CLAUDE_CONFIG_DIR" in
   *second) echo '{{"type":"assistant","message":{{"content":[{{"type":"text","text":"done"}}]}}}}'; echo '{{"type":"result","subtype":"success","is_error":false,"result":"done"}}';;
   *) echo '{{"type":"rate_limit_event","rate_limit_info":{{"status":"rejected","resetsAt":4102444800}}}}'; echo '{{"type":"result","subtype":"success","is_error":true,"result":"You have hit your limit"}}';;
  esac;;
esac; done"#, log.display());
    Spec { program: "/bin/sh".into(), args: vec!["-c".into(), script, "agent".into()], env: vec![], cwd: Some(std::env::temp_dir().to_string_lossy().into_owned()) }
}
/// A login folder the server lists and reads as signed in with an expired token: no network, no limit read, ready.
#[cfg(unix)]
fn signed_in(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(".credentials.json"), r#"{"claudeAiOauth":{"accessToken":"t","expiresAt":1}}"#).unwrap();
}
/// A home folder with no other claude.ai login in it: the server lists every `.claude*` folder there.
#[cfg(unix)]
fn empty_home(tag: &str) -> String {
    let h = std::env::temp_dir().join(format!("relay-e2e-home-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&h).unwrap();
    h.to_string_lossy().into_owned()
}
#[cfg(unix)]
fn until(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() { assert!(t.elapsed() < Duration::from_secs(30), "{what}"); std::thread::sleep(Duration::from_millis(100)); }
}
#[cfg(unix)]
fn say(n: &mut Numbered, text: &str) {
    let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}}).to_string();
    let id = n.command("input", serde_json::json!({"line": line}), true);
    n.applied(&id);
}

/// A phone shows the logins on its server with their limits. HOME is empty (and the config folder the test's own): no
/// login is found, so nothing is read from the keychain or asked of the network.
#[cfg(unix)]
#[test]
fn a_phone_reads_the_logins_here_with_their_limits() {
    let s = start_env("logins", 0, vec![("HOME".into(), empty_home("logins"))]);
    let phone = linked(&paired(&s, "laptop"), "phone");
    let logins = phone.claude_accounts().unwrap();
    assert_eq!(logins.len(), 1);
    assert_eq!(logins[0]["dir"], "");
    assert_eq!(logins[0]["limits"], serde_json::json!({"ok": false, "reason": "no-login"}));
}

#[cfg(unix)]
#[test]
fn a_turn_refused_for_the_limit_goes_on_on_the_next_login() {
    use relay_remote::proto::Switch;
    let second = std::env::temp_dir().join(format!("relay-e2e-switch-login-{}/second", std::process::id()));
    signed_in(&second);
    let s = start_env("switch", 0, vec![("RELAY_CLAUDE_ACCOUNTS".into(), second.to_string_lossy().into_owned()), ("HOME".into(), empty_home("switch"))]);
    signed_in(&s.data.join("claude"));
    let laptop = paired(&s, "laptop");
    let log = s.data.join("turns.log");
    let spec = limited_agent(&log);
    let switch = Switch { auto: true, retry: false };
    let _c = laptop.launch_switch(&meta("c:1"), &spec, switch).unwrap();
    let mut n = Numbered::open(&laptop, "c:1");
    say(&mut n, "write the report");
    // the follower sees the old agent end; asking again right then finds the new one (the server holds that attach until
    // it runs), where a conversation that really ended has none: that is how a phone keeps following it
    n.until(|n| n.got.iter().any(|u| matches!(u, relay_protocol::Update::Event(_, e) if e["exit"].is_number())));
    let pid_after = match laptop.attach_host("c:1").unwrap() { client::Host::Numbered { pid, .. } => pid, _ => panic!("the conversation is gone, not moved") };
    let turns = || std::fs::read_to_string(&log).unwrap_or_default().lines().map(String::from).collect::<Vec<_>>();
    until("the turn was not sent again", || turns().len() >= 2);
    let (own, other) = (turns()[0].clone(), turns()[1].clone());
    // refused on the server's own login, then its own message again on the other, in the same Claude session
    assert!(own.starts_with(&format!("{}|write the report|", s.data.join("claude").display())), "{own}");
    assert_eq!(other, format!("{}|write the report|--resume 0b1e2c3d-0000-4000-8000-0000000000aa", second.display()));
    // listed on the login it runs on now
    until("the conversation is not listed on the other login", || laptop.list().unwrap().iter().any(|m| m.key == "c:1" && m.account == second.to_string_lossy()));
    // the app still asks for the login it left: it stays where the server moved it, and attaches to the agent that runs
    let pid = laptop.list().unwrap().iter().find(|m| m.key == "c:1").unwrap().pid;
    assert_eq!(pid, pid_after);
    let again = laptop.launch_switch(&meta("c:1"), &spec, switch).unwrap();
    assert_eq!(again.agent.id(), pid);
    assert_eq!(laptop.list().unwrap().iter().find(|m| m.key == "c:1").unwrap().account, second.to_string_lossy());
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
    std::fs::remove_dir_all(second.parent().unwrap()).ok();
}

#[cfg(unix)]
#[test]
fn with_no_login_free_the_turn_waits_for_the_reset_and_survives_a_restart() {
    use relay_remote::proto::Switch;
    let s = start_env("switchwait", 0, vec![("HOME".into(), empty_home("switchwait"))]);
    signed_in(&s.data.join("claude"));
    let laptop = paired(&s, "laptop");
    let log = s.data.join("turns.log");
    let _c = laptop.launch_switch(&meta("c:1"), &limited_agent(&log), Switch { auto: true, retry: true }).unwrap();
    let mut n = Numbered::open(&laptop, "c:1");
    say(&mut n, "write the report");
    let file = s.data.join("switch.json");
    let retries = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&file).unwrap_or_default()).map(|v| v["retries"].clone()).unwrap_or_default();
    until("no retry was scheduled", || retries().as_array().is_some_and(|r| !r.is_empty()));
    // the reset it named, a minute after; on the server's own login, the only one
    let r = retries()[0].clone();
    assert_eq!((r["at"].as_i64(), r["known"].as_bool(), r["account"].as_str(), r["text"].as_str()), (Some(4_102_444_800_000 + 60_000), Some(true), Some(""), Some("write the report")));
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
    // the server restarts after the reset: what waits is sent
    let mut s = s;
    s.child.kill().ok();
    s.child.wait().ok();
    let mut saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    saved["retries"][0]["at"] = serde_json::json!(1);
    std::fs::write(&file, saved.to_string()).unwrap();
    let s = bounce(s);
    until("the retry was not sent", || std::fs::read_to_string(&log).unwrap().lines().count() >= 2);
    assert!(std::fs::read_to_string(&log).unwrap().lines().nth(1).unwrap().contains("|write the report|"));
    until("the retry stays in the file", || retries().as_array().is_some_and(|r| r.is_empty()));
    // refused again: that stays, nothing is sent a third time
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 2);
    assert_eq!(retries(), serde_json::json!([]));
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
}

/// The waiting turns in the server's switch.json.
#[cfg(unix)]
fn waiting(s: &Server) -> Vec<serde_json::Value> {
    let saved: serde_json::Value = std::fs::read_to_string(s.data.join("switch.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    saved["retries"].as_array().cloned().unwrap_or_default()
}

#[cfg(unix)]
#[test]
fn a_stopped_conversation_does_not_go_on_at_the_reset() {
    use relay_remote::proto::Switch;
    let s = start_env("switchstop", 0, vec![("HOME".into(), empty_home("switchstop"))]);
    signed_in(&s.data.join("claude"));
    let laptop = paired(&s, "laptop");
    let spec = limited_agent(&s.data.join("turns.log"));
    // the Mac's Stop goes to the conversation's host, the phone's to the server
    for by_host in [true, false] {
        let c = laptop.launch_switch(&meta("c:1"), &spec, Switch { auto: true, retry: true }).unwrap();
        let mut n = Numbered::open(&laptop, "c:1");
        say(&mut n, "write the report");
        until("no retry was scheduled", || waiting(&s).len() == 1);
        if by_host { n.command("stop", serde_json::json!({}), true); } else { laptop.kill("c:1", c.agent.id()).unwrap(); }
        until("the turn still waits", || waiting(&s).is_empty());
        until("the agent still runs", || laptop.list().unwrap().iter().all(|m| m.pid == 0));
    }
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
}

#[cfg(unix)]
#[test]
fn a_waiting_turn_goes_out_once_the_vault_opens_after_a_restart() {
    use relay_remote::proto::Switch;
    let mut s = start_env("switchlocked", 0, vec![("HOME".into(), empty_home("switchlocked"))]);
    signed_in(&s.data.join("claude"));
    let laptop = paired(&s, "laptop");
    let key = "ab".repeat(32);
    laptop.unlock(&key).unwrap();
    let log = s.data.join("turns.log");
    let spec = Spec { cwd: Some(format!("{}/vault", laptop.info().unwrap().work)), ..limited_agent(&log) };
    let _c = laptop.launch_switch(&meta("c:1"), &spec, Switch { auto: true, retry: true }).unwrap();
    let mut n = Numbered::open(&laptop, "c:1");
    say(&mut n, "write the report");
    until("no retry was scheduled", || waiting(&s).len() == 1);
    // the machine starts again after the reset, its working copy gone and the laptop asleep
    s.child.kill().ok();
    s.child.wait().ok();
    let file = s.data.join("switch.json");
    let mut saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    saved["retries"][0]["at"] = serde_json::json!(1);
    std::fs::write(&file, saved.to_string()).unwrap();
    let s = restart(s);
    std::thread::sleep(Duration::from_secs(2));
    let turns = || std::fs::read_to_string(&log).unwrap().lines().count();
    assert_eq!((waiting(&s).len(), turns()), (1, 1), "it waits for the vault");
    laptop.unlock(&key).unwrap();
    until("the turn was not sent", || turns() == 2);
    assert!(waiting(&s).is_empty());
    Command::new("pkill").args(["-9", "-f", &s.agents.to_string_lossy()]).status().ok();
}
