//! The app's stdin/stdout to `codex app-server` (JSON-RPC 2.0, one JSON object per line), for one conversation.
//! Run as `relay --codex-bridge <codex-bin> '<config json>'`; config: {cwd, model, effort, sandbox, approval, fenced, resume, fork, instructions, sock}.
//! Fenced (a workspace) it also reads codex's config for the folder first, to switch off its MCP servers (`thread_params`).
//!
//! It does the handshake the app cannot (initialize, initialized, thread/start, thread/resume or thread/fork, which gives
//! the thread id) and then passes lines both ways: every line codex writes goes to stdout unchanged, every line the app
//! writes goes to codex with the thread id, model and effort filled in (the Rust side writes `turn/start` without them),
//! `turn/interrupt` with the turn running. [`SET_MODEL`] is the bridge's own: the model of the turns after it, and so is
//! [`ASIDE`]: a side question, asked on a copy of the thread whose messages stay in here. Server requests
//! the app has no card for are declined here, so a turn never waits on an answer nobody can give. When the app closes
//! stdin (or is gone) codex is stopped.

use agent_core::bridge::{self, exit_code, read_line, text, In, Out};
use agent_core::Task;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

// server requests the Rust side turns into permission cards (src/app_server.rs)
const ASKS: [&str; 7] = ["item/commandExecution/requestApproval", "item/fileChange/requestApproval", "execCommandApproval", "applyPatchApproval",
    "item/tool/requestUserInput", "mcpServer/elicitation/request", "item/permissions/requestApproval"];

/// `bridge_main(bin, config json)`: the exit code.
pub fn main(bin: &str, cfg: &str) -> i32 { bridge::main(cfg, |cfg, input, out, gone| run(bin, cfg, input, out, gone)) }

/// The app's model switch (lib.rs `set_model`), kept here: codex takes a model per `turn/start`, not between turns.
pub const SET_MODEL: &str = "relay/setModel";

/// What a turn is told, as a message into it, when the user stops a subagent it started; and that request's id.
const STOPPED: &str = agent_core::prompt::text(include_str!("../../../prompts/conversation/agent-stopped.md"));
pub const NOTE: &str = "<agent_stopped>";
const TOLD: &str = "agent-stopped";

/// A side question ({id, text}) and, back to the app, its answer ({id, text, error}).
pub const ASIDE: &str = "relay/aside";
/// The asides under way: `asked` until their copy of the thread is there, by the request that makes it, then `open` by
/// that thread, with what it said last.
#[derive(Default)]
struct Asides { asked: HashMap<String, (Value, Value)>, open: HashMap<String, (Value, String)> }
impl Asides {
    /// The request that copies `thread` for an aside: ephemeral, without a tool of any kind (codex's own, `mcp`, the web).
    fn ask(&mut self, m: &Value, thread: &str, cfg: &Value, mcp: &[String], model: Option<&str>) -> Value {
        let mut cfg = cfg.clone();
        for (k, v) in [("sandbox", "read-only"), ("approval", "never"), ("effort", "low")] { cfg[k] = v.into(); }
        if let Some(m) = model { cfg["model"] = m.into(); }
        let mut p = thread_params(&cfg, mcp, false, &Value::Null);
        p["config"]["features"] = crate::APPS.iter().chain(&crate::SHELL).chain(&["plugins"]).map(|f| (f.to_string(), json!(false))).collect::<Map<_, _>>().into();
        p["config"]["mcp_servers"] = off(mcp);
        p["config"]["web_search"] = "disabled".into();
        p["ephemeral"] = true.into();
        let id = format!("aside:{}", m["params"]["id"].as_str().unwrap_or(""));
        self.asked.insert(id.clone(), (m["params"].clone(), p.clone()));
        p["threadId"] = thread.into();
        p["excludeTurns"] = true.into();
        json!({"id": id, "method": "thread/fork", "params": p})
    }
    /// A message from codex: None when it is not an aside's, else what to send codex and the app for it.
    fn take(&mut self, m: &Value) -> Option<(Option<Value>, Option<Value>)> {
        let answer = |id: &Value, text: &str, error: bool| Some(json!({"method": ASIDE, "params": {"id": id, "text": text, "error": error}}));
        if let Some(id) = m["id"].as_str().filter(|_| m.get("method").is_none()) {
            if id == "aside-done" { return Some((None, None)); }
            if let Some(id) = id.strip_prefix("turn:aside:") {
                let Some(why) = m["error"]["message"].as_str() else { return Some((None, None)) };
                self.open.retain(|_, (q, _)| q != id);
                return Some((None, answer(&json!(id), why, true)));
            }
            let (q, start) = self.asked.remove(id)?;
            let Some(t) = m["result"]["thread"]["id"].as_str() else {
                let why = m["error"]["message"].as_str().unwrap_or("");
                // nothing said in the conversation yet: a thread of its own answers
                if why.starts_with("no rollout found") && !start.is_null() {
                    self.asked.insert(id.into(), (q, Value::Null));
                    return Some((Some(json!({"id": id, "method": "thread/start", "params": start})), None));
                }
                return Some((None, answer(&q["id"], why, true)));
            };
            self.open.insert(t.into(), (q["id"].clone(), String::new()));
            return Some((Some(json!({"id": format!("turn:{id}"), "method": "turn/start", "params": {"threadId": t, "input": [{"type": "text", "text": q["text"], "text_elements": []}]}})), None));
        }
        let p = &m["params"];
        // a copy announces itself before the answer that names it
        if m["method"] == "thread/started" && p["thread"]["ephemeral"] == true { return Some((None, None)); }
        let t = p["threadId"].as_str().filter(|t| self.open.contains_key(*t))?;
        if m.get("id").is_some() { return Some((Some(json!({"id": m["id"], "error": {"code": -32601, "message": "not in a side question"}})), None)); }
        if m["method"] == "item/completed" && p["item"]["type"] == "agentMessage" { self.open.get_mut(t)?.1 = p["item"]["text"].as_str().unwrap_or("").into(); }
        if m["method"] != "turn/completed" { return Some((None, None)); }
        let (id, text) = self.open.remove(t)?;
        let failed = p["turn"]["error"]["message"].as_str();
        Some((Some(json!({"id": "aside-done", "method": "thread/unsubscribe", "params": {"threadId": t}})), answer(&id, failed.unwrap_or(&text), failed.is_some() || text.is_empty())))
    }
}
/// These MCP servers switched off, as codex config.
fn off(mcp: &[String]) -> Value { mcp.iter().map(|n| (n.clone(), json!({"enabled": false}))).collect::<Map<_, _>>().into() }

/// The subagents at work, to the app: {tasks: [agent_core::Task]}, the whole set after each change.
pub const TASKS: &str = "relay/tasks";
/// What a line of codex leaves out and whoever reads it by itself needs (app_server.rs `standing`), put on it here.
#[derive(Default)]
struct Notes { changes: HashMap<String, Value>, said: String }
impl Notes {
    /// On `m`, a message of codex; `main` is the conversation's thread. True when it changed: `beside` for a turn or a message
    /// of a subagent's thread, `changes` for the approval of a file change, `said` for the end of the conversation's turn.
    fn put(&mut self, m: &mut Value, main: &str) -> bool {
        let Some(method) = m["method"].as_str().map(String::from) else { return false };
        let p = &mut m["params"];
        let own = p["threadId"].as_str().is_none_or(|t| t == main);
        match method.as_str() {
            "item/started" if p["item"]["type"] == "fileChange" => { self.changes.insert(text(&p["item"], "id").unwrap_or_default(), p["item"]["changes"].clone()); }
            "item/fileChange/patchUpdated" => { self.changes.insert(text(p, "itemId").unwrap_or_default(), p["changes"].clone()); }
            "item/fileChange/requestApproval" => { p["changes"] = self.changes.get(p["itemId"].as_str().unwrap_or("")).cloned().unwrap_or_default(); return true; }
            "item/completed" => {
                self.changes.remove(p["item"]["id"].as_str().unwrap_or(""));
                if own && p["item"]["type"] == "agentMessage" { self.said = text(&p["item"], "text").unwrap_or_default(); }
            }
            "turn/started" | "turn/completed" | "item/started" if !own => { p["beside"] = true.into(); return true; }
            "turn/completed" => { p["said"] = std::mem::take(&mut self.said).into(); return true; }
            _ => {}
        }
        false
    }
}
/// [`TASKS`] of the threads with a turn running besides `main`, each by the name in `agents`.
fn at_work(turns: &BTreeMap<String, String>, agents: &HashMap<String, (String, String)>, main: &str) -> Value {
    let tasks: Vec<Task> = turns.keys().filter(|t| *t != main).map(|t| Task { id: t.clone(), kind: "local_agent".into(),
        description: agents.get(t).map(|a| crate::rollout::agent_name(&a.1)).unwrap_or_default(), ..Default::default() }).collect();
    json!({"method": TASKS, "params": {"tasks": tasks}})
}

const EOF: i32 = i32::MIN; // codex ended during the handshake

// what a fenced conversation's profile keeps read-only in the workspace: the agents' config and instructions.
// `.claude` covers the folder it links to (codex resolves the link). `.codex`, `.agents` and `.git` are what
// `:workspace` itself keeps, which a profile's own `:project_roots` table replaces, so they are listed again.
// Nested instruction files are not listed: they are notes that sync, which any member can write anyway.
const READ_ONLY: [&str; 9] = [".claude", "CLAUDE.md", "CLAUDE.local.md", "AGENTS.md", "AGENTS.override.md", ".relay", ".codex", ".agents", ".git"];
// and a main vault's: what `:workspace` keeps, and `.relay`, which holds what agents may do (`actions` in config.json)
const KEPT: [&str; 4] = [".relay", ".codex", ".agents", ".git"];
fn read_only(names: &[&str]) -> Value { names.iter().map(|p| (p.to_string(), json!("read"))).collect::<Map<_, _>>().into() }
const PROFILE: &str = "relay-workspace";
/// What a fenced conversation's commands may still read outside the workspace: everything else is `none` (`:root`),
/// so a note cannot have Codex read a file of yours and write it into a note that syncs. Measured with codex-cli 0.163
/// (`codex sandbox`, then a real thread): without one of these `zsh -lc`, git or a here-document fails.
/// - `:minimal`: macOS's own system folders (dyld, /bin, /usr, /System, /dev, /etc and the like), without which no
///   program starts.
/// - `/opt/homebrew`: the Homebrew programs, as Relay's guard lets them through (policy.rs, `SYSTEM`). Not its `var`,
///   where the databases and logs of Homebrew services live.
/// - `~/.gitconfig` and the files `config`, `ignore` and `attributes` of `~/.config/git`: git stops with "unable to
///   access" when it cannot read its global config. Not that folder whole, git's credential store can be in it.
/// `:tmpdir` (the user's `$TMPDIR`) stays writable as in `:workspace`: here-documents and xcrun need it. `/tmp` does not.
/// The workspace itself is the project root. Codex itself is not in the sandbox: it reads `~/.codex` (login, sessions)
/// as before, its commands do not. A workspace conversation gets no project repos, so none are listed.
///
/// On Windows (`windows`), from codex-cli 0.163's source, not measured on a Windows machine: `:minimal` is
/// `C:\Windows`, `C:\Program Files`, `C:\Program Files (x86)` and `C:\ProgramData` there, which holds its shell
/// (PowerShell, else cmd) and Git for Windows, so Homebrew has no counterpart. Git's global config is the same files
/// under the profile folder (`%USERPROFILE%\.gitconfig`, `.config\git`). Which folder `:tmpdir` is there is not
/// checked.
// ponytail: codex's elevated Windows sandbox refuses a profile without `:root` read ("requires effective `:root` read
// access"), so a workspace's commands fail there rather than read outside. `:root` read is the way if that is wanted
fn readable(home: &str, windows: bool) -> Map<String, Value> {
    let (sep, abs) = if windows {
        ('\\', home.as_bytes().get(1) == Some(&b':') || home.starts_with("\\\\"))
    } else { ('/', home.starts_with('/')) };
    let home = home.trim_end_matches(['/', '\\']);
    let mut fs = Map::new();
    for (p, a) in [(":root", "none"), (":slash_tmp", "none"), (":minimal", "read")] { fs.insert(p.into(), a.into()); }
    if !windows { for (p, a) in [("/opt/homebrew", "read"), ("/opt/homebrew/var", "none")] { fs.insert(p.into(), a.into()); } }
    if abs { for x in [".gitconfig", ".config/git/config", ".config/git/ignore", ".config/git/attributes"] { fs.insert(format!("{home}{sep}{}", x.replace('/', &sep.to_string())), "read".into()); } }
    fs
}
/// Relay's permission profile as codex config: a sandbox that reads the project and `readable`, and writes the project
/// (READ_ONLY aside) when `write`.
pub fn profile(home: &str, write: bool) -> Map<String, Value> {
    let mut fs = readable(home, cfg!(windows));
    let (base, roots) = if write { (":workspace", read_only(&READ_ONLY)) } else { (":read-only", json!("read")) };
    fs.insert(":project_roots".into(), roots);
    Map::from_iter([("default_permissions".into(), PROFILE.into()), ("permissions".into(), json!({PROFILE: {"extends": base, "filesystem": fs}}))])
}
/// zsh puts a here-document in `$TMPPREFIX*`, by default in /tmp, which the profile closes: in the temp folder it opens.
pub fn here_docs(cmd: &mut Command) { cmd.env("TMPPREFIX", std::env::temp_dir().join("zsh")); }
// the first codex-cli this ran against with permission profiles (docs/workspaces.md › Trust)
const MIN_FENCED: (u32, u32) = (0, 163);

/// The app's socket (`sock`, for `relay` actions) in a main-vault conversation's `workspace-write` sandbox, which
/// otherwise refuses it ("Operation not permitted"), so every action needed an approval. The profile is `:workspace`
/// plus that one Unix socket, less `.relay` (KEPT). Measured with codex-cli 0.177 on macOS (`codex sandbox`, then app-server threads):
/// `network.enabled` with the `network_proxy` feature lets a command reach the listed socket and Codex's own proxy,
/// which refuses every host since none is listed; another socket, loopback and the internet stay closed. Without the
/// feature `network.enabled` is the whole network, so both go in the thread's config and an older codex keeps the
/// plain sandbox. A command run outside the sandbox (approved) gets no proxy and the whole network, as before.
const SOCKET_PROFILE: &str = "relay-socket";
const MIN_SOCKET: (u32, u32) = (0, 177);
// codex's own permission text says "Network access is enabled" for a profile with network on
const SOCKET_NOTE: &str = "In the sandbox the network reaches only Relay's socket (for `relay`): a command that needs the internet fails there, so run it with `require_escalated` straight away.";

/// What a worker's sandbox opens for a git worktree outside the vault, so it can edit and commit there: the worktree and,
/// of the checkout's `.git`, the objects, refs, logs and this worktree's own folder. Not what decides what git runs or
/// where it looks (hooks, config, the pointers between the two), since you and Relay run git there outside the sandbox,
/// and not the checkout itself. Measured with codex-cli 0.179 (`codex sandbox`): the commit works, each of the rest is refused.
fn worktree_rules(dir: &str) -> Map<String, Value> {
    let at = |p: PathBuf, a: &str| (p.to_string_lossy().into_owned(), Value::from(a));
    let tree = Path::new(dir);
    let mut fs: Map<String, Value> = std::iter::once(at(tree.into(), "write")).chain([".git", ".relay", ".codex", ".agents"].map(|p| at(tree.join(p), "read"))).collect();
    // `<checkout>/.git/worktrees/<name>`, from the worktree's `.git` file
    let own = std::fs::read_to_string(tree.join(".git")).ok().and_then(|s| Some(tree.join(s.trim().strip_prefix("gitdir: ")?))).and_then(|p| p.canonicalize().ok());
    let Some((own, git)) = own.as_deref().and_then(|p| Some((p, p.parent().filter(|w| w.ends_with("worktrees"))?.parent()?))) else { return fs };
    fs.extend(["objects", "refs", "logs"].map(|p| at(git.join(p), "write")));
    fs.insert(own.to_string_lossy().into_owned(), "write".into());
    fs.extend(["commondir", "gitdir", "config.worktree"].map(|p| at(own.join(p), "read")));
    fs
}

/// Every file of a change (`changes` of a fileChange item) is in one of `roots`, by its real path, and none is what
/// READ_ONLY names: a change that Accept edits lets through. Codex, asked to ask, asks for edits too, and applies an accepted one
/// outside its sandbox.
fn within(changes: &Value, cwd: &Path, roots: &[PathBuf]) -> bool {
    let ok = |p: &str| {
        let p = cwd.join(p);
        let mut at = p.as_path();
        // a new file: by the folder it goes in, and a link to nowhere is no new file
        while at.symlink_metadata().is_err() { match at.parent() { Some(up) => at = up, None => return false } }
        let (Ok(real), Ok(rest)) = (at.canonicalize(), p.strip_prefix(at)) else { return false };
        let real = real.join(rest);
        let plain = |c: std::path::Component| matches!(c, std::path::Component::Normal(n) if !READ_ONLY.iter().any(|r| n.eq_ignore_ascii_case(r)));
        rest.components().all(plain) && roots.iter().any(|r| real.strip_prefix(r).is_ok_and(|x| x.components().next().is_some() && x.components().all(plain)))
    };
    changes.as_array().is_some_and(|c| !c.is_empty() && c.iter().all(|c| c["path"].as_str().is_some_and(ok)
        && match &c["kind"]["move_path"] { Value::Null => true, m => m.as_str().is_some_and(ok) }))
}

/// From initialize's `userAgent` ("relay/0.163.0 (Mac OS ...) ..."): a codex of at least `min` (major, minor).
fn at_least(user_agent: &str, min: (u32, u32)) -> bool {
    let v = user_agent.split_once('/').map(|(_, r)| r).unwrap_or("").split([' ', '-', '+']).next().unwrap_or("");
    let mut n = v.split('.').map(|p| p.parse::<u32>().ok());
    match (n.next().flatten(), n.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor) >= min,
        _ => false,
    }
}

/// The socket to open: a main-vault conversation in `workspace-write` that has one (lib.rs leaves it out for a guest).
fn socket(cfg: &Value) -> Option<String> {
    text(cfg, "sock").filter(|_| cfg["fenced"] != true && text(cfg, "sandbox").is_none_or(|s| s == "workspace-write"))
}
/// The user's codex config (config/read) has nothing a profile would drop or that would open more: their own
/// `[sandbox_workspace_write]` (extra writable roots, network), a profile of their own, or the proxy switched off.
fn plain_sandbox(c: &Value) -> bool {
    c["sandbox_workspace_write"].is_null() && c["default_permissions"].is_null() && c["permissions"].is_null() && c["features"]["network_proxy"] != false
}

/// thread/start (and thread/resume) params. Fenced (a workspace): approvals to the app (Relay's guard and the cards),
/// never to codex's own auto review. Its MCP servers (`mcp`, from config/read), plugins and apps are off, as Claude
/// Code runs there with `--strict-mcp-config`. And the sandbox becomes Relay's permission profile: `workspace-write` the
/// same sandbox with READ_ONLY kept and none of the user's own extra writable roots, `read-only` the same read-only one,
/// both reading only the workspace and `readable` outside it. `open_socket`: a main vault's `workspace-write` becomes
/// SOCKET_PROFILE (the handshake checked the codex and the user's config).
/// A worker's worktrees (`trees`) are open in that profile ([`worktree_rules`]); in the plain sandbox they are writable roots
/// next to the user's own (`roots`, from config/read), where codex keeps `.git` closed and a commit asks.
fn thread_params(cfg: &Value, mcp: &[String], open_socket: bool, roots: &Value) -> Value {
    let sandbox = text(cfg, "sandbox").unwrap_or("workspace-write".into());
    let mut opts = json!({"cwd": cfg["cwd"], "approvalPolicy": text(cfg, "approval").unwrap_or("on-request".into()), "sandbox": sandbox});
    let trees: Vec<&str> = cfg["trees"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut config = Map::new();
    if let Some(m) = text(cfg, "model") { opts["model"] = m.into(); }
    if let Some(e) = text(cfg, "effort") { config.insert("model_reasoning_effort".into(), e.into()); }
    if let Some(i) = text(cfg, "instructions") { opts["developerInstructions"] = i.into(); }
    // who answers an approval request: codex's own reviewer or the user (lib.rs REVIEWER); unset, codex's config decides
    if let Some(r) = text(cfg, "reviewer") { opts["approvalsReviewer"] = r.into(); }
    if cfg["fenced"] == true {
        opts["approvalsReviewer"] = "user".into();
        config.insert("features".into(), json!({"plugins": false, "apps": false}));
        config.insert("mcp_servers".into(), off(mcp));
        // codex takes a sandbox or a profile, not both: both modes a workspace allows become Relay's profile
        opts.as_object_mut().unwrap().remove("sandbox");
        config.extend(profile(cfg["home"].as_str().unwrap_or(""), sandbox == "workspace-write"));
    } else if let Some(sock) = socket(cfg).filter(|_| open_socket) {
        opts.as_object_mut().unwrap().remove("sandbox");
        config.insert("features".into(), json!({"network_proxy": true}));
        config.insert("default_permissions".into(), SOCKET_PROFILE.into());
        let mut fs = Map::from_iter([(":project_roots".to_string(), read_only(&KEPT))]);
        for t in trees { fs.extend(worktree_rules(t)); }
        config.insert("permissions".into(), json!({SOCKET_PROFILE: {"extends": ":workspace", "filesystem": fs, "network": {"enabled": true, "unix_sockets": {sock: "allow"}}}}));
        opts["developerInstructions"] = match text(cfg, "instructions") { Some(i) => format!("{i}\n\n{SOCKET_NOTE}"), None => SOCKET_NOTE.into() }.into();
    } else if sandbox == "workspace-write" && !trees.is_empty() {
        let roots: Vec<&Value> = roots.as_array().into_iter().flatten().chain(cfg["trees"].as_array().unwrap()).collect();
        config.insert("sandbox_workspace_write.writable_roots".into(), json!(roots));
    }
    if !config.is_empty() { opts["config"] = config.into(); }
    opts
}

/// The app's MCP servers (`Grants::servers`) as codex's dynamic tools, a namespace each. Codex takes them only when a
/// thread starts and keeps them with it, so a resume or a fork has the ones it started with.
fn dynamic_tools(servers: &Value) -> Value {
    servers.as_array().into_iter().flatten().map(|s| {
        let tools: Vec<Value> = s["tools"].as_array().into_iter().flatten()
            .map(|t| json!({"type": "function", "name": t["name"], "description": t["description"], "inputSchema": t["inputSchema"]})).collect();
        json!({"type": "namespace", "name": s["name"], "description": s["instructions"], "tools": tools})
    }).collect()
}

/// Slash UI commands become protocol operations, skills become explicit skill input items.
fn prepare_turn(message: &Value, skills: &HashMap<String, Value>) -> Result<Value, String> {
    let mut message = message.clone();
    let empty = vec![];
    let inputs = message["params"]["input"].as_array().unwrap_or(&empty);
    let Some(first) = inputs.iter().find(|i| i["type"] == "text") else { return Ok(message) };
    let t = first["text"].as_str().unwrap_or("").to_string();
    if !t.starts_with('/') { return Ok(message); }
    let (command, args) = match t.split_once(char::is_whitespace) { Some((c, a)) => (c, a.trim_start()), None => (t.as_str(), "") };
    if command == "/compact" || command == "/review" {
        if inputs.iter().any(|i| i["type"] != "text") { return Err("This command does not accept attachments".into()); }
        if command == "/compact" && !args.is_empty() { return Err("/compact does not accept arguments".into()); }
        let mut params = Map::new();
        params.insert("threadId".into(), message["params"]["threadId"].clone());
        let mut method = "thread/compact/start";
        if command == "/review" {
            method = "review/start";
            params.insert("delivery".into(), "inline".into());
            params.insert("target".into(), if args.is_empty() { json!({"type": "uncommittedChanges"}) } else { json!({"type": "custom", "instructions": args}) });
        }
        return Ok(json!({"id": message["id"], "method": method, "params": params}));
    }
    if let Some(name) = command.strip_prefix("/skill:") {
        let skill = skills.get(name).ok_or_else(|| format!("Skill is unavailable or disabled: {name}"))?;
        let inputs = message["params"]["input"].as_array_mut().unwrap();
        let first = inputs.iter_mut().find(|i| i["type"] == "text").unwrap();
        first["text"] = format!("${name}{}", if args.is_empty() { String::new() } else { format!(" {args}") }).into();
        first.as_object_mut().unwrap().remove("text_elements");
        inputs.push(json!({"type": "skill", "name": name, "path": skill["path"]}));
    }
    Ok(message)
}

/// The enabled skills of a `skills/list` result by name, the first of a name winning.
fn skill_map(result: &Value) -> HashMap<String, Value> {
    let mut skills = HashMap::new();
    for skill in result["data"].as_array().into_iter().flatten().flat_map(|g| g["skills"].as_array().into_iter().flatten()) {
        if skill["enabled"].as_bool().unwrap_or(true) && skill["path"].as_str().is_some_and(|p| !p.is_empty()) {
            skills.entry(skill["name"].as_str().unwrap_or("").to_string()).or_insert_with(|| skill.clone());
        }
    }
    skills
}

/// The bridge on `input`/`out`; `gone(code)` is called (from a thread) when codex ends by itself, the process exit in
/// the app. Returns the exit code.
pub fn run<W: Write + Send + 'static>(bin: &str, cfg: &Value, input: impl BufRead, out: W, gone: fn(i32)) -> i32 {
    let mut cmd = Command::new(bin);
    cmd.arg("app-server").stdin(Stdio::piped()).stdout(Stdio::piped());
    if cfg["fenced"] == true { here_docs(&mut cmd); }
    let Some((_kept, mut codex)) = bridge::spawn(&mut cmd) else { return 1 };
    let pid = codex.id();
    let cin = In::new(codex.stdin.take().unwrap());
    let mut cout = BufReader::new(codex.stdout.take().unwrap());
    let out = Out::new(out);
    // the answer to request `rid`, what comes before it passed on
    let until = |cout: &mut BufReader<_>, rid: i64| bridge::answer(cout, rid, &out).ok_or(EOF);
    let hs = (|| -> Result<(String, HashMap<String, Value>, Option<String>, Vec<String>), i32> {
        let io = |_| 0;
        cin.send(&json!({"id": 0, "method": "initialize", "params": {"clientInfo": {"name": "relay", "title": "Relay", "version": "0.1.0"},
            "capabilities": cfg["servers"].is_array().then(|| json!({"experimentalApi": true}))}})).map_err(io)?;
        let init = until(&mut cout, 0)?;
        cin.send(&json!({"method": "initialized"})).map_err(io)?;
        let ua = init["result"]["userAgent"].as_str().unwrap_or("");
        let fenced = cfg["fenced"] == true;
        let mut open_socket = socket(cfg).is_some() && at_least(ua, MIN_SOCKET);
        // an older codex ignores the profile and would fall back to the user's own sandbox_mode: refuse instead
        if fenced && !at_least(ua, MIN_FENCED) {
            out.json(&json!({"id": 2, "error": {"message": format!("Codex {}.{} or newer is needed in a workspace", MIN_FENCED.0, MIN_FENCED.1)}}));
            agent_core::terminate(pid);
            return Err(1);
        }
        // the config codex gives this folder (the user's, and a project layer's)
        cin.send(&json!({"id": 4, "method": "config/read", "params": {"cwd": cfg["cwd"]}})).map_err(io)?;
        let c = until(&mut cout, 4)?;
        if fenced && c.get("error").is_some() { out.json(&json!({"id": 2, "error": c["error"]})); agent_core::terminate(pid); return Err(1); }
        // its MCP servers, to switch off: fenced, and in a side question
        let mcp: Vec<String> = c["result"]["config"]["mcp_servers"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
        // unreadable, or settings of the user's own: the plain sandbox, where an action asks as before
        open_socket = open_socket && c.get("error").is_none() && plain_sandbox(&c["result"]["config"]);
        let opts = thread_params(cfg, &mcp, open_socket, &c["result"]["config"]["sandbox_workspace_write"]["writable_roots"]);
        let mut r = None;
        if let Some(id) = text(cfg, "resume") {
            let mut p = opts.clone();
            p["threadId"] = id.into();
            cin.send(&json!({"id": 1, "method": "thread/resume", "params": p})).map_err(io)?;
            r = Some(until(&mut cout, 1)?);
        }
        if let Some(id) = text(cfg, "fork").filter(|_| r.is_none()) {
            let mut p = opts.clone();
            p["threadId"] = id.into();
            p["excludeTurns"] = true.into(); // the copy's history is read from its rollout, not this response
            cin.send(&json!({"id": 5, "method": "thread/fork", "params": p})).map_err(io)?;
            r = Some(until(&mut cout, 5)?);
        }
        if r.as_ref().is_none_or(|r| r.get("error").is_some()) { // nothing to resume or fork, or codex no longer has it: a new thread
            let mut p = opts;
            if cfg["servers"].is_array() { p["dynamicTools"] = dynamic_tools(&cfg["servers"]); }
            cin.send(&json!({"id": 2, "method": "thread/start", "params": p})).map_err(io)?;
            r = Some(until(&mut cout, 2)?);
        }
        let r = r.unwrap();
        out.json(&r); // the Rust side reads the thread id (or the error) from it
        let Some(thread) = r["result"]["thread"]["id"].as_str().filter(|s| !s.is_empty()).map(String::from) else {
            agent_core::terminate(pid);
            return Err(1);
        };
        let cwd = cfg["cwd"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
        cin.send(&json!({"id": 3, "method": "skills/list", "params": {"cwds": [cwd], "forceReload": true}})).map_err(io)?;
        let skills = skill_map(&until(&mut cout, 3)?["result"]);
        // the CLI's own model, for a switch back to it: what the thread resolved to when started without one
        let default = match text(cfg, "model") {
            None => r["result"]["model"].as_str().map(String::from),
            Some(_) => {
                cin.send(&json!({"id": 6, "method": "model/list", "params": {}})).map_err(io)?;
                let list = until(&mut cout, 6)?;
                list["result"]["data"].as_array().into_iter().flatten().find(|m| m["isDefault"] == true).and_then(|m| text(m, "model"))
            }
        };
        Ok((thread, skills, default, mcp))
    })();
    let (thread, skills, default, mcp) = match hs { Ok(h) => h, Err(EOF) => return exit_code(&mut codex), Err(c) => return c };
    let skills = Arc::new(Mutex::new(skills));

    // the turn running in each thread (the conversation's, its subagents'), for turn/interrupt
    let turns: Arc<Mutex<BTreeMap<String, String>>> = Arc::default();
    // each subagent's thread: the one that started it, and its name there
    let agents: Arc<Mutex<HashMap<String, (String, String)>>> = Arc::default();
    let asides: Arc<Mutex<Asides>> = Arc::default();
    let pump = {
        // the thread may know tools it was given earlier and is not now (mail switched off)
        let mine: Vec<String> = cfg["servers"].as_array().into_iter().flatten().filter_map(|s| text(s, "name")).collect();
        // Accept edits: the folders a change may be in without asking
        let cwd = PathBuf::from(cfg["cwd"].as_str().unwrap_or(""));
        let editable: Vec<PathBuf> = if cfg["accept_edits"] == true { cfg["trees"].as_array().into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).chain([cwd.clone()]).filter_map(|p| p.canonicalize().ok()).collect() } else { vec![] };
        let mut notes = Notes::default();
        let home = crate::codex_home(cfg["home"].as_str().unwrap_or("")).to_string_lossy().into_owned();
        let (cin, out, turns, agents, skills, asides, main) = (cin.clone(), out.clone(), turns.clone(), agents.clone(), skills.clone(), asides.clone(), thread.clone());
        std::thread::spawn(move || {
            let mut line = String::new();
            while read_line(&mut cout, &mut line) {
                let mut m = serde_json::from_str::<Value>(&line);
                // which login the limits are of
                if let Some(m) = m.as_mut().ok().filter(|m| m["method"] == "account/rateLimits/updated") { m["params"]["home"] = home.clone().into(); line = m.to_string(); }
                if let Some((send, tell)) = m.as_ref().ok().and_then(|m| asides.lock().unwrap().take(m)) {
                    if let Some(s) = send { let _ = cin.send(&s); }
                    if let Some(t) = tell { out.json(&t); }
                    continue;
                }
                if let Some(m) = m.as_mut().ok() { if notes.put(m, &main) { line = m.to_string(); } }
                if let Some(m) = m.as_ref().ok().filter(|m| m["method"] == "item/fileChange/requestApproval") {
                    if m["params"]["grantRoot"].is_null() && within(&m["params"]["changes"], &cwd, &editable) {
                        let _ = cin.send(&json!({"id": m["id"], "result": {"decision": "accept"}}));
                        continue;
                    }
                }
                if let Some(m) = m.as_ref().ok().filter(|m| m.get("id").is_some() && m["method"].as_str().is_some_and(|x| !ASKS.contains(&x))) {
                    if m["method"] != "item/tool/call" || !mine.iter().any(|s| m["params"]["namespace"] == **s) {
                        let _ = cin.send(&json!({"id": m["id"], "error": {"code": -32601, "message": "not supported by Relay"}}));
                        continue;
                    }
                }
                if m.as_ref().is_ok_and(|m| m["id"] == TOLD) { continue; } // the turn may have ended just before: nobody to tell
                out.line(&line);
                let Ok(m) = m else { continue };
                match m["method"].as_str() {
                    Some("turn/started") => { turns.lock().unwrap().insert(text(&m["params"], "threadId").unwrap_or(main.clone()), text(&m["params"]["turn"], "id").unwrap_or_default()); }
                    Some("turn/completed") => { turns.lock().unwrap().remove(&text(&m["params"], "threadId").unwrap_or(main.clone())); }
                    Some("item/started") if m["params"]["item"]["type"] == "subAgentActivity" => {
                        let it = &m["params"]["item"];
                        if let (Some(id), Some(name), Some(by)) = (text(it, "agentThreadId"), text(it, "agentPath"), text(&m["params"], "threadId")) { agents.lock().unwrap().entry(id).or_insert((by, name)); }
                    }
                    _ => {}
                }
                if matches!(m["method"].as_str(), Some("turn/started" | "turn/completed")) && m["params"]["beside"] == true { out.json(&at_work(&turns.lock().unwrap(), &agents.lock().unwrap(), &main)); }
                if m["id"] == crate::app_server::RELOAD && m["result"].is_object() { *skills.lock().unwrap() = skill_map(&m["result"]); }
            }
            let code = exit_code(&mut codex);
            gone(code); // codex is gone: so is the conversation's process
            code
        })
    };
    let mut n = 10;
    let mut model = text(cfg, "model");
    for line in input.lines() {
        let Ok(line) = line else { break };
        let Ok(mut m) = serde_json::from_str::<Value>(&line) else { continue };
        if !m.is_object() { continue; }
        if m["method"] == SET_MODEL {
            // shortcut: "" with no default known (model/list failed) sends none, so codex keeps the last one; a restart resets it
            model = text(&m["params"], "model").or_else(|| default.clone());
            continue;
        }
        if m["method"] == ASIDE {
            let ask = asides.lock().unwrap().ask(&m, &thread, cfg, &mcp, model.as_deref());
            if cin.send(&ask).is_err() { break; }
            continue;
        }
        if m["method"] == "turn/interrupt" {
            let of = text(&m["params"], "threadId").unwrap_or(thread.clone());
            let Some(t) = turns.lock().unwrap().get(&of).cloned() else { continue }; // no turn runs: nothing to stop
            m["params"]["turnId"] = t.into();
            // codex doesn't tell the turn that started a subagent, which then waits for it until its wait times out
            if let Some((by, name)) = agents.lock().unwrap().get(&of) {
                if let Some(t) = turns.lock().unwrap().get(by) {
                    let note = format!("{NOTE}{}</agent_stopped>", agent_core::prompt::fill(STOPPED, &[("agent", name)]));
                    let _ = cin.send(&json!({"id": TOLD, "method": "turn/steer", "params": {"threadId": by, "expectedTurnId": t, "input": [{"type": "text", "text": note}]}}));
                }
            }
        }
        if m["method"].is_string() && m["params"].is_object() {
            if m["params"]["threadId"] == "" { m["params"]["threadId"] = thread.clone().into(); }
            n += 1;
            if m.get("id").is_none() { m["id"] = n.into(); }
            if m["method"] == "turn/start" {
                for (k, v) in [("model", model.clone()), ("effort", text(cfg, "effort"))] {
                    if let Some(v) = v { m["params"].as_object_mut().unwrap().entry(k).or_insert(v.into()); }
                }
            }
        }
        let m = if m["method"] == "turn/start" {
            match prepare_turn(&m, &skills.lock().unwrap()) {
                Ok(p) => p,
                Err(e) => { out.json(&json!({"id": m["id"], "error": {"message": e}})); continue; }
            }
        } else { m };
        if cin.send(&m).is_err() { break; }
    }
    agent_core::terminate(pid);
    pump.join().unwrap_or(1)
}

/// Codex's lines as the bridge passes them on, for the tests; the first thread named is the conversation's.
#[cfg(test)]
pub fn noted(lines: &str) -> Vec<Value> {
    let mut all: Vec<Value> = lines.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let main = all.iter().find_map(|m| text(&m["result"]["thread"], "id").or_else(|| text(&m["params"], "threadId"))).unwrap();
    let mut notes = Notes::default();
    for m in &mut all { notes.put(m, &main); }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepare(text: &str, extra: Vec<Value>) -> Result<Value, String> {
        let mut input = vec![json!({"type": "text", "text": text})];
        input.extend(extra);
        let skills = HashMap::from([("writer".to_string(), json!({"name": "writer", "path": "/skills/writer/SKILL.md"}))]);
        prepare_turn(&json!({"id": 11, "method": "turn/start", "params": {"threadId": "t", "model": "m", "effort": "high", "input": input}}), &skills)
    }

    #[test]
    fn compact_and_review_leave_no_turn_only_fields() {
        assert_eq!(prepare("/compact", vec![]).unwrap(), json!({"id": 11, "method": "thread/compact/start", "params": {"threadId": "t"}}));
        assert_eq!(prepare("/review", vec![]).unwrap()["params"]["target"], json!({"type": "uncommittedChanges"}));
        assert_eq!(prepare("/review focus on errors", vec![]).unwrap()["params"]["target"], json!({"type": "custom", "instructions": "focus on errors"}));
        assert!(prepare("/compact instructions", vec![]).is_err());
        assert!(prepare("/compact", vec![json!({"type": "image", "url": "data:x"})]).is_err());
    }

    #[test]
    fn skill_invocation_is_explicit_and_keeps_arguments_and_attachments() {
        let image = json!({"type": "image", "url": "data:x"});
        let r = prepare("/skill:writer rewrite this\nwith examples", vec![image.clone()]).unwrap();
        assert_eq!(r["params"]["input"], json!([{"type": "text", "text": "$writer rewrite this\nwith examples"}, image, {"type": "skill", "name": "writer", "path": "/skills/writer/SKILL.md"}]));
        assert_eq!(r["params"]["model"], "m");
        assert!(prepare("/skill:removed", vec![]).is_err());
        assert_eq!(prepare("ordinary /text", vec![]).unwrap()["params"]["input"][0]["text"], "ordinary /text");
    }

    #[test]
    fn main_vault_threads_keep_the_chosen_sandbox_and_codexs_own_mcp() {
        let cfg = json!({"cwd": "/v", "model": "m", "effort": "high", "sandbox": "workspace-write", "approval": "on-request", "fenced": false, "instructions": "i"});
        assert_eq!(thread_params(&cfg, &["mine".into()], false, &Value::Null), json!({"cwd": "/v", "approvalPolicy": "on-request", "sandbox": "workspace-write", "model": "m", "developerInstructions": "i", "config": {"model_reasoning_effort": "high"}}));
        assert!(thread_params(&json!({"cwd": "/v"}), &[], false, &Value::Null).get("config").is_none());
        assert!(thread_params(&json!({"cwd": "/v"}), &[], false, &Value::Null).get("approvalsReviewer").is_none());
        assert_eq!(thread_params(&json!({"cwd": "/v", "reviewer": "auto_review"}), &[], false, &Value::Null)["approvalsReviewer"], "auto_review");
        // a workspace: the user, whatever was asked for
        assert_eq!(thread_params(&json!({"cwd": "/w", "reviewer": "auto_review", "fenced": true}), &[], false, &Value::Null)["approvalsReviewer"], "user");
    }

    #[test]
    fn a_workspace_thread_gets_relays_profile_and_no_mcp_servers() {
        let cfg = json!({"cwd": "/w", "home": "/me/", "sandbox": "workspace-write", "approval": "on-request", "fenced": true});
        let p = thread_params(&cfg, &["node_repl".into(), "fake".into()], false, &Value::Null);
        assert!(p.get("sandbox").is_none()); // a profile, not a sandbox mode: codex refuses both
        assert_eq!(p["approvalsReviewer"], "user");
        assert_eq!(p["config"]["default_permissions"], PROFILE);
        // nothing outside the workspace to read but the system's programs and git's config, the agents' files kept
        let outside = json!({":root": "none", ":slash_tmp": "none", ":minimal": "read", "/opt/homebrew": "read", "/opt/homebrew/var": "none",
            "/me/.gitconfig": "read", "/me/.config/git/config": "read", "/me/.config/git/ignore": "read", "/me/.config/git/attributes": "read"});
        let mut fs = outside.clone();
        fs[":project_roots"] = json!({".claude": "read", "CLAUDE.md": "read", "CLAUDE.local.md": "read", "AGENTS.md": "read", "AGENTS.override.md": "read", ".relay": "read", ".codex": "read", ".agents": "read", ".git": "read"});
        assert_eq!(p["config"]["permissions"], json!({"relay-workspace": {"extends": ":workspace", "filesystem": fs}}));
        assert_eq!(p["config"]["mcp_servers"], json!({"node_repl": {"enabled": false}, "fake": {"enabled": false}}));
        assert_eq!(p["config"]["features"], json!({"plugins": false, "apps": false}));
        // read-only stays read-only, with the same reads, still without MCP servers
        let p = thread_params(&json!({"cwd": "/w", "home": "/me", "sandbox": "read-only", "fenced": true}), &[], false, &Value::Null);
        let mut fs = outside;
        fs[":project_roots"] = json!("read");
        assert!(p.get("sandbox").is_none());
        assert_eq!(p["config"]["permissions"], json!({"relay-workspace": {"extends": ":read-only", "filesystem": fs}}));
        assert_eq!(p["config"]["mcp_servers"], json!({}));
        // no home known: no home path at all, rather than one at the disk's root
        let p = thread_params(&json!({"cwd": "/w", "fenced": true}), &[], false, &Value::Null);
        assert!(p["config"]["permissions"][PROFILE]["filesystem"].get("/.gitconfig").is_none());
    }

    #[test]
    fn a_windows_workspace_profile_reads_windows_paths() {
        let fs = readable(r"C:\Users\me\", true);
        assert_eq!(Value::Object(fs), json!({":root": "none", ":slash_tmp": "none", ":minimal": "read",
            r"C:\Users\me\.gitconfig": "read", r"C:\Users\me\.config\git\config": "read", r"C:\Users\me\.config\git\ignore": "read", r"C:\Users\me\.config\git\attributes": "read"}));
        assert!(readable(r"\\server\home\me", true).contains_key(r"\\server\home\me\.gitconfig"));
        // no home known, or a Mac path on Windows: no home path at all
        for h in ["", "/me", "me"] { assert_eq!(readable(h, true).len(), 3, "{h}"); }
        assert_eq!(readable("/me", false)["/me/.gitconfig"], "read");
    }
    #[test]
    fn only_a_codex_with_permission_profiles_runs_fenced() {
        let has_profiles = |ua| at_least(ua, MIN_FENCED);
        assert!(has_profiles("relay/0.163.0 (Mac OS 26.4.1; arm64) unknown (relay; 0.1.0)"));
        assert!(has_profiles("relay/0.170.2-alpha.1 (Linux)") && has_profiles("relay/1.0.0"));
        assert!(!has_profiles("relay/0.159.2 (Mac OS 26.1; arm64)"));
        assert!(!has_profiles("") && !has_profiles("relay") && !has_profiles("relay/x.y"));
        assert!(at_least("relay/0.177.4 (Mac OS 27.0; arm64)", MIN_SOCKET) && !at_least("relay/0.176.9", MIN_SOCKET));
    }

    #[test]
    fn a_main_vault_thread_reaches_only_the_apps_socket() {
        let cfg = json!({"cwd": "/v", "sandbox": "workspace-write", "approval": "on-request", "fenced": false, "instructions": "i", "sock": "/t/relay-agents/relay.sock"});
        let p = thread_params(&cfg, &[], true, &Value::Null);
        assert!(p.get("sandbox").is_none()); // a profile, not a sandbox mode
        assert_eq!(p["config"], json!({"features": {"network_proxy": true}, "default_permissions": SOCKET_PROFILE,
            "permissions": {"relay-socket": {"extends": ":workspace", "filesystem": {":project_roots": {".relay": "read", ".codex": "read", ".agents": "read", ".git": "read"}}, "network": {"enabled": true, "unix_sockets": {"/t/relay-agents/relay.sock": "allow"}}}}}));
        assert_eq!(p["developerInstructions"], format!("i\n\n{SOCKET_NOTE}"));
        // not checked or not wanted, another sandbox, a workspace or no socket: as before
        assert_eq!(thread_params(&cfg, &[], false, &Value::Null)["sandbox"], "workspace-write");
        for (k, v) in [("sandbox", json!("read-only")), ("sandbox", json!("danger-full-access")), ("sock", Value::Null)] {
            let mut c = cfg.clone();
            c[k] = v.clone();
            let p = thread_params(&c, &[], true, &Value::Null);
            assert!(p["sandbox"] == c["sandbox"] && p.get("config").is_none(), "{k}={v}");
        }
        let mut c = cfg.clone();
        c["fenced"] = true.into();
        assert_eq!(thread_params(&c, &[], true, &Value::Null)["config"]["default_permissions"], PROFILE);
        assert!(thread_params(&c, &[], true, &Value::Null)["config"]["permissions"][PROFILE].get("network").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn accepted_edits_stay_in_the_folders_and_off_the_agents_own_files() {
        let d = std::env::temp_dir().join(format!("relay-codex-within-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(d.join("v/notes")).unwrap();
        std::fs::create_dir_all(d.join("out")).unwrap();
        std::fs::write(d.join("v/a.md"), "").unwrap();
        std::os::unix::fs::symlink(d.join("out"), d.join("v/link")).unwrap();
        std::os::unix::fs::symlink(d.join("out/none.md"), d.join("v/dangling.md")).unwrap();
        let (v, roots) = (d.join("v"), [d.join("v").canonicalize().unwrap()]);
        let one = |p: &str, to: Value| within(&json!([{"path": p, "kind": {"type": "update", "move_path": to}, "diff": ""}]), &v, &roots);
        for p in ["a.md", "notes/new.md", "new/deep/b.md", &v.join("a.md").to_string_lossy()] { assert!(one(p, Value::Null), "{p}"); }
        for p in ["../out/x.md", "notes/../../out/x.md", "new/../../out/x.md", "link/x.md", "dangling.md", "/etc/hosts", ".git/hooks/pre-commit", ".GIT/config", "notes/CLAUDE.md", ".relay/config.json", ""] { assert!(!one(p, Value::Null), "{p}"); }
        assert!(one("a.md", json!("notes/a.md")) && !one("a.md", json!("../out/a.md")));
        assert!(!within(&json!([]), &v, &roots) && !within(&Value::Null, &v, &roots));
        std::fs::remove_dir_all(d).ok();
    }
    #[test]
    fn a_worker_commits_in_its_worktree_and_leaves_gits_own_settings() {
        let d = std::env::temp_dir().join(format!("relay-codex-tree-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        let (own, tree) = (d.join("app/.git/worktrees/app-relay-1"), d.join("app-relay-1"));
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", own.display())).unwrap();
        let (git, own) = (d.canonicalize().unwrap().join("app/.git"), own.canonicalize().unwrap());
        let tree = tree.to_string_lossy().into_owned();
        let cfg = json!({"cwd": "/v", "sandbox": "workspace-write", "sock": "/t/relay.sock", "trees": [tree]});
        let fs = thread_params(&cfg, &[], true, &Value::Null)["config"]["permissions"][SOCKET_PROFILE]["filesystem"].clone();
        let of = |p: PathBuf| fs[&*p.to_string_lossy()].clone();
        for p in [Path::new(&tree).to_path_buf(), git.join("objects"), git.join("refs"), git.join("logs"), own.clone()] { assert_eq!(of(p.clone()), "write", "{p:?}"); }
        for p in [Path::new(&tree).join(".git"), Path::new(&tree).join(".codex"), own.join("commondir"), own.join("gitdir"), own.join("config.worktree")] { assert_eq!(of(p.clone()), "read", "{p:?}"); }
        for p in [git.clone(), git.join("hooks"), git.join("config"), d.join("app")] { assert!(of(p.clone()).is_null(), "{p:?}"); }
        assert_eq!(fs[":project_roots"], read_only(&KEPT));
        // the user's own sandbox settings: their folders and the worktree, codex keeps `.git` closed there
        let p = thread_params(&cfg, &[], false, &json!(["/mine"]));
        assert_eq!((&p["sandbox"], &p["config"]["sandbox_workspace_write.writable_roots"]), (&json!("workspace-write"), &json!(["/mine", tree])));
        // a folder that is no worktree opens nothing of git's
        assert_eq!(worktree_rules("/nowhere").len(), 5);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn the_users_own_sandbox_settings_keep_the_plain_sandbox() {
        assert!(plain_sandbox(&json!({"sandbox_mode": "workspace-write", "sandbox_workspace_write": null, "default_permissions": null, "permissions": null, "features": {"network_proxy": null}})));
        assert!(plain_sandbox(&json!({"features": {"network_proxy": true}})));
        assert!(!plain_sandbox(&json!({"sandbox_workspace_write": {"writable_roots": ["/x"]}})));
        assert!(!plain_sandbox(&json!({"default_permissions": "mine"})));
        assert!(!plain_sandbox(&json!({"permissions": {"mine": {}}})));
        assert!(!plain_sandbox(&json!({"features": {"network_proxy": false}})));
    }
}
