//! The orchestrator's workers on this machine: packages/relay-orch runs them, as in the app, and this is what it needs
//! of the server (`ServerHost`), per laptop (ns). A worker started here goes on with the laptop closed: its `relay-orch`
//! tools are answered by this process, its done is pushed with a PR (github.rs), and its record waits here until the
//! laptop asks (`orch`, `workers`). The coordinator, the board pipelines and Slack stay in the app, and so does every
//! conversation that holds a stranger's text.
//!
//! The records are in the working copy's `sessions`, so they are sealed with the transcripts and come back with them.

use crate::{agents, host_cmd, Server};
use agent_core::AgentProvider;
use relay_orch::{Handle, Host, Shared};
use relay_remote::broker::{self, Meta};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// The in-process MCP servers a conversation's agent is told of at its start.
pub(crate) fn servers_of(key: &str) -> &'static [&'static str] { if relay_orch::is_worker(crate::plain(key)) { &["relay-orch"] } else { &[] } }

const SET: &str = "automations-set.json";
struct ServerHost { s: Arc<Server>, ns: String, gate: Arc<Mutex<()>> }
impl ServerHost {
    fn full(&self, key: &str) -> String { format!("{}:{key}", self.ns) }
    /// What the laptop's profile says for the orchestrator (`orch`): `shared` files and folders, relative to the vault,
    /// `repos` (GitHub repo -> project) and `max`.
    fn said(&self) -> Value { self.s.profile(&self.ns).map(|mut p| p["orch"].take()).unwrap_or_default() }
    /// The automations the laptop has run here, and its wall clock (`{automations, zone}`): sealed with the workers'
    /// records, a prompt is the user's own text.
    fn set(&self) -> Value { std::fs::read_to_string(self.data().join(SET)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default() }
    fn work(&self) -> PathBuf { self.s.mirror.work_of(&self.ns) }
}
impl Host for ServerHost {
    fn away(&self) -> bool { true }
    fn data(&self) -> PathBuf {
        let dir = self.work().join("sessions").join("relay-orch");
        // only beside the transcripts: without the working copy (locked since a restart of the machine) nothing is made
        if self.work().join("sessions").is_dir() { std::fs::create_dir_all(&dir).ok(); }
        dir
    }
    fn lock(&self) -> MutexGuard<'_, ()> { self.gate.lock().unwrap_or_else(|e| e.into_inner()) }
    fn settings(&self) -> Value { json!({"orch": {"max": self.said()["max"]}, "automations": self.set()["automations"], "experimental": {"automations": true}}) }
    fn zone(&self) -> relay_orch::automations::Zone { serde_json::from_value(self.set()["zone"].take()).unwrap_or_default() }
    fn checkout(&self, repo: &str) -> Result<String, String> { self.s.github.ensure(&self.ns, repo).map(|r| r.path) }
    fn github(&self, path: &str) -> Result<Value, String> { self.s.github.get(&self.ns, path) }
    fn agent_on(&self, id: &str) -> bool { agent_registry::get(id).is_some_and(|a| a.caps().orch && !agents::kept_apart(a)) }
    fn vault(&self) -> Result<String, String> {
        let dir = self.work().join("vault");
        // readable while its working copy is there, also when this process restarted since and has no key yet
        if dir.is_dir() { Ok(dir.to_string_lossy().into_owned()) } else { Err(self.s.locked()) }
    }
    fn shared(&self, vault: &str) -> Shared {
        let said = self.said();
        let under = |k: &str| said["shared"][k].as_array().into_iter().flatten().filter_map(Value::as_str)
            .filter(|p| relay_remote::sync::safe_rel(p)).map(|p| Path::new(vault).join(p).to_string_lossy().into_owned()).collect();
        Shared { files: under("files"), dirs: under("dirs") }
    }
    fn repo_projects(&self, _: &str) -> HashMap<String, String> { serde_json::from_value(self.said()["repos"].take()).unwrap_or_default() }
    fn path(&self) -> String { self.s.info.path.clone() }
    fn can_push(&self) -> Result<(), String> { if self.s.mirror.is_open(&self.ns) { Ok(()) } else { Err(self.s.locked()) } }
    fn git_env(&self) -> Vec<(String, String)> { self.s.github.env(&self.ns) }
    fn cards(&self) -> Vec<Value> { self.s.open_cards(&self.ns) }
    fn emit(&self, _: Value) {} // the laptop asks

    fn provider(&self, key: &str, asked: &str) -> &'static dyn AgentProvider { agent_registry::get_or_first(self.s.known_agent(&self.full(key)).as_deref().or(Some(asked))) }
    fn processes(&self) -> Vec<(String, bool)> {
        let busy = self.s.busy_keys(&self.ns);
        crate::metas(&self.ns).into_iter().map(|m| (m.key.clone(), busy.contains(&m.key))).collect()
    }
    fn process_tainted(&self, _: &str) -> bool { false }
    fn turn(&self, key: &str, name: &str, model: &str, taint: bool, text: &str) -> Result<bool, String> {
        if taint { return Err("a stranger's text stays on the laptop".into()); }
        let full = self.full(key);
        if self.s.busy.lock().unwrap_or_else(|e| e.into_inner()).contains(&full) { return Ok(false); }
        let agent = self.provider(key, &relay_orch::agent_of(&self.s.orch(&self.ns), key));
        if !self.s.runs(&full) {
            // no key since a restart: the turn stays queued and goes out when the laptop connects (Server::orch_opened)
            if !self.s.mirror.is_open(&self.ns) { eprintln!("relay-server: {full} waits for the vault: it opens when Relay on the laptop connects"); return Ok(false); }
            if let Err(e) = self.s.worker_up(&self.ns, key, name, model) {
                // off this thread, which holds the lock: the worker's record must not say it runs
                let (h, key) = (self.s.orch(&self.ns), key.to_string());
                std::thread::spawn(move || relay_orch::exited(&h, &key));
                return Err(e);
            }
        }
        let line = agent.input(&agent_core::Turn { text: text.into(), images: vec![], human: false }).ok_or("no input")?;
        // busy from here: its first line comes only after the model starts to answer
        self.s.busy.lock().unwrap_or_else(|e| e.into_inner()).insert(full.clone());
        let sent = host_cmd(&full, None, None, "input", json!({"line": line})).unwrap_or_else(|| Err("its agent is gone".into()));
        if sent.is_err() { self.s.busy.lock().unwrap_or_else(|e| e.into_inner()).remove(&full); }
        sent.map(|_| true)
    }
    fn kill(&self, key: &str) { self.s.drop_retry(&self.full(key)); self.s.sup.stop_any(&self.full(key)); }
    fn forget_session(&self, key: &str) { self.s.set_sid(&self.full(key), None); }
    fn reply(&self, key: &str, _pid: u32, rid: &Value, reply: Value) {
        let full = self.full(key);
        let Some(line) = self.s.agent_for(&full).control_reply(rid, Ok(reply)) else { return };
        if let Some(Err(e)) = host_cmd(&full, None, None, "input", json!({"line": line})) { eprintln!("relay-server: {full}: a tool's answer did not arrive: {e}"); }
    }

    fn confirm(&self, _: &str, _: u32, _: &str, _: &Value) -> Result<(), String> { Err("only in Relay on the laptop".into()) }
    fn board(&self, _: &str, _: &str, _: &Value) -> Result<String, String> { Err("the board runs in Relay on the laptop".into()) }
    fn post_answer(&self, _: &Value, _: &str) {}
    fn turn_over(&self, _: &Value) {}
    /// Only what a worker's done needs, `pr create`, over GitHub's API: there is no gh here.
    fn gh(&self, args: &[&str]) -> Result<String, String> {
        let flag = |k: &str| args.iter().position(|a| *a == k).and_then(|i| args.get(i + 1)).copied().unwrap_or("");
        match args {
            ["pr", "create", ..] => self.s.github.open_pr(&self.ns, flag("-R"), flag("--head"), flag("--base"), flag("--title"), flag("--body")),
            _ => Err("only in Relay on the laptop".into()),
        }
    }
    fn review(&self, _: Option<&str>, _: &str, _: &str, _: &str) -> Result<String, String> { Err("unsupported".into()) }
    fn write(&self, _: Option<&str>, _: &str, _: &str) -> Result<String, String> { Err("unsupported".into()) }
}

impl Server {
    /// Laptop `ns`'s orchestrator here.
    pub(crate) fn orch(self: &Arc<Self>, ns: &str) -> Handle {
        let gate = self.orch_gates.lock().unwrap_or_else(|e| e.into_inner()).entry(ns.into()).or_default().clone();
        Arc::new(ServerHost { s: self.clone(), ns: ns.into(), gate })
    }
    /// The worker behind a namespaced key: its laptop, its own key.
    fn worker_key(key: &str) -> Option<(&str, &str)> { key.split_once(':').filter(|(_, k)| relay_orch::is_worker(k)) }
    /// The laptop's request about its workers here (`do`).
    pub(crate) fn orch_op(self: &Arc<Self>, ns: &str, req: &Value) -> Result<Value, String> {
        let h = self.orch(ns);
        let s = |k: &str| req[k].as_str().filter(|v| !v.is_empty()).map(String::from);
        let since = req["since"].as_i64().unwrap_or(0);
        if req["do"] == "workers" { return Ok(relay_orch::answer(&h, None, since)); }
        if !self.mirror.is_open(ns) { return Err(self.locked()); }
        match req["do"].as_str() {
            Some("automations") => {
                crate::write_private(&h.data().join(SET), &json!({"automations": req["automations"], "zone": req["zone"]}).to_string()).map_err(|e| e.to_string())?;
                relay_orch::automations::tick(&h); // a new one counts from now, not from the next round
                return Ok(json!({}));
            }
            Some("run") => {
                relay_orch::automations::run_now(&h, &s("id").unwrap_or_default())?;
                return Ok(relay_orch::answer(&h, None, since));
            }
            _ => {}
        }
        let worker = s("worker").unwrap_or_default();
        let key = match req["do"].as_str().unwrap_or("") {
            "start" => {
                let agent = agent_registry::get(req["agent"].as_str().unwrap_or("")).ok_or("no such agent here")?;
                self.runs_workers(ns, agent)?;
                let repo = match s("repo") { Some(r) => Some(self.github.ensure(ns, &r)?.path), None => None };
                let route = |k: &str| req[k].clone();
                let origin = serde_json::from_value(route("origin")).map_err(|e| e.to_string())?;
                let destination = serde_json::from_value(route("destination")).map_err(|e| e.to_string())?;
                relay_orch::start_routed(&h, s("title").ok_or("title is required")?, s("task").ok_or("task is required")?, s("project").unwrap_or_default(), repo, agent.id().into(), s("model"), origin, destination)?.key
            }
            "restart" => relay_orch::restart(&h, &worker)?.key,
            "message" => { relay_orch::send_to(&h, &worker, &s("full").unwrap_or_default(), &s("text").unwrap_or_default())?; worker }
            "stop" => { if !relay_orch::stop(&h, &worker) { return Err(format!("no worker {worker}")); } worker }
            other => return Err(format!("unknown orchestrator request {other:?}")),
        };
        Ok(relay_orch::answer(&h, Some(&key), since))
    }
    /// Whether `agent` can run a worker here now, said before anything is made for it.
    fn runs_workers(&self, ns: &str, agent: &dyn AgentProvider) -> Result<(), String> {
        if !agent.caps().orch || agents::kept_apart(agent) { return Err(format!("workers on {} run on Claude Code, not on {}", self.info.host, agent.name())); }
        if self.profile(ns).is_none() { return Err(format!("{} does not know yet how the laptop starts its agents: try again in a few seconds", self.info.host)); }
        Ok(())
    }
    /// A worker's process, started with the orchestrator's flags when it does not run: for a turn of Relay's own, and for
    /// a device that opens the conversation, whose own command would lack them.
    pub(crate) fn worker_up(self: &Arc<Self>, ns: &str, key: &str, name: &str, model: &str) -> Result<String, String> {
        let h = self.orch(ns);
        let w = relay_orch::worker_of(&h, key).ok_or_else(|| format!("no worker {key} on {}", self.info.host))?;
        let agent = agent_registry::get_or_first(Some(&relay_orch::agent_of(&h, key)));
        self.runs_workers(ns, agent)?;
        let full = format!("{ns}:{key}");
        let sid = self.sids.lock().unwrap().get(&full).cloned();
        let launch = agent_core::Launch { key, name, model, effort: "", resume: sid.as_deref(), fork: None, turn: None };
        let vault = h.vault()?;
        let req = self.from_profile(ns, &vault, &launch, |g| {
            relay_orch::flags(g, key, &vault, &h.shared(&vault), Some(&w), &agent.models());
            if let Some(mode) = relay_orch::automations::mode_of(&h, key) { g.mode = Some(mode); }
        })?;
        self.ensure_up(ns, ns, &req, agent.control_init(servers_of(&full)))
    }
    pub(crate) fn runs(&self, key: &str) -> bool { broker::load_meta(&broker::meta_path(key)).is_some_and(|m: Meta| m.pid != 0) && broker::dial(key).is_some() }

    /// A line of a conversation's output: a worker's tool call is answered, and its turn's end goes to the orchestrator.
    /// `limited`: a turn refused for a usage limit, which switch.rs goes on with, or gives up (`orch_refused`).
    pub(crate) fn orch_line(self: &Arc<Self>, key: &str, agent: &dyn AgentProvider, ev: &Value, limited: bool) {
        let Some((ns, k)) = Server::worker_key(key) else { return };
        relay_orch::alive(k);
        if ev["type"] == "control_request" {
            for e in agent.parser()(&ev.to_string()) {
                let agent_core::Event::Control { id, server: Some(server), message } = e else { continue };
                if server == "relay-orch" { relay_orch::control(&self.orch(ns), k, 0, id, &message); }
            }
        }
        let s = agent.standing(k, ev);
        if s.running == Some(false) && !limited {
            let h = self.orch(ns);
            relay_orch::turn_end(&h, k, s.said.as_deref().unwrap_or(""));
            relay_orch::flush(&h, k); // what was sent while the turn ran
        }
    }
    /// A worker's turn was refused for a limit and nothing goes on with it: that is its end.
    pub(crate) fn orch_refused(self: &Arc<Self>, key: &str) {
        if let Some((ns, k)) = Server::worker_key(key) { relay_orch::turn_end(&self.orch(ns), k, "It stopped at a usage limit."); }
    }
    /// A worker's process ended: its end, unless switch.rs is moving it to another login.
    pub(crate) fn orch_exited(self: &Arc<Self>, key: &str) {
        let Some((ns, k)) = Server::worker_key(key) else { return };
        let (me, h, key, k) = (self.clone(), self.orch(ns), key.to_string(), k.to_string());
        std::thread::spawn(move || { me.wait_moving(&key); if !me.runs(&key) { relay_orch::exited(&h, &k); } });
    }
    /// The mirror opened: the turns that waited for the vault go out, and what was done meanwhile is pushed.
    pub(crate) fn orch_opened(self: &Arc<Self>, ns: &str) {
        let (h, locked) = (self.orch(ns), self.locked());
        std::thread::spawn(move || {
            relay_orch::flush_all(&h);
            for w in relay_orch::load(&h).into_iter().filter(|w| w.pr_error.as_ref() == Some(&locked)) {
                if let Err(e) = relay_orch::republish(&h, &w.key) { eprintln!("relay-server: {}: not pushed: {e}", w.key); }
            }
        });
    }
    /// Every few seconds: the automations that are due, of every laptop whose vault opened since this process started.
    pub(crate) fn orch_tick(self: &Arc<Self>) {
        let known: Vec<String> = self.orch_gates.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
        for ns in known { relay_orch::automations::tick(&self.orch(&ns)); }
    }
    /// Every minute: the workers that look stuck, of every laptop that has some.
    pub(crate) fn orch_stalls(self: &Arc<Self>) {
        let known: Vec<String> = self.orch_gates.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
        for ns in known { relay_orch::stalls(&self.orch(&ns)); }
    }
}
