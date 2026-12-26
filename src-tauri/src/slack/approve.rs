// A guest's permission card in the owner's Slack DM (#712). A trusted asker's thread run, or a worker it dispatched,
// raises a card as any conversation does (session/tauri_sink.rs); Relay then DMs the owner what was asked and by whom,
// with Allow, Deny and Open in Relay, and says in the thread that it waits. The click comes over Socket Mode.
//
// Slack answers through the app's own path (crate::answer_from), so whichever answers first wins: the app, the phone
// (its answer goes straight to the agent, the card closes on the tool's result) or Slack. Every answer then rewrites
// the DM to "Allowed in <place>" without buttons.
//
// The risk rule holds here, not only in which buttons the DM has: Slack may allow a guest's `dispatch` of worktree
// work, and Edit, Write and Bash inside the dispatched worker's own worktree. Anything else (another tool, a path or
// command reaching outside, a question) is approved in Relay only: its DM has only Open in Relay, an Allow for it is
// refused. A click counts only from the owner's Slack id with the card's nonce, kept in memory: after a restart every
// old button is stale.

use crate::orch::{self, Worker};
use crate::{trc, trc_v, App};
use agent_core::pending::Request;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

/// Where a card was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place { Relay, Slack, Phone }

/// One card's DM while it waits.
#[derive(Clone, Debug, Default)]
struct Approval {
    key: String,
    nonce: String,
    /// Slack may allow it (the risk rule)
    ok: bool,
    question: bool,
    /// the asker's thread: (channel, thread ts)
    thread: (String, String),
    /// the DM once posted: (channel, ts)
    dm: Option<(String, String)>,
    /// the DM's text above the buttons, kept for the update
    what: String,
    /// how it was answered, when that came before the DM was posted
    settled: Option<String>,
}

#[derive(Default)]
struct Approvals(HashMap<String, Approval>);

#[derive(Debug, PartialEq)]
enum Refused { NotOwner, Unknown, Stale, NotApprovable }
impl Refused {
    fn as_str(&self) -> &'static str {
        match self { Refused::NotOwner => "not the owner", Refused::Unknown => "unknown card", Refused::Stale => "stale", Refused::NotApprovable => "not approvable from Slack" }
    }
}

impl Approvals {
    /// A click: the card id it answers, or why it does nothing. `value` is the button's "<card id>:<nonce>".
    fn check(&self, value: &str, user: &str, me: &str, action: &str) -> Result<String, Refused> {
        if me.is_empty() || user != me { return Err(Refused::NotOwner); }
        let (id, nonce) = value.split_once(':').ok_or(Refused::Unknown)?;
        let a = self.0.get(id).ok_or(Refused::Unknown)?;
        // the same length and every byte compared, so the time taken says nothing about the nonce
        if a.nonce.len() != nonce.len() || a.nonce.bytes().zip(nonce.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) != 0 { return Err(Refused::Unknown); }
        if a.settled.is_some() { return Err(Refused::Stale); }
        if action != "open" && !a.ok { return Err(Refused::NotApprovable); }
        Ok(id.to_string())
    }
    /// A card answered (`text` says how): the DM to rewrite, once. None when it has no DM, the DM is not posted yet
    /// (the poster rewrites it), or it was answered already.
    fn settle(&mut self, id: &str, text: String) -> Option<Approval> {
        let a = self.0.get_mut(id)?;
        if a.settled.is_some() { return None; }
        a.settled = Some(text);
        if a.dm.is_none() { return None; }
        self.0.remove(id)
    }
}

static OPEN: std::sync::LazyLock<Mutex<Approvals>> = std::sync::LazyLock::new(Default::default);

/// Edit, Write and Bash in the worker's worktree, a guest's dispatch of worktree work: what Slack may allow.
/// `dispatcher`: the card is from a guest's thread conversation; `trees`: the worktrees of a guest's dispatched worker.
fn approvable(card: &Request, dispatcher: bool, trees: &[String]) -> bool {
    // the DM shows all of it, or Slack does not allow it
    if card.kind == "question" || shown(card).chars().count() > MAX_CODE { return false; }
    let i = &card.input;
    let path = |k: &str| i[k].as_str().is_some_and(|p| path_inside(p, trees));
    match card.tool_name.as_str() {
        "mcp__relay-orch__dispatch" => dispatcher && i["repo"].as_str().is_some_and(|r| !r.trim().is_empty()),
        _ if dispatcher || trees.is_empty() => false,
        "Edit" | "Write" | "MultiEdit" => path("file_path"),
        "NotebookEdit" => path("notebook_path"),
        "Bash" => i["command"].as_str().is_some_and(|c| bash_inside(c, trees)),
        _ => false,
    }
}

/// An absolute path in one of the worktrees, no `..` and nothing in `.git`, and still there once its existing part
/// is resolved (a symlink in the worktree pointing out of it).
fn path_inside(p: &str, trees: &[String]) -> bool {
    let p = Path::new(p);
    if !p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir) || c.as_os_str() == ".git") { return false; }
    trees.iter().any(|t| p.starts_with(t) && real(p).starts_with(real(Path::new(t))))
}
/// The path with its longest existing part resolved.
fn real(p: &Path) -> PathBuf {
    let mut rest = vec![];
    let mut cur = p;
    loop {
        if let Ok(r) = cur.canonicalize() { return rest.iter().rev().fold(r, |acc: PathBuf, x| acc.join(x)); }
        let (Some(parent), Some(name)) = (cur.parent(), cur.file_name()) else { return p.to_path_buf() };
        rest.push(name);
        cur = parent;
    }
}

/// Words a Slack-approved command never has: Relay's own actions, mail, the keychain, root, other apps, and a second
/// `cd` (it could go back where the session started).
const REFUSED_WORDS: [&str; 8] = ["relay", "himalaya", "security", "sudo", "osascript", "cd", "pushd", "popd"];

/// A Bash command that starts with `cd <worktree> &&` and names no path outside the worktrees. Anything the shell
/// could expand into a path (variables, substitutions, `~`, escapes) or a `..` makes it Relay's to approve.
// shortcut: lexical, a relative path through a symlink in the worktree is not resolved; the worker's own repo is the
// guest's work anyway
fn bash_inside(cmd: &str, trees: &[String]) -> bool {
    let cmd = cmd.trim();
    if cmd.contains(['$', '`', '~', '\\', '\n', '\r']) || cmd.contains("..") || cmd.contains(".git/") { return false; }
    let Some((dir, rest)) = cmd.strip_prefix("cd ").and_then(|r| r.split_once("&&")) else { return false };
    let dir = dir.trim().trim_matches(|c| c == '"' || c == '\'');
    if !path_inside(dir, trees) { return false; }
    rest.split(|c: char| c.is_whitespace() || ";|&<>()='\"".contains(c)).filter(|w| !w.is_empty())
        .all(|w| !REFUSED_WORDS.contains(&w) && w != ".git" && (!w.starts_with('/') || path_inside(w, trees)))
}

/// Slack's three escapes, for text people did not write as mrkdwn.
fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }
fn cut(s: &str, max: usize) -> String { if s.chars().count() <= max { s.into() } else { format!("{}…", s.chars().take(max).collect::<String>()) } }
/// How much of a request a DM shows: a Slack section holds 3000 characters, escapes included.
const MAX_CODE: usize = 1500;
/// Code in a DM: escaped, and its fence kept closed.
fn code(s: &str) -> String { format!("```{}```", esc(&cut(s, MAX_CODE)).replace("```", "'''")) }
/// What a request would run or change, whole: the task, the command, or the file and what goes in and out of it.
fn shown(card: &Request) -> String {
    let i = &card.input;
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let edit = |e: &Value| format!("- {}\n+ {}", s(e, "old_string").replace('\n', "\n- "), s(e, "new_string").replace('\n', "\n+ "));
    match card.tool_name.as_str() {
        "mcp__relay-orch__dispatch" => s(i, "task"),
        "Bash" => s(i, "command"),
        "Edit" => format!("{}\n{}", s(i, "file_path"), edit(i)),
        "MultiEdit" => format!("{}\n{}", s(i, "file_path"), i["edits"].as_array().into_iter().flatten().map(edit).collect::<Vec<_>>().join("\n")),
        "Write" => format!("{}\n{}", s(i, "file_path"), s(i, "content")),
        "NotebookEdit" => format!("{}\n{}", s(i, "notebook_path"), s(i, "new_source")),
        _ => i.to_string(),
    }
}

/// What the card asks, as the DM's mrkdwn: who asked where, then the exact tool and what it would run or change.
fn what(card: &Request, r: &Value) -> String {
    let asker = esc(r["name"].as_str().unwrap_or("?"));
    let place = if r["dm"] == true { trc("slack.dm.in_dm") } else { format!("<#{}>", r["channel"].as_str().unwrap_or("")) };
    let head = trc("slack.dm.asked").replace("{name}", &format!("*{asker}*")).replace("{where}", &place);
    let i = &card.input;
    let body = match card.tool_name.as_str() {
        "mcp__relay-orch__dispatch" => {
            let repo = i["repo"].as_str().unwrap_or("").trim_end_matches('/').rsplit('/').next().unwrap_or("");
            format!("{}\n>{}\n{}", trc_v("slack.dm.dispatch", &esc(repo)), esc(&cut(i["title"].as_str().unwrap_or(""), 200)), code(&shown(card)))
        }
        t => format!("{}\n{}", esc(t), code(&shown(card))),
    };
    format!("{head}\n{body}")
}

/// The DM's blocks: the request, then Allow, Deny and Open in Relay, or only Open in Relay with why.
fn blocks(what: &str, ok: bool, value: &str) -> Value {
    let button = |id: &str, label: String, style: Option<&str>| {
        let mut b = json!({"type": "button", "action_id": id, "text": {"type": "plain_text", "text": label}, "value": value});
        if let Some(s) = style { b["style"] = json!(s); }
        b
    };
    let mut out = vec![json!({"type": "section", "text": {"type": "mrkdwn", "text": what}})];
    let mut buttons = vec![];
    if ok {
        buttons.push(button("allow", trc("slack.dm.allow"), Some("primary")));
        buttons.push(button("deny", trc("slack.dm.deny"), Some("danger")));
    } else {
        out.push(json!({"type": "context", "elements": [{"type": "mrkdwn", "text": trc("slack.dm.only_relay")}]}));
    }
    buttons.push(button("open", trc("slack.dm.open"), None));
    out.push(json!({"type": "actions", "block_id": "relay-approval", "elements": buttons}));
    json!(out)
}
/// The DM once answered: the request, and how it was answered, without buttons.
fn answered_blocks(what: &str, how: &str) -> Value {
    json!([{"type": "section", "text": {"type": "mrkdwn", "text": what}}, {"type": "context", "elements": [{"type": "mrkdwn", "text": esc(how)}]}])
}

fn place_name(p: Place) -> String { match p { Place::Relay => "Relay".into(), Place::Slack => "Slack".into(), Place::Phone => trc("slack.dm.phone") } }
/// How an answer reads in the DM: allowed, denied or answered (a question) in a place; None: no longer waiting.
fn how(verdict: Option<bool>, question: bool, place: Place) -> String {
    match verdict {
        None => trc("slack.dm.gone"),
        Some(_) if question => trc_v("slack.dm.answered", &place_name(place)),
        Some(true) => trc_v("slack.dm.allowed", &place_name(place)),
        Some(false) => trc_v("slack.dm.denied", &place_name(place)),
    }
}

/// The conversation's worker when it is a guest's, with whether it is the thread's conversation (which dispatches)
/// and its worktrees (a dispatched worker's).
fn guest_of(w: &Worker) -> Option<(bool, Vec<String>)> {
    if !orch::guest(&w.origin()) { return None; }
    Some((orch::thread_conv(w), w.worktree.iter().cloned().chain(w.trees.iter().map(|t| t.worktree.clone())).collect()))
}

/// A card was written for conversation `card.project`: a guest's goes to the owner's DM. Off the caller's thread.
/// Not while Mentions (beta) is off in Labs: the card then waits in Relay only.
pub fn raised(app: &AppHandle, card: &Request) {
    if !orch::is_worker(&card.project) || !crate::mentions_on(&app.state::<App>().settings.lock().unwrap()) { return; }
    let (app, card) = (app.clone(), card.clone());
    std::thread::spawn(move || post(&app, &card));
}

fn post(app: &AppHandle, card: &Request) {
    let Some(via) = super::via(app) else { return };
    let Some(w) = orch::worker_of(app, &card.project) else { return };
    let Some((dispatcher, trees)) = guest_of(&w) else { return };
    let me = super::me(app);
    let r = w.origin().reference;
    let thread = (r["channel"].as_str().unwrap_or("").to_string(), r["thread"].as_str().unwrap_or("").to_string());
    let ok = approvable(card, dispatcher, &trees);
    let what = what(card, &r);
    let nonce = relay_remote::tls::random_secret();
    let value = format!("{}:{nonce}", card.id);
    // the first open card of its thread says so there
    let first = {
        let mut open = OPEN.lock().unwrap();
        let first = !open.0.values().any(|a| a.thread == thread && a.settled.is_none());
        open.0.insert(card.id.clone(), Approval { key: card.project.clone(), nonce, ok, question: card.kind == "question", thread: thread.clone(), what: what.clone(), ..Default::default() });
        first
    };
    let fallback = trc("slack.dm.fallback").replace("{name}", r["name"].as_str().unwrap_or("?"));
    let posted = via.post("dm", "", &fallback, &blocks(&what, ok, &value));
    let dm = match posted {
        Ok(dm) => dm,
        Err(e) => { super::log(app, &format!("approval DM failed: {e}")); OPEN.lock().unwrap().0.remove(&card.id); return; }
    };
    super::log(app, &format!("approval DM for a {} card", if ok { "Slack" } else { "Relay-only" }));
    if first && !thread.0.is_empty() {
        let name = me["name"].as_str().unwrap_or("?");
        if let Err(e) = via.post(&thread.0, &thread.1, &trc_v("slack.waiting", name), &Value::Null) {
            super::log(app, &format!("post failed: {e}"));
        }
    }
    // answered while the DM was on its way: rewrite it now
    let done = {
        let mut open = OPEN.lock().unwrap();
        match open.0.get_mut(&card.id) {
            Some(a) if a.settled.is_some() => open.0.remove(&card.id),
            Some(a) => { a.dm = Some(dm.clone()); None }
            None => None,
        }
    };
    if let Some(a) = done { rewrite(app, &via, &dm, &a.what, a.settled.as_deref().unwrap_or("")); }
}

fn rewrite(app: &AppHandle, via: &super::Via, dm: &(String, String), what: &str, how: &str) {
    if let Err(e) = via.update(&dm.0, &dm.1, how, &answered_blocks(what, how)) {
        super::log(app, &format!("approval DM update failed: {e}"));
    }
}

/// A card was answered (`verdict`: allowed or denied; None: it no longer waits, the turn ended or the agent
/// stopped asking): its DM, if it has one, says so and loses its buttons.
pub fn settled(app: &AppHandle, id: &str, verdict: Option<bool>, place: Place) {
    let a = {
        let mut open = OPEN.lock().unwrap();
        let question = open.0.get(id).map(|a| a.question);
        let Some(question) = question else { return };
        open.settle(id, how(verdict, question, place))
    };
    let Some(a) = a else { return };
    let (Some(via), Some(dm)) = (super::via(app), a.dm.clone()) else { return };
    let app = app.clone();
    std::thread::spawn(move || rewrite(&app, &via, &dm, &a.what, a.settled.as_deref().unwrap_or("")));
}

/// How a card closed by the agent itself was answered: the phone answers straight to the agent, so its card closes on
/// the tool's result. Its deny carries the phone's own message; any other end of the wait has no verdict.
pub fn verdict_elsewhere(card: &Request, ev: &Value) -> Option<bool> {
    let id = card.tool_use_id.as_deref()?;
    let r = ev["message"]["content"].as_array()?.iter().find(|c| c["type"] == "tool_result" && c["tool_use_id"] == id)?;
    if r["is_error"] != true { return Some(true); }
    r["content"].to_string().contains("Denied from the phone").then_some(false)
}

/// A button in a DM, over Socket Mode: Allow and Deny answer the card as the app would, Open in Relay brings the
/// conversation up. Only the owner's click with a known nonce counts; the log says only why one did not.
pub fn clicked(app: &AppHandle, payload: &Value, user: &str) {
    if payload["type"] != "block_actions" { return; }
    let Some(act) = payload["actions"].as_array().and_then(|a| a.first()) else { return };
    let (action, value) = (act["action_id"].as_str().unwrap_or(""), act["value"].as_str().unwrap_or(""));
    if !["allow", "deny", "open"].contains(&action) { return; }
    let me = super::me(app)["id"].as_str().unwrap_or("").to_string();
    let checked = {
        let open = OPEN.lock().unwrap();
        open.check(value, user, &me, action).map(|id| { let key = open.0[&id].key.clone(); (id, key) })
    };
    let (id, key) = match checked {
        Ok(x) => x,
        Err(why) => return super::log(app, &format!("click refused: {}", why.as_str())),
    };
    if action == "open" {
        let w = crate::windows::show_active(app);
        app.emit_to(w, "open-chat", key).ok();
        return;
    }
    let decision = decision(&id, action == "allow", app);
    let st = app.state::<App>();
    if let Err(e) = crate::answer_from(app, &st, &id, &decision, Place::Slack) { super::log(app, &format!("click not applied: {e}")); }
}

/// Slack's answer, as the phone's: the card's own input on allow, never its suggestions ("always allow", a mode).
fn decision(id: &str, allow: bool, app: &AppHandle) -> Value {
    let input = agent_core::pending::read(&crate::pending_dir(app), id).map(|r| r.input).unwrap_or(Value::Null);
    if allow { json!({"behavior": "allow", "updatedInput": input}) } else { json!({"behavior": "deny", "message": "Denied from Slack."}) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(tool: &str, input: Value) -> Request { let mut r = Request::new("tool", tool, input); r.project = "w:1".into(); r }
    fn wt() -> (String, Vec<String>) {
        let d = std::env::temp_dir().join(format!("relay-approve-{}", std::process::id())).join("app-wt");
        std::fs::create_dir_all(d.join("src")).unwrap();
        let s = d.canonicalize().unwrap().to_string_lossy().into_owned();
        (s.clone(), vec![s])
    }

    #[test]
    fn slack_may_allow_only_worktree_work() {
        let (w, trees) = wt();
        // a guest's dispatch with a repo: worktree work; without one it would run in the vault
        assert!(approvable(&card("mcp__relay-orch__dispatch", json!({"title": "x", "task": "y", "repo": "/r/app"})), true, &[]));
        assert!(!approvable(&card("mcp__relay-orch__dispatch", json!({"title": "x", "task": "y"})), true, &[]));
        assert!(!approvable(&card("mcp__relay-orch__dispatch", json!({"repo": "/r/app"})), false, &trees), "only the thread's conversation dispatches");
        // edits inside the worktree, not outside, not through .. or .git, not in the vault
        assert!(approvable(&card("Edit", json!({"file_path": format!("{w}/src/a.ts")})), false, &trees));
        assert!(approvable(&card("Write", json!({"file_path": format!("{w}/new/b.ts")})), false, &trees));
        assert!(!approvable(&card("Edit", json!({"file_path": format!("{w}/../other/a.ts")})), false, &trees));
        assert!(!approvable(&card("Edit", json!({"file_path": format!("{w}/.git/config")})), false, &trees));
        assert!(!approvable(&card("Write", json!({"file_path": "/Users/me/vault/Note.md"})), false, &trees), "a vault write");
        assert!(!approvable(&card("Edit", json!({"file_path": "src/a.ts"})), false, &trees), "relative: unknown base");
        // the thread's conversation has no worktree: its own edits are Relay's
        assert!(!approvable(&card("Edit", json!({"file_path": format!("{w}/src/a.ts")})), true, &trees));
        assert!(!approvable(&card("Edit", json!({"file_path": format!("{w}/src/a.ts")})), false, &[]));
        // Bash: cd into the worktree first, nothing outside it
        assert!(approvable(&card("Bash", json!({"command": format!("cd {w} && pnpm test")})), false, &trees));
        assert!(approvable(&card("Bash", json!({"command": format!("cd \"{w}\" && git commit -am 'x' && git push -u origin relay/x")})), false, &trees));
        assert!(approvable(&card("Bash", json!({"command": format!("cd {w}/src && cat {w}/src/a.ts > {w}/b.ts")})), false, &trees));
        for c in ["pnpm test".to_string(), "cd /tmp && ls".into(), format!("cd {w} && cat /etc/passwd"), format!("cd {w} && cat ~/.ssh/id_rsa"),
            format!("cd {w} && cat $HOME/x"), format!("cd {w} && echo `id`"), format!("cd {w} && cat ../x"), format!("cd {w} && cd - && ls"),
            format!("cd {w} && relay mail.send"), format!("cd {w} && himalaya list"), format!("cd {w} && sudo ls"), format!("cd {w} && ls >/tmp/x"),
            format!("cd {w} && git --git-dir=/r/.git log"), format!("cd {w} && ls\nrm -rf /"), format!("cd {w} && cat \\/etc/passwd")] {
            assert!(!approvable(&card("Bash", json!({"command": c})), false, &trees), "{c}");
        }
        // more than the DM shows: only Relay, where all of it is
        let long = "x".repeat(MAX_CODE);
        assert!(!approvable(&card("Bash", json!({"command": format!("cd {w} && echo {long}; pnpm test")})), false, &trees));
        assert!(!approvable(&card("Edit", json!({"file_path": format!("{w}/src/a.ts"), "old_string": "a", "new_string": long})), false, &trees));
        assert!(!approvable(&card("mcp__relay-orch__dispatch", json!({"task": format!("{long}y"), "repo": "/r/app"})), true, &[]));
        assert_eq!(shown(&card("Edit", json!({"file_path": "/w/a.ts", "old_string": "a\nb", "new_string": "c"}))), "/w/a.ts\n- a\n- b\n+ c");
        // anything else: mail, relay's tools, a question, Full access (a mode change is never a tool Slack allows)
        assert!(!approvable(&card("mcp__relay-mail__save_draft", json!({})), false, &trees));
        assert!(!approvable(&card("mcp__relay-orch__report", json!({})), false, &trees));
        assert!(!approvable(&card("ExitPlanMode", json!({})), false, &trees));
        let mut q = card("AskUserQuestion", json!({"questions": []}));
        q.kind = "question".into();
        assert!(!approvable(&q, false, &trees));
    }

    #[test]
    fn a_symlink_out_of_the_worktree_is_outside() {
        let (w, trees) = wt();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(std::env::temp_dir(), format!("{w}/out")).ok();
            assert!(!path_inside(&format!("{w}/out/x"), &trees));
        }
        assert!(path_inside(&format!("{w}/src/x"), &trees));
    }

    fn open_one(ok: bool) -> Approvals {
        let mut a = Approvals::default();
        a.0.insert("abc123".into(), Approval { key: "w:1".into(), nonce: "n0nce".into(), ok, ..Default::default() });
        a
    }

    #[test]
    fn only_the_owner_with_the_cards_nonce_may_click() {
        let a = open_one(true);
        assert_eq!(a.check("abc123:n0nce", "U1", "U1", "allow"), Ok("abc123".into()));
        assert_eq!(a.check("abc123:n0nce", "U2", "U1", "allow"), Err(Refused::NotOwner), "someone else's click");
        assert_eq!(a.check("abc123:n0nce", "", "", "allow"), Err(Refused::NotOwner), "no owner set: nobody");
        assert_eq!(a.check("abc123:wrong", "U1", "U1", "allow"), Err(Refused::Unknown));
        assert_eq!(a.check("abc123:n0nc", "U1", "U1", "allow"), Err(Refused::Unknown));
        assert_eq!(a.check("ffff:n0nce", "U1", "U1", "deny"), Err(Refused::Unknown), "a card from before a restart");
        assert_eq!(a.check("abc123", "U1", "U1", "deny"), Err(Refused::Unknown));
    }

    #[test]
    fn a_relay_only_card_cannot_be_allowed_or_denied_from_slack() {
        let a = open_one(false);
        assert_eq!(a.check("abc123:n0nce", "U1", "U1", "allow"), Err(Refused::NotApprovable));
        assert_eq!(a.check("abc123:n0nce", "U1", "U1", "deny"), Err(Refused::NotApprovable));
        assert_eq!(a.check("abc123:n0nce", "U1", "U1", "open"), Ok("abc123".into()));
    }

    #[test]
    fn the_first_answer_wins_and_the_dm_is_rewritten_once() {
        let mut a = open_one(true);
        a.0.get_mut("abc123").unwrap().dm = Some(("D1".into(), "1.0".into()));
        let first = a.settle("abc123", "Allowed in Relay".into()).unwrap();
        assert_eq!((first.dm, first.settled), (Some(("D1".into(), "1.0".into())), Some("Allowed in Relay".into())));
        assert!(a.settle("abc123", "Denied in Slack".into()).is_none(), "a later answer changes nothing");
        assert_eq!(a.check("abc123:n0nce", "U1", "U1", "allow"), Err(Refused::Unknown), "its buttons are stale");
        // answered before its DM was posted: kept, settled, the poster rewrites it
        let mut b = open_one(true);
        assert!(b.settle("abc123", "Allowed on the phone".into()).is_none());
        assert_eq!(b.check("abc123:n0nce", "U1", "U1", "allow"), Err(Refused::Stale));
        assert!(b.settle("abc123", "x".into()).is_none());
    }

    #[test]
    fn the_dm_shows_the_exact_request_and_the_buttons_the_rule_allows() {
        let r = json!({"name": "Laurent <x>", "channel": "C1", "dm": false});
        let w = what(&card("Bash", json!({"command": "cd /w && echo '<!channel>' ```"})), &r);
        assert!(w.contains("*Laurent &lt;x&gt;*") && w.contains("<#C1>"), "{w}");
        assert!(w.contains("```cd /w &amp;&amp; echo '&lt;!channel&gt;' '''```"), "{w}");
        let b = blocks(&w, true, "abc123:n0nce");
        let buttons = b[1]["elements"].as_array().unwrap();
        assert_eq!(buttons.iter().map(|x| x["action_id"].as_str().unwrap()).collect::<Vec<_>>(), ["allow", "deny", "open"]);
        assert!(buttons.iter().all(|x| x["value"] == "abc123:n0nce" && x["type"] == "button" && x["text"]["type"] == "plain_text"));
        assert_eq!((b[0]["type"].as_str(), b[0]["text"]["type"].as_str(), b[1]["type"].as_str()), (Some("section"), Some("mrkdwn"), Some("actions")));
        let only = blocks(&w, false, "abc123:n0nce");
        assert_eq!(only[1]["type"], "context");
        assert_eq!(only[2]["elements"].as_array().unwrap().iter().map(|x| x["action_id"].as_str().unwrap()).collect::<Vec<_>>(), ["open"]);
        let done = answered_blocks(&w, "Allowed in <Slack>");
        assert!(done.as_array().unwrap().iter().all(|x| x["type"] != "actions"), "no buttons once answered");
        assert_eq!(done[1]["elements"][0]["text"], "Allowed in &lt;Slack&gt;");
        let d = what(&card("mcp__relay-orch__dispatch", json!({"title": "Fix login", "task": "the form", "repo": "/r/spardex/"})), &json!({"name": "L", "dm": true}));
        assert!(d.contains("spardex") && d.contains(">Fix login"), "{d}");
    }

    #[test]
    fn a_card_closed_by_the_agent_says_how_the_phone_answered() {
        let mut c = card("Bash", json!({}));
        c.tool_use_id = Some("t1".into());
        let res = |err: bool, text: &str| json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "is_error": err, "content": text}]}});
        assert_eq!(verdict_elsewhere(&c, &res(false, "ok")), Some(true));
        assert_eq!(verdict_elsewhere(&c, &res(true, "Denied from the phone's notification.")), Some(false));
        assert_eq!(verdict_elsewhere(&c, &res(true, "exit 1")), None, "an allowed tool that failed: no verdict to claim");
        assert_eq!(verdict_elsewhere(&c, &json!({"type": "result"})), None);
    }
}
