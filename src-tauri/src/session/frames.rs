// The frame loop of one agent process: each stdout line from its broker through the provider's parser, the effects
// the events have (session id, permission cards, turn accounting, limits, the git snapshots around tool calls) and
// the events that go on to the webview. The loop knows the world only through a Sink, so it runs against recorded
// frames in the tests (tests.rs); tauri_sink.rs is the real one.
use crate::{commits, worktrees};
use agent_core::{pending, AgentProvider, Event, Parser};
use relay_remote::broker;
use relay_remote::link::rp;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::BufRead;
use std::path::PathBuf;

/// A turn that ended, for whatever follows one: the limit retry and the orchestrator.
pub(crate) struct TurnEnd<'a> {
    /// the model the process runs on, "" when its slot is gone
    pub model: String,
    /// the turn was refused for the account's limit, and the reset the provider named (epoch ms)
    pub limited: bool,
    pub hint: Option<i64>,
    /// the turn did nothing yet
    pub fresh: bool,
    /// a turn end that was buffered while the app was closed
    pub replay: bool,
    /// the agent's last text block, for a worker that ends without a report (orch.rs)
    pub last: &'a str,
}

/// What the loop does outside itself. The real one is TauriSink (the webview, the app's state and files); a test's
/// records the calls.
pub(crate) trait Sink {
    /// An `agent` event for the webview: {type, ..}.
    fn emit(&self, ev: Value);
    /// The account's limits are used up: the next message moves to another one (with auto-switch on).
    fn spend(&self);
    /// A request of the CLI on its control pipe (Event::Control): the mail and orchestrator tools, answered by the app.
    fn control(&self, id: &Value, server: Option<&str>, message: &Value);
    /// Turn accounting, see Turns. `turn_ended` gives the model the process runs on.
    fn working(&self);
    /// An echo of a message the agent took up: whether Relay sent it (see Turns::picked).
    fn picked(&self) -> bool;
    fn turn_ended(&self) -> String;
    /// The background tasks still running, as Claude listed them after a change, and one of them that ended (see Background).
    fn tasks(&self, tasks: &[agent_core::Task]);
    fn task_ended(&self, id: &str);
    /// The provider's session id, kept for resume.
    fn session(&self, sid: &str);
    /// A permission card or question raised in the provider's own protocol.
    fn permission(&self, req: &pending::Request);
    /// Closes this conversation's open cards that `closes` picks: another device answered them (see `closes`). `ev`: the line that closed them.
    fn close_cards(&self, closes: &dyn Fn(&pending::Request) -> bool, ev: &Value);
    /// Repos whose reflog changed around a tool call, and the git worktrees a tool call made.
    fn committed(&self, repos: Vec<PathBuf>);
    fn worktrees(&self, made: Vec<String>);
    fn after_turn(&self, end: &TurnEnd);
    /// The frames ended: `exited` the agent said so, else the connection dropped. Takes the slot back, or goes on
    /// reading through a reconnect.
    fn closed(&self, exited: bool);
    /// The replayed frames are through (or there were none): what the frames could not bring can be asked now.
    fn caught_up(&self) {}
    /// A conversation followed through its host: the state it says now (`whole`: the first, or after a reset, else the one
    /// an event carries). Its cards, turn and background tasks are this, not what the lines say (Reader::hosted).
    fn state(&self, _state: &Value, _whole: bool) {}
}

enum Flow { Next, Exit }

pub(crate) struct Reader {
    p: &'static dyn AgentProvider,
    parse: Parser,
    /// the first `backlog` frames came in while the app was closed: their effects still happen, but the webview
    /// only hears the turn end, it reads the rest from the transcript
    backlog: usize,
    /// whether the model and the effort were left to the CLI
    inherit: (bool, bool),
    /// the checkouts the git snapshots look at
    root: PathBuf,
    // this turn: refused for the account's limit (and the reset the provider named, epoch ms), and whether it did anything
    limited: bool,
    hint: Option<i64>,
    worked: bool,
    last: String,
    // worktrees there were before each tool call that may add one, by call id (see worktrees.rs)
    wt_before: HashMap<String, HashSet<PathBuf>>,
    // the same for the repos' reflogs around a tool call that may commit (see commits.rs)
    commit_before: HashMap<String, commits::Snapshot>,
    err: Vec<String>,
    /// followed through its host: cards, turn and background tasks come from its state, so the lines raise and close no
    /// card and set no task (the sink counts no turn either)
    hosted: bool,
}

impl Reader {
    pub fn new(p: &'static dyn AgentProvider, backlog: usize, inherit: (bool, bool), root: PathBuf) -> Self { Reader { p, ..Self::with_parser(p.parser(), backlog, inherit, root) } }
    pub fn with_parser(parse: Parser, backlog: usize, inherit: (bool, bool), root: PathBuf) -> Self {
        Reader { p: crate::agents::PROVIDERS[0], parse, backlog, inherit, root, limited: false, hint: None, worked: false, last: String::new(), wt_before: HashMap::new(), commit_before: HashMap::new(), err: vec![], hosted: false }
    }
    pub fn hosted(mut self) -> Self { self.hosted = true; self }

    /// Reads until the broker says the agent exited or the connection ends, then reports it to the sink.
    pub fn run(&mut self, sink: &dyn Sink, frames: impl BufRead) {
        let mut exited = false;
        // the webview reads what the replayed frames said from the transcript: told once the backlog is through
        let mut synced = self.backlog == 0;
        if synced { sink.caught_up(); }
        for (n, f) in frames.lines().map_while(Result::ok).enumerate() {
            if !synced && n >= self.backlog { sink.emit(json!({"type": "resync"})); sink.caught_up(); synced = true; }
            if let Flow::Exit = self.frame(sink, n, &f) { exited = true; break; }
        }
        if !synced { sink.emit(json!({"type": "resync"})); sink.caught_up(); }
        // stderr, collected for when it ends
        if !self.err.is_empty() { sink.emit(json!({"type": "stderr", "text": self.err.join("\n")})); }
        sink.closed(exited);
    }

    /// `run` for a conversation followed through its host, from the updates its link gives (relay_remote::link): a whole state
    /// has the webview read the transcript again, an event brings a line and the state after it. A state that names
    /// `replay_to` (rp::CAP_BACKLOG: the app came back) is followed by the events it missed, up to that number: their lines are
    /// handled as the line path handles its backlog (`replay`), the webview reads the rest from the transcript, and their
    /// states are not applied, the whole one before them is already the newest. Returns whether the agent exited (else the
    /// connection ended); the caller reports that to the sink once it is done with the connection.
    pub fn run_host(&mut self, sink: &dyn Sink, updates: impl Iterator<Item = rp::Update>) -> bool {
        let mut exited = false;
        let mut backlog = 0;
        for u in updates {
            match u {
                rp::Update::State(s) => {
                    backlog = s[rp::REPLAY_TO].as_u64().unwrap_or(0);
                    sink.state(&s, true);
                    if backlog == 0 { sink.emit(json!({"type": "resync"})); }
                }
                rp::Update::Event(n, e) => {
                    let replay = n <= backlog;
                    if !replay && e["state"].is_object() { sink.state(&e["state"], false); }
                    if let Some(l) = e["out"].as_str() { self.line(sink, replay, l); }
                    if let Some(l) = e["err"].as_str() { self.err.push(l.into()); }
                    if replay && n == backlog { sink.emit(json!({"type": "resync"})); }
                    if e["exit"].is_number() { exited = true; break; }
                }
            }
        }
        if !self.err.is_empty() { sink.emit(json!({"type": "stderr", "text": self.err.join("\n")})); }
        exited
    }

    fn frame(&mut self, sink: &dyn Sink, n: usize, f: &str) -> Flow {
        let line = match broker::frame(f) { broker::Frame::Out(l) => l, broker::Frame::Err(l) => { self.err.push(l); return Flow::Next; } broker::Frame::Other => return Flow::Next, broker::Frame::Exit => return Flow::Exit };
        self.line(sink, n < self.backlog, &line);
        Flow::Next
    }

    fn line(&mut self, sink: &dyn Sink, replay: bool, line: &str) {
        // a card answered elsewhere (the phone) goes away; the desktop's own answer arrives here too, nothing left to close
        if let Ok(ev) = serde_json::from_str::<Value>(line) {
            if !self.hosted && self.p.standing("", &ev).closing { sink.close_cards(&|c| self.p.closes(c, &ev, replay), &ev); }
        }
        // the events of a provider's own message (a refusal) are not work the turn did
        let mut synthetic = false;
        for ev in (self.parse)(line) {
            if ev == Event::Synthetic { synthetic = true; } else { self.event(sink, ev, replay, synthetic); }
        }
    }

    fn event(&mut self, sink: &dyn Sink, ev: Event, replay: bool, synthetic: bool) {
        // Replayed activity restores turns surviving an app restart. Repeated model steps never
        // count as extra user messages; Claude's assistant blocks also provide this signal.
        if !synthetic && matches!(&ev, Event::Text { .. } | Event::Thinking { .. } | Event::ToolCall { .. }) { self.worked = true; }
        if matches!(&ev, Event::Working | Event::Text { .. } | Event::Thinking { .. } | Event::ToolCall { .. }) { sink.working(); }
        self.git(sink, &ev, replay);
        match &ev {
            Event::Session { id } => sink.session(id),
            // the provider says the account's limit is used up; replayed or not, the account is spent
            Event::Limited { resets_at } => {
                sink.spend();
                self.limited = true;
                self.hint = *resets_at;
                return;
            }
            // the turn's error text says the same, with no reset to name
            Event::TurnLimited => { sink.spend(); self.limited = true; return; }
            // the control pipe's traffic stays between the CLI and the app, the webview only hears the commands and the failures
            Event::Control { id, server, message } => { sink.control(id, server.as_deref(), message); return; }
            // the set of background tasks is a level: replayed after a restart, the last one is right
            Event::Tasks { tasks } => { if !self.hosted { sink.tasks(tasks); } sink.emit(serde_json::to_value(&ev).unwrap_or_default()); return; }
            Event::TaskEnded { id, .. } => if !self.hosted { sink.task_ended(id) },
            Event::Stderr { .. } | Event::Commands { .. } | Event::SideAnswer { .. } => { sink.emit(serde_json::to_value(&ev).unwrap_or_default()); return; }
            // raised in the provider's own protocol: a card like any other, answered through respond()
            Event::Permission { request } => { if self.hosted { return; } sink.permission(request) }
            Event::Resolved { model, effort } => {
                if !replay { sink.emit(json!({"type": "resolved", "model": model, "effort": effort, "default_model": self.inherit.0, "default_effort": self.inherit.1})); }
                return;
            }
            Event::Text { text, delta } => { if !delta { self.last.clear(); } self.last.push_str(text); }
            // a turn end answers every message taken up in its turn, at least the one that started it
            Event::Picked { text } => if !sink.picked() {
                // typed on the phone (Remote Control): not waiting in the webview, so it goes into the conversation now
                if !replay && !text.is_empty() { sink.emit(json!({"type": "said", "text": text})); }
                return;
            },
            Event::TurnEnd { .. } => self.turn_end(sink, replay),
            _ => {}
        }
        if !replay || matches!(ev, Event::TurnEnd { .. }) { sink.emit(serde_json::to_value(&ev).unwrap_or_default()); }
    }

    /// The snapshots around a tool call that may commit or add a worktree, and what changed by its result.
    fn git(&mut self, sink: &dyn Sink, ev: &Event, replay: bool) {
        match ev {
            Event::ToolCall { id, input, .. } => {
                if !replay && commits::may_commit(input) { self.commit_before.insert(id.clone(), commits::snapshot(&self.root)); }
                if worktrees::may_add(input) { self.wt_before.insert(id.clone(), worktrees::snapshot(&self.root)); }
            }
            Event::ToolResult { id, .. } => {
                if let Some(before) = self.commit_before.remove(id) {
                    let repos = commits::changed(&before, &commits::snapshot(&self.root));
                    sink.committed(repos);
                }
                if let Some(before) = self.wt_before.remove(id) {
                    let made: Vec<String> = worktrees::snapshot(&self.root).difference(&before).map(|p| p.to_string_lossy().into()).collect();
                    if !made.is_empty() { sink.worktrees(made); }
                }
            }
            _ => {}
        }
    }

    fn turn_end(&mut self, sink: &dyn Sink, replay: bool) {
        let model = sink.turn_ended();
        sink.after_turn(&TurnEnd { model, limited: self.limited, hint: self.hint, fresh: !self.worked, replay, last: &self.last });
        (self.limited, self.hint, self.worked) = (false, None, false);
        // ponytail: a turn end replayed after a restart counts again, fine while reports are rare
        self.last.clear();
    }
}
