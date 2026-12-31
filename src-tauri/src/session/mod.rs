// One conversation's agent process: the decision to start, keep, switch or restart it (plan.rs), the turns it has
// running (Turns), its frame loop (frames.rs, started by tauri_sink.rs) and what happens to it when the app quits,
// restarts or loses the connection. The process itself is run by its broker (relay_remote::broker) so it outlives the app.
// The commands in lib.rs are thin wrappers around send and stop here.

mod account;
mod frames;
mod host;
mod pipe;
mod plan;
mod starts;
mod tauri_sink;
#[cfg(test)]
mod tests;

pub(crate) use account::{account_of, here, limit_key, list_there, machine_of, read_there, server_switches, switch_of};
pub(crate) use pipe::pipe_reply;
pub(crate) use starts::Starts;

use crate::{actions, agents, broker, env_of, machine_git, machines, mirror, need_vault, orch, provider_of, tr, trc, trc_v, ui_lang_of, App, EnvBuf};
use agent_core::{AgentProvider, Image, Launch, Task, Turn, IMAGE_TYPES};
use plan::{Running, Step};
use starts::{in_slot, Gate, Locks, Slot};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};

/// The messages a process has not answered yet. `running`: sent and not answered, also in the broker's file so a
/// restart takes them from there; at quit only an agent with a turn running stays. `picked`: the messages Claude
/// took up in the turn running (Event::Picked), the ones its turn end answers.
/// Every change that moves `running` is returned, for the caller to persist.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Turns { running: u32, picked: u32 }
impl Turns {
    pub fn new(running: u32) -> Self { Turns { running, picked: 0 } }
    pub fn busy(&self) -> bool { self.running > 0 }
    pub fn count(&self) -> u32 { self.running }
    fn set(&mut self, n: u32) -> Option<u32> { (n != self.running).then(|| { self.running = n; n }) }
    /// Live work, also a replayed one: a turn is running. Repeated model steps are no extra message.
    pub fn working(&mut self) -> Option<u32> { self.set(self.running.max(1)) }
    /// Claude echoed a message it took up. False when Relay sent no more than the echoes so far: a message typed
    /// elsewhere (the phone, with Remote Control on), which no turn end of ours answers.
    pub fn picked(&mut self) -> bool { let own = self.picked < self.running; if own { self.picked += 1; } own }
    /// A turn end answers every message its turn took up, at least the one that started it.
    pub fn ended(&mut self) -> Option<u32> { let n = self.running.saturating_sub(self.picked.max(1)); self.picked = 0; self.set(n) }
    /// The turn as a conversation's host says it (its state): running is at least one, idle none.
    pub fn hosted(&mut self, busy: bool) -> Option<u32> { if busy { self.working() } else { self.picked = 0; self.set(0) } }
    /// A message went in.
    pub fn sent(&mut self) -> Option<u32> { self.set(self.running + 1) }
}

/// The background tasks (subagents, shells, monitors) a process still runs, also after its turn ended: the last set
/// Claude listed (Event::Tasks), less the ones it said ended since (Event::TaskEnded). A move asks about them first.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Background(Vec<Task>);
impl Background {
    /// The whole set after a change: it replaces what was there.
    pub fn set(&mut self, tasks: &[Task]) { self.0 = tasks.to_vec(); }
    pub fn ended(&mut self, id: &str) { self.0.retain(|t| t.id != id); }
    pub fn live(&self) -> &[Task] { &self.0 }
}

/// A conversation's agent. opts: the model and effort it runs with. tainted: it holds mail text (see mark_tainted),
/// kept in its broker file for after a restart. account: the config folder it runs on ("" the CLI's own), see
/// agents::accounts. remote: on a work machine (machines.rs), stopped and taken back through its relay-server.
/// tasks: its background tasks still running (Background).
pub(crate) struct Proc { pub child: broker::Agent, pub stdin: Box<dyn Write + Send>, pub opts: (String, String), pub provider: &'static str, pub tainted: bool, pub key: String, pub turns: Turns, pub account: String, pub remote: bool, pub tasks: Background }
impl Proc {
    fn save(&self, turns: Option<u32>) { if let Some(n) = turns { broker::save_turns(&self.key, self.child.id(), n); } }
    pub fn working(&mut self) { let n = self.turns.working(); self.save(n); }
    pub fn turn_ended(&mut self) { let n = self.turns.ended(); self.save(n); }
    pub fn host_turn(&mut self, busy: bool) { let n = self.turns.hosted(busy); self.save(n); }
    fn sent(&mut self) { let n = self.turns.sent(); self.save(n); }
    fn running(&self) -> Running<'_> { Running { provider: self.provider, account: &self.account, remote: self.remote, opts: &self.opts, busy: self.turns.busy() } }
    /// A process the app takes back after a restart: the turns its broker file says are running, not one assumed.
    fn of_meta(agent: broker::Agent, stdin: Box<dyn Write + Send>, m: broker::Meta, provider: &'static str) -> Proc {
        Proc { child: agent, stdin, opts: (m.model, m.effort), provider, tainted: m.tainted, key: m.key, turns: Turns::new(m.turns), account: m.account, remote: false, tasks: Background::default() }
    }
    /// Marks a session that holds mail text: it stays on this Mac (see send) and a worker's report says so. Its
    /// permissions do not change, it runs in the user's own mode.
    pub fn mark_tainted(&mut self) {
        self.tainted = true;
        if let Some(m) = broker::load_meta(&broker::meta_path(&self.key)) { broker::save_meta(&broker::Meta { tainted: true, ..m }); }
    }
}

/// What a new process reads: the frames of its broker, the first `backlog` buffered while the app was away, and
/// whether the model and the effort were left to the CLI. `host`: a conversation followed through its host has no frames.
struct Feed { frames: Box<dyn BufRead + Send>, backlog: usize, inherit: (bool, bool), host: Option<host::HostConn> }

/// What a process starts with, beyond its provider.
struct Start<'a> {
    project: &'a str, name: &'a str, fork: Option<&'a str>, opts: (String, String), turn: Option<&'a Turn>,
    from_mail: bool, account: &'a str, machine: Option<&'a str>, about: Option<&'a str>,
    /// the vault picked for a general conversation, checked (policy::picked_vault): its first start runs there
    vault: Option<&'a str>,
}

/// A process started with a turn has it running, one started for later has none.
fn start_turns(turn: Option<&Turn>) -> u32 { u32::from(turn.is_some()) }

/// App's locks, for a start (starts.rs).
fn locks(state: &App) -> Locks<'_> { Locks { starts: &state.starts, gate: &state.vault_gate, procs: &state.procs } }
/// What a message hears when the agent ended before it could be written.
fn ended(p: &dyn AgentProvider) -> String { format!("{} start: the agent ended", p.id()) }

/// Starts a conversation's agent and puts it in its slot, which the caller made free (`in_slot`). `procs` is not held: a
/// work machine that answers slowly holds up only this conversation. `gate`: the vault lock, let go for a work machine.
fn spawn(app: &AppHandle, state: &App, p: &'static dyn AgentProvider, gate: &mut Gate, s: Start) -> Result<(), String> {
    let Start { project, name, fork, opts, turn, from_mail, account, machine, about, vault } = s;
    let main = need_vault(state)?;
    let saved = state.sids.lock().unwrap().get(project).filter(|s| s.provider == p.id() && p.valid_session(&s.sid)).cloned();
    let resume = saved.as_ref().map(|s| s.sid.clone());
    tauri_sink::drop_cards(&crate::pending_dir(app), project);
    // a conversation runs in one vault and only there: a resumed one in the vault it started in (the provider finds
    // it by that folder), a new one in its project's, a new general one in the vault picked for it, the orchestrator's
    // in the main vault
    let dir = match &saved {
        // its vault's folder gone (moved, a disk not mounted): refused, not resumed with the main vault's rules
        Some(s) if !s.vault.is_empty() && !Path::new(&s.vault).is_dir() => return Err(format!("this conversation's vault is not here: {}", s.vault)),
        Some(s) if !s.vault.is_empty() => s.vault.clone(),
        Some(_) => main.clone(),
        None if orch::is_orch(project) => main.clone(),
        None => match about {
            Some(a) => crate::project_home(state, a)?.0,
            None => vault.map_or_else(|| main.clone(), String::from),
        },
    };
    let shared = dir != main;
    // OpenCode, Pi and Antigravity get no fence: a shared vault's conversation is Claude Code's (its own rules) or Codex's (Relay's guard)
    if shared && p.caps().fence == agent_core::Fence::None { return Err(trc("err.vault_agents")); }
    let extra = if shared { dir.as_str() } else { "" };
    // a fork carries the other conversation's transcript: only one from this same vault
    let fork_vault = |f: &str| state.sids.lock().unwrap().values().find(|s| s.sid == f).map(|s| s.vault.clone()).unwrap_or_default();
    let fork = fork.filter(|f| resume.is_none() && p.caps().fork && p.valid_session(f) && fork_vault(f) == extra);
    let l = Launch { key: project, name, model: &opts.0, effort: &opts.1, resume: resume.as_deref(), fork, turn };
    let caps = p.caps();
    let settings = state.settings.lock().unwrap().clone();
    // a machine for shared vaults only runs nothing (machines.rs), also when picked anyway
    if machine.and_then(|id| machines::Machines::find(&settings, id)).is_some_and(|m| machines::shared_only(&m)) { return Err(trc("err.machine_shared_only")); }
    // where the composer or Settings › Machines says (machines.rs); a fork copies a session of this Mac, so stays
    // a shared vault's conversation stays on this Mac: a machine has the main vault's mirror only
    let remote = if caps.remote && fork.is_none() && !shared { state.machines.bind_for(&settings, p.id(), project, resume.is_some(), machine) } else { None };
    // a work machine has logins of its own: the account is one of them (account.rs account_there), never this Mac's
    let mut account = match &remote {
        Some((_, b)) if account::machine_of(account).is_some_and(|(id, _)| id == b.machine) => account.to_string(),
        Some((_, b)) => account::account_there(state, p, project, &opts.0, &b.machine),
        None if account::machine_of(account).is_some() => account::account_here(state, p, project, &opts.0),
        None => account.to_string(),
    };
    // the server gets its own folder for the login ("" its own login), this Mac keeps it with the machine's id
    let there = account::machine_of(&account).map_or(account.as_str(), |(_, d)| d);
    let meta = broker::Meta { key: project.into(), provider: p.id().into(), model: opts.0.clone(), effort: opts.1.clone(), tainted: false, pid: 0, account: there.into(), turns: start_turns(turn), hosted: false };
    let (c, mail_on, remote) = if let Some((m, mut bind)) = remote {
        // no fence there (policy::hold_for_vault leaves these agents alone), and from here on it is the network
        drop(gate.take());
        if from_mail { return Err(trc("err.machine_mail")); }
        let name = m["name"].as_str().unwrap_or("");
        let down = |e: String| trc_v("err.machine_down", &format!("{name}: {e}"));
        let mut info = state.machines.info(&m).map_err(down)?;
        // installed or signed in since the poller asked
        if machines::bin_on(&info, p, name).is_err() { info = state.machines.client(&m).info().map_err(down)?; }
        let bin = machines::bin_on(&info, p, name)?;
        bind.cwd = machines::cwd_or_vault(bind.cwd, &info);
        let mut eb = env_of(app, state, p);
        // that machine's paths and its agent; no mail tools there, and the mode comes with the mirrored settings
        eb.grants = agent_core::Grants { mail: false, machine: true, ..eb.grants };
        // at its first start, the project's repo the page made ready there (machine_git.rs): the agent gets its folder
        // and a line saying where it is. The conversation itself stays in the vault, so the vault's rules load
        let repo = if resume.is_none() { machine_git::ready(project, &bind.machine) } else { None };
        if let Some(r) = &repo { eb.grants.system = Some(machine_git::repo_line(eb.grants.system.as_deref(), r)); eb.grants.trees.push(r.path.clone()); }
        // the login there goes with the launch (meta.account), not as a folder of this Mac
        let mut opts = eb.opts;
        if p.caps().accounts && opts.is_object() { opts["account"] = json!(""); opts["accounts"] = json!([]); }
        let eb = EnvBuf { home: info.home.clone(), vault: bind.cwd.clone(), path: info.path.clone(), bin, pending: PathBuf::from(&info.pending), grants: eb.grants, opts };
        let mut cmd = p.command(&eb.env(), &l)?;
        cmd.current_dir(&bind.cwd).env("PATH", &info.path);
        // the mirror gives the session there what Claude Code here has: context, plugins, permissions, the vault's memory.
        // Another agent gets the server's own settings, and the repo as one of its worktrees (above)
        if p.id() == agents::FIRST {
            let (args, env) = mirror::session_args(&info, &bind.cwd);
            cmd.args(args).envs(env);
            if let Some(r) = &repo { cmd.arg("--add-dir").arg(&r.path); }
        }
        let switch = switch_of(&settings, p, &state.pins.lock().unwrap().get(project).cloned().unwrap_or_default());
        let c = host::dial(state, &m, project, Some((&meta, &broker::Spec::of(&cmd), switch))).and_then(|c| c.ok_or_else(|| "relay-server: no broker".to_string())).map_err(|e| format!("{} start ({}): {e}", p.id(), m["name"].as_str().unwrap_or("")))?;
        state.machines.set_bind(project, bind);
        (c, false, true)
    } else {
        let mut eb = env_of(app, state, p);
        eb.vault = dir.clone();
        if caps.accounts { eb.opts["account"] = json!(account); }
        // a session that has to run on the login it began on, whatever a new conversation gets now
        let own = resume.as_deref().or(fork).and_then(|s| p.session_account(&eb.env(), s));
        if let Some(own) = own { eb.opts["account"] = json!(own); account = own; }
        if caps.orch && orch::is_orch(project) { // the orchestrator's coordinator and workers (orch.rs)
            orch::flags(&mut eb.grants, project, &dir, &orch::shared(app, &dir), orch::worker_of(app, project).as_ref(), &p.models());
            eb.grants.mode = crate::automations::mode_of(app, project); // an automation's run: its permissions
        }
        // fenced, started and put in its slot under the vault lock (`gate`): a vault added meanwhile
        // (policy::hold_for_vault) waits for this, and then finds the agent to stop
        crate::fence_in(app, state, &mut eb);
        if eb.grants.mail { eb.grants.servers.push(crate::mail::server()); }
        let mut cmd = p.command(&eb.env(), &l)?;
        // `relay` (actions.rs) first on the PATH, and which conversation it speaks for
        let bin = actions::bin_dir(app).map(|b| format!("{}{}", b.display(), agent_core::PATH_SEP)).unwrap_or_default();
        cmd.current_dir(&dir).env("PATH", format!("{bin}{}", state.path)).env(actions::CONVERSATION, project);
        let c = if hosted_here(p) { host::dial_local(state, project, Some((&meta, &cmd))).and_then(|c| c.ok_or_else(|| "no broker".to_string())) } else { broker::launch(&meta, &cmd).map(Into::into) };
        (c.map_err(|e| format!("{} start: {e}", p.id()))?, eb.grants.mail, false)
    };
    let host::Remote { mut agent, mut stdin, frames, backlog, host } = c;
    // a worker's on a machine was told there of the tools it has, which that server answers (relay-server orch.rs)
    if caps.control && !(remote && orch::is_orch(project)) {
        let servers: Vec<&str> = [(mail_on, "relay-mail"), (caps.orch && orch::is_orch(project), "relay-orch")].into_iter().filter(|s| s.0).map(|s| s.1).collect();
        if let Some(line) = p.control_init(&servers) {
            // an agent that did not take it is nobody's: stopped, not left running
            writeln!(stdin, "{line}").and_then(|_| stdin.flush()).map_err(|e| { agent.kill().ok(); format!("{} start: {e}", p.id()) })?;
        }
    }
    // a resumed or forked session may keep its own model: only a fresh one shows the CLI's defaults
    let fresh = resume.is_none() && fork.is_none();
    let inherit = (fresh && opts.0.is_empty(), fresh && opts.1.is_empty());
    let pid = agent.id();
    let mut proc = Proc { child: agent, stdin, opts, provider: p.id(), tainted: false, key: project.into(), turns: Turns::new(start_turns(turn)), account: account.clone(), remote, tasks: Background::default() };
    // a chat about a mail, or one that read mail before a restart, starts restricted
    if from_mail { proc.mark_tainted(); }
    // in its slot before it is read: what it says is only taken from the agent in the slot (tauri_sink.rs with_proc)
    state.procs.lock().unwrap().insert(project.into(), proc);
    tauri_sink::read_agent(app, project, p, pid, Feed { frames, backlog, inherit, host }, &account, extra);
    Ok(())
}

/// Whether a conversation of this Mac is followed through its broker's host: one of an agent whose lines say where it
/// stands (`AgentProvider::standing`), as a machine's need to. What happened while the app was
/// away (a tool call on the control pipe, a limit, a turn end) comes back as the host's backlog (rp::CAP_BACKLOG), the
/// orchestrator's conversations included.
fn hosted_here(p: &dyn AgentProvider) -> bool { p.caps().hosted }

/// A message for a conversation, as the webview's `send` command gives it.
pub(crate) struct Msg {
    pub project: String, pub text: String, pub images: Option<Vec<Value>>, pub name: Option<String>, pub fork: Option<String>,
    pub model: Option<String>, pub effort: Option<String>, pub provider: Option<String>, pub mail: Option<bool>,
    pub told: Option<String>, pub context: Option<String>, pub machine: Option<String>, pub about: Option<String>,
    pub vault: Option<String>,
}

/// Sends a message to a conversation: starts its process, keeps it, switches its model or restarts it (plan.rs), and
/// writes the turn to its stdin.
pub(crate) fn send(app: &AppHandle, state: &App, r: Msg) -> Result<(), String> {
    let Msg { project, text, images, name, fork, model, effort, provider, mail, told, context, machine, about, vault } = r;
    let p = provider_of(state, &project, provider.as_deref());
    // the orchestrator's conversations stay on this Mac, its tools are answered over this pipe (orch.rs); a worker the
    // coordinator started on a work machine stays there, its server answers them
    let machine = if orch::is_orch(&project) { Some(orch::worker_of(app, &project).and_then(|w| w.machine).unwrap_or_default()) } else { machine };
    // the project the agent is told about: the line in front of the message (agent_core::envelope)
    // a shared vault's project by its name in that vault, not by the "Name (folder)" it shows under
    // the user's own words, before the envelope: a pipeline coordinator acts only on a ticket they name (orch.rs gate)
    let said = text.clone();
    let told = told.filter(|t| !t.is_empty()).map(|t| if about.as_deref() == Some(t.as_str()) { crate::project_home(state, &t).map_or(t, |(_, n)| n) } else { t });
    // a move stopped its background tasks: the agent hears so with the next message (stop_for_move)
    let note = note_for(app, &project);
    let text = match &note { Some(n) => agent_core::envelope::note(n, &text), None => text };
    let text = match told { Some(t) => agent_core::envelope::wrap(&t, context.as_deref().unwrap_or(""), &text), None => text };
    // pasted images, only the types the webview allows, for a provider that takes them
    let images: Vec<Image> = if !p.caps().images { vec![] } else {
        images.unwrap_or_default().into_iter().filter_map(|i| Some(Image { media_type: i["media_type"].as_str()?.into(), data: i["data"].as_str()?.into() }))
            .filter(|i| IMAGE_TYPES.contains(&i.media_type.as_str())).collect()
    };
    if images.is_empty() && text.trim().is_empty() { return Err(tr(ui_lang_of(&state.settings.lock().unwrap()), "err.empty")); }
    let turn = Turn { text, images, human: true };
    // empty = the CLI default from its settings. Only aliases and model ids, never a stray flag
    let model = model.filter(|m| agent_core::safe_model(m)).unwrap_or_default();
    let effort = effort.filter(|e| p.efforts().iter().any(|c| c.id == *e)).unwrap_or_default();
    let opts = (model, effort);
    let name = name.unwrap_or_else(|| project.clone());
    // an orchestrator conversation that heard a stranger's text stays restricted, also in a new process (orch.rs)
    let orch_taint = orch::is_orch(&project) && orch::tainted(app, &project);
    let account = account_of(state, p, &project, &opts.0);
    in_slot(locks(state), &project, |procs| {
        // a vault being added stops every agent once the server answered: a turn sent now would be cut off
        if crate::policy::adding() { return Err(trc("err.vault_adding")); }
        // the vault picked for a general conversation, only one of the vaults here (checked under the vault lock)
        let vault = crate::policy::picked_vault(&state.settings.lock().unwrap(), vault.as_deref())?;
        let Some(x) = procs.get_mut(&project) else { return Ok(Slot::Start(None, (account, vault))) };
        // one process per turn: the next message waits for this one
        if !p.caps().persistent { return Err(trc("err.agent_busy")); }
        let account = plan::account_for(account, Some(&x.running()), p.id());
        match plan::step(&x.running(), p.id(), p.caps().live_model, &account, &opts) {
            Step::Restart => return Ok(Slot::Start(procs.remove(&project), (account, vault))),
            Step::SetModel => {
                if let Some(line) = p.set_model(&opts.0) { writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).map_err(|e| e.to_string())?; }
                x.opts.0 = opts.0.clone();
            }
            Step::Keep => {}
        }
        Ok(Slot::Keep)
    }, |gate, was_tainted, (account, vault)| {
        // one process per turn starts with its message, the others get it on their stdin below
        let (turn, from_mail) = if p.caps().persistent { (None, mail.unwrap_or(false) || was_tainted || orch_taint) } else { (Some(&turn), false) };
        spawn(app, state, p, gate, Start { project: &project, name: &name, fork: fork.as_deref(), opts: opts.clone(), turn, from_mail, account: &account, machine: machine.as_deref(), about: about.as_deref(), vault: vault.as_deref() })
    }, |x| {
        if !p.caps().persistent { return Ok(()); }
        let line = p.input(&turn).ok_or_else(|| format!("{}: no input", p.id()))?;
        let x = x.ok_or_else(|| ended(p))?;
        // a process that runs already gets mail text with this message (the history of a conversation it goes on from)
        if mail == Some(true) && !x.tainted { x.mark_tainted(); }
        // the user starts this turn, unless one runs: a pipeline coordinator acts only in the user's own turn (orch.rs gate)
        if !x.turns.busy() { orch::turn_started(&project, Some(&said)); }
        writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).map_err(|e| e.to_string())?;
        x.sent();
        Ok(())
    })?;
    if note.is_some() { note_sent(app, &project); }
    Ok(())
}

/// A control line about one of a running conversation's background tasks ([`AgentProvider::stop_task`], [`AgentProvider::task_output`]).
pub(crate) fn task_line(state: &App, project: &str, line: impl Fn(&dyn AgentProvider) -> Option<String>) -> Result<(), String> {
    let mut procs = state.procs.lock().unwrap();
    let x = procs.get_mut(project).ok_or("not running")?;
    let Some(l) = crate::agents::get(x.provider).ok().and_then(|p| line(p)) else { return Ok(()) };
    writeln!(x.stdin, "{l}").and_then(|_| x.stdin.flush()).map_err(|e| e.to_string())
}

/// Has a running conversation pick up skills and plugins changed on disk (its answer comes as events). False: no
/// process runs for it, or its provider cannot, and it reads them when it starts anyway.
pub(crate) fn reload(state: &App, project: &str) -> Result<bool, String> {
    let Some(line) = provider_of(state, project, None).reload() else { return Ok(false) };
    let mut procs = state.procs.lock().unwrap();
    let Some(x) = procs.get_mut(project) else { return Ok(false) };
    writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).map_err(|e| e.to_string())?;
    Ok(true)
}

/// `reload` for every running conversation (a provider that cannot, or one that is busy, is skipped: it reads them when it starts).
pub(crate) fn reload_all(state: &App) {
    let keys: Vec<String> = state.procs.lock().unwrap().keys().cloned().collect();
    for key in keys { reload(state, &key).ok(); }
}

/// Remote Control on or off for a running conversation (the terminal's /remote-control): the answer comes back as an
/// `agent` event of type `remote`. The process must be running, it is what claude.ai connects to.
pub(crate) fn remote_control(state: &App, project: &str, on: bool) -> Result<(), String> {
    state.starts.wait(project);
    let mut procs = state.procs.lock().unwrap();
    let x = procs.get_mut(project).ok_or_else(|| trc("err.remote_idle"))?;
    let line = provider_of(state, project, Some(x.provider)).remote_control(on).filter(|_| !x.remote).ok_or_else(|| trc("err.remote_none"))?;
    writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).map_err(|e| e.to_string())
}

/// A side question (`/btw`) for a conversation: written to its running process, which answers from the conversation's
/// context without taking it into it, also while a turn runs. The answer comes back as a `side_answer` event. A
/// conversation with no process yet (idle for long, or after a restart) gets one started the way `send` does, resumed
/// on its session, without a turn. `r.text` is the question; `history` the earlier question/response pairs of this aside.
pub(crate) fn side_question(app: &AppHandle, state: &App, r: Msg, id: &str, history: &Value) -> Result<(), String> {
    let Msg { project, text, name, model, effort, provider, machine, about, vault, .. } = r;
    let p = provider_of(state, &project, provider.as_deref());
    let line = p.side_question(id, &text, history).filter(|_| p.caps().persistent).ok_or_else(|| format!("{}: no side questions", p.id()))?;
    let model = model.filter(|m| agent_core::safe_model(m)).unwrap_or_default();
    let effort = effort.filter(|e| p.efforts().iter().any(|c| c.id == *e)).unwrap_or_default();
    let opts = (model, effort);
    let name = name.unwrap_or_else(|| project.clone());
    let account = account_of(state, p, &project, &opts.0);
    in_slot(locks(state), &project, |procs| {
        if crate::policy::adding() { return Err(trc("err.vault_adding")); }
        if procs.contains_key(&project) { return Ok(Slot::Keep); }
        Ok(Slot::Start(None, crate::policy::picked_vault(&state.settings.lock().unwrap(), vault.as_deref())?))
    }, |gate, _, vault| spawn(app, state, p, gate, Start { project: &project, name: &name, fork: None, opts, turn: None, from_mail: false, account: &account, machine: machine.as_deref(), about: about.as_deref(), vault: vault.as_deref() }),
    |x| {
        let x = x.ok_or_else(|| ended(p))?;
        writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).map_err(|e| e.to_string())
    })?;
    Ok(())
}

/// A move refused for the background tasks the conversation still runs: this, then `{"count", "tasks"}` (what each was
/// asked), for the bar that offers to wait or to stop them (machines.ts bgTasksOf).
pub(crate) const BG_TASKS: &str = "bg-tasks:";

/// What a background task is, in a line: what it was asked, else its kind.
fn task_label(t: &Task) -> String {
    let what = if t.description.trim().is_empty() { t.agent.clone().unwrap_or_else(|| t.kind.clone()) } else { t.description.trim().to_string() };
    if what.is_empty() { t.id.clone() } else { what }
}

/// A move with background tasks still running is refused, unless the user chose to stop them (`stop`): they would
/// be cut off mid-call and the conversation there would wait for them forever.
pub(crate) fn tasks_in_the_way(live: &[Task], stop: bool) -> Result<(), String> {
    if live.is_empty() || stop { return Ok(()); }
    Err(format!("{BG_TASKS}{}", json!({"count": live.len(), "tasks": live.iter().map(task_label).collect::<Vec<_>>()})))
}

/// What the agent hears with the first message after a move that stopped its background tasks (`to`: where it went).
pub(crate) fn stopped_note(to: &str, stopped: &[Task]) -> String {
    let list: String = stopped.iter().map(|t| format!("\n- {}", task_label(t))).collect();
    format!("Before this conversation moved to {to}, these background tasks were stopped and will not report back:{list}\nRelaunch them if still needed.")
}

/// Stops a conversation's agent for a move, gently, so its transcript ends cleanly: its background tasks are asked
/// to stop and the turn running is interrupted, each given until `wait` to end before the process is killed. The
/// background tasks that were running, for the note the agent gets after the move.
pub(crate) fn stop_for_move(state: &App, key: &str, wait: std::time::Duration) -> Vec<Task> {
    let say = |lines: &dyn Fn(&dyn AgentProvider, &Proc) -> Vec<String>| -> Option<u32> {
        let mut procs = state.procs.lock().unwrap();
        let x = procs.get_mut(key)?;
        let p = agents::get(x.provider).ok()?;
        for l in lines(p, x) { writeln!(x.stdin, "{l}").ok(); }
        x.stdin.flush().ok();
        Some(x.child.id())
    };
    // until the process is gone or `done` says so, at most `wait`
    let settle = |pid: u32, done: &dyn Fn(&Proc) -> bool| {
        let until = std::time::Instant::now() + wait;
        while std::time::Instant::now() < until {
            if state.procs.lock().unwrap().get(key).filter(|x| x.child.id() == pid).map_or(true, done) { break; }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    };
    state.starts.wait(key);
    let tasks = state.procs.lock().unwrap().get(key).map(|x| x.tasks.live().to_vec()).unwrap_or_default();
    if !tasks.is_empty() {
        if let Some(pid) = say(&|p, x| x.tasks.live().iter().filter_map(|t| p.stop_task(&t.id)).collect()) { settle(pid, &|x| x.tasks.live().is_empty()); }
    }
    // a stopped task may start a turn of its own (its notification): interrupted too
    if let Some(pid) = say(&|p, _| p.interrupt().into_iter().collect()) { settle(pid, &|x| !x.turns.busy()); }
    end(state, key);
    tasks
}

/// The note a moved conversation's next message carries (stopped_note), kept until a message takes it, also over a restart.
fn notes_file(app: &AppHandle) -> PathBuf { crate::data_dir(app).join("move-notes.json") }
pub(crate) fn leave_note(app: &AppHandle, key: &str, note: &str) {
    let mut all: serde_json::Map<String, Value> = relay_remote::sync::load_state(&notes_file(app)).0;
    all.insert(key.into(), json!(note));
    crate::util::write_file(&notes_file(app), Value::Object(all).to_string()).ok();
}
fn note_for(app: &AppHandle, key: &str) -> Option<String> {
    crate::util::read_json::<serde_json::Map<String, Value>>(&notes_file(app)).get(key).and_then(|n| n.as_str()).map(String::from)
}
fn note_sent(app: &AppHandle, key: &str) {
    let mut all: serde_json::Map<String, Value> = relay_remote::sync::load_state(&notes_file(app)).0;
    if all.remove(key).is_some() { crate::util::write_file(&notes_file(app), Value::Object(all).to_string()).ok(); }
}

/// Stops a conversation's agent (starts.rs), false when it has none.
pub(crate) fn end(state: &App, key: &str) -> bool {
    starts::end(locks(state), key)
}

pub(crate) fn stop(app: &AppHandle, state: &App, project: &str) {
    if orch::is_worker(project) { orch::stop(app, project); return; }
    // shortcut: an orchestrator's queued reports go out when its turn ends, into the agent about to be killed: its turn is
    // cut off as before, until its stop can hold those back
    let ended = if orch::is_orch(project) { end(state, project) } else { starts::end_turn(locks(state), project, broker::TURN_END_WAIT) };
    if ended { tauri_sink::drop_cards(&crate::pending_dir(app), project); }
}

/// Relay itself writes a turn into a conversation of the app (the orchestrator's briefs and reports): its process
/// is started when it is not running, on this Mac, on the model it runs with, else `model`. `taint`: the text may
/// carry a stranger's words, so the conversation is restricted first. False, and nothing written, while a turn runs.
pub(crate) fn spawn_or_get(app: &AppHandle, key: &str, name: &str, model: &str, taint: bool, text: &str) -> Result<bool, String> {
    let state = app.state::<App>();
    // the orchestrator's tools are answered over a provider's control pipe
    let p = provider_of(&state, key, Some(&orch::agent_of(app, key)));
    if !p.caps().orch { return Err(format!("{} does not run the orchestrator's tools", p.name())); }
    let model = if agent_core::safe_model(model) { model.to_string() } else { String::new() };
    let account = account_of(&state, p, key, &model);
    let taint = taint || orch::tainted(app, key);
    let sent = in_slot(locks(&state), key, |procs| {
        if crate::policy::adding() || procs.get(key).is_some_and(|x| x.turns.busy()) { return Ok(Slot::Leave); }
        // its account used up and auto-switch picked another: the account is a start flag, so a new process (as in send)
        Ok(match procs.get(key) {
            Some(x) if x.remote || x.account == account => Slot::Keep,
            _ => Slot::Start(procs.remove(key), ()),
        })
    }, |gate, was_tainted, ()| spawn(app, &state, p, gate, Start { project: key, name, fork: None, opts: (model, String::new()), turn: None, from_mail: taint || was_tainted, account: &account, machine: Some(""), about: None, vault: None }),
    |x| {
        let x = x.ok_or_else(|| ended(p))?;
        if taint && !x.tainted { x.mark_tainted(); }
        let line = p.input(&Turn { text: text.to_string(), images: vec![], human: false }).ok_or_else(|| format!("{}: no input", p.id()))?;
        orch::turn_started(key, None); // Relay starts this turn, not the user
        writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).map_err(|e| e.to_string())?;
        x.sent();
        Ok(())
    })?;
    Ok(sent.is_some())
}

/// A conversation shared with the phone (share.rs), opened there: its process on this Mac, started (resuming its
/// session, on the CLI's default model) when it has none, so the phone can follow it and write to it.
pub(crate) fn ensure_local(app: &AppHandle, key: &str) -> Result<(), String> {
    let state = app.state::<App>();
    let p = provider_of(&state, key, None);
    if !p.caps().persistent { return Err(format!("{}: a turn at a time, not from the phone", p.name())); }
    let account = account_of(&state, p, key, "");
    in_slot(locks(&state), key, |procs| {
        // the phone writes its turns past `send`: none while a vault is being added, which stops every agent after
        if crate::policy::adding() { return Err(trc("err.vault_adding")); }
        Ok(if procs.contains_key(key) { Slot::Leave } else { Slot::Start(None, ()) })
    }, |gate, _, ()| spawn(app, &state, p, gate, Start { project: key, name: key, fork: None, opts: Default::default(), turn: None, from_mail: false, account: &account, machine: Some(""), about: None, vault: None }),
    |_| Ok(()))?;
    Ok(())
}

/// The agent behind `pid` ended: takes its process out of the slot. A process replaced for a model or effort switch
/// exits quietly, its successor keeps the slot: false then.
fn release(procs: &mut HashMap<String, Proc>, key: &str, pid: u32) -> bool {
    if procs.get(key).is_some_and(|x| x.child.id() != pid) { return false; }
    procs.remove(key);
    true
}

/// Only a running turn keeps a local agent alive past the app; a work machine's agents stay.
fn dies_at_quit(x: &Proc) -> bool { !x.turns.busy() && !x.remote }

/// The app quits: an agent with no turn running stops (the next message resumes its session, nothing is lost), so
/// only a running turn keeps an agent and its broker alive while the app is closed.
pub(crate) fn quit(app: &AppHandle) {
    let st = app.state::<App>();
    // a message on its way still goes out, and an agent being started is in the table by then
    st.starts.wait_sent();
    // a work machine's agents stay: that is what the machine is for, and its server winds an idle one down itself
    for (_, mut x) in st.procs.lock().unwrap().drain().filter(|(_, x)| dies_at_quit(x)) { x.child.kill().ok(); broker::forget(&x.key, x.child.id()); }
}

/// Take a conversation back after its connection dropped: a work machine's every few seconds while its slot still holds
/// this agent, for at most an hour; one of this Mac's (followed through its host) for a minute, and at once not at all when
/// its broker is gone, since it ended with it. False when it is gone (it ended, or was stopped).
fn reconnect(app: &AppHandle, key: &str, p: &'static dyn AgentProvider, pid: u32) -> bool {
    let st = app.state::<App>();
    let remote = st.machines.bind_of(key).is_some();
    // a conversation followed through its host is taken back for as long as it runs there (the host keeps what was missed)
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(match (remote, st.machines.link(key).is_some()) { (true, true) => u32::MAX as u64, (true, false) => 3600, _ => 60 });
    while std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_secs(3));
        if !st.procs.lock().unwrap().get(key).is_some_and(|x| x.child.id() == pid) { return true; } // stopped or replaced: nothing to do
        let dialed = if remote {
            let Some(m) = st.machines.bind_of(key).and_then(|b| machines::Machines::find(&st.settings.lock().unwrap(), &b.machine)) else { return false };
            host::dial(&st, &m, key, None)
        } else { host::dial_local(&st, key, None) };
        match dialed {
            Ok(Some(c)) if c.agent.id() == pid => {
                let host::Remote { agent, stdin, frames, backlog, host } = c;
                let account = st.procs.lock().unwrap().get_mut(key).map(|x| { x.stdin = stdin; x.child = agent; x.account.clone() }).unwrap_or_default();
                tauri_sink::read_agent(app, key, p, pid, Feed { frames, backlog, inherit: (false, false), host }, &account, "");
                return true;
            }
            Ok(_) => return false,
            Err(_) => continue,
        }
    }
    false
}

/// The host of work machine conversation `key` said its agent (`pid`) exited: when the server replaced it (another login at a
/// usage limit) the new agent is followed in its place and no end is shown. The server holds this attach until the
/// replacement runs, so nothing running answers at once. False: it ended, or this Mac let it go.
pub(crate) fn follow_moved(app: &AppHandle, key: &str, p: &'static dyn AgentProvider, pid: u32) -> bool {
    let st = app.state::<App>();
    if !st.procs.lock().unwrap().get(key).is_some_and(|x| x.child.id() == pid) { return false; }
    let Some(b) = st.machines.bind_of(key) else { return false };
    let Some(m) = machines::Machines::find(&st.settings.lock().unwrap(), &b.machine) else { return false };
    let Ok(Some(c)) = host::dial(&st, &m, key, None) else { return false };
    let login = st.machines.client(&m).list().ok().and_then(|l| l.into_iter().find(|x| x.key == key)).map(|x| x.account).unwrap_or_default();
    let account = if p.caps().accounts { account::on_machine(&b.machine, &login) } else { String::new() };
    let host::Remote { agent, stdin, frames, backlog, host } = c;
    let new = agent.id();
    {
        let mut procs = st.procs.lock().unwrap();
        let Some(x) = procs.get_mut(key) else { return false };
        (x.stdin, x.child, x.account) = (stdin, agent, account.clone());
    }
    {
        let mut all = st.sids.lock().unwrap();
        if let Some(s) = all.get_mut(key).filter(|s| s.account != account && !account.is_empty()) { s.account = account.clone(); crate::save_sids(app, &all); }
    }
    tauri_sink::read_agent(app, key, p, new, Feed { frames, backlog, inherit: (false, false), host }, &account, "");
    true
}

/// After a restart, and every few seconds after that, a work machine's conversations: the ones whose broker runs
/// there are the app's (again). One this Mac did not start (its phone did, on the same machine) is adopted: bound to
/// that machine in its mirrored vault, its session recorded, and listed (`remote-chat`), so its history and replies
/// go there like any of this Mac's. Off the setup thread, a machine that does not answer only delays its own.
pub(crate) fn reattach_remote(app: &AppHandle) {
    let st = app.state::<App>();
    let list: Vec<Value> = machines::runners(&st.settings.lock().unwrap()).cloned().collect();
    for m in list {
        let id = m["id"].as_str().unwrap_or("").to_string();
        let c = st.machines.client(&m);
        let Ok((metas, sids, titles)) = c.list_named() else { continue };
        for meta in metas {
            // one being started here is not taken back as well, and one being taken back is not started
            let Some(_start) = st.starts.try_begin(&meta.key) else { continue };
            if st.procs.lock().unwrap().contains_key(&meta.key) { continue; }
            match st.machines.bind_of(&meta.key) {
                Some(b) if b.machine == id => {}
                Some(_) => continue,
                // a conversation of this Mac with the same key: not the phone's
                None if st.sids.lock().unwrap().contains_key(&meta.key) => continue,
                None => {
                    // the session id comes with its first turn: without one yet, the next round
                    let (Some(sid), Ok(info)) = (sids.get(&meta.key), st.machines.info(&m)) else { continue };
                    st.machines.set_bind(&meta.key, machines::Bind { machine: id.clone(), cwd: machines::cwd_or_vault(String::new(), &info) });
                    let mut all = st.sids.lock().unwrap();
                    all.insert(meta.key.clone(), agents::Sess { provider: meta.provider.clone(), sid: sid.clone(), ..Default::default() });
                    crate::save_sids(app, &all);
                    drop(all);
                    app.emit("remote-chat", json!({"key": meta.key, "title": titles.get(&meta.key), "provider": meta.provider})).ok();
                }
            }
            // the login there ("" its own, also for one the phone started), as this Mac names it: a server that moved the
            // conversation to another at its limit is followed, so the next launch asks for that login, not the spent one
            let account = if agents::get(&meta.provider).is_ok_and(|p| p.caps().accounts) { account::on_machine(&id, &meta.account) } else { String::new() };
            {
                let mut all = st.sids.lock().unwrap();
                if let Some(s) = all.get_mut(&meta.key).filter(|s| s.provider == meta.provider && s.account != account && !account.is_empty()) {
                    s.account = account.clone();
                    crate::save_sids(app, &all);
                }
            }
            // stopped there (listed for its session only): adopted above, nothing to attach to
            if meta.pid == 0 { continue; }
            let (Ok(p), Ok(Some(conn))) = (agents::get(&meta.provider), host::dial(&st, &m, &meta.key, None)) else { continue };
            let host::Remote { agent, stdin, frames, backlog, host } = conn;
            let pid = agent.id();
            let x = Proc { child: agent, stdin, opts: (meta.model, meta.effort), provider: p.id(), tainted: false, key: meta.key.clone(), turns: Turns::new(1), account: account.clone(), remote: true, tasks: Background::default() };
            st.procs.lock().unwrap().insert(meta.key.clone(), x);
            tauri_sink::read_agent(app, &meta.key, p, pid, Feed { frames, backlog, inherit: (false, false), host }, &account, "");
        }
    }
}

/// After a restart: the conversations whose broker is still there are the app's again, the files of the others go.
/// Each with the turns its file says are running: a turn that ended before the restart is not running again, one that
/// ended while the app was away ends with its replayed turn end.
pub(crate) fn reattach(app: &AppHandle) {
    let Ok(dir) = fs::read_dir(broker::dir()) else { return };
    for f in dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")) {
        let Some(m) = broker::load_meta(&f) else { fs::remove_file(&f).ok(); continue };
        let Ok(p) = agents::get(&m.provider) else { fs::remove_file(&f).ok(); continue };
        // an older app followed only Claude's through the host: its brokers still run
        let c = if hosted_here(p) && (m.hosted || m.provider == "claude") { host::dial_local(&app.state::<App>(), &m.key, None) } else { Ok(broker::reattach(&m.key).map(Into::into)) };
        let Ok(Some(host::Remote { agent, stdin, frames, backlog, host })) = c else { fs::remove_file(&f).ok(); continue };
        let pid = agent.id();
        let (key, account) = (m.key.clone(), m.account.clone());
        let x = Proc::of_meta(agent, stdin, m, p.id());
        app.state::<App>().procs.lock().unwrap().insert(key.clone(), x);
        // the vault it runs in, as its session was saved before the restart
        let vault = app.state::<App>().sids.lock().unwrap().get(&key).map(|s| s.vault.clone()).unwrap_or_default();
        tauri_sink::read_agent(app, &key, p, pid, Feed { frames, backlog, inherit: (false, false), host }, &account, &vault);
    }
}
