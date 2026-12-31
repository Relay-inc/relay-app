// The broker: one small process per conversation that holds the agent's pipes, so the conversation survives the app
// quitting. It is this same binary started as `relay --broker <socket> <spec>` (main.rs), about 2 MB of its own
// memory, idle while it waits. The app talks to it over a Unix socket and gets the agent back after a restart.
//
// Socket, one line each. Broker: `p <pid> ?` first (the agent's pid), or `! <error>` when the agent did not start. App:
// `i <id>`, who is connecting (`app` for this Mac's app, a device's fingerprint over a relay-server, empty for a
// connection that only waits for the start). Broker: `n <count>`, how many lines follow that this id has not had yet;
// then `o <line>` for the agent's stdout, `e <line>` for its stderr, `x <code>` when it exited. App to broker: raw lines
// for the agent's stdin. A broker from before ids (the app updated while it ran) says `p <pid> <count>` and takes no id.
//
// Several apps may follow one conversation (the laptop and its phone): every line goes to each, and each id gets what
// it missed when it comes back, without taking the conversation from the others. A second connection with the same id
// replaces the first. Without any app the broker buffers the agent's output and replays it on reconnect. After its grace without the app it
// closes the agent's stdin and removes its socket: the agent finishes its turn and exits, as it did before brokers,
// so nothing lingers when the app stays closed.
//
// A client of the numbered protocol (relay-protocol) starts with a JSON line instead of `i <id>` (the broker's first
// line, `p <pid> ?`, comes first for it too: skip it). The broker is that conversation's host: it reads the agent's
// output with the reducer (reducer.rs), numbers it as events `{"out": line}`, `{"err": line}`, `{"closed": card}`,
// `{"exit": code}` (each with `state` when it changed it; `stopped` says which client's `stop` ended the agent), and takes commands `input` ({line}, to the agent's stdin), `answer` ({id, decision}) and `stop`.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::sync::OnceLock;
use crate::reducer::Reducer;
use agent_core::AgentProvider;
use crate::sock::{UnixListener, UnixStream};
use relay_protocol as rp;
use serde_json::{json, Value};
use std::sync::mpsc::{sync_channel, SyncSender};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{fs, thread};

fn env_secs(name: &str, default: u64) -> Duration { Duration::from_secs(std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(default)) }
// how long a broker waits for the app before it winds its agent down, whatever it does; a relay-server sets
// RELAY_BROKER_GRACE_SECS for its brokers, so they outlive a server that is away for a while
fn grace() -> Duration {
    static G: OnceLock<Duration> = OnceLock::new();
    *G.get_or_init(|| env_secs("RELAY_BROKER_GRACE_SECS", 15 * 60))
}
// how long a conversation with nothing to do keeps its agent, whoever follows it (`Reducer::idle`): the next message starts
// it again on the same session. More than the hour an agent can plan its own next step ahead (ScheduleWakeup).
// shortcut: a job the agent planned further ahead (CronCreate) goes with it; count it in `Reducer::idle` when that is missed
fn idle_after() -> Duration {
    static I: OnceLock<Duration> = OnceLock::new();
    *I.get_or_init(|| env_secs("RELAY_BROKER_IDLE_SECS", 2 * 3600))
}
// output buffered while the app is away, at most this many bytes; the oldest lines go first (one Claude line can
// carry a whole file, so a line count would not bound the memory)
const MAX_BACKLOG: usize = 4 << 20;
// how long a new connection has to say who it is, and how long one line to an app may block before that app is dropped
const HELLO: Duration = Duration::from_secs(10);
const STALL: Duration = Duration::from_secs(30);
// the broker's threads only shuttle lines, their stacks stay small
const STACK: usize = 128 << 10;
fn spawn<F: FnOnce() + Send + 'static>(f: F) -> thread::JoinHandle<()> { thread::Builder::new().stack_size(STACK).spawn(f).expect("broker thread") }

/// The provider's command, owned, so it crosses into the broker process (and over the wire to a relay-server).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Spec { pub program: String, pub args: Vec<String>, pub env: Vec<(String, Option<String>)>, pub cwd: Option<String> }
impl Spec {
    pub fn of(cmd: &Command) -> Spec {
        let s = |o: &std::ffi::OsStr| o.to_string_lossy().into_owned();
        Spec { program: s(cmd.get_program()), args: cmd.get_args().map(s).collect(),
            env: cmd.get_envs().map(|(k, v)| (s(k), v.map(s))).collect(), cwd: cmd.get_current_dir().map(|d| d.to_string_lossy().into_owned()) }
    }
    fn command(&self) -> Command {
        let mut c = Command::new(&self.program);
        c.args(&self.args);
        for (k, v) in &self.env { match v { Some(v) => { c.env(k, v); } None => { c.env_remove(k); } } }
        if let Some(d) = &self.cwd { c.current_dir(d); }
        c
    }
}

/// What the app keeps next to the socket, to take a conversation back after a restart.
#[derive(Serialize, Deserialize, Clone)]
/// `pid`: the agent's, so the end of one process never removes the file of the one that replaced it.
/// `turns`: the turns running (see Proc in lib.rs), so a restart only shows the ones that really are; a file from
/// before it was kept counts one, as every reattached agent did.
pub struct Meta { pub key: String, pub provider: String, pub model: String, pub effort: String, pub tainted: bool, #[serde(default)] pub pid: u32, #[serde(default)] pub account: String,
    #[serde(default = "one")] pub turns: u32,
    /// Started for its host (`launch_host`): its broker knows this agent's lines. shortcut: also read for a broker an older
    /// app left running (session/mod.rs hosted_here); drop it once none can be
    #[serde(default)] pub hosted: bool }
fn one() -> u32 { 1 }

/// The folder with the sockets (agent-core's `agents_dir`, where a Codex bridge also finds the app's socket).
pub fn dir() -> PathBuf { agent_core::agents_dir() }
fn base(key: &str) -> PathBuf { dir().join(&sha1_smol::Sha1::from(key).digest().to_string()[..12]) }
pub fn meta_path(key: &str) -> PathBuf { base(key).with_extension("json") }
fn sock_path(key: &str) -> PathBuf { base(key).with_extension("sock") }
pub fn save_meta(m: &Meta) { fs::write(meta_path(&m.key), serde_json::to_string(m).unwrap()).ok(); }
pub fn load_meta(path: &Path) -> Option<Meta> { serde_json::from_str(&fs::read_to_string(path).ok()?).ok() }
/// The turns the agent with this pid has running, for after a restart.
pub fn save_turns(key: &str, pid: u32, turns: u32) {
    if let Some(m) = load_meta(&meta_path(key)).filter(|m| m.pid == pid) { save_meta(&Meta { turns, ..m }); }
}
/// The agent with this pid is gone: its file goes, unless a newer process of the conversation already wrote its own.
pub fn forget(key: &str, pid: u32) { if load_meta(&meta_path(key)).is_some_and(|m| m.pid == pid) { fs::remove_file(meta_path(key)).ok(); } }

/// How long a stopped turn gets to end by itself after its interrupt, before its agent is killed.
pub const TURN_END_WAIT: Duration = Duration::from_secs(2);

/// How to stop an agent that runs on another machine: its relay-server kills it by pid.
pub type Stop = std::sync::Arc<dyn Fn(u32) -> std::io::Result<()> + Send + Sync>;
/// The agent a broker runs: its pid, for the app's "is this still the same process" checks, and to stop it.
pub struct Agent { pid: u32, stop: Option<Stop> }
impl From<u32> for Agent { fn from(pid: u32) -> Self { Agent { pid, stop: None } } }
impl Agent {
    /// An agent on a work machine, stopped through its server.
    pub fn remote(pid: u32, stop: Stop) -> Self { Agent { pid, stop: Some(stop) } }
    pub fn id(&self) -> u32 { self.pid }
    /// Stops the agent; its broker then reports the exit and quits too.
    pub fn kill(&mut self) -> std::io::Result<()> {
        match &self.stop {
            Some(f) => f(self.pid),
            // the system call, not /bin/kill: a minimal Linux install has no such file
            #[cfg(unix)]
            None => if self.pid > 0 && unsafe { libc::kill(self.pid as libc::pid_t, libc::SIGKILL) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) },
            // the agent itself, what it started ends with the broker's Job Object once the broker sees it exit
            #[cfg(windows)]
            None => if self.pid > 0 { agent_core::job::kill_pid(self.pid) } else { Err(std::io::ErrorKind::NotFound.into()) },
        }
    }
}
/// A connection to a broker: the agent, where its stdin goes, and the frames to read (the first `backlog` were
/// buffered while the app was away). Local brokers are a Unix socket (a named pipe on Windows), a work machine's a TLS stream.
pub struct Conn { pub agent: Agent, pub stdin: Box<dyn Write + Send>, pub frames: Box<dyn BufRead + Send>, pub backlog: usize }

// The project a broker's host derives card ids with, from its launcher: the Mac's own conversations "" (what its parser
// derives, agent-claude's stream.rs), a relay-server's the app's key (what the server and a phone derive). Not the agent's.
const PROJECT_ENV: &str = "RELAY_BROKER_PROJECT";
// the agent it runs (its provider's id), whose output the host reads
const AGENT_ENV: &str = "RELAY_BROKER_AGENT";
/// The id this Mac's app connects to its own brokers with.
pub const APP: &str = "app";
/// Start a broker for `cmd` and connect to it, as the app.
pub fn launch(meta: &Meta, cmd: &Command) -> Result<Conn, String> { launch_as(meta, &Spec::of(cmd), APP, "") }
/// Start a broker for a Spec, the way a relay-server gets it from the app, and wait until it runs. The connection
/// takes no lines but keeps them for `device` (its broker id): it attaches with that id and gets them all, even those
/// another follower (the server's own watcher) read first.
pub fn launch_spec(meta: &Meta, spec: &Spec, device: &str) -> Result<Conn, String> {
    // the key here is `<device>:<the app's key>`; the cards a phone derives use the app's key as their project
    launch_as(meta, spec, &format!("?{device}"), meta.key.split_once(':').map_or(&meta.key, |x| x.1))
}
// `project`: the card ids' namespace for the broker's host (see PROJECT_ENV)
fn spawn_broker(meta: &Meta, spec: &Spec, project: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let sock = sock_path(&meta.key);
    fs::remove_file(&sock).ok();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let spec = serde_json::to_string(spec).unwrap();
    // its own process group, so a Ctrl-C on `tauri dev` does not reach it; waited for, so it leaves no zombie
    let mut b = Command::new(exe);
    b.arg("--broker").arg(&sock).arg(spec).env(PROJECT_ENV, project).env(AGENT_ENV, &meta.provider).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    b.process_group(0);
    #[cfg(unix)]
    let mut b = b.spawn().map_err(|e| format!("broker: {e}"))?;
    // Windows: a process group of its own (no Ctrl-C from the console of `tauri dev`), no console window, and out of
    // a Job Object the app may run in (cargo's), where the job allows that, so the broker outlives the app
    #[cfg(windows)]
    let mut b = {
        use std::os::windows::process::CommandExt;
        const NEW_GROUP: u32 = 0x200; // CREATE_NEW_PROCESS_GROUP
        const BREAKAWAY: u32 = 0x0100_0000; // CREATE_BREAKAWAY_FROM_JOB
        let flags = NEW_GROUP | agent_core::job::NO_WINDOW;
        b.creation_flags(flags | BREAKAWAY).spawn().or_else(|_| b.creation_flags(flags).spawn()).map_err(|e| format!("broker: {e}"))?
    };
    spawn(move || { b.wait().ok(); });
    Ok(sock)
}
fn launch_as(meta: &Meta, spec: &Spec, id: &str, project: &str) -> Result<Conn, String> {
    let sock = spawn_broker(meta, spec, project)?;
    for _ in 0..100 {
        if let Ok(c) = connect(&sock, id) {
            if let Ok(c) = &c { save_meta(&Meta { pid: c.agent.id(), ..meta.clone() }); }
            return c;
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err("broker: no socket".into())
}
/// A raw connection to a conversation's broker, for a client of the numbered protocol; None when there is none.
pub fn dial(key: &str) -> Option<UnixStream> { UnixStream::connect(sock_path(key)).ok() }
/// A conversation's broker as a client of the numbered protocol, for a caller that follows by lines otherwise: its pid
/// and the socket after its greeting. None when there is no broker, or one that greets otherwise.
pub fn host(key: &str) -> Option<(u32, UnixStream)> { match greet(key) { Ok(Greeted::Numbered(pid, s)) => Some((pid, s)), _ => None } }
/// What a broker on this machine greets a client of the numbered protocol with.
pub enum Greeted {
    /// the broker's pid, and the connection with nothing said on it: its first line is the caller's `relay_protocol` hello
    Numbered(u32, UnixStream),
    /// it predates the numbered protocol (or is not there): follow it with `reattach`
    Old,
}
/// `dial` and read the broker's greeting; a broker that is not there, or hangs up, is `Old`. Err with the broker's own words when it could not start its agent.
pub fn greet(key: &str) -> Result<Greeted, String> { greet_at(&sock_path(key)) }
/// How long a broker's greeting may take: it says it at once.
const GREETING: Duration = Duration::from_secs(5);
/// `greet` for the broker listening at `sock`.
pub fn greet_at(sock: &Path) -> Result<Greeted, String> {
    let Ok(s) = UnixStream::connect(sock) else { return Ok(Greeted::Old) };
    let Ok(c) = s.try_clone() else { return Ok(Greeted::Old) };
    // a broker that hangs (a stopped process) does not hold up the app's start
    s.set_read_timeout(Some(GREETING)).ok();
    let mut first = String::new();
    if BufReader::new(c).read_line(&mut first).is_err() { return Ok(Greeted::Old) }
    s.set_read_timeout(None).ok();
    let mut p = first.trim_end().splitn(3, ' ');
    // only a broker that says `p <pid> ?` takes a numbered hello as its first line: any other would write it to its agent
    match (p.next(), p.next(), p.next()) {
        (Some("p"), Some(pid), Some("?")) => Ok(Greeted::Numbered(pid.parse().unwrap_or(0), s)),
        (Some("!"), ..) => Err(first.get(2..).unwrap_or("").trim().to_string()),
        _ => Ok(Greeted::Old),
    }
}
/// `launch` for a client of the numbered protocol: the broker is started and waited for, its meta kept, the connection
/// handed over as `greet` has it. 
pub fn launch_host(meta: &Meta, cmd: &Command) -> Result<(u32, UnixStream), String> {
    spawn_broker(meta, &Spec::of(cmd), "")?;
    for _ in 0..100 {
        if let Greeted::Numbered(pid, s) = greet(&meta.key)? {
            save_meta(&Meta { pid, hosted: true, ..meta.clone() });
            return Ok((pid, s));
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err("broker: no socket".into())
}
/// Take back a conversation whose broker outlived the app. None when there is none (it ended, or its grace ran out).
pub fn reattach(key: &str) -> Option<Conn> { connect(&sock_path(key), APP).ok()?.ok() }
/// Follow a conversation as `id` beside the apps (a relay-server's notifications): every line from now on, and what
/// that id missed. None when its broker is gone.
pub fn follow(key: &str, id: &str) -> Option<Conn> { connect(&sock_path(key), id).ok()?.ok() }

fn connect(sock: &Path, id: &str) -> std::io::Result<Result<Conn, String>> {
    let s = UnixStream::connect(sock)?;
    let frames = BufReader::new(s.try_clone()?);
    open(Box::new(s), Box::new(frames), id)
}
/// Say hello to a broker over any stream as `id`: the agent and the lines this id missed, or why it did not start.
pub fn open(mut stdin: Box<dyn Write + Send>, mut frames: Box<dyn BufRead + Send>, id: &str) -> std::io::Result<Result<Conn, String>> {
    let mut hello = String::new();
    frames.read_line(&mut hello)?;
    let mut w = hello.trim_end().splitn(3, ' ');
    Ok(match (w.next(), w.next(), w.next()) {
        (Some("p"), Some(pid), Some("?")) => {
            writeln!(stdin, "i {id}")?;
            stdin.flush()?;
            let mut n = String::new();
            frames.read_line(&mut n)?;
            let backlog = n.trim_end().strip_prefix("n ").and_then(|n| n.parse().ok()).ok_or_else(|| std::io::Error::other(format!("broker: {}", n.trim())))?;
            Ok(Conn { agent: Agent::from(pid.parse::<u32>().unwrap_or(0)), stdin, frames, backlog })
        }
        (Some("p"), Some(pid), Some(n)) => Ok(Conn { agent: Agent::from(pid.parse::<u32>().unwrap_or(0)), stdin, frames, backlog: n.parse().unwrap_or(0) }),
        (Some("!"), ..) => Err(hello.get(2..).unwrap_or("").trim().to_string()),
        _ => Err(format!("broker: {}", hello.trim())),
    })
}

/// One frame from a broker.
pub enum Frame { Out(String), Err(String), Exit, Other }
pub fn frame(line: &str) -> Frame {
    match line.split_at(line.len().min(2)) { ("o ", l) => Frame::Out(l.into()), ("e ", l) => Frame::Err(l.into()), ("x ", _) | ("x", "") => Frame::Exit, _ => Frame::Other }
}

// ---------- the broker process

// A connected app: gen tells two connections of the same id apart, so an old one ending does not drop a newer one.
struct Client { id: String, gen: u64, s: UnixStream }
// ring: the lines some id that connected before has not had yet, the first numbered `first`; seen: per id, the number
// of the next line it gets. winding: stdin closed after GRACE, no more connections.
struct State { clients: Vec<Client>, seen: HashMap<String, u64>, ring: VecDeque<String>, first: u64, bytes: usize, gen: u64, away: Option<Instant>, winding: bool }
impl State {
    fn next(&self) -> u64 { self.first + self.ring.len() as u64 }
    // to every app; kept until every id that came before has it
    fn send(&mut self, frame: String) {
        let n = self.next();
        let State { clients, seen, .. } = self;
        clients.retain_mut(|c| {
            let ok = writeln!(c.s, "{frame}").is_ok();
            if ok { seen.insert(c.id.clone(), n + 1); } else { c.s.shutdown(std::net::Shutdown::Both).ok(); }
            ok
        });
        if self.clients.is_empty() && self.away.is_none() { self.away = Some(Instant::now()); }
        self.bytes += frame.len();
        self.ring.push_back(frame);
        self.trim();
    }
    // what every id has goes; past MAX_BACKLOG the oldest goes anyway
    fn trim(&mut self) {
        let low = self.seen.values().min().copied().unwrap_or(self.first);
        while self.first < low || self.bytes > MAX_BACKLOG {
            let Some(f) = self.ring.pop_front() else { break };
            self.bytes -= f.len();
            self.first += 1;
        }
    }
    fn gone(&mut self, gen: u64) {
        self.clients.retain(|c| c.gen != gen);
        if self.clients.is_empty() && self.away.is_none() { self.away = Some(Instant::now()); }
    }
}

// ---------- the numbered protocol

// Events a returning subscriber can resume from; a subscriber more than QUEUE frames behind is dropped, it resumes from its cursor.
// shortcut: counted in events, and one Claude line can carry a whole file (RING large lines is unbounded memory); bound it by bytes like MAX_BACKLOG when a conversation shows it
const RING: usize = 4096;
const QUEUE: usize = RING + 256; // a resume replays up to RING events at once
// a subscriber: frames queued for its own writer thread, so no socket write happens under the hub's lock
struct Sub { tx: SyncSender<String>, gen: u64, passive: bool, writer: thread::JoinHandle<()> }
// host and reducer behind one lock, held for in-memory work only. present: the non-passive subscribers, who keep the agent up like an app.
// auto_file: where the conversation's way of answering its own questions is kept, so its next agent still has it
// stopped: the client whose `stop` ended the agent
// left: when the last of those went (or the start); active: the last change of state or message; winding: the agent is let go, no more input
struct Hub { agent: &'static dyn AgentProvider, host: rp::Host, red: Reducer, subs: HashMap<String, Sub>, gen: u64, present: usize, t0: Instant, auto_file: PathBuf, stopped: Option<String>, left: Instant, active: Instant, winding: bool }
// a thread that panicked under the lock must not take the agent's output threads, and so the line protocol, with it
fn held(m: &Mutex<Hub>) -> std::sync::MutexGuard<'_, Hub> { m.lock().unwrap_or_else(|e| e.into_inner()) }
impl Hub {
    fn new(agent: &'static dyn AgentProvider, project: &str, auto_file: PathBuf) -> Hub {
        let mut red = Reducer::new(agent, project);
        let mode = fs::read_to_string(&auto_file).unwrap_or_default();
        if agent_core::pending::AUTO_MODES.contains(&mode.trim()) { red.set_auto(mode.trim()); }
        let epoch = u64::from_str_radix(&agent_core::pending::new_id(), 16).unwrap_or(1);
        Hub { agent, host: rp::Host::new(epoch, red.state(), RING), red, subs: HashMap::new(), gen: 0, present: 0, t0: Instant::now(), auto_file, stopped: None, left: Instant::now(), active: Instant::now(), winding: false }
    }
    fn now(&self) -> u64 { self.t0.elapsed().as_millis() as u64 }
    // a full or gone queue drops the subscriber
    fn send(&mut self, device: &str, f: rp::Frame) {
        if self.subs.get(device).is_some_and(|s| s.tx.try_send(f.encode()).is_err()) { self.remove(device); }
    }
    fn remove(&mut self, device: &str) {
        if let Some(s) = self.subs.remove(device) { self.host.drop_subscriber(device); if !s.passive { self.present -= 1; self.left = Instant::now(); } }
    }
    // an event that changed the state carries the state after it, so no subscriber reads agent output to know it
    fn publish(&mut self, mut payload: Value, changed: bool) {
        let state = self.red.state();
        if changed { payload["state"] = state.clone(); self.active = Instant::now(); }
        for (d, f) in self.host.append(payload, state) { self.send(&d, f); }
    }
    // the lines for the agent's stdin: its own questions answered (see `auto_answers`), before any subscriber saw a card
    fn line(&mut self, stdout: bool, l: String) -> Vec<String> {
        if !stdout { self.publish(json!({"err": l}), false); return vec![]; }
        let changed = serde_json::from_str::<Value>(&l).is_ok_and(|ev| self.red.line(&ev));
        let writes = self.auto_answers();
        self.publish(json!({"out": l}), changed);
        writes
    }
    // the open questions the conversation answers itself: their cards are taken, the answer lines returned
    fn auto_answers(&mut self) -> Vec<String> {
        let agent = self.agent;
        self.red.auto_answers().iter().filter_map(|(card, decision)| agent.respond(card, decision)).collect()
    }
    // whether the agent may go: nobody there for the grace, by the numbered protocol or the other (`away`), or nothing done,
    // asked or running for `idle`
    fn over(&self, away: Option<Instant>, grace: Duration, idle: Duration) -> bool {
        (self.present == 0 && self.left.elapsed() > grace && away.is_some_and(|t| t.elapsed() > grace)) || (self.active.elapsed() > idle && self.red.idle())
    }
    // the exit is the last event; the writers are returned to be joined, so the broker leaves after they sent it
    fn finish(&mut self, code: i32) -> Vec<thread::JoinHandle<()>> {
        self.red.exited(code);
        let mut exit = json!({"exit": code});
        if let Some(by) = self.stopped.take() { exit["stopped"] = json!(by); }
        self.publish(exit, true);
        self.present = 0;
        self.subs.drain().map(|(_, s)| s.writer).collect()
    }
}

// One subscriber of the numbered protocol, on its own thread, after its hello line.
fn serve(hub: &Mutex<Hub>, stdin: &Mutex<Option<std::process::ChildStdin>>, pid: u32, hello: &str, r: BufReader<UnixStream>, w: UnixStream) {
    let Ok(hello) = rp::Frame::decode(hello.trim_end()) else { return };
    let rp::Frame::Hello { device, passive, .. } = &hello else { return };
    let (device, passive) = (device.clone(), *passive);
    w.set_write_timeout(Some(STALL)).ok();
    let (tx, rx) = sync_channel::<String>(QUEUE);
    let writer = spawn(move || {
        let mut w = w;
        for f in rx { if writeln!(w, "{f}").is_err() { break; } }
        w.shutdown(std::net::Shutdown::Both).ok(); // the reader below ends with it
    });
    let gen = {
        let mut h = held(&hub);
        h.gen += 1;
        let gen = h.gen;
        h.remove(&device); // a new connection of the same device replaces the old
        let now = h.now();
        let replies = h.host.receive(&device, hello, now, |_, _| rp::Outcome::Rejected("hello".into()));
        h.subs.insert(device.clone(), Sub { tx, gen, passive, writer });
        if !passive { h.present += 1; }
        for f in replies { h.send(&device, f); }
        gen
    };
    for l in r.lines().map_while(Result::ok) {
        let Ok(frame) = rp::Frame::decode(&l) else { continue };
        let (mut writes, mut stop, mut closed, mut auto) = (vec![], false, None, false);
        {
            let mut h = held(&hub);
            if !h.subs.get(&device).is_some_and(|s| s.gen == gen) { break; }
            let now = h.now();
            let Hub { agent, host, red, auto_file, stopped, active, winding, .. } = &mut *h;
            let replies = host.receive(&device, frame, now, |kind, body| match kind {
                // its stdin is closed: said, so the message is not lost in it
                "input" if *winding => rp::Outcome::Rejected("the agent just stopped after a long time without messages, send it again".into()),
                "input" => match body["line"].as_str() { Some(l) => { *active = Instant::now(); writes.push(l.to_string()); rp::Outcome::Applied } None => rp::Outcome::Rejected("no line".into()) },
                "answer" => match body["id"].as_str().and_then(|id| red.answer(id)) {
                    None => rp::Outcome::Rejected("answered already".into()),
                    Some(card) => match agent.respond(&card, &body["decision"]) {
                        Some(line) => { writes.push(line); closed = Some(card.id); rp::Outcome::Applied }
                        None => rp::Outcome::Rejected("no request id".into()),
                    },
                },
                // how the conversation answers its own questions from now on: kept in a file for its next agent, "" asks the user again
                "auto" => match body["mode"].as_str().filter(|m| m.is_empty() || agent_core::pending::AUTO_MODES.contains(m)) {
                    None => rp::Outcome::Rejected("unknown mode".into()),
                    Some(m) => {
                        if m.is_empty() { fs::remove_file(&*auto_file).ok(); } else { fs::write(&*auto_file, m).ok(); }
                        auto = red.set_auto(m);
                        rp::Outcome::Applied
                    }
                },
                // `if_idle`: the server's replacement of an old host, which a turn that began meanwhile must not lose
                "stop" if body["if_idle"] == true && !crate::reducer::state_idle(&red.state()) => rp::Outcome::Rejected("busy".into()),
                "stop" => { stop = true; *stopped = Some(device.clone()); rp::Outcome::Applied }
                _ => rp::Outcome::Rejected("unknown command".into()),
            });
            for f in replies { h.send(&device, f); }
            // the answer changed the state: every subscriber gets it now, not with the agent's next line
            if let Some(id) = closed { h.publish(json!({"closed": id}), true); }
            // switched on while a question waits: it is answered now. Every subscriber hears the new state
            if auto { writes.extend(h.auto_answers()); h.publish(json!({"auto": true}), true); }
        }
        // the agent's stdin has its own lock, never held with the hub's
        if !writes.is_empty() {
            if let Some(i) = &mut *stdin.lock().unwrap() { for l in &writes { if writeln!(i, "{l}").and_then(|_| i.flush()).is_err() { break; } } }
        }
        if stop { Agent::from(pid).kill().ok(); }
    }
    {
        let mut h = held(&hub);
        if h.subs.get(&device).is_some_and(|s| s.gen == gen) { h.remove(&device); }
    }
}

/// Removes the socket at `sock` when it is still the one this broker bound (`ino`). A conversation restarted on another
/// account or effort gets a new broker on the same path before the old one has seen its agent die: the old broker's
/// cleanup must not take the new socket with it ("broker: no socket" on the first message after an account switch).
fn remove_own(sock: &str, ino: u64) {
    if fs::metadata(sock).is_ok() && self::ino(sock) == ino { fs::remove_file(sock).ok(); }
}
/// The socket file's inode, 0 where there is none (Windows: a named pipe, removed as before).
#[cfg(unix)]
fn ino(sock: &str) -> u64 { use std::os::unix::fs::MetadataExt; fs::metadata(sock).map_or(0, |m| m.ino()) }
#[cfg(not(unix))]
fn ino(_: &str) -> u64 { 0 }

pub fn main(sock: &str, spec: &str) {
    let listener = UnixListener::bind(sock).unwrap_or_else(|_| std::process::exit(1));
    // Windows: the agent and all it starts in a Job Object, ended when the broker goes (see the exit below)
    #[cfg(windows)]
    let job = agent_core::job::Job::new().unwrap_or_else(|_| std::process::exit(1));
    let ino = ino(sock);
    let child = serde_json::from_str::<Spec>(spec).map_err(|e| e.to_string())
        .and_then(|s| {
            let mut c = s.command();
            c.env_remove(PROJECT_ENV).env_remove(AGENT_ENV).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            #[cfg(unix)]
            let child = c.spawn();
            #[cfg(windows)]
            let child = job.spawn(&mut c);
            child.map_err(|e| e.to_string())
        });
    let mut child = match child {
        Ok(c) => c,
        Err(e) => { // tell the app why, then go
            if let Ok((mut c, _)) = listener.accept() { writeln!(c, "! {e}").ok(); }
            remove_own(sock, ino); return;
        }
    };
    let pid = child.id();
    let hub = Arc::new(Mutex::new(Hub::new(agent_registry::get_or_first(std::env::var(AGENT_ENV).ok().as_deref()), &std::env::var(PROJECT_ENV).unwrap_or_default(), Path::new(sock).with_extension("answer"))));
    let st = Arc::new(Mutex::new(State { clients: Vec::new(), seen: HashMap::new(), ring: VecDeque::new(), first: 0, bytes: 0, gen: 0, away: Some(Instant::now()), winding: false }));
    // its own lock: a write that blocks on a full pipe must not hold up the output threads
    let stdin = Arc::new(Mutex::new(child.stdin.take()));
    let pipe = |r: Box<dyn std::io::Read + Send>, tag: &'static str| {
        let (st, hub, stdin) = (st.clone(), hub.clone(), stdin.clone());
        spawn(move || for l in lines(r) {
            st.lock().unwrap().send(format!("{tag} {l}"));
            let writes = held(&hub).line(tag == "o", l); // the hub's lock is let go before the agent's stdin is taken
            if !writes.is_empty() { if let Some(i) = &mut *stdin.lock().unwrap() { for w in &writes { if writeln!(i, "{w}").and_then(|_| i.flush()).is_err() { break; } } } }
        })
    };
    let out = pipe(Box::new(child.stdout.take().unwrap()), "o");
    let err = pipe(Box::new(child.stderr.take().unwrap()), "e");
    // the agent ends: the rest of its output, its exit code, then the broker goes
    let (st2, hub2, sock2) = (st.clone(), hub.clone(), sock.to_string());
    spawn(move || {
        // Windows: what the agent started may still hold its output pipes, so the job ends it first and the reads
        // then see the end. The output already in the pipes is still read.
        #[cfg(windows)]
        let code = { let c = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1); job.kill(); c };
        out.join().ok(); err.join().ok();
        #[cfg(unix)]
        // killed by a signal: 128 + its number, as a shell reports it, so a log tells a kill (137) from a crash
        let code = child.wait().ok().and_then(|s| { use std::os::unix::process::ExitStatusExt; s.code().or(s.signal().map(|n| 128 + n)) }).unwrap_or(-1);
        st2.lock().unwrap().send(format!("x {code}"));
        let writers = held(&hub2).finish(code);
        for w in writers { w.join().ok(); }
        remove_own(&sock2, ino);
        std::process::exit(0);
    });
    // the app away longer than GRACE, or the conversation idle for too long: close the agent's stdin and the socket, the agent winds down on its own
    let (st3, hub3, in3, sock3) = (st.clone(), hub.clone(), stdin.clone(), sock.to_string());
    spawn(move || loop {
        thread::sleep(grace().min(idle_after()).min(Duration::from_secs(30)));
        let mut s = st3.lock().unwrap();
        let mut h = held(&hub3);
        if h.over(s.away.filter(|_| s.clients.is_empty()), grace(), idle_after()) { (s.winding, h.winding) = (true, true); drop(h); *in3.lock().unwrap() = None; remove_own(&sock3, ino); return; }
    });
    // the heartbeat of the numbered protocol: a ping for every subscriber, and those that went silent are dropped
    let hub5 = hub.clone();
    spawn(move || loop {
        thread::sleep(Duration::from_secs(5));
        let mut h = held(&hub5);
        let now = h.now();
        for (d, f) in h.host.pings(now) { h.send(&d, f); }
        for d in h.host.dead(now) { h.remove(&d); }
    });
    for conn in listener.incoming() {
        let Ok(c) = conn else { continue };
        if st.lock().unwrap().winding { continue; } // winding down: the app follows the transcript instead
        // its own thread: waiting for an app's id must not hold up the others
        let (st4, in4, hub4) = (st.clone(), stdin.clone(), hub.clone());
        spawn(move || {
            let Ok(mut c2) = c.try_clone() else { return };
            if writeln!(c2, "p {pid} ?").is_err() { return; }
            let mut r = BufReader::new(c);
            let mut hello = String::new();
            r.get_ref().set_read_timeout(Some(HELLO)).ok();
            if r.read_line(&mut hello).is_err() { return; }
            r.get_ref().set_read_timeout(None).ok();
            if hello.starts_with('{') { return serve(&hub4, &in4, pid, &hello, r, c2); }
            let Some(id) = hello.strip_prefix("i ").map(|i| i.trim_end().to_string()) else { return };
            // a stalled app (a phone gone out of range) must not hold up the agent or the others: it is dropped, and
            // gets the lines again when it comes back
            c2.set_write_timeout(Some(STALL)).ok();
            let mut s = st4.lock().unwrap();
            // no id: a connection that waited for the start (and may write a first line), it gets no output;
            // `?id` the same, holding the lines from the start for that id until it connects
            if let Some(device) = id.strip_prefix('?') { let first = s.first; s.seen.entry(device.to_string()).or_insert(first); }
            let gen = if id.is_empty() || id.starts_with('?') {
                if writeln!(c2, "n 0").is_err() { return; }
                None
            } else {
                let from = s.seen.get(&id).copied().unwrap_or(s.first).max(s.first);
                let skip = (from - s.first) as usize;
                let sent = writeln!(c2, "n {}", s.ring.len() - skip).is_ok() && s.ring.iter().skip(skip).all(|f| writeln!(c2, "{f}").is_ok());
                if !sent { return; } // the lines stay for its next connection
                // a new connection of the same app replaces the old one
                s.clients.retain(|o| { let same = o.id == id; if same { o.s.shutdown(std::net::Shutdown::Both).ok(); } !same });
                s.gen += 1;
                let gen = s.gen;
                let next = s.next();
                s.seen.insert(id.clone(), next);
                s.clients.push(Client { id, gen, s: c2 });
                s.away = None;
                s.trim();
                Some(gen)
            };
            drop(s);
            // the app's lines go to the agent's stdin; when the app goes, the agent keeps running
            for l in r.lines().map_while(Result::ok) {
                if let Some(i) = &mut *in4.lock().unwrap() { if writeln!(i, "{l}").and_then(|_| i.flush()).is_err() { break; } }
            }
            if let Some(gen) = gen { st4.lock().unwrap().gone(gen); }
        });
    }
}

/// The agent's output by the line, to its end. Bytes that are no UTF-8 (a tool's raw output) are replaced: a line that
/// is refused would end the reading, and the agent then blocks on a pipe nobody empties.
fn lines(r: impl std::io::Read) -> impl Iterator<Item = String> {
    let mut r = BufReader::new(r);
    std::iter::from_fn(move || {
        let mut b = Vec::new();
        r.read_until(b'\n', &mut b).ok().filter(|n| *n > 0)?;
        if b.ends_with(b"\n") { b.pop(); if b.ends_with(b"\r") { b.pop(); } }
        Some(String::from_utf8_lossy(&b).into_owned())
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_byte_that_is_no_text_does_not_end_the_output() {
        assert_eq!(lines(&b"one\r\nt\xFFwo\n\nlast"[..]).collect::<Vec<_>>(), ["one", "t\u{FFFD}wo", "", "last"]);
    }
    use super::*;
    // the first message after an account switch said "broker: no socket": the old broker's exit removed the new socket
    #[test]
    fn an_old_broker_leaves_the_new_socket_alone() {
        use std::os::unix::fs::MetadataExt;
        let sock = std::env::temp_dir().join(format!("relay-broker-test-{}.sock", std::process::id()));
        let sock = sock.to_str().unwrap();
        fs::remove_file(sock).ok();
        let _old = UnixListener::bind(sock).unwrap();
        let old = fs::metadata(sock).unwrap().ino();
        fs::remove_file(sock).unwrap(); // launch_as clears the path for the new broker
        let _new = UnixListener::bind(sock).unwrap();
        remove_own(sock, old); // the old broker's agent dies after the restart
        assert!(Path::new(sock).exists());
        remove_own(sock, fs::metadata(sock).unwrap().ino());
        assert!(!Path::new(sock).exists());
    }

    #[test]
    fn turns_survive_a_restart() {
        // a file from before turns were kept: one running, as before
        let old: Meta = serde_json::from_str(r#"{"key":"k","provider":"claude","model":"","effort":"","tainted":false,"pid":7}"#).unwrap();
        assert_eq!(old.turns, 1);
        fs::create_dir_all(dir()).unwrap();
        let key = format!("test-turns-{}", std::process::id());
        save_meta(&Meta { key: key.clone(), provider: "claude".into(), model: String::new(), effort: String::new(), tainted: false, pid: 7, account: String::new(), turns: 1, hosted: false });
        save_turns(&key, 7, 0);
        assert_eq!(load_meta(&meta_path(&key)).unwrap().turns, 0);
        save_turns(&key, 8, 3); // another process of the conversation: not this file
        assert_eq!(load_meta(&meta_path(&key)).unwrap().turns, 0);
        fs::remove_file(meta_path(&key)).ok();
    }
    // what a broker on this machine says first decides how it is followed: only `p <pid> ?` takes the numbered hello
    #[test]
    fn a_local_broker_is_followed_by_what_it_greets_with() {
        fs::create_dir_all(dir()).unwrap();
        let key = format!("test-greet-{}", std::process::id());
        let sock = sock_path(&key);
        for (said, numbered) in [("p 42 ?\n", true), ("p 42 3\n", false)] {
            fs::remove_file(&sock).ok();
            let l = UnixListener::bind(&sock).unwrap();
            let t = thread::spawn(move || { let (mut c, _) = l.accept().unwrap(); c.write_all(said.as_bytes()).unwrap(); });
            assert_eq!(matches!(greet(&key), Ok(Greeted::Numbered(42, _))), numbered, "{said}");
            t.join().unwrap();
        }
        fs::remove_file(&sock).ok();
        assert!(matches!(greet(&key), Ok(Greeted::Old)), "no socket: nothing to follow");
    }
    // only an "x" line ends the stream; anything else the broker writes is not an exit
    #[test]
    fn frames_only_an_x_line_exits() {
        assert!(matches!(frame("o hi"), Frame::Out(o) if o == "hi"));
        assert!(matches!(frame("e hi"), Frame::Err(e) if e == "hi"));
        assert!(matches!(frame("x 0"), Frame::Exit));
        for other in ["", "o", "! gone", "h"] {
            assert!(matches!(frame(other), Frame::Other), "{other:?}");
        }
    }
}
