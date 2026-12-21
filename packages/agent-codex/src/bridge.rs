//! The app's stdin/stdout to `codex app-server` (JSON-RPC 2.0, one JSON object per line), for one conversation.
//! Run as `relay --codex-bridge <codex-bin> '<config json>'`; config: {cwd, model, effort, sandbox, approval, fenced, resume, fork, instructions, sock}.
//! Fenced (a workspace) it also reads codex's config for the folder first, to switch off its MCP servers (`thread_params`).
//!
//! It does the handshake the app cannot (initialize, initialized, thread/start, thread/resume or thread/fork, which gives
//! the thread id) and then passes lines both ways: every line codex writes goes to stdout unchanged, every line the app
//! writes goes to codex with the thread id, model and effort filled in (the Rust side writes `turn/start` without them),
//! `turn/interrupt` with the turn running. [`SET_MODEL`] is the bridge's own: the model of the turns after it. Server requests
//! the app has no card for are declined here, so a turn never waits on an answer nobody can give. When the app closes
//! stdin (or is gone) codex is stopped.

use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

// server requests the Rust side turns into permission cards (src/app_server.rs)
const ASKS: [&str; 7] = ["item/commandExecution/requestApproval", "item/fileChange/requestApproval", "execCommandApproval", "applyPatchApproval",
    "item/tool/requestUserInput", "mcpServer/elicitation/request", "item/permissions/requestApproval"];

/// `bridge_main(bin, config json)`: the exit code.
pub fn main(bin: &str, cfg: &str) -> i32 {
    let Ok(cfg) = serde_json::from_str::<Value>(cfg) else { return 1 };
    run(bin, &cfg, std::io::stdin().lock(), std::io::stdout(), |c| std::process::exit(c))
}

/// The app's model switch (lib.rs `set_model`), kept here: codex takes a model per `turn/start`, not between turns.
pub const SET_MODEL: &str = "relay/setModel";

const EOF: i32 = i32::MIN; // codex ended during the handshake

fn text(v: &Value, k: &str) -> Option<String> { v[k].as_str().filter(|s| !s.is_empty()).map(String::from) }

// what a fenced conversation's profile keeps read-only in the workspace: the agents' config and instructions.
// `.claude` covers the folder it links to (codex resolves the link). `.codex`, `.agents` and `.git` are what
// `:workspace` itself keeps, which a profile's own `:project_roots` table replaces, so they are listed again.
// Nested instruction files are not listed: they are notes that sync, which any member can write anyway.
const READ_ONLY: [&str; 8] = [".claude", "CLAUDE.md", "CLAUDE.local.md", "AGENTS.md", "AGENTS.override.md", ".codex", ".agents", ".git"];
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
// the first codex-cli this ran against with permission profiles (docs/workspaces.md › Trust)
const MIN_FENCED: (u32, u32) = (0, 163);

/// The app's socket (`sock`, for `relay` actions) in a main-vault conversation's `workspace-write` sandbox, which
/// otherwise refuses it ("Operation not permitted"), so every action needed an approval. The profile is `:workspace`
/// plus that one Unix socket. Measured with codex-cli 0.177 on macOS (`codex sandbox`, then app-server threads):
/// `network.enabled` with the `network_proxy` feature lets a command reach the listed socket and Codex's own proxy,
/// which refuses every host since none is listed; another socket, loopback and the internet stay closed. Without the
/// feature `network.enabled` is the whole network, so both go in the thread's config and an older codex keeps the
/// plain sandbox. A command run outside the sandbox (approved) gets no proxy and the whole network, as before.
const SOCKET_PROFILE: &str = "relay-socket";
const MIN_SOCKET: (u32, u32) = (0, 177);
// codex's own permission text says "Network access is enabled" for a profile with network on
const SOCKET_NOTE: &str = "In the sandbox the network reaches only Relay's socket (for `relay`): a command that needs the internet fails there, so run it with `require_escalated` straight away.";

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
fn thread_params(cfg: &Value, mcp: &[String], open_socket: bool) -> Value {
    let sandbox = text(cfg, "sandbox").unwrap_or("workspace-write".into());
    let mut opts = json!({"cwd": cfg["cwd"], "approvalPolicy": text(cfg, "approval").unwrap_or("on-request".into()), "sandbox": sandbox});
    let mut config = Map::new();
    if let Some(m) = text(cfg, "model") { opts["model"] = m.into(); }
    if let Some(e) = text(cfg, "effort") { config.insert("model_reasoning_effort".into(), e.into()); }
    if let Some(i) = text(cfg, "instructions") { opts["developerInstructions"] = i.into(); }
    // who answers an approval request: codex's own reviewer or the user (lib.rs REVIEWER); unset, codex's config decides
    if let Some(r) = text(cfg, "reviewer") { opts["approvalsReviewer"] = r.into(); }
    if cfg["fenced"] == true {
        opts["approvalsReviewer"] = "user".into();
        config.insert("features".into(), json!({"plugins": false, "apps": false}));
        config.insert("mcp_servers".into(), mcp.iter().map(|n| (n.clone(), json!({"enabled": false}))).collect::<Map<_, _>>().into());
        // codex takes a sandbox or a profile, not both: both modes a workspace allows become Relay's profile
        let mut fs = readable(cfg["home"].as_str().unwrap_or(""), cfg!(windows));
        let base = if sandbox == "workspace-write" {
            fs.insert(":project_roots".into(), READ_ONLY.iter().map(|p| (p.to_string(), json!("read"))).collect::<Map<_, _>>().into());
            ":workspace"
        } else {
            fs.insert(":project_roots".into(), "read".into());
            ":read-only"
        };
        opts.as_object_mut().unwrap().remove("sandbox");
        config.insert("default_permissions".into(), PROFILE.into());
        config.insert("permissions".into(), json!({PROFILE: {"extends": base, "filesystem": fs}}));
    } else if let Some(sock) = socket(cfg).filter(|_| open_socket) {
        opts.as_object_mut().unwrap().remove("sandbox");
        config.insert("features".into(), json!({"network_proxy": true}));
        config.insert("default_permissions".into(), SOCKET_PROFILE.into());
        config.insert("permissions".into(), json!({SOCKET_PROFILE: {"extends": ":workspace", "network": {"enabled": true, "unix_sockets": {sock: "allow"}}}}));
        opts["developerInstructions"] = match text(cfg, "instructions") { Some(i) => format!("{i}\n\n{SOCKET_NOTE}"), None => SOCKET_NOTE.into() }.into();
    }
    if !config.is_empty() { opts["config"] = config.into(); }
    opts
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
    #[cfg(unix)]
    let Ok(mut codex) = cmd.spawn() else { return 1 };
    // Windows: codex and the commands it runs in a Job Object, ended when this bridge goes
    #[cfg(windows)]
    let Some((_job, mut codex)) = agent_core::job::Job::new().ok().and_then(|j| j.spawn(&mut cmd).ok().map(|c| (j, c))) else { return 1 };
    let pid = codex.id();
    let cin = Arc::new(Mutex::new(codex.stdin.take().unwrap()));
    let mut cout = BufReader::new(codex.stdout.take().unwrap());
    let out = Arc::new(Mutex::new(out));
    let send = |cin: &Mutex<ChildStdin>, m: &Value| -> std::io::Result<()> {
        let mut w = cin.lock().unwrap();
        writeln!(w, "{m}")?;
        w.flush()
    };
    let emit = |out: &Mutex<W>, line: &str| {
        let mut w = out.lock().unwrap();
        let _ = w.write_all(line.as_bytes());
        if !line.ends_with('\n') { let _ = w.write_all(b"\n"); }
        let _ = w.flush();
    };
    // pass codex's lines on until the response to request `rid`, and return that one (not passed on)
    let until = |cout: &mut BufReader<_>, rid: i64| -> Result<Value, i32> {
        let mut line = String::new();
        loop {
            line.clear();
            if read_line(cout, &mut line) == 0 { return Err(EOF); }
            let m: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
            if m["id"] == rid && m.get("method").is_none() { return Ok(m); }
            emit(&out, &line);
        }
    };
    let hs = (|| -> Result<(String, HashMap<String, Value>, Option<String>), i32> {
        let io = |_| 0;
        send(&cin, &json!({"id": 0, "method": "initialize", "params": {"clientInfo": {"name": "relay", "title": "Relay", "version": "0.1.0"}, "capabilities": null}})).map_err(io)?;
        let init = until(&mut cout, 0)?;
        send(&cin, &json!({"method": "initialized"})).map_err(io)?;
        let mut mcp = vec![];
        let ua = init["result"]["userAgent"].as_str().unwrap_or("");
        let fenced = cfg["fenced"] == true;
        let mut open_socket = socket(cfg).is_some() && at_least(ua, MIN_SOCKET);
        // an older codex ignores the profile and would fall back to the user's own sandbox_mode: refuse instead
        if fenced && !at_least(ua, MIN_FENCED) {
            emit(&out, &json!({"id": 2, "error": {"message": format!("Codex {}.{} or newer is needed in a workspace", MIN_FENCED.0, MIN_FENCED.1)}}).to_string());
            agent_core::terminate(pid);
            return Err(1);
        }
        if fenced || open_socket {
            // the config codex gives this folder (the user's, and a project layer's)
            send(&cin, &json!({"id": 4, "method": "config/read", "params": {"cwd": cfg["cwd"]}})).map_err(io)?;
            let c = until(&mut cout, 4)?;
            if fenced {
                if c.get("error").is_some() { emit(&out, &json!({"id": 2, "error": c["error"]}).to_string()); agent_core::terminate(pid); return Err(1); }
                // its MCP servers, to switch off
                mcp = c["result"]["config"]["mcp_servers"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
            }
            // unreadable, or settings of the user's own: the plain sandbox, where an action asks as before
            open_socket = open_socket && c.get("error").is_none() && plain_sandbox(&c["result"]["config"]);
        }
        let opts = thread_params(cfg, &mcp, open_socket);
        let mut r = None;
        if let Some(id) = text(cfg, "resume") {
            let mut p = opts.clone();
            p["threadId"] = id.into();
            send(&cin, &json!({"id": 1, "method": "thread/resume", "params": p})).map_err(io)?;
            r = Some(until(&mut cout, 1)?);
        }
        if let Some(id) = text(cfg, "fork").filter(|_| r.is_none()) {
            let mut p = opts.clone();
            p["threadId"] = id.into();
            p["excludeTurns"] = true.into(); // the copy's history is read from its rollout, not this response
            send(&cin, &json!({"id": 5, "method": "thread/fork", "params": p})).map_err(io)?;
            r = Some(until(&mut cout, 5)?);
        }
        if r.as_ref().is_none_or(|r| r.get("error").is_some()) { // nothing to resume or fork, or codex no longer has it: a new thread
            send(&cin, &json!({"id": 2, "method": "thread/start", "params": opts})).map_err(io)?;
            r = Some(until(&mut cout, 2)?);
        }
        let r = r.unwrap();
        emit(&out, &r.to_string()); // the Rust side reads the thread id (or the error) from it
        let Some(thread) = r["result"]["thread"]["id"].as_str().filter(|s| !s.is_empty()).map(String::from) else {
            agent_core::terminate(pid);
            return Err(1);
        };
        let cwd = cfg["cwd"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
        send(&cin, &json!({"id": 3, "method": "skills/list", "params": {"cwds": [cwd], "forceReload": true}})).map_err(io)?;
        let skills = skill_map(&until(&mut cout, 3)?["result"]);
        // the CLI's own model, for a switch back to it: what the thread resolved to when started without one
        let default = match text(cfg, "model") {
            None => r["result"]["model"].as_str().map(String::from),
            Some(_) => {
                send(&cin, &json!({"id": 6, "method": "model/list", "params": {}})).map_err(io)?;
                let list = until(&mut cout, 6)?;
                list["result"]["data"].as_array().into_iter().flatten().find(|m| m["isDefault"] == true).and_then(|m| text(m, "model"))
            }
        };
        Ok((thread, skills, default))
    })();
    let (thread, skills, default) = match hs { Ok(h) => h, Err(EOF) => return codex_code(&mut codex), Err(c) => return c };
    let skills = Arc::new(Mutex::new(skills));

    // the turn running, for turn/interrupt
    let turn: Arc<Mutex<Option<String>>> = Arc::default();
    let pump = {
        let (cin, out, turn, skills) = (cin.clone(), out.clone(), turn.clone(), skills.clone());
        std::thread::spawn(move || {
            let mut line = String::new();
            loop {
                line.clear();
                if read_line(&mut cout, &mut line) == 0 { break; }
                emit(&out, &line);
                let Ok(m) = serde_json::from_str::<Value>(&line) else { continue };
                match m["method"].as_str() {
                    Some("turn/started") => *turn.lock().unwrap() = text(&m["params"]["turn"], "id"),
                    Some("turn/completed") => *turn.lock().unwrap() = None,
                    _ => {}
                }
                if m["id"] == crate::app_server::RELOAD && m["result"].is_object() { *skills.lock().unwrap() = skill_map(&m["result"]); }
                if m.get("id").is_some() && m["method"].as_str().is_some_and(|x| !ASKS.contains(&x)) {
                    let _ = send(&cin, &json!({"id": m["id"], "error": {"code": -32601, "message": "not supported by the vault app"}}));
                }
            }
            let code = codex_code(&mut codex);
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
        if m["method"] == "turn/interrupt" {
            let Some(t) = turn.lock().unwrap().clone() else { continue }; // no turn runs: nothing to stop
            m["params"]["turnId"] = t.into();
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
                Err(e) => { emit(&out, &json!({"id": m["id"], "error": {"message": e}}).to_string()); continue; }
            }
        } else { m };
        if send(&cin, &m).is_err() { break; }
    }
    agent_core::terminate(pid);
    pump.join().unwrap_or(1)
}

fn read_line<R: BufRead>(r: &mut R, line: &mut String) -> usize {
    let mut buf = vec![];
    let n = r.read_until(b'\n', &mut buf).unwrap_or(0);
    line.push_str(&String::from_utf8_lossy(&buf));
    n
}

fn codex_code(c: &mut Child) -> i32 { c.wait().ok().and_then(|s| s.code()).unwrap_or(1) }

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
        assert_eq!(thread_params(&cfg, &["mine".into()], false), json!({"cwd": "/v", "approvalPolicy": "on-request", "sandbox": "workspace-write", "model": "m", "developerInstructions": "i", "config": {"model_reasoning_effort": "high"}}));
        assert!(thread_params(&json!({"cwd": "/v"}), &[], false).get("config").is_none());
        assert!(thread_params(&json!({"cwd": "/v"}), &[], false).get("approvalsReviewer").is_none());
        assert_eq!(thread_params(&json!({"cwd": "/v", "reviewer": "auto_review"}), &[], false)["approvalsReviewer"], "auto_review");
        // a workspace: the user, whatever was asked for
        assert_eq!(thread_params(&json!({"cwd": "/w", "reviewer": "auto_review", "fenced": true}), &[], false)["approvalsReviewer"], "user");
    }

    #[test]
    fn a_workspace_thread_gets_relays_profile_and_no_mcp_servers() {
        let cfg = json!({"cwd": "/w", "home": "/me/", "sandbox": "workspace-write", "approval": "on-request", "fenced": true});
        let p = thread_params(&cfg, &["node_repl".into(), "fake".into()], false);
        assert!(p.get("sandbox").is_none()); // a profile, not a sandbox mode: codex refuses both
        assert_eq!(p["approvalsReviewer"], "user");
        assert_eq!(p["config"]["default_permissions"], PROFILE);
        // nothing outside the workspace to read but the system's programs and git's config, the agents' files kept
        let outside = json!({":root": "none", ":slash_tmp": "none", ":minimal": "read", "/opt/homebrew": "read", "/opt/homebrew/var": "none",
            "/me/.gitconfig": "read", "/me/.config/git/config": "read", "/me/.config/git/ignore": "read", "/me/.config/git/attributes": "read"});
        let mut fs = outside.clone();
        fs[":project_roots"] = json!({".claude": "read", "CLAUDE.md": "read", "CLAUDE.local.md": "read", "AGENTS.md": "read", "AGENTS.override.md": "read", ".codex": "read", ".agents": "read", ".git": "read"});
        assert_eq!(p["config"]["permissions"], json!({"relay-workspace": {"extends": ":workspace", "filesystem": fs}}));
        assert_eq!(p["config"]["mcp_servers"], json!({"node_repl": {"enabled": false}, "fake": {"enabled": false}}));
        assert_eq!(p["config"]["features"], json!({"plugins": false, "apps": false}));
        // read-only stays read-only, with the same reads, still without MCP servers
        let p = thread_params(&json!({"cwd": "/w", "home": "/me", "sandbox": "read-only", "fenced": true}), &[], false);
        let mut fs = outside;
        fs[":project_roots"] = json!("read");
        assert!(p.get("sandbox").is_none());
        assert_eq!(p["config"]["permissions"], json!({"relay-workspace": {"extends": ":read-only", "filesystem": fs}}));
        assert_eq!(p["config"]["mcp_servers"], json!({}));
        // no home known: no home path at all, rather than one at the disk's root
        let p = thread_params(&json!({"cwd": "/w", "fenced": true}), &[], false);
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
        let p = thread_params(&cfg, &[], true);
        assert!(p.get("sandbox").is_none()); // a profile, not a sandbox mode
        assert_eq!(p["config"], json!({"features": {"network_proxy": true}, "default_permissions": SOCKET_PROFILE,
            "permissions": {"relay-socket": {"extends": ":workspace", "network": {"enabled": true, "unix_sockets": {"/t/relay-agents/relay.sock": "allow"}}}}}));
        assert_eq!(p["developerInstructions"], format!("i\n\n{SOCKET_NOTE}"));
        // not checked or not wanted, another sandbox, a workspace or no socket: as before
        assert_eq!(thread_params(&cfg, &[], false)["sandbox"], "workspace-write");
        for (k, v) in [("sandbox", json!("read-only")), ("sandbox", json!("danger-full-access")), ("sock", Value::Null)] {
            let mut c = cfg.clone();
            c[k] = v.clone();
            let p = thread_params(&c, &[], true);
            assert!(p["sandbox"] == c["sandbox"] && p.get("config").is_none(), "{k}={v}");
        }
        let mut c = cfg.clone();
        c["fenced"] = true.into();
        assert_eq!(thread_params(&c, &[], true)["config"]["default_permissions"], PROFILE);
        assert!(thread_params(&c, &[], true)["config"]["permissions"][PROFILE].get("network").is_none());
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
