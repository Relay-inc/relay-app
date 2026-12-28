// The real Sink of the frame loop: the webview, the app's state and files. read_agent starts the loop on its thread.
use super::frames::{Reader, Sink, TurnEnd};
use super::host::HostConn;
use super::{account::limit_key, pipe, reconnect, release, Feed};
use crate::{agents, broker, home, orch, pending_dir, retry, save_sids, save_worktrees, unlinked_repos, App};
use agent_core::{pending, AgentProvider};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};

/// `hosted`: followed through its host, whose state counts the turn (`state`), not the lines.
struct TauriSink { app: AppHandle, key: String, p: &'static dyn AgentProvider, pid: u32, account: String, vault: String, pending: PathBuf, hosted: bool }

impl TauriSink {
    /// This conversation's process, when it is still the one in its slot.
    fn with_proc<R>(&self, f: impl FnOnce(&mut super::Proc) -> R) -> Option<R> {
        self.app.state::<App>().procs.lock().unwrap().get_mut(&self.key).filter(|x| x.child.id() == self.pid).map(f)
    }
}

impl Sink for TauriSink {
    /// A work machine's conversation: Claude lists its background tasks (subagents, shells, monitors) only when the set
    /// changes, so ones that started while this Mac did not follow never came. The server keeps the last set; asked
    /// after the replay, so an older replayed set does not cover it (the phone does the same, mobile read()).
    fn caught_up(&self) {
        if self.hosted || self.with_proc(|x| x.remote) != Some(true) { return; }
        let st = self.app.state::<App>();
        let Some(m) = st.machines.bind_of(&self.key).and_then(|b| crate::machines::Machines::find(&st.settings.lock().unwrap(), &b.machine)) else { return };
        // an older server has no `tasks`; a conversation missing from it has none running
        let Ok(mut all) = st.machines.client(&m).tasks() else { return };
        if !all.is_object() { return; }
        let tasks = match all[self.key.as_str()].take() { Value::Null => json!([]), t => t };
        if let Some(ev) = self.p.tasks_event(&tasks) {
            if let agent_core::Event::Tasks { tasks } = &ev { self.tasks(tasks); }
            self.emit(serde_json::to_value(&ev).unwrap_or_default());
        }
    }
    /// What a conversation's host says: its open cards are the pending folder's for it (the ones it dropped were answered
    /// elsewhere, the new ones are raised as the lines would), the turn is its turn, the background tasks its set. Cards the
    /// host never had stay (see `dropped`).
    fn state(&self, state: &Value, whole: bool) {
        let open = relay_remote::link::open_cards(&self.key, self.p.id(), state);
        let folder = pending::list(&self.pending);
        let have: Vec<String> = folder.iter().filter(|v| v["project"] == self.key.as_str()).filter_map(|v| v["id"].as_str().map(String::from)).collect();
        for id in dropped(&folder, &self.key, &open) {
            pending::discard(&self.pending, &id);
            crate::slack::approve::settled(&self.app, &id, None, crate::slack::approve::Place::Phone);
        }
        for r in open.iter().filter(|r| !have.contains(&r.id)) {
            self.permission(r);
            self.emit(json!({"type": "permission", "request": r}));
        }
        // the session id comes with the state, a fresh subscription does not replay the line that carried it
        if let Some(sid) = state["sid"].as_str().filter(|s| self.p.valid_session(s)) {
            if self.app.state::<App>().sids.lock().unwrap().get(&self.key).is_none_or(|s| s.sid != sid) { self.session(sid); }
        }
        self.app.state::<App>().machines.autos.lock().unwrap().insert(self.key.clone(), state["auto"].as_str().unwrap_or("").into());
        self.with_proc(|x| x.host_turn(state["turn"] == "running"));
        // Claude lists its background tasks only when the set changes: the state has the ones from before this Mac followed
        if state["tasks"].is_array() {
            if let Some(ev) = self.p.tasks_event(&state["tasks"]) {
                if let agent_core::Event::Tasks { tasks } = &ev { self.tasks(tasks); if whole { self.emit(serde_json::to_value(&ev).unwrap_or_default()); } }
            }
        }
    }
    fn emit(&self, ev: Value) { self.app.emit("agent", json!({"project": self.key, "provider": self.p.id(), "event": ev})).ok(); }
    fn spend(&self) { self.app.state::<App>().spent.lock().unwrap().insert(limit_key(self.p, &self.account)); }
    fn control(&self, id: &Value, server: Option<&str>, message: &Value) { pipe::control(&self.app, self.p, &self.key, self.pid, id, server, message); }
    fn working(&self) { orch::alive(&self.key); if !self.hosted { self.with_proc(|x| x.working()); } }
    fn picked(&self) -> bool { self.with_proc(|x| x.turns.picked()).unwrap_or(true) }
    fn turn_ended(&self) -> String { self.with_proc(|x| { if !self.hosted { x.turn_ended(); } x.opts.0.clone() }).unwrap_or_default() }
    fn tasks(&self, tasks: &[agent_core::Task]) { self.with_proc(|x| x.tasks.set(tasks)); }
    fn task_ended(&self, id: &str) { self.with_proc(|x| x.tasks.ended(id)); }
    fn session(&self, sid: &str) {
        let st = self.app.state::<App>();
        let mut sids = st.sids.lock().unwrap();
        // a reader that does not know the vault (a reattach) keeps the one the same session was saved with
        let vault = if self.vault.is_empty() { sids.get(&self.key).filter(|s| s.sid == sid).map(|s| s.vault.clone()).unwrap_or_default() } else { self.vault.clone() };
        sids.insert(self.key.clone(), agents::Sess { provider: self.p.id().into(), sid: sid.into(), account: self.account.clone(), vault });
        save_sids(&self.app, &sids);
    }
    fn permission(&self, req: &pending::Request) {
        let mut r = req.clone();
        (r.project, r.provider, r.relay) = (self.key.clone(), self.p.id().into(), true);
        // Relay's fence for an agent whose CLI does not read the rules (policy::guard): a deny, never a card
        let st = self.app.state::<App>();
        let vault = Some(self.vault.clone()).filter(|v| !v.is_empty())
            .or_else(|| st.sids.lock().unwrap().get(&self.key).map(|s| s.vault.clone()).filter(|v| !v.is_empty()))
            .or_else(|| crate::need_vault(&st).ok()).unwrap_or_default();
        if let Some(line) = crate::policy::guard(&self.app, &st, self.p, &vault).and_then(|g| crate::policy::screen(&g, self.p, &r)) {
            self.with_proc(|x| { use std::io::Write; writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).ok() });
            return;
        }
        if pending::write(&self.pending, &r).is_ok() { crate::slack::approve::raised(&self.app, &r); } // a guest's: to the user's Slack DM
    }
    // the webview polls the pending folder: a card whose file is gone disappears there; its Slack DM says how it ended
    fn close_cards(&self, closes: &dyn Fn(&pending::Request) -> bool, ev: &Value) {
        for r in pending::list(&self.pending).into_iter().filter_map(|v| serde_json::from_value::<pending::Request>(v).ok()) {
            if r.project == self.key && closes(&r) {
                pending::discard(&self.pending, &r.id);
                self.app.state::<App>().machines.answered_here(&json!(r)); // the server's twin stays hidden until its poll drops it
                crate::slack::approve::settled(&self.app, &r.id, crate::slack::approve::verdict_elsewhere(&r, ev), crate::slack::approve::Place::Phone);
            }
        }
    }
    fn committed(&self, repos: Vec<PathBuf>) {
        for repo in unlinked_repos(&self.app, &self.key, repos) { self.app.emit("repo-unlinked", json!({"key": self.key, "repo": repo})).ok(); }
    }
    fn worktrees(&self, made: Vec<String>) {
        let st = self.app.state::<App>();
        let mut w = st.worktrees.lock().unwrap();
        w.entry(self.key.clone()).or_default().extend(made);
        save_worktrees(&self.app, &w);
    }
    fn after_turn(&self, end: &TurnEnd) {
        let (model, limited, hint, fresh) = retry_args(end);
        // refused for its limit with another account free: it goes on there, a worker has not ended
        // on a server that does this itself (it moved the conversation or waits for the reset) the app only shows it
        let server = limited && super::server_switches(&self.app.state::<App>(), &self.key);
        let moved = limited && !server && !end.replay && retry::switched(&self.app, &self.key, self.p, &self.account, model, fresh);
        if !server { retry::turn_end(&self.app, &self.key, self.p, &self.account, model, limited, hint, fresh); }
        if orch::is_worker(&self.key) && !moved { orch::turn_end(&self.app, &self.key, end.last); }
        orch::turn_ended(&self.key); // a pipeline coordinator's actions need the user's next turn
        if !end.replay && orch::is_orch(&self.key) { orch::flush(&self.app, &self.key); } // what Relay queued while the turn ran
    }
    fn closed(&self, exited: bool) {
        // a work machine's connection that dropped without the agent ending (the Mac slept, the wifi went): its
        // agent goes on there, take it back once the machine answers again; a local broker's likewise while its socket is there
        if !exited && (self.hosted || self.app.state::<App>().machines.bind_of(&self.key).is_some()) && reconnect(&self.app, &self.key, self.p, self.pid) { return; }
        // a server that replaced the agent (another login at a usage limit): this end is not the conversation's
        if exited && self.hosted && super::server_switches(&self.app.state::<App>(), &self.key) && super::follow_moved(&self.app, &self.key, self.p, self.pid) { return; }
        broker::forget(&self.key, self.pid);
        {
            let st = self.app.state::<App>();
            // replaced by one still being started: the slot and the link are that one's, not empty
            let _start = st.starts.begin(&self.key);
            if !release(&mut st.procs.lock().unwrap(), &self.key, self.pid) { return; }
            if self.hosted { st.machines.unhost(&self.key); }
        }
        // a server's cards stay while its agent may still go on there
        if exited || self.hosted || self.app.state::<App>().machines.bind_of(&self.key).is_none() { drop_cards(&self.pending, &self.key); }
        if orch::is_worker(&self.key) { orch::exited(&self.app, &self.key); }
        self.emit(json!({"type": "exit"}));
    }
}

/// The agent's open cards of conversation `key` go with its process: the next one may count its requests from 1 again
/// (Antigravity), and would take the answer to an old card for its own.
pub(super) fn drop_cards(pending: &Path, key: &str) {
    for id in dropped(&pending::list(pending), key, &[]) { pending::discard(pending, &id); }
}

/// The cards in the folder (`folder`, as listed) of conversation `key` that its host's state (`open`) dropped: only the ones
/// the host's state put there, answered through the host (`relay`). A card of the app's own (a `relay` action waiting
/// for its answer file, any provider) is not in the host's state and stays.
fn dropped(folder: &[Value], key: &str, open: &[pending::Request]) -> Vec<String> {
    folder.iter().filter(|v| v["project"] == key && v["relay"] == true).filter_map(|v| v["id"].as_str()).filter(|id| !open.iter().any(|r| r.id == *id)).map(String::from).collect()
}

/// What retry hears of a turn end: the model, whether the limit refused it, the reset named, whether it did nothing.
fn retry_args<'a>(end: &'a TurnEnd) -> (&'a str, bool, Option<i64>, bool) { (&end.model, end.limited, end.hint, end.fresh) }

/// The agent's output, from its broker: each stdout line through the provider's parser to the webview as `agent`
/// events, stderr collected for when it ends (frames.rs). `account`: the one the process runs on.
pub(super) fn read_agent(app: &AppHandle, key: &str, p: &'static dyn AgentProvider, pid: u32, feed: Feed, account: &str, vault: &str) {
    let sink = TauriSink { app: app.clone(), key: key.into(), p, pid, account: account.into(), vault: vault.into(), pending: pending_dir(app), hosted: feed.host.is_some() };
    let mut reader = Reader::new(p, feed.backlog, feed.inherit, PathBuf::from(home()).join("projects"));
    let Some(host) = feed.host else { std::thread::spawn(move || reader.run(&sink, feed.frames)); return };
    std::thread::spawn(move || {
        let HostConn { link, updates, end, gen } = host;
        let exited = reader.hosted().run_host(&sink, updates.into_iter());
        // the connection is gone before the app is told, so nothing is sent on it while it is taken back
        link.detach(gen);
        end();
        sink.closed(exited);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, project: &str, relay: bool) -> Value {
        let mut r = pending::Request::new("permission", "Bash", json!({}));
        (r.id, r.project, r.relay) = (id.into(), project.into(), relay);
        json!(r)
    }

    #[test]
    fn the_host_drops_only_the_cards_it_put_there() {
        // "a" came from the host and is not in its state any more, "b" still is, "f" is a card the app's own `relay` action
        // wrote for the conversation (only the folder has it), "z" is another conversation's
        let folder = [card("a", "c:1", true), card("b", "c:1", true), card("f", "c:1", false), card("z", "c:2", true)];
        let open = relay_remote::link::open_cards("c:1", "claude", &json!({"cards": [serde_json::to_value(pending::Request { id: "b".into(), ..pending::Request::new("permission", "Bash", json!({})) }).unwrap()]}));
        assert_eq!(dropped(&folder, "c:1", &open), ["a"]);
        // the host's end drops its cards and leaves the folder-only one
        assert_eq!(dropped(&folder, "c:1", &[]), ["a", "b"]);
    }

    #[test]
    fn retry_hears_the_limit_the_reset_and_whether_the_turn_was_fresh() {
        let end = TurnEnd { model: "opus".into(), limited: true, hint: Some(5), fresh: false, replay: true, last: "x" };
        assert_eq!(retry_args(&end), ("opus", true, Some(5), false));
        let end = TurnEnd { model: "".into(), limited: false, hint: None, fresh: true, replay: false, last: "" };
        assert_eq!(retry_args(&end), ("", false, None, true));
    }
}
