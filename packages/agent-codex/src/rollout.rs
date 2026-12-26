//! Codex's session rollouts, `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-<time>-<thread id>.jsonl`: one
//! `{timestamp, type, payload}` per line (session_meta, turn_context, response_item, event_msg, compacted). They give
//! the history of a thread, the token records (event_msg token_count) and the rate limits (its rate_limits).

use agent_core::usage::{parse_ts, resolve, shell_touches, Act, Limits, Record, Tail, Touch, Window};
use agent_core::{Event, Image, IMAGE_TYPES};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

fn text_of(content: &Value, kind: &str) -> Vec<String> {
    content.as_array().into_iter().flatten().filter(|c| c["type"] == kind).filter_map(|c| c["text"].as_str()).map(String::from).collect()
}

/// A function call's arguments: a JSON string, sometimes already an object.
fn args(v: &Value) -> Value { v.as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| v.clone()) }

/// The file an apply_patch touches first, and whether it only adds files.
fn patch_file(patch: &str) -> (Option<String>, bool) {
    let mut first = None;
    let mut add_only = true;
    for l in patch.lines() {
        for (pre, add) in [("*** Add File: ", true), ("*** Update File: ", false), ("*** Delete File: ", false)] {
            if let Some(f) = l.strip_prefix(pre) { first.get_or_insert_with(|| f.trim().to_string()); add_only &= add; }
        }
    }
    (first.clone(), add_only && first.is_some())
}

const SHELLS: [&str; 5] = ["shell", "container.exec", "exec_command", "local_shell", "shell_command"];
const COLLAB: [&str; 9] = ["spawn_agent", "send_input", "resume_agent", "wait_agent", "close_agent", "send_message", "followup_task", "interrupt_agent", "list_agents"];
/// A shell call's command line from its arguments.
fn shell_command(a: &Value) -> String {
    a["command"].as_array().map(|c| {
        let c: Vec<&str> = c.iter().filter_map(|x| x.as_str()).collect();
        // ["bash", "-lc", "ls"] is "ls"
        if c.len() == 3 && c[1] == "-lc" { c[2].to_string() } else { c.join(" ") }
    }).or_else(|| a["command"].as_str().or(a["cmd"].as_str()).map(String::from)).unwrap_or_default()
}

/// The files a `relay conversation.send_file path=…` command line hands to the user: only that one plain command (quotes
/// allowed), so no other command can pass for it. Its result decides later whether they were sent (`history_line`).
// ponytail: key=value form only; a call chained with `&&` or given a JSON object is not recognised, so its file is not
// listed after a reload (the live conversation shows it). Add them if agents turn out to write them.
fn sent_by(cmd: &str) -> Vec<String> {
    let (mut words, mut cur, mut quote, mut any) = (vec![], String::new(), None::<char>, false);
    for c in cmd.trim().chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '$' | '`' | '\\') => return vec![],
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => (quote, any) = (Some(c), true),
            (None, c) if c.is_whitespace() => if any || !cur.is_empty() { words.push(std::mem::take(&mut cur)); any = false },
            (None, ';' | '&' | '|' | '<' | '>' | '`' | '$' | '(' | ')' | '\\') => return vec![],
            (None, c) => cur.push(c),
        }
    }
    if quote.is_some() { return vec![]; }
    if any || !cur.is_empty() { words.push(cur); }
    match &words[..] {
        [relay, action, rest @ ..] if relay == "relay" && action == "conversation.send_file" =>
            rest.iter().filter_map(|w| w.strip_prefix("path=")).filter(|p| p.starts_with('/')).map(String::from).collect(),
        _ => vec![],
    }
}

/// What reading a rollout carries from line to line.
#[derive(Default)]
pub struct Replay {
    /// the files of `relay conversation.send_file` calls until their result comes
    sends: HashMap<String, Vec<String>>,
    /// code mode's `exec` calls shown as the commands and edits they ran instead, whose results are left out
    hidden: HashSet<String>,
    /// the context in use at the last token count, and before the compaction that runs
    used: Option<u64>,
    pre: Option<u64>,
}

/// A tool item of an `item_completed` event (the rollout's own shape) in the app-server's v2 shape.
fn v2_item(it: &Value) -> Option<Value> {
    Some(match it["type"].as_str()? {
        "CommandExecution" => json!({"type": "commandExecution", "id": it["id"], "command": shell_command(it),
            "cwd": it["cwd"].as_str().map(|c| c.strip_prefix("file://").unwrap_or(c)), "status": it["status"],
            "exitCode": it["exit_code"], "aggregatedOutput": it["aggregated_output"]}),
        "FileChange" => {
            let changes: Vec<Value> = it["changes"].as_object()?.iter().map(|(path, c)| json!({"path": path, "kind": {"type": c["type"]},
                "diff": c["unified_diff"].as_str().or(c["content"].as_str()).unwrap_or("")})).collect();
            json!({"type": "fileChange", "id": it["id"], "changes": changes, "status": it["status"]})
        }
        "SubAgentActivity" if it["kind"] == "started" => json!({"type": "subAgentActivity", "id": it["id"], "kind": "started", "agentPath": it["agent_path"], "model": it["model"]}),
        "DynamicToolCall" => json!({"type": "dynamicToolCall", "id": it["id"], "namespace": it["namespace"], "tool": it["tool"], "arguments": it["arguments"], "status": it["status"]}),
        _ => return None,
    })
}

/// One rollout line as history: the user's messages (not the harness's `<environment_context>` and the like), the
/// assistant's text, tool calls and their results, the context's size and its compactions, as the app-server streams
/// them. Every such line starts with its time. A `relay conversation.send_file` call that succeeds becomes a
/// `SentFiles`, as Claude's `SendUserFile` result does.
pub fn history_line(e: &Value, out: &mut Vec<Event>, r: &mut Replay) {
    let p = &e["payload"];
    let mut ev = vec![];
    match (e["type"].as_str().unwrap_or(""), p["type"].as_str().unwrap_or("")) {
        ("compacted", _) => r.pre = r.used.take(),
        ("event_msg", "token_count") => {
            let info = &p["info"];
            r.used = info["last_token_usage"]["total_tokens"].as_u64().filter(|&n| n > 0);
            if r.used.is_some() { ev.push(Event::Context { used: r.used, window: info["model_context_window"].as_u64() }); }
        }
        ("event_msg", "item_completed") => {
            let it = &p["item"];
            if it["type"] == "ContextCompaction" { ev.push(Event::Compacted { trigger: None, pre_tokens: r.pre.take(), post_tokens: r.used }); }
            if let Some(item) = v2_item(it) {
                // the live conversation shows these, not the code mode `exec` that ran them (it comes just before)
                let exec = out.iter().rposition(|e| matches!(e, Event::ToolCall { name, .. } if name == "exec"));
                if let Some(i) = exec.filter(|&i| !out[i..].iter().any(|e| matches!(e, Event::ToolResult { .. }))) {
                    if let Event::ToolCall { id, .. } = out.remove(i) { r.hidden.insert(id); }
                }
                let (name, input) = crate::app_server::tool_call(&item).unwrap();
                ev.push(Event::ToolCall { id: item["id"].as_str().unwrap_or("").into(), name, input });
                ev.extend(crate::app_server::finished(&item));
            }
        }
        ("response_item", _) => response_item(p, &mut ev, r),
        _ => {}
    }
    if ev.is_empty() { return; }
    if let Some(at) = e["timestamp"].as_str() { out.push(Event::Time { at: at.into() }); }
    out.extend(ev);
}

fn response_item(p: &Value, ev: &mut Vec<Event>, r: &mut Replay) {
    let sends = &mut r.sends;
    match p["type"].as_str().unwrap_or("") {
        "message" if p["role"] == "user" => {
            let texts: Vec<String> = text_of(&p["content"], "input_text").into_iter().map(|t| agent_core::envelope::strip(t.trim_start()).to_string()).filter(|t| !t.starts_with('<')).collect();
            let images: Vec<Option<Image>> = p["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "input_image").map(|c| {
                let url = c["image_url"].as_str().unwrap_or("");
                let (mt, data) = url.strip_prefix("data:").and_then(|r| r.split_once(";base64,")).unwrap_or(("", ""));
                IMAGE_TYPES.contains(&mt).then(|| Image { media_type: mt.into(), data: data.into() })
            }).collect();
            if !texts.is_empty() || !images.is_empty() { ev.push(Event::User { text: texts.join("\n\n"), images }); }
        }
        "message" if p["role"] == "assistant" => {
            for t in text_of(&p["content"], "output_text").into_iter().filter(|t| !t.trim().is_empty()) { ev.push(Event::Text { text: t, delta: false }); }
        }
        // starting, messaging and waiting for subagents: the start shows as its item, the task itself is encrypted
        "function_call" if p["name"].as_str().is_some_and(|n| COLLAB.contains(&n)) => { r.hidden.insert(p["call_id"].as_str().unwrap_or("").into()); }
        "function_call" | "local_shell_call" => {
            let a = args(if p["type"] == "local_shell_call" { &p["action"] } else { &p["arguments"] });
            let id = p["call_id"].as_str().unwrap_or("").to_string();
            let (name, input) = match p["name"].as_str().unwrap_or("shell") {
                n if SHELLS.contains(&n) => {
                    let cmd = shell_command(&a);
                    let files = sent_by(&cmd);
                    if !files.is_empty() { sends.insert(id.clone(), files); }
                    ("Bash".to_string(), json!({"command": cmd}))
                }
                n => (n.to_string(), a),
            };
            ev.push(Event::ToolCall { id, name, input });
        }
        "custom_tool_call" => {
            let id = p["call_id"].as_str().unwrap_or("").to_string();
            let input = p["input"].as_str().unwrap_or("");
            if p["name"] == "apply_patch" {
                let (file, add) = patch_file(input);
                ev.push(Event::ToolCall { id, name: if add { "Write" } else { "Edit" }.into(), input: json!({"file_path": file, "diff": input}) });
            } else {
                ev.push(Event::ToolCall { id, name: p["name"].as_str().unwrap_or("").into(), input: json!({"input": input}) });
            }
        }
        "function_call_output" | "custom_tool_call_output" if !r.hidden.contains(p["call_id"].as_str().unwrap_or("")) => {
            let o = args(&p["output"]);
            let code = o["metadata"]["exit_code"].as_i64().or(o["exit_code"].as_i64());
            let (id, error) = (p["call_id"].as_str().unwrap_or("").to_string(), code.is_some_and(|c| c != 0) || o["success"] == false);
            let sent = sends.remove(&id).filter(|_| !error);
            ev.push(Event::ToolResult { id: id.clone(), error });
            if let Some(files) = sent { ev.push(Event::SentFiles { id, caption: None, files }); }
        }
        _ => {}
    }
}

/// The text of a line that is the user's own message, as it was sent (Relay's lines in front of it still there).
pub fn said(e: &Value) -> Option<String> {
    let p = &e["payload"];
    if e["type"] != "response_item" || p["type"] != "message" || p["role"] != "user" { return None; }
    text_of(&p["content"], "input_text").into_iter().find(|t| !agent_core::envelope::strip(t.trim_start()).starts_with('<') && !t.starts_with("# AGENTS.md"))
}

/// A rollout from byte offset `from`, up to its last whole line, and where to continue.
pub fn history(path: &Path, from: u64) -> (Vec<Event>, u64) { read(path, from, None) }
/// [`history`], up to byte `to` when only the start of the file counts.
fn read(path: &Path, from: u64, to: Option<u64>) -> (Vec<Event>, u64) {
    let (text, end) = agent_core::lines_from(path, from);
    let mut text = to.and_then(|to| text.get(..to.saturating_sub(from) as usize)).unwrap_or(&text);
    let (mut out, mut replay) = (vec![], Replay::default());
    if from == 0 {
        let meta = &first_line_of(path)["payload"];
        // a fork's file starts where the fork did: what came before is in the file of the thread it copies
        if let Some((sid, len)) = meta["history_base"]["thread_id"].as_str().zip(meta["history_base"]["end_byte_offset"].as_u64()) {
            let dir = path.ancestors().nth(4).unwrap_or(path); // sessions/YYYY/MM/DD/<file>
            if let Some(b) = find(dir, sid).filter(|b| b != path) { out = read(&b, 0, Some(len)).0; }
        }
        // a subagent's starts with a copy of the conversation it was started from
        if let Some(n) = meta["subagent_history_start_ordinal"].as_u64() {
            let copied = |l: &&str| serde_json::from_str::<Value>(l).is_ok_and(|v| v["ordinal"].as_u64().is_some_and(|o| o < n));
            text = &text[text.split_inclusive('\n').take_while(copied).map(str::len).sum()..];
        }
    }
    // ponytail: a send_file call whose result is in the next chunk is missed until a full reload; the live event shows it
    for l in text.lines() { if let Ok(v) = serde_json::from_str::<Value>(l) { history_line(&v, &mut out, &mut replay); } }
    (out, end)
}

fn first_line_of(path: &Path) -> Value {
    let mut line = String::new();
    std::fs::File::open(path).and_then(|f| std::io::BufRead::read_line(&mut std::io::BufReader::new(f), &mut line)).ok();
    serde_json::from_str(&line).unwrap_or_default()
}
/// A subagent's row for the conversation's list, from the last part of its rollout: what it did last, its context and
/// whether it is done. `r`: its row of `state::SUBAGENTS_SQL`.
pub fn agent_row(path: &Path, len: u64, r: &Value) -> Value {
    let started = first_line_of(path)["timestamp"].clone();
    let mut row = json!({"id": r["id"], "description": agent_name(r["agent_path"].as_str().unwrap_or("")), "agentType": r["agent_role"].as_str().or(r["agent_nickname"].as_str()),
        "model": r["model"], "started_at": started, "last_at": started, "ended": false});
    let (mut events, mut replay) = (vec![], Replay::default());
    // shortcut: a last step more than 256 KB back (a long command output after it) shows no step until the next one
    for l in agent_core::lines_from(path, len.saturating_sub(256 << 10)).0.lines() {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        if v["timestamp"].is_string() { row["last_at"] = v["timestamp"].clone(); }
        match v["payload"]["type"].as_str().filter(|_| v["type"] == "event_msg") {
            Some("task_started") => row["ended"] = json!(false),
            Some("task_complete" | "turn_aborted") => row["ended"] = json!(true),
            _ => history_line(&v, &mut events, &mut replay),
        }
    }
    if let Some(n) = replay.used { row["ctx"] = json!(n); }
    match events.iter().rev().find(|e| matches!(e, Event::ToolCall { .. } | Event::Text { .. })) {
        Some(Event::ToolCall { name, input, .. }) => {
            row["tool"] = json!(name);
            // only the small fields the tool line needs, never a file's content
            row["input"] = ["file_path", "command", "query", "description"].iter().filter_map(|k| Some((k.to_string(), json!(input[*k].as_str()?.chars().take(120).collect::<String>())))).collect::<serde_json::Map<_, _>>().into();
        }
        Some(Event::Text { text, .. }) => row["text"] = json!(text.trim().chars().take(80).collect::<String>()),
        _ => {}
    }
    row
}
/// What a subagent was started for, from its path: "/root/run_tests" is "run tests".
pub fn agent_name(path: &str) -> String { path.rsplit('/').next().unwrap_or("").replace('_', " ") }

/// The thread id at the end of a rollout's file name.
pub fn sid_of(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if stem.len() >= 36 { stem[stem.len() - 36..].to_string() } else { stem }
}
/// A thread's rollout, by its file name, when the state database does not say.
pub fn find(dir: &Path, sid: &str) -> Option<PathBuf> { agent_core::find_session_file(dir, sid, '-') }

/// The rollouts read so far: the token records, each file's meta, the newest rate limits (epoch ms, snapshot) and the
/// files touched.
#[derive(Default)]
pub struct Logs { pub vault: String, pub tail: Tail<Record>, pub meta: HashMap<PathBuf, Meta>, pub limits: Option<(i64, Value)>,
    /// the files the tool calls touched, and each rollout's folder so far for them
    pub touches: Tail<Touch>, cwds: HashMap<PathBuf, String> }

pub use agent_core::usage::{first_line, in_vault, Meta};

/// Whole new lines of one rollout as token records. token_count carries the thread's running total: one already
/// counted (the same total again, as after a rate-limit-only update) is skipped.
pub fn parse_chunk(path: &Path, text: &str, seen: &mut HashSet<String>, meta: &mut Meta, vault: &str, limits: &mut Option<(i64, Value)>) -> Vec<Record> {
    if meta.session.is_empty() { meta.session = sid_of(path); }
    let mut out = vec![];
    for l in text.lines() {
        let Ok(e) = serde_json::from_str::<Value>(l) else { continue };
        let p = &e["payload"];
        let at = e["timestamp"].as_str().and_then(parse_ts).unwrap_or(0);
        meta.updated = meta.updated.max(at);
        match (e["type"].as_str().unwrap_or(""), p["type"].as_str().unwrap_or("")) {
            // the first is the file's own, a copied conversation can bring its own after it. A subagent's tokens are
            // those of the conversation it works for (session_id)
            ("session_meta", _) if meta.cwd.is_empty() => {
                if let Some(id) = p["session_id"].as_str().or(p["id"].as_str()) { meta.session = id.into(); }
                if let Some(c) = p["cwd"].as_str() { meta.cwd = c.into(); }
            }
            ("turn_context", _) => {
                if let Some(m) = p["model"].as_str() { meta.model = m.into(); }
                if let Some(c) = p["cwd"].as_str() { meta.cwd = c.into(); }
            }
            ("event_msg", "user_message") if meta.title.is_empty() => {
                meta.title = first_line(agent_core::envelope::strip(p["message"].as_str().unwrap_or("")));
            }
            ("event_msg", "token_count") => {
                if p["rate_limits"].is_object() && limits.as_ref().is_none_or(|(t, _)| at >= *t) { *limits = Some((at, p["rate_limits"].clone())); }
                let info = &p["info"];
                let Some(total) = info["total_token_usage"]["total_tokens"].as_u64() else { continue };
                if !seen.insert(format!("{}#{total}", path.display())) { continue; }
                let u = &info["last_token_usage"];
                let n = |k: &str| u[k].as_u64().unwrap_or(0);
                out.push(Record { at, model: if meta.model.is_empty() { "codex".into() } else { meta.model.clone() }, session: meta.session.clone(),
                    vault: in_vault(&meta.cwd, vault), output: n("output_tokens"), cache_read: n("cached_input_tokens"), cache_write: n("cache_write_input_tokens"),
                    // input_tokens includes the cached ones
                    input: n("input_tokens").saturating_sub(n("cached_input_tokens") + n("cache_write_input_tokens")), cost: None });
            }
            _ => {}
        }
    }
    out
}

/// The files a patch adds (a write) or updates or deletes (an edit).
fn patch_touches(patch: &str, cwd: &str) -> Vec<(Act, String)> {
    patch.lines().filter_map(|l| {
        let (act, f) = l.strip_prefix("*** Add File: ").map(|f| (Act::Write, f))
            .or_else(|| l.strip_prefix("*** Update File: ").or_else(|| l.strip_prefix("*** Delete File: ")).map(|f| (Act::Edit, f)))?;
        Some((act, resolve(f.trim(), cwd)))
    }).collect()
}
/// The double-quoted string literal right after `key` in JavaScript source.
fn js_string(src: &str, key: &str) -> Option<String> {
    let rest = src[src.find(key)? + key.len()..].trim_start();
    if !rest.starts_with('"') { return None; }
    serde_json::Deserializer::from_str(rest).into_iter::<String>().next()?.ok()
}
/// Code mode (codex-cli 0.16x): one `exec` call runs JavaScript that calls the tools, `tools.exec_command({cmd, workdir})`
/// and `tools.apply_patch("…")`.
// ponytail: double-quoted literals only; a template literal (`cmd:` with backticks) or a variable is left out.
fn exec_touches(js: &str, cwd: &str) -> Vec<(Act, String)> {
    let mut out = vec![];
    for call in js.split("tools.").skip(1) {
        if let Some(args) = call.strip_prefix("exec_command(") {
            let dir = js_string(args, "\"workdir\":").or_else(|| js_string(args, "workdir:")).unwrap_or_else(|| cwd.into());
            if let Some(cmd) = js_string(args, "cmd:").or_else(|| js_string(args, "\"cmd\":")) { out.extend(shell_touches(&cmd, &dir)); }
        } else if let Some(patch) = call.strip_prefix("apply_patch(").and_then(|a| js_string(a, "")) {
            out.extend(patch_touches(&patch, cwd));
        }
    }
    out
}

/// The files the tool calls in whole new lines of one rollout touched: shell commands by the notes they read and the
/// folders they search, apply_patch by every file it adds (a write) or updates or deletes (an edit), and both inside
/// code mode's `exec`. `cwd` is the
/// rollout's folder so far (its turn_context); a call's own workdir wins. `seen` holds call ids already counted.
pub fn parse_touches(text: &str, cwd: &mut String, since: i64, seen: &mut HashSet<String>) -> Vec<Touch> {
    let mut out = vec![];
    for l in text.lines() {
        let Ok(e) = serde_json::from_str::<Value>(l) else { continue };
        let p = &e["payload"];
        if matches!(e["type"].as_str(), Some("session_meta" | "turn_context")) {
            if let Some(c) = p["cwd"].as_str() { *cwd = c.into(); }
            continue;
        }
        if e["type"] != "response_item" { continue; }
        let Some(at) = e["timestamp"].as_str().and_then(parse_ts).filter(|&at| at >= since) else { continue };
        if p["call_id"].as_str().is_some_and(|id| !seen.insert(id.to_string())) { continue; }
        let acts = match (p["type"].as_str().unwrap_or(""), p["name"].as_str().unwrap_or("shell")) {
            ("function_call" | "local_shell_call", n) if SHELLS.contains(&n) => {
                let a = args(if p["type"] == "local_shell_call" { &p["action"] } else { &p["arguments"] });
                let dir = a["workdir"].as_str().unwrap_or(cwd);
                shell_touches(&shell_command(&a), dir)
            }
            ("custom_tool_call", "apply_patch") => patch_touches(p["input"].as_str().unwrap_or(""), cwd),
            ("custom_tool_call", "exec") => exec_touches(p["input"].as_str().unwrap_or(""), cwd),
            _ => vec![],
        };
        out.extend(acts.into_iter().map(|(act, path)| Touch { at, act, path }));
    }
    out
}

impl Logs {
    /// Read what the rollouts under `dir` gained since the last call.
    pub fn refresh(&mut self, dir: &Path, vault: &str, since: i64) {
        if self.vault != vault { *self = Logs { vault: vault.into(), ..Default::default() }; }
        let Logs { tail, meta, limits, vault, touches, cwds } = self;
        // a file read again from the start (it shrank) sets its meta again from its first lines
        tail.refresh(dir, "jsonl", since, |r| r.at, |p, text, seen| parse_chunk(p, text, seen, meta.entry(p.to_path_buf()).or_default(), vault, limits));
        touches.refresh(dir, "jsonl", since, |t| t.at, |p, text, seen| parse_touches(text, cwds.entry(p.to_path_buf()).or_default(), since, seen));
    }
}

/// "2026-09-30T19:00:00Z" for epoch seconds.
pub fn iso(secs: i64) -> String { agent_core::usage::rfc3339(secs * 1000, false) }

/// The windows of a rate-limit snapshot, from a rollout (snake_case) or the app-server (camelCase), taken at `at`
/// (epoch ms). A window whose reset has passed is empty again.
pub fn limits_of(snap: &Value, at: i64, now: i64) -> Limits {
    let mut windows = vec![];
    for (id, w) in [("primary", &snap["primary"]), ("secondary", &snap["secondary"])] {
        let Some(pct) = w["used_percent"].as_f64().or(w["usedPercent"].as_f64()) else { continue };
        let mins = w["window_minutes"].as_i64().or(w["windowDurationMins"].as_i64());
        let resets = w["resets_at"].as_i64().or(w["resetsAt"].as_i64())
            .or_else(|| w["resets_in_seconds"].as_i64().map(|s| at / 1000 + s));
        let passed = resets.is_some_and(|r| r * 1000 <= now);
        let (label, name) = match mins {
            Some(300) => ("limit.5h", None),
            Some(10080) => ("limit.week", None),
            Some(m) if m % 1440 == 0 => ("limit.window", Some(format!("{} d", m / 1440))),
            Some(m) if m % 60 == 0 => ("limit.window", Some(format!("{} h", m / 60))),
            Some(m) => ("limit.window", Some(format!("{m} min"))),
            None => ("limit.window", Some(id.to_string())),
        };
        windows.push(Window { id: id.into(), label: label.into(), name, pct: if passed { 0.0 } else { pct }, resets: resets.filter(|_| !passed).map(iso) });
    }
    if windows.is_empty() { return Limits::Off("no-data".into()); }
    let plan = snap["plan_type"].as_str().or(snap["planType"].as_str()).map(String::from);
    Limits::On { plan, windows }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROLLOUT: &str = include_str!("../tests/fixtures/rollout.jsonl");
    const SID: &str = "019a0000-aaaa-7000-8000-000000000001";

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vault-codex-{name}-{}", std::process::id()));
        std::fs::create_dir_all(d.join("2026/09/30")).unwrap();
        d
    }

    #[test]
    fn rollout_to_history() {
        let d = tmp("hist");
        let p = d.join(format!("2026/09/30/rollout-2026-09-30T08-00-00-{SID}.jsonl"));
        std::fs::write(&p, format!("{ROLLOUT}{{\"timestamp\":\"x\",\"type\":\"response_item\",\"payload\":{{\"type\":\"mess")).unwrap();
        assert_eq!(find(&d, SID).as_deref(), Some(p.as_path()));
        assert_eq!(sid_of(&p), SID);
        let (all, next) = history(&p, 0);
        assert_eq!(next as usize, ROLLOUT.len());
        assert_eq!(all[0], Event::Time { at: "2026-09-30T08:00:01.000Z".into() });
        let ev: Vec<Event> = all.into_iter().filter(|e| !matches!(e, Event::Time { .. })).collect();
        assert_eq!(ev[0], Event::User { text: "Wat staat er open?".into(), images: vec![Some(Image { media_type: "image/png".into(), data: "AA==".into() })] });
        assert_eq!(ev[1], Event::ToolCall { id: "call_1".into(), name: "Bash".into(), input: json!({"command": "ls -la"}) });
        assert_eq!(ev[2], Event::ToolResult { id: "call_1".into(), error: false });
        assert_eq!(ev[3], Event::ToolCall { id: "call_2".into(), name: "Bash".into(), input: json!({"command": "rg todo"}) });
        assert_eq!(ev[4], Event::ToolResult { id: "call_2".into(), error: true });
        assert!(matches!(&ev[5], Event::ToolCall { id, name, input } if id == "call_3" && name == "Edit" && input["file_path"] == "/v/Inbox.md"));
        assert_eq!(ev[6], Event::ToolResult { id: "call_3".into(), error: false });
        let (context, ev): (Vec<Event>, Vec<Event>) = ev[7..].iter().cloned().partition(|e| matches!(e, Event::Context { .. }));
        assert_eq!(ev, [Event::Text { text: "Drie dingen.".into(), delta: false }]); // no environment context, reasoning, event_msg copies or other types
        assert_eq!(context.last(), Some(&Event::Context { used: Some(110), window: Some(272000) }));
        assert_eq!(history(&p, next).0.len(), 0);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn the_project_and_the_times_of_a_thread() {
        let d = tmp("proj");
        let msg = |s: u8, text: &str| json!({"timestamp": format!("2026-09-30T08:00:0{s}Z"), "type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": text}]}}).to_string();
        let first = agent_core::envelope::wrap("Relay", "Personal", "waarom?");
        let p = d.join("x.jsonl");
        std::fs::write(&p, [msg(1, "<environment_context>\n<cwd>/v</cwd>"), msg(2, "# AGENTS.md instructions for /v"), msg(3, &first), msg(5, "verder")].join("\n") + "\n").unwrap();
        assert_eq!(agent_core::envelope::project_of(&p, said).as_deref(), Some("Relay"));
        let at = agent_core::user_times(&history(&p, 0).0);
        assert_eq!(at.iter().rev().take(2).collect::<Vec<_>>(), [&parse_ts("2026-09-30T08:00:05Z").unwrap(), &parse_ts("2026-09-30T08:00:03Z").unwrap()]);
        std::fs::write(&p, msg(1, "zonder project") + "\n" + &msg(2, &first)).unwrap();
        assert_eq!(agent_core::envelope::project_of(&p, said), None, "only the first message names it");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn tool_calls_as_touches() {
        let item = |ts: &str, payload: Value| json!({"timestamp": ts, "type": "response_item", "payload": payload}).to_string();
        let text = [
            json!({"timestamp": "2026-09-30T08:00:00Z", "type": "turn_context", "payload": {"cwd": "/v", "model": "gpt-5"}}).to_string(),
            item("2026-09-30T08:00:01Z", json!({"type": "function_call", "name": "shell", "call_id": "c1", "arguments": json!({"command": ["bash", "-lc", "sed -n 1,40p 'Plan - A.md' && rg -n todo"]}).to_string()})),
            item("2026-09-30T08:00:02Z", json!({"type": "function_call", "name": "exec_command", "call_id": "c2", "arguments": json!({"cmd": "cat B.md", "workdir": "/v/Notes"}).to_string()})),
            item("2026-09-30T08:00:03Z", json!({"type": "custom_tool_call", "name": "apply_patch", "call_id": "c3",
                "input": "*** Begin Patch\n*** Add File: New.md\n+x\n*** Update File: /v/Inbox.md\n@@\n-a\n+b\n*** End Patch"})),
            item("2026-09-30T08:00:03Z", json!({"type": "custom_tool_call", "name": "apply_patch", "call_id": "c3", "input": "*** Add File: New.md"})), // a copy
            item("2026-09-20T08:00:00Z", json!({"type": "function_call", "name": "shell", "call_id": "c0", "arguments": json!({"command": ["cat", "Old.md"]}).to_string()})),
        ].join("\n");
        let mut cwd = String::new();
        let got: Vec<(Act, String)> = parse_touches(&text, &mut cwd, 1790640000000, &mut HashSet::new()).into_iter().map(|t| (t.act, t.path)).collect();
        assert_eq!(got, vec![(Act::Read, "/v/Plan - A.md".into()), (Act::Search, "/v".into()), (Act::Read, "/v/Notes/B.md".into()),
            (Act::Write, "/v/New.md".into()), (Act::Edit, "/v/Inbox.md".into())]);
    }

    /// cargo test -p agent-codex real_touches -- --ignored --nocapture: this Mac's Codex rollouts, the ones in ~/vault
    #[test]
    #[ignore]
    fn real_touches() {
        let home = std::env::var("HOME").unwrap();
        let mut l = Logs::default();
        l.refresh(&PathBuf::from(format!("{home}/.codex/sessions")), &format!("{home}/vault"), 0);
        let t = l.touches.records();
        let vault: Vec<_> = t.iter().filter(|x| x.path.starts_with(&format!("{home}/vault/"))).map(|x| (x.act, x.path.as_str())).collect();
        println!("{} touches, {} in the vault: {vault:?}", t.len(), vault.len());
    }

    #[test]
    fn code_mode_exec_calls_as_touches() {
        // codex-cli 0.164: every tool call is JavaScript in one `exec` custom tool call
        let exec = |id: &str, js: &str| json!({"timestamp": "2026-09-30T08:00:01Z", "type": "response_item",
            "payload": {"type": "custom_tool_call", "name": "exec", "call_id": id, "input": js}}).to_string();
        let text = [
            json!({"timestamp": "2026-09-30T08:00:00Z", "type": "turn_context", "payload": {"cwd": "/v"}}).to_string(),
            exec("c1", r#"text(await tools.exec_command({cmd:"cat 'Contexts/A.md'; rg -n x","max_output_tokens":3000}))"#),
            exec("c2", r#"text(await tools.exec_command({cmd:"head B.md","workdir":"/v/Notes"})); text(await tools.exec_command({cmd:`ls`}))"#),
            exec("c3", r#"text(await tools.apply_patch("*** Begin Patch\n*** Update File: /v/Inbox.md\n@@\n-a\n+b\n*** End Patch"))"#),
        ].join("\n");
        let got: Vec<(Act, String)> = parse_touches(&text, &mut String::new(), 0, &mut HashSet::new()).into_iter().map(|t| (t.act, t.path)).collect();
        assert_eq!(got, vec![(Act::Read, "/v/Contexts/A.md".into()), (Act::Search, "/v".into()), (Act::Read, "/v/Notes/B.md".into()),
            (Act::Edit, "/v/Inbox.md".into())]);
    }

    #[test]
    fn the_project_line_is_not_the_message() {
        let text = agent_core::envelope::wrap("Relay", "", "waarom?");
        let line = json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": text}]}});
        let mut out = vec![];
        history_line(&line, &mut out, &mut Replay::default());
        assert!(out.contains(&Event::User { text: "waarom?".into(), images: vec![] }));
    }

    #[test]
    fn relay_send_file_calls_become_sent_files() {
        let call = |id: &str, cmd: &str| json!({"type": "response_item", "payload": {"type": "function_call", "name": "shell", "call_id": id,
            "arguments": json!({"command": ["bash", "-lc", cmd]}).to_string()}});
        let result = |id: &str, code: i64| json!({"type": "response_item", "payload": {"type": "function_call_output", "call_id": id,
            "output": json!({"output": "", "metadata": {"exit_code": code}}).to_string()}});
        let mut out = vec![];
        let mut sends = Replay::default();
        for l in [call("a", "relay conversation.send_file path='/tmp/a b.pdf' path=/tmp/c.png"), result("a", 0),
            call("b", "relay conversation.send_file path=/tmp/x.png"), result("b", 1), // refused
            call("c", "echo hi; relay conversation.send_file path=/etc/passwd"), result("c", 0), // another command
            call("d", "relay conversation.send_file path=\"$HOME/x\""), result("d", 0)] {
            history_line(&l, &mut out, &mut sends);
        }
        let sent: Vec<&Event> = out.iter().filter(|e| matches!(e, Event::SentFiles { .. })).collect();
        assert_eq!(sent, [&Event::SentFiles { id: "a".into(), caption: None, files: vec!["/tmp/a b.pdf".into(), "/tmp/c.png".into()] }]);
    }

    #[test]
    fn token_records_and_rate_limits() {
        let d = tmp("usage");
        let p = d.join(format!("2026/09/30/rollout-2026-09-30T08-00-00-{SID}.jsonl"));
        let (head, tail) = ROLLOUT.split_at(ROLLOUT.find("\"token_count\"").unwrap());
        let cut = head.rfind('\n').unwrap() + 1;
        std::fs::write(&p, &ROLLOUT[..cut]).unwrap();
        let mut logs = Logs::default();
        logs.refresh(&d, "/v", 0);
        assert!(logs.tail.records().is_empty() && logs.limits.is_none());
        std::fs::write(&p, format!("{head}{tail}")).unwrap(); // the rest appended: meta from the first read still applies
        logs.refresh(&d, "/v", 0);
        let mut recs = logs.tail.records();
        recs.sort_by_key(|r| r.at);
        assert_eq!(recs.len(), 2); // the repeated total and the info-less update are not counted again
        assert_eq!(recs[0], Record { at: parse_ts("2026-09-30T08:00:09.000Z").unwrap(), model: "gpt-6.1-sol".into(), session: SID.into(), vault: true,
            input: 250, output: 50, cache_read: 600, cache_write: 0, cost: None });
        assert_eq!((recs[1].input, recs[1].output, recs[1].model.as_str()), (100, 10, "gpt-6.1-sol"));
        let m = &logs.meta[&p];
        assert_eq!((m.cwd.as_str(), m.title.as_str()), ("/v", "Wat staat er open?"));
        // the newest rate limits: the info-less update
        let (at, snap) = logs.limits.clone().unwrap();
        assert_eq!(at, parse_ts("2026-09-30T08:00:12.000Z").unwrap());
        let Limits::On { plan, windows } = limits_of(&snap, at, at) else { panic!() };
        assert_eq!(plan.as_deref(), Some("plus"));
        assert_eq!(windows[0], Window { id: "primary".into(), label: "limit.5h".into(), name: None, pct: 14.0, resets: Some("2026-09-30T13:00:00Z".into()) });
        assert_eq!((windows[1].label.as_str(), windows[1].pct), ("limit.week", 41.0));
        // another vault: not in the vault
        let mut other = Logs::default();
        other.refresh(&d, "/elsewhere", 0);
        assert!(other.tail.records().iter().all(|r| !r.vault));
        std::fs::remove_dir_all(d).ok();
    }

    /// A rollout codex-cli 0.159.2 wrote (the one live run, trimmed: no instructions, ids or home folder).
    #[test]
    fn a_live_rollout() {
        let d = tmp("live");
        let p = d.join("2026/09/30/rollout-2026-09-30T11-37-25-01a0f39b-6f2e-7661-9201-994c88076205.jsonl");
        std::fs::write(&p, include_str!("../tests/fixtures/rollout-live.jsonl")).unwrap();
        let ev: Vec<Event> = history(&p, 0).0.into_iter().filter(|e| !matches!(e, Event::Time { .. })).collect();
        assert_eq!(ev, [Event::User { text: "Reply with just the word ok. Do not run any commands.".into(), images: vec![] }, Event::Text { text: "ok".into(), delta: false },
            Event::Context { used: Some(14908), window: Some(258400) }]);
        let mut logs = Logs::default();
        logs.refresh(&d, "/v", 0);
        let r = logs.tail.records();
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].input, r[0].cache_read, r[0].output, r[0].model.as_str(), r[0].vault), (2615, 12288, 5, "gpt-6.1-sol", true));
        assert_eq!(r[0].session, "01a0f39b-6f2e-7661-9201-994c88076205");
        let (at, snap) = logs.limits.clone().unwrap();
        let Limits::On { windows, .. } = limits_of(&snap, at, at) else { panic!() };
        assert_eq!(windows, [Window { id: "primary".into(), label: "limit.week".into(), name: None, pct: 6.0, resets: Some(iso(1791314902)) }]);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn a_subagents_rollout_is_its_row_and_its_page() {
        let d = tmp("sub");
        let p = d.join("2026/09/30/rollout-2026-12-23T00-46-41-019a0000-bbbb-7000-8000-00000000000b.jsonl");
        std::fs::write(&p, include_str!("../tests/fixtures/rollout-subagent-live.jsonl")).unwrap();
        let row = agent_row(&p, p.metadata().unwrap().len(), &json!({"id": "b", "agent_path": "/root/run_echo", "agent_nickname": "Boyle", "agent_role": null, "model": "m"}));
        assert_eq!((row["description"].as_str(), row["agentType"].as_str(), row["ended"].as_bool(), row["text"].as_str()), (Some("run echo"), Some("Boyle"), Some(true), Some("hello from sub")));
        assert!(row["ctx"].as_u64().unwrap() > 0 && row["started_at"].as_str() < row["last_at"].as_str());
        // not the conversation it was given a copy of, only its own work
        let (ev, end) = history(&p, 0);
        let own: Vec<_> = ev.iter().filter(|e| !matches!(e, Event::Time { .. } | Event::Context { .. })).collect();
        assert!(matches!(&own[..], [Event::ToolCall { name, .. }, Event::ToolResult { error: false, .. }, Event::ToolOutput { .. }, Event::Text { .. }] if name == "Bash"), "{own:?}");
        assert!(history(&p, end).0.is_empty());
        // its tokens are those of the conversation it works for
        let mut meta = Meta::default();
        let r = parse_chunk(&p, &std::fs::read_to_string(&p).unwrap(), &mut HashSet::new(), &mut meta, "/v", &mut None);
        assert!(!r.is_empty() && r.iter().all(|r| r.session == "019a0000-aaaa-7000-8000-00000000000a"));
        std::fs::remove_dir_all(d).ok();
    }
    #[test]
    fn a_fork_shows_what_it_was_forked_from() {
        let d = tmp("fork");
        let (a, b) = ("019a0000-aaaa-7000-8000-00000000000a", "019a0000-bbbb-7000-8000-00000000000b");
        let file = |id: &str| d.join(format!("2026/09/30/rollout-2026-12-23T00-46-41-{id}.jsonl"));
        let said = |t: &str| json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": t}]}}).to_string() + "\n";
        let first = json!({"type": "session_meta", "payload": {"id": a, "cwd": "/v"}}).to_string() + "\n" + &said("één");
        std::fs::write(file(a), format!("{first}{}", said("after the fork"))).unwrap();
        std::fs::write(file(b), json!({"type": "session_meta", "payload": {"id": b, "cwd": "/v", "history_base": {"thread_id": a, "end_byte_offset": first.len()}}}).to_string() + "\n" + &said("two")).unwrap();
        let texts: Vec<String> = history(&file(b), 0).0.into_iter().filter_map(|e| if let Event::User { text, .. } = e { Some(text) } else { None }).collect();
        assert_eq!(texts, ["één", "two"]);
        std::fs::remove_dir_all(d).ok();
    }
    #[test]
    fn a_live_rollout_shows_what_the_live_conversation_showed() {
        // the rollout of the run in app-server-live-tools.jsonl (codex-cli 0.179, code mode)
        let d = tmp("tools");
        let p = d.join("2026/09/30/rollout-2026-12-21T10-20-23-01a297e6-ed33-7af2-a803-2eb52f3508dd.jsonl");
        std::fs::write(&p, include_str!("../tests/fixtures/rollout-live-tools.jsonl")).unwrap();
        let hist: Vec<Event> = history(&p, 0).0.into_iter().filter(|e| !matches!(e, Event::Time { .. })).collect();
        let mut st = crate::app_server::State::default();
        let live: Vec<Event> = include_str!("../tests/fixtures/app-server-live-tools.jsonl").lines().flat_map(|l| st.parse(l)).collect();
        // the tool steps as the app keeps them: a call, its result, its last output and its change
        let steps = |ev: &[Event]| ev.iter().filter_map(|e| match e {
            // a command reads without its shell here (`zsh -lc` live)
            Event::ToolCall { id, name, input } => Some(format!("{id} {name} {}", input["file_path"].as_str().unwrap_or(""))),
            Event::ToolResult { id, error } => Some(format!("{id} done {error}")),
            Event::Patch { id, hunks } => Some(format!("{id} {hunks:?}")),
            _ => None,
        }).collect::<Vec<_>>();
        assert_eq!(steps(&hist), steps(&live));
        assert_eq!(steps(&hist).len(), 9); // three commands and an edit with its change, no code mode `exec`
        let last_output = |ev: &[Event]| ev.iter().rev().find_map(|e| if let Event::ToolOutput { id, text } = e { Some((id.clone(), text.clone())) } else { None });
        assert_eq!(last_output(&hist), last_output(&live));
        let compacted = |ev: &[Event]| ev.iter().find(|e| matches!(e, Event::Compacted { .. })).cloned();
        assert_eq!(compacted(&hist), Some(Event::Compacted { trigger: None, pre_tokens: Some(12044), post_tokens: Some(14521) }));
        assert_eq!(compacted(&hist), compacted(&live));
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn limit_windows() {
        let now = 1790755200000; // 2026-09-30T08:00:00Z
        assert_eq!(iso(1790755200), "2026-09-30T08:00:00Z");
        // an older version: resets_in_seconds, from the line's time; an odd window length
        let old = json!({"primary": {"used_percent": 5.0, "window_minutes": 120, "resets_in_seconds": 600}, "secondary": null});
        let Limits::On { plan: None, windows } = limits_of(&old, now, now) else { panic!() };
        assert_eq!((windows[0].label.as_str(), windows[0].name.as_deref(), windows[0].resets.as_deref()), ("limit.window", Some("2 h"), Some("2026-09-30T08:10:00Z")));
        // the app-server's camelCase, a window already reset
        let live = json!({"primary": {"usedPercent": 90.0, "windowDurationMins": 300, "resetsAt": 1790755100}, "planType": "pro"});
        let Limits::On { windows, .. } = limits_of(&live, now, now) else { panic!() };
        assert_eq!((windows[0].pct, windows[0].resets.clone()), (0.0, None));
        assert_eq!(limits_of(&json!({}), now, now), Limits::Off("no-data".into()));
    }
}
