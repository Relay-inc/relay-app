//! A usage limit on a conversation this server runs: the server moves it to another claude.ai login here, or waits for
//! the reset, without the Mac app being open (the Mac does the same for its own conversations, src-tauri retry.rs).
//!
//! The server follows every conversation's host already (`watch_host`); a [`Tracker`] reads each agent line like the
//! app's reader does and says when a turn ended refused for its limit. `on_limit` then marks that login spent for the
//! conversation's model, and [`plan`] decides: another login that is free (the agent restarts there on the same Claude
//! session, and the turn is sent again), else, when the conversation asks to wait, the earliest reset. What the app
//! said per conversation (`launch`'s `switch`, `proto::Switch`) and what it launched with is kept in `switch.json`, with
//! the retries that wait, so a restart of the server loses neither. One resend per limit hit: a second refusal stays.

use crate::{accounts, agents, host_cmd, sock_of, stamp, write_private, Server};
use agent_core::usage::now_ms;
use agent_core::account::{no_login, pick_account, reset_of, used_up, RESUME};
use agent_core::{AgentProvider, Event, Parser, Turn};
use relay_remote::broker::{self, Meta, Spec};
use relay_remote::proto::Switch;
use relay_remote::sock::UnixStream;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::thread;

/// Without a reset named, the limits are looked at again after this long, and a login without one counts as spent this long.
const RECHECK: i64 = 15 * 60_000;
/// A reset that is known is waited for a minute longer.
const MARGIN: i64 = 60_000;

/// How a conversation was last started here, what it asked for, and whether the server moved it since.
#[derive(Serialize, Deserialize, Clone)]
pub struct Launched { pub meta: Meta, pub spec: Spec, pub switch: Switch, #[serde(default)] pub moved: bool }

/// A refused turn that waits for a reset: at `at` (epoch ms) it is sent as `text` on login `account`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Retry { pub key: String, pub account: String, pub model: String, pub at: i64, pub known: bool, pub text: String }

/// A login that refused a turn for `model`, until `until` (epoch ms; a guess unless `known`).
#[derive(Clone, Debug, PartialEq)]
pub struct Mark { pub dir: String, pub model: String, pub until: i64, pub known: bool }

#[derive(Default, Serialize, Deserialize)]
pub struct State {
    pub launched: HashMap<String, Launched>,
    pub retries: Vec<Retry>,
    /// the agent of a conversation that moved here and has not run here yet: nothing else says it is not Claude Code's
    #[serde(default)] pub arrived: HashMap<String, String>,
    // in memory: marks and the limits last read are cheap to read again, a resend is not to be repeated
    #[serde(skip)] marks: Vec<Mark>,
    #[serde(skip)] fired: HashSet<String>,
    #[serde(skip)] seen: HashMap<String, Value>,
    /// the conversations whose agent is being replaced: an `attach` waits for the new one instead of finding none
    #[serde(skip)] moving: HashSet<String>,
    /// when a conversation was last stopped by its user: a turn refused before that is not sent again
    #[serde(skip)] stopped: HashMap<String, Instant>,
}

/// A login here with its limits as `claude_accounts` reads them (`Limits::json`, Null when not read).
#[derive(Deserialize, Clone, Debug)]
pub struct Login { pub dir: String, #[serde(default)] pub limits: Value }

#[derive(Debug, PartialEq)]
pub enum Plan { Stay, Switch(String), Wait { dir: String, at: i64, known: bool } }

/// When login `l` has room for `model` again, as far as marks and limits say; None when it has room now.
fn free_at(marks: &[Mark], l: &Login, model: &str, now: i64) -> Option<(i64, bool)> {
    let mut v: Vec<(i64, bool)> = marks.iter().filter(|m| m.dir == l.dir && m.model == model && m.until > now).map(|m| (m.until, m.known)).collect();
    if used_up(&l.limits, model) { v.push(reset_of(&l.limits, model).map_or((now + RECHECK, false), |r| (r.max(now), true))); }
    v.into_iter().max_by_key(|x| x.0)
}

/// What to do for a conversation of `model` on login `cur`, whose turn was refused. `auto`: it may move to another
/// login (the next listed one that has room and is signed in); `retry`: it may wait for a reset. Nothing free: the
/// ready login that resets first (only `cur` without `auto`), a minute after it when the reset is known.
pub fn plan(logins: &[Login], cur: &str, model: &str, auto: bool, retry: bool, marks: &[Mark], now: i64) -> Plan {
    let find = |d: &str| logins.iter().find(|l| l.dir == d);
    let dirs: Vec<String> = logins.iter().map(|l| l.dir.clone()).collect();
    let to = pick_account(&dirs, cur, auto, |d| find(d).is_some_and(|l| free_at(marks, l, model, now).is_some()), |d| find(d).is_some_and(|l| !no_login(&l.limits)));
    if to != cur { return Plan::Switch(to); }
    if !retry { return Plan::Stay; }
    logins.iter().filter(|l| (auto || l.dir == cur) && !no_login(&l.limits)).filter_map(|l| Some((l, free_at(marks, l, model, now)?)))
        .min_by_key(|(_, (at, _))| *at).map_or(Plan::Stay, |(l, (at, known))| Plan::Wait { dir: l.dir.clone(), at: if known { at + MARGIN } else { at }, known })
}

impl State {
    fn stopped_since(&self, key: &str, t: Instant) -> bool { self.stopped.get(key).is_some_and(|s| *s >= t) }
    /// The marks the limits just read make stale go: a reset that passed, a login whose limits read fine again.
    fn refresh(&mut self, logins: &[Login], now: i64) {
        self.marks.retain(|m| m.until > now && !logins.iter().any(|l| l.dir == m.dir && l.limits["ok"] == true && !used_up(&l.limits, &m.model)));
        self.seen = logins.iter().map(|l| (l.dir.clone(), l.limits.clone())).collect();
    }
    /// `r` waits for its time, in place of an earlier one of its conversation. False: that was stopped after `since`.
    fn wait(&mut self, r: Retry, since: Instant) -> bool {
        if self.stopped_since(&r.key, since) { return false; }
        self.retries.retain(|x| x.key != r.key);
        self.retries.push(r);
        true
    }
    fn mark(&mut self, m: Mark) {
        self.marks.retain(|x| !(x.dir == m.dir && x.model == m.model));
        self.marks.push(m);
    }
}

/// How a turn ended, as far as limit handling cares.
#[derive(Debug, PartialEq)]
pub struct Ended { pub limited: bool, pub hint: Option<i64>, pub fresh: bool, pub said: String }

/// Reads the agent's lines like the app's reader (src-tauri session/frames.rs) and reports each turn's end.
pub struct Tracker { parse: Parser, worked: bool, limited: bool, hint: Option<i64>, said: Vec<String> }
impl Tracker {
    pub fn new(agent: &dyn AgentProvider) -> Tracker { Tracker { parse: agent.parser(), worked: false, limited: false, hint: None, said: vec![] } }
    pub fn line(&mut self, line: &str) -> Option<Ended> {
        // the events of a provider's own message (a refusal) are not work the turn did
        let (mut synthetic, mut end) = (false, None);
        for ev in (self.parse)(line) {
            match ev {
                Event::Synthetic => synthetic = true,
                Event::Text { .. } | Event::Thinking { .. } | Event::ToolCall { .. } => self.worked |= !synthetic,
                Event::Limited { resets_at } => { self.limited = true; self.hint = resets_at; }
                Event::TurnLimited => self.limited = true,
                Event::Picked { text } => if !text.is_empty() { self.said.push(text) },
                Event::TurnEnd { .. } => {
                    end = Some(Ended { limited: self.limited, hint: self.hint, fresh: !self.worked, said: self.said.join("\n\n") });
                    (self.worked, self.limited, self.hint, self.said) = (false, false, None, vec![]);
                }
                _ => {}
            }
        }
        end
    }
}

/// `key` is marked as moving until this drops, whichever way `move_to` returns.
struct Moving<'a>(&'a Server, String);
impl Drop for Moving<'_> {
    fn drop(&mut self) { self.0.sw.lock().unwrap_or_else(|e| e.into_inner()).moving.remove(&self.1); }
}

impl Server {
    fn save_switch(&self, st: &State) {
        if let Err(e) = write_private(&self.data.join("switch.json"), &serde_json::to_string(st).unwrap_or_default()) { eprintln!("relay-server: switch.json: {e}"); }
    }
    pub(crate) fn load_switch(data: &Path) -> State {
        relay_remote::sync::load_state(&data.join("switch.json")).0
    }
    /// Conversation `key` of `agent` moved here.
    pub(crate) fn note_arrival(&self, key: &str, agent: &str) {
        let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
        if st.arrived.insert(key.into(), agent.into()).as_deref() != Some(agent) { self.save_switch(&st); }
    }
    /// Forget what a conversation that is forgotten left.
    pub(crate) fn forget_switch(&self, key: &str) {
        let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
        let had = st.launched.remove(key).is_some() | st.arrived.remove(key).is_some() | st.retries.iter().any(|r| r.key == key);
        st.retries.retain(|r| r.key != key);
        st.fired.remove(key);
        st.stopped.insert(key.into(), Instant::now());
        if had { self.save_switch(&st); }
    }

    /// The conversation was stopped: the turn that waits for a limit's reset is not sent any more, nor one whose limits are
    /// read or whose login is changed right now.
    pub(crate) fn drop_retry(&self, key: &str) {
        let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
        st.stopped.insert(key.into(), Instant::now());
        if st.retries.iter().any(|r| r.key == key) { st.retries.retain(|r| r.key != key); self.save_switch(&st); }
    }
    /// Whether a conversation without a process gets one again by itself: it moves to another login, or waits for a reset.
    pub(crate) fn goes_on(&self, key: &str) -> bool {
        let st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
        st.moving.contains(key) || st.retries.iter().any(|r| r.key == key)
    }
    /// The logins here with their limits read now (network), the marks that went stale dropped.
    fn read_logins(&self) -> Vec<Login> { serde_json::from_value(self.claude_accounts()["accounts"].clone()).unwrap_or_default() }
    /// Those of `agent` for conversation `key`, with the name the conversation's own login has among them: an agent whose
    /// conversations stay with their login has that one, named after the agent.
    fn logins_for(&self, key: &str, agent: &dyn AgentProvider, account: &str) -> (Vec<Login>, String) {
        if agent.caps().switches { return (self.read_logins(), account.into()); }
        let ns = key.split_once(':').map_or("", |x| x.0);
        (vec![Login { dir: agent.id().into(), limits: self.reading(ns, agent, "", |env| agent.limits(env).json()) }], agent.id().into())
    }
    /// What `claude_accounts` read, kept: `start` decides on it without a network call of its own.
    pub(crate) fn note_limits(&self, accounts: &Value) {
        let logins: Vec<Login> = serde_json::from_value(accounts.clone()).unwrap_or_default();
        self.sw.lock().unwrap_or_else(|e| e.into_inner()).refresh(&logins, now_ms());
    }

    /// The login a conversation starts on: with `switch.auto`, the first free one when the one it would take is spent
    /// (as the limits were last read and the turns refused since), else `asked`.
    pub(crate) fn first_free(&self, asked: &str, model: &str, switch: Switch) -> String {
        // listing them can take a while (the keychain): not under the lock
        let here = self.logins();
        let st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
        let logins: Vec<Login> = here.into_iter().map(|a| Login { limits: st.seen.get(&a.dir).cloned().unwrap_or_default(), dir: a.dir }).collect();
        match plan(&logins, asked, model, switch.auto, false, &st.marks, now_ms()) { Plan::Switch(d) => d, _ => asked.to_string() }
    }

    /// The login a launch of `key` runs on: `asked`, unless the server moved the conversation since (its limit) and the
    /// app, which does not know yet, asks for the login it left, with auto-switch on. Then the login it was moved to
    /// stays, and the second is true. Once the app asks for that login itself, or has auto-switch off, it decides again.
    pub(crate) fn launch_account(&self, key: &str, asked: &str, switch: Switch, logins: &[accounts::Account]) -> (String, bool) {
        let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
        let Some(rec) = st.launched.get_mut(key).filter(|r| r.moved) else { return (asked.to_string(), false) };
        if switch.auto && rec.meta.account != asked && logins.iter().any(|a| a.dir == rec.meta.account) { return (rec.meta.account.clone(), true); }
        rec.moved = false;
        self.save_switch(&st);
        (asked.to_string(), false)
    }
    /// A conversation's agent started as `meta` and `spec` (the app's command, the login in it).
    pub(crate) fn note_launch(&self, meta: &Meta, spec: &Spec, switch: Switch, moved: bool) {
        let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
        st.launched.insert(meta.key.clone(), Launched { meta: Meta { pid: 0, turns: 0, ..meta.clone() }, spec: spec.clone(), switch, moved });
        self.save_switch(&st);
    }

    /// A turn of `key` ended (not one replayed). A turn that went through leaves nothing to retry; a refused one is
    /// handled on a thread (it reads the limits), unless it is the resend's own refusal.
    pub(crate) fn turn_ended(self: &Arc<Self>, key: &str, end: Ended) {
        let since = {
            let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
            let again = st.fired.remove(key);
            if !end.limited {
                if st.retries.iter().any(|r| r.key == key) { st.retries.retain(|r| r.key != key); self.save_switch(&st); }
                return;
            }
            if again || !st.launched.contains_key(key) { drop(st); return self.orch_refused(key); }
            Instant::now()
        };
        let (me, key) = (self.clone(), key.to_string());
        thread::spawn(move || me.on_limit(&key, end, since));
    }

    /// `since`: when the turn was refused; a stop after it leaves nothing to send.
    fn on_limit(self: &Arc<Self>, key: &str, end: Ended, since: Instant) {
        let Some(rec) = self.sw.lock().unwrap_or_else(|e| e.into_inner()).launched.get(key).cloned() else { return };
        let (agent, model, now) = (agent_registry::get_or_first(Some(&rec.meta.provider)), rec.meta.model.clone(), now_ms());
        // the limits first, so what they say about the refused turn's own login cannot undo the mark
        let (logins, cur) = self.logins_for(key, agent, &rec.meta.account);
        let reset = end.hint.or_else(|| logins.iter().find(|l| l.dir == cur).and_then(|l| reset_of(&l.limits, &model)));
        let p = {
            let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
            st.mark(Mark { dir: cur.clone(), model: model.clone(), until: reset.map_or(now + RECHECK, |t| t.max(now)), known: reset.is_some() });
            plan(&logins, &cur, &model, rec.switch.auto && agent.caps().switches, rec.switch.retry, &st.marks, now)
        };
        let text = if end.fresh && !end.said.is_empty() { end.said } else { RESUME.to_string() };
        eprintln!("relay-server: {} {key} hit its limit on login {cur:?}: {p:?}", stamp());
        match p {
            Plan::Stay => self.orch_refused(key),
            Plan::Switch(dir) => if let Err(e) = self.move_to(key, &dir, &text, since) { eprintln!("relay-server: {key}: not moved to login {dir:?}: {e}"); self.orch_refused(key); },
            Plan::Wait { dir, at, known } => {
                let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
                if st.wait(Retry { key: key.into(), account: dir, model, at, known, text }, since) { self.save_switch(&st); }
            }
        }
    }

    /// Send `text` as the conversation's next turn on login `dir`: through the running agent when it is on that login,
    /// else the agent restarts there on the same session. Under the conversation's operation, so a launch or a
    /// stop of it waits. Not when it was stopped after `since`.
    fn move_to(self: &Arc<Self>, key: &str, dir: &str, text: &str, since: Instant) -> Result<(), String> {
        // from before the old agent stops until the new one runs: a device that sees the old one end asks again (`wait_moving`)
        self.sw.lock().unwrap_or_else(|e| e.into_inner()).moving.insert(key.into());
        let _moving = Moving(self, key.into());
        let rec = self.sw.lock().unwrap_or_else(|e| e.into_inner()).launched.get(key).cloned().ok_or("not started here")?;
        let agent = agent_registry::get_or_first(Some(&rec.meta.provider));
        // one with a folder per device (agents.rs) stays on its login: `dir` only names the agent
        let apart = self.agent_home(key.split_once(':').map_or("", |x| x.0), agent)?;
        let dir = if apart.is_some() { "" } else { dir };
        let logins = self.logins();
        let login = logins.iter().find(|a| a.dir == dir).ok_or("no such login")?;
        let op = self.sup.op(key);
        if self.sw.lock().unwrap_or_else(|e| e.into_inner()).stopped_since(key, since) { return Err("stopped meanwhile".into()); }
        if self.busy.lock().unwrap_or_else(|e| e.into_inner()).contains(key) { return Err("a turn runs".into()); }
        let running = broker::load_meta(&broker::meta_path(key)).filter(|m| m.pid != 0 && UnixStream::connect(sock_of(key)).is_ok());
        let mut conn = None;
        if running.as_ref().is_some_and(|m| m.account == dir) {
            // already there: the refusal came from a window that reset since
        } else {
            if let Some(m) = running {
                self.sup.kill_in(&op, key, m.pid)?;
                // its follower ends with it: a new one must not find the old still registered
                let t = Instant::now();
                while self.watching.lock().unwrap_or_else(|e| e.into_inner()).contains(key) && t.elapsed() < Duration::from_secs(5) { thread::sleep(Duration::from_millis(10)); }
            }
            let mut spec = rec.spec.clone();
            if let Some(k) = agent.account_env().filter(|_| apart.is_none()) {
                spec.env.retain(|(x, _)| x != k);
                if !dir.is_empty() { spec.env.push((k.into(), Some(dir.into()))); }
            }
            // the same session goes on there: its transcript goes along
            if let Some(sid) = self.sids.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned() {
                agent.resume_with(&mut spec.args, &sid);
                self.bring_back(key.split_once(':').map_or("", |x| x.0), &sid);
                if let Some(cwd) = spec.cwd.as_deref().filter(|_| apart.is_none()) { self.carry(agent, &logins, login, &sid, cwd)?; }
            }
            let meta = Meta { account: dir.into(), pid: 0, ..rec.meta.clone() };
            eprintln!("relay-server: {} moving {key} to login {dir:?}", stamp());
            let mut c = broker::launch_spec(&meta, &spec, "server")?;
            self.watch_key(key);
            if let Some(l) = agent.control_init(crate::orch::servers_of(key)) { writeln!(c.stdin, "{l}").and_then(|_| c.stdin.flush()).ok(); }
            conn = Some(c);
            let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(r) = st.launched.get_mut(key) { (r.meta.account, r.spec, r.moved) = (dir.into(), spec, apart.is_none()); }
            self.save_switch(&st);
        }
        drop(op);
        self.sw.lock().unwrap_or_else(|e| e.into_inner()).moving.remove(key);
        // one resend per limit hit: the next refusal of this conversation stays
        {
            let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
            if st.stopped_since(key, since) { return Err("stopped meanwhile".into()); }
            st.fired.insert(key.into());
            st.retries.retain(|r| r.key != key);
            self.save_switch(&st);
        }
        let line = agent.input(&Turn { text: text.into(), images: vec![], human: true }).ok_or("no input")?;
        let t = Instant::now();
        let sent = loop {
            // the new host is not always numbered yet
            match host_cmd(key, None, None, "input", json!({"line": line})) {
                Some(r) => break r,
                None if t.elapsed() < Duration::from_secs(10) => thread::sleep(Duration::from_millis(100)),
                None => break Err("the conversation's host did not answer".into()),
            }
        };
        drop(conn);
        if sent.is_err() { self.sw.lock().unwrap_or_else(|e| e.into_inner()).fired.remove(key); }
        sent
    }

    /// A device attaching to a conversation whose agent is being replaced waits (at most 15 s) for the new one: the old
    /// agent's end then does not look like the conversation's own, and a device that asks again right after it finds the new host.
    pub(crate) fn wait_moving(&self, key: &str) {
        let t = Instant::now();
        while self.sw.lock().unwrap_or_else(|e| e.into_inner()).moving.contains(key) && t.elapsed() < Duration::from_secs(15) { thread::sleep(Duration::from_millis(50)); }
    }

    /// Whether a waiting turn of `key` stays in the list although its time came: its agent has to start in a vault that is locked
    /// (since a restart, until its laptop connects), or a turn runs, whose end says what becomes of it.
    fn holds(&self, key: &str) -> bool {
        if self.busy.lock().unwrap_or_else(|e| e.into_inner()).contains(key) { return true; }
        let ns = key.split_once(':').map_or("", |x| x.0);
        if self.mirror.is_open(ns) { return false; }
        let Some(rec) = self.sw.lock().unwrap_or_else(|e| e.into_inner()).launched.get(key).cloned() else { return false };
        if agents::kept_apart(agent_registry::get_or_first(Some(&rec.meta.provider))) { return true; }
        rec.spec.cwd.as_deref().is_some_and(|d| Path::new(d).starts_with(self.mirror.work_of(ns))) && !self.runs(key)
    }

    /// The retries whose time came. A reset that was only a guess is checked against the limits first.
    pub(crate) fn retries_due(self: &Arc<Self>, now: i64) {
        let due: Vec<Retry> = self.sw.lock().unwrap_or_else(|e| e.into_inner()).retries.iter().filter(|r| r.at <= now).cloned().collect();
        for r in due {
            if self.holds(&r.key) { continue; }
            if !r.known {
                let (logins, _) = self.logins_for(&r.key, self.agent_for(&r.key), "");
                if let Some(l) = logins.iter().find(|l| l.dir == r.account).filter(|l| used_up(&l.limits, &r.model)) {
                    let at = reset_of(&l.limits, &r.model).map_or(now + RECHECK, |x| x + MARGIN);
                    let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(x) = st.retries.iter_mut().find(|x| x.key == r.key) { (x.at, x.known) = (at, reset_of(&l.limits, &r.model).is_some()); }
                    self.save_switch(&st);
                    continue;
                }
            }
            let since = {
                let mut st = self.sw.lock().unwrap_or_else(|e| e.into_inner());
                if !st.retries.contains(&r) { continue; } // answered by a turn that went through meanwhile
                st.retries.retain(|x| x.key != r.key);
                st.marks.retain(|m| !(m.dir == r.account && m.model == r.model));
                self.save_switch(&st);
                Instant::now()
            };
            if let Err(e) = self.move_to(&r.key, &r.account, &r.text, since) {
                eprintln!("relay-server: {}: retry not sent: {e}", r.key);
                self.orch_refused(&r.key);
                if self.sw.lock().unwrap_or_else(|e| e.into_inner()).stopped_since(&r.key, since) { continue; }
                self.push_card(&r.key, &format!("{} could not go on after its usage limit", self.agent_for(&r.key).short_name()), None, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(dir: &str, pct: f64, resets: Option<&str>) -> Login {
        Login { dir: dir.into(), limits: json!({"ok": true, "windows": [{"id": "session", "name": null, "pct": pct, "resets": resets}]}) }
    }
    fn mark(dir: &str, until: i64, known: bool) -> Mark { Mark { dir: dir.into(), model: "sonnet".into(), until, known } }
    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn a_refused_login_moves_to_the_next_free_one() {
        let l = [login("", 10.0, None), login("/b", 10.0, None), login("/c", 10.0, None)];
        // marked spent by the refusal: the next listed login that has room
        assert_eq!(plan(&l, "", "sonnet", true, false, &[mark("", NOW + 1, true)], NOW), Plan::Switch("/b".into()));
        // a login that is spent too (a mark of another conversation, or its limits) is skipped
        assert_eq!(plan(&l, "", "sonnet", true, false, &[mark("", NOW + 1, true), mark("/b", NOW + 1, true)], NOW), Plan::Switch("/c".into()));
        let full = [login("", 100.0, None), login("/b", 100.0, None), login("/c", 40.0, None)];
        assert_eq!(plan(&full, "", "sonnet", true, false, &[], NOW), Plan::Switch("/c".into()));
        // never to one that is not signed in
        let mut out = l.clone();
        out[1].limits = json!({"ok": false, "reason": "no-login"});
        assert_eq!(plan(&out, "", "sonnet", true, false, &[mark("", NOW + 1, true)], NOW), Plan::Switch("/c".into()));
        // a mark of another model, or one that ran out, leaves the login free
        let m = Mark { model: "opus".into(), ..mark("/b", NOW + 1, true) };
        assert_eq!(plan(&l, "", "sonnet", true, false, &[mark("", NOW + 1, true), m, mark("/b", NOW - 1, true)], NOW), Plan::Switch("/b".into()));
        // without auto-switch it stays and, without retry, does nothing
        assert_eq!(plan(&l, "", "sonnet", false, false, &[mark("", NOW + 1, true)], NOW), Plan::Stay);
    }

    #[test]
    fn with_no_login_free_it_waits_for_the_earliest_reset() {
        let l = [login("", 10.0, None), login("/b", 10.0, None)];
        let marks = [mark("", NOW + 3_600_000, true), mark("/b", NOW + 600_000, true)];
        assert_eq!(plan(&l, "", "sonnet", true, true, &marks, NOW), Plan::Wait { dir: "/b".into(), at: NOW + 600_000 + MARGIN, known: true });
        // no auto-switch: only the conversation's own login counts
        assert_eq!(plan(&l, "", "sonnet", false, true, &marks, NOW), Plan::Wait { dir: "".into(), at: NOW + 3_600_000 + MARGIN, known: true });
        // a reset that is a guess is looked at again after RECHECK, with no minute added
        assert_eq!(plan(&l[..1], "", "sonnet", true, true, &[mark("", NOW + RECHECK, false)], NOW), Plan::Wait { dir: "".into(), at: NOW + RECHECK, known: false });
        // the window's own reset counts when it is what the limits say
        let w = [login("", 100.0, Some("2026-10-04T13:00:00Z"))];
        let reset = agent_core::usage::parse_ts("2026-10-04T13:00:00Z").unwrap();
        assert_eq!(plan(&w, "", "sonnet", true, true, &[], reset - 1000), Plan::Wait { dir: "".into(), at: reset + MARGIN, known: true });
        // nothing spent: nothing to wait for
        assert_eq!(plan(&l, "", "sonnet", true, true, &[], NOW), Plan::Stay);
    }

    #[test]
    fn marks_go_when_the_reset_passed_or_the_limits_read_fine_again() {
        let mut st = State::default();
        st.mark(mark("", NOW + 1000, true));
        st.mark(mark("/b", NOW + 1000, true));
        st.mark(mark("/c", NOW + 1000, true));
        st.mark(mark("", NOW + 2000, true)); // replaces the first
        assert_eq!(st.marks.len(), 3);
        // /b reads fine again, /c still full, the own login's mark is not the limits' to undo while it is unread
        st.refresh(&[login("/b", 10.0, None), login("/c", 100.0, None)], NOW);
        assert_eq!(st.marks.iter().map(|m| m.dir.as_str()).collect::<Vec<_>>(), ["/c", ""]);
        st.refresh(&[], NOW + 5000);
        assert!(st.marks.is_empty());
    }

    fn server(tag: &str) -> (std::path::PathBuf, Arc<Server>) {
        let d = std::env::temp_dir().join(format!("relay-switch-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        let s = Arc::new(Server::new(&d).unwrap());
        (d, s)
    }
    fn waiting(key: &str) -> Retry { Retry { key: key.into(), account: "".into(), model: "sonnet".into(), at: NOW, known: true, text: "go on".into() } }
    fn started(s: &Server, key: &str, cwd: &Path) {
        let meta = Meta { key: key.into(), provider: "claude".into(), model: "sonnet".into(), effort: String::new(), tainted: false, pid: 0, account: String::new(), turns: 0, hosted: false };
        s.note_launch(&meta, &Spec { program: "/nowhere".into(), args: vec![], env: vec![], cwd: Some(cwd.to_string_lossy().into_owned()) }, Switch { auto: true, retry: true }, false);
    }

    #[test]
    fn a_stop_cancels_the_turn_that_waits_and_one_on_its_way() {
        let (d, s) = server("stop");
        started(&s, "ns:c", &d);
        let refused = Instant::now();
        assert!(s.sw.lock().unwrap().wait(waiting("ns:c"), refused));
        s.drop_retry("ns:c");
        assert_eq!(Server::load_switch(&d).retries, [], "not after a restart either");
        // the stop came while the limits were read, or before the agent started on another login
        assert!(!s.sw.lock().unwrap().wait(waiting("ns:c"), refused));
        assert_eq!(s.move_to("ns:c", "", "go on", refused), Err("stopped meanwhile".into()));
        // a turn refused after the stop waits as any
        assert!(s.sw.lock().unwrap().wait(waiting("ns:c"), Instant::now()));
        assert!(s.sw.lock().unwrap().wait(waiting("ns:other"), refused));
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn a_waiting_turn_stays_while_the_vault_is_locked_and_one_that_fails_is_said() {
        use std::io::{Read, Write};
        let (d, s) = server("locked");
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        crate::push::put(&d, "ns", "phone", &format!("http://{}/up", l.local_addr().unwrap()), None).unwrap();
        started(&s, "ns:c", &s.mirror.work_of("ns").join("vault"));
        // this one never started here: it cannot be sent
        for k in ["ns:c", "ns:gone"] { s.sw.lock().unwrap().wait(waiting(k), Instant::now()); }
        s.retries_due(NOW);
        assert_eq!(s.sw.lock().unwrap().retries, [waiting("ns:c")]);
        let (mut c, _) = l.accept().unwrap();
        let mut buf = [0u8; 2048];
        let n = c.read(&mut buf).unwrap();
        write!(c, "HTTP/1.1 201 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        let said = String::from_utf8_lossy(&buf[..n]).into_owned();
        assert!(said.contains("Claude could not go on after its usage limit") && said.contains("gone"), "{said}");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn a_turn_end_says_whether_the_limit_refused_it_and_what_was_said() {
        let mut t = Tracker::new(&agent_claude::PROVIDER);
        let user = json!({"type": "user", "isReplay": true, "message": {"role": "user", "content": "write the report"}}).to_string();
        let rejected = json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "resetsAt": 1_760_000_000}}).to_string();
        let refusal = json!({"type": "assistant", "message": {"model": "<synthetic>", "content": [{"type": "text", "text": "You've hit your limit"}]}}).to_string();
        let result = json!({"type": "result", "subtype": "success", "is_error": true, "result": "You've hit your limit · resets 9pm"}).to_string();
        assert_eq!([&user, &rejected, &refusal].map(|l| t.line(l)), [None, None, None]);
        // nothing happened in the turn: fresh, with the reset the event named, and the message that started it
        assert_eq!(t.line(&result), Some(Ended { limited: true, hint: Some(1_760_000_000_000), fresh: true, said: "write the report".into() }));
        // the next turn did work, so it is no fresh one; a turn that went through is not limited
        let work = json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "on it"}]}}).to_string();
        let ok = json!({"type": "result", "subtype": "success", "is_error": false, "result": "done"}).to_string();
        assert_eq!([&user, &work].map(|l| t.line(l)), [None, None]);
        assert_eq!(t.line(&ok), Some(Ended { limited: false, hint: None, fresh: false, said: "write the report".into() }));
    }
}
