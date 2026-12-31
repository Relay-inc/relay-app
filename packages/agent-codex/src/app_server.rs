//! `codex app-server` (JSON-RPC 2.0 over stdio, v2 protocol of codex-cli 0.159) as the contract's events, the turns
//! the app sends, and the answers to its approval requests. bridge.rs does the handshake and fills in the thread id.

use agent_core::{pending::Request, Event, Hunk, Standing, Task, Turn, TurnUsage, IMAGE_TYPES};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

/// The id of [`reload`]'s request, whose answer is [`Event::Reload`] and the commands.
pub const RELOAD: &str = "reload";
/// `skills/list` read anew from disk, for the session's folder.
pub fn reload() -> String { json!({"id": RELOAD, "method": "skills/list", "params": {"cwds": [], "forceReload": true}}).to_string() }

/// The newest rate limits an app-server pushed (`account/rateLimits/updated`): epoch ms and the snapshot.
pub static LIVE_LIMITS: Mutex<BTreeMap<String, (i64, Value)>> = Mutex::new(BTreeMap::new());

/// A turn as `turn/start`; bridge.rs fills in `threadId` (and the model and effort it was started with).
/// Images go inline as data URLs.
pub fn turn_start(turn: &Turn) -> Value {
    let mut input: Vec<Value> = vec![];
    if !turn.text.is_empty() { input.push(json!({"type": "text", "text": turn.text, "text_elements": []})); }
    for i in turn.images.iter().filter(|i| IMAGE_TYPES.contains(&i.media_type.as_str())) {
        input.push(json!({"type": "image", "url": format!("data:{};base64,{}", i.media_type, i.data)}));
    }
    json!({"method": "turn/start", "params": {"threadId": "", "input": input}})
}

/// The request id as it goes in `tool_use_id`: which protocol (v2 item/*, v1 execCommand/applyPatch) and the JSON id.
fn ask_id(v2: bool, id: &Value) -> String { format!("{}:{id}", if v2 { "v2" } else { "v1" }) }

/// The JSON-RPC response to an approval request raised as [`Event::Permission`].
pub fn respond(req: &Request, decision: &Value) -> Option<String> {
    let (proto, id) = req.tool_use_id.as_deref()?.split_once(':')?;
    let id: Value = serde_json::from_str(id).ok()?;
    let allow = decision["behavior"] == "allow";
    let answers = &decision["updatedInput"]["answers"];
    let result = match (proto, allow) {
        ("v2", true) => json!({"decision": "accept"}),
        ("v2", false) => json!({"decision": "decline"}),
        ("v1", true) => json!({"decision": "approved"}),
        ("v1", false) => json!({"decision": {"denied": {"rejection": decision["message"].as_str().unwrap_or("")}}}),
        // request_user_input has no decline: a skipped question is no answers
        ("input", _) => json!({"answers": req.input["questions"].as_array().into_iter().flatten()
            .filter_map(|q| Some((q["id"].as_str()?.to_string(), json!({"answers": [answers[q["question"].as_str()?].as_str()?]}))))
            .filter(|_| allow).collect::<serde_json::Map<_, _>>()}),
        ("elicit", true) => json!({"action": "accept", "content": if req.kind == "question" { form_content(&req.input, answers) } else { Value::Null }}),
        ("elicit", false) => json!({"action": "decline", "content": null}),
        // the profile asked for, granted as asked; "always" for the rest of the session
        ("perm", true) => json!({"permissions": req.input["permissions"], "scope": if decision["updatedPermissions"].as_array().is_some_and(|p| !p.is_empty()) { "session" } else { "turn" }}),
        ("perm", false) => json!({"permissions": {}}),
        _ => return None,
    };
    Some(json!({"id": id, "result": result}).to_string())
}

const YES_NO: [(&str, bool); 2] = [("Yes", true), ("No", false)];

/// An MCP form elicitation's fields as the questions of a card, each with its `field` and `type` (and an option's
/// `value` where it differs from its label); None when a field is not a primitive one, or there are none.
fn form_questions(message: &str, schema: &Value) -> Option<Vec<Value>> {
    let props = schema["properties"].as_object().filter(|p| !p.is_empty())?;
    props.iter().enumerate().map(|(i, (field, f))| {
        let label = f["title"].as_str().unwrap_or(field);
        let label = if f["description"].is_string() { format!("{label} ({})", f["description"].as_str().unwrap()) } else { label.to_string() };
        let opt = |l: &Value, v: &Value| json!({"label": l, "description": "", "value": v});
        let consts = |a: &Value| a.as_array().map(|a| a.iter().map(|o| opt(&o["title"], &o["const"])).collect::<Vec<_>>());
        let plain = |a: &Value, names: &Value| a.as_array().map(|a| a.iter().enumerate().map(|(n, v)| opt(names.get(n).unwrap_or(v), v)).collect::<Vec<_>>());
        let (options, multi) = match f["type"].as_str()? {
            "boolean" => (Some(YES_NO.iter().map(|(l, v)| opt(&json!(l), &json!(v))).collect()), false),
            "array" => (consts(&f["items"]["anyOf"]).or_else(|| plain(&f["items"]["enum"], &Value::Null)), true),
            "string" => (consts(&f["oneOf"]).or_else(|| plain(&f["enum"], &f["enumNames"])), false),
            "number" | "integer" => (None, false),
            _ => return None,
        };
        if multi && options.is_none() { return None; }
        let question = if i == 0 { format!("{message} — {label}") } else { label };
        Some(json!({"question": question, "header": field, "field": field, "type": f["type"], "options": options.unwrap_or_default(), "multiSelect": multi}))
    }).collect()
}

/// The card's answers as an elicitation's `content`: per field its value in the schema's type, an option's label back
/// to its value. A field left empty is left out.
// shortcut: a multi-select answer is split on ", " (how the card joins them), a label with ", " in it breaks
fn form_content(input: &Value, answers: &Value) -> Value {
    let mut content = serde_json::Map::new();
    for q in input["questions"].as_array().into_iter().flatten() {
        let (Some(field), Some(a)) = (q["field"].as_str(), answers[q["question"].as_str().unwrap_or("")].as_str()) else { continue };
        let value_of = |s: &str| q["options"].as_array().into_iter().flatten().find(|o| o["label"] == s).map_or(json!(s), |o| o["value"].clone());
        let v = match q["type"].as_str() {
            Some("array") => a.split(", ").map(value_of).collect(),
            Some("integer") => a.trim().parse::<i64>().map_or(json!(a), Value::from),
            Some("number") => a.trim().parse::<f64>().map_or(json!(a), Value::from),
            _ => value_of(a),
        };
        content.insert(field.into(), v);
    }
    content.into()
}

/// The paths a permissions request asks for, for Relay's guard: every path entry and glob, the disk's root for `:root`.
fn asked_paths(fs: &Value) -> Vec<Value> {
    let legacy = ["read", "write"].iter().flat_map(|k| fs[k].as_array().cloned().unwrap_or_default());
    let entries = fs["entries"].as_array().into_iter().flatten().filter_map(|e| {
        let p = &e["path"];
        match p["type"].as_str()? { "path" => Some(p["path"].clone()), "glob_pattern" => Some(p["pattern"].clone()),
            _ if p["value"]["kind"] == "root" => Some(json!("/")), _ => p["value"]["path"].as_str().map(|s| json!(s)) }
    });
    legacy.chain(entries).filter(|p| p.is_string()).collect()
}

fn tokens(b: &Value) -> TurnUsage {
    let n = |k: &str| b[k].as_u64().unwrap_or(0);
    // inputTokens includes the cached ones
    TurnUsage { input: n("inputTokens").saturating_sub(n("cachedInputTokens") + n("cacheWriteInputTokens")), output: n("outputTokens"),
        cache_read: n("cachedInputTokens"), cache_write: n("cacheWriteInputTokens"), cost: None }
}

/// A thread item as a tool call, in the canonical names where they match.
pub fn tool_call(item: &Value) -> Option<(String, Value)> {
    let s = |k: &str| item[k].as_str().unwrap_or("").to_string();
    Some(match item["type"].as_str()? {
        "commandExecution" => ("Bash".into(), json!({"command": s("command"), "cwd": s("cwd")})),
        "fileChange" => {
            let ch = item["changes"].as_array().cloned().unwrap_or_default();
            let add = !ch.is_empty() && ch.iter().all(|c| c["kind"]["type"] == "add");
            let path = ch.first().map(|c| c["path"].clone()).unwrap_or(Value::Null);
            let diff: Vec<&str> = ch.iter().filter_map(|c| c["diff"].as_str()).collect();
            (if add { "Write" } else { "Edit" }.into(), json!({"file_path": path, "files": ch.len(), "diff": diff.join("\n")}))
        }
        "mcpToolCall" => (format!("mcp__{}__{}", s("server"), s("tool")), item["arguments"].clone()),
        // the app's own servers (mail), named as every agent's MCP tools are
        "dynamicToolCall" => (format!("mcp__{}__{}", s("namespace"), s("tool")), item["arguments"].clone()),
        "webSearch" => ("WebSearch".into(), json!({"query": s("query")})),
        "subAgentActivity" if item["kind"] == "started" => ("Agent".into(), json!({"description": crate::rollout::agent_name(&s("agentPath")), "model": item["model"]})),
        _ => return None,
    })
}
/// A file change's `diff` as hunks: a unified diff for an update, the whole file for an add or a delete.
pub fn hunks(change: &Value) -> Vec<Hunk> {
    let diff = change["diff"].as_str().unwrap_or("");
    let whole = |sign: &str| diff.lines().map(|l| format!("{sign}{l}")).collect::<Vec<_>>();
    match change["kind"]["type"].as_str() {
        Some("add") => return vec![Hunk { old_start: 0, new_start: 1, lines: whole("+") }],
        Some("delete") => return vec![Hunk { old_start: 1, new_start: 0, lines: whole("-") }],
        _ => {}
    }
    let mut out: Vec<Hunk> = vec![];
    for l in diff.lines() {
        if let Some(h) = l.strip_prefix("@@ -") {
            // "@@ -1,2 +1,3 @@": the start of each side
            let start = |s: &str| s.split(',').next().and_then(|n| n.parse().ok()).unwrap_or(0);
            let mut sides = h.split(' ');
            let old = start(sides.next().unwrap_or(""));
            let new = start(sides.next().unwrap_or("").trim_start_matches('+'));
            out.push(Hunk { old_start: old, new_start: new, lines: vec![] });
        } else if let Some(h) = out.last_mut() { h.lines.push(l.into()); }
    }
    out
}
/// A finished tool item (v2 shape) as its result, the whole output of a command and the change of a file edit.
pub fn finished(it: &Value) -> Vec<Event> {
    let id = it["id"].as_str().unwrap_or("");
    let mut out = vec![Event::ToolResult { id: id.into(), error: failed(it) }];
    // the whole output: the deltas may not carry its start
    if let Some(t) = it["aggregatedOutput"].as_str().filter(|t| !t.trim().is_empty()) { out.push(Event::ToolOutput { id: id.into(), text: t.into() }); }
    let hunks: Vec<Hunk> = it["changes"].as_array().into_iter().flatten().flat_map(hunks).collect();
    if !hunks.is_empty() && !failed(it) { out.push(Event::Patch { id: id.into(), hunks }); }
    out
}
fn failed(item: &Value) -> bool {
    matches!(item["status"].as_str(), Some("failed" | "declined")) || item["exitCode"].as_i64().is_some_and(|c| c != 0) || !item["error"].is_null()
}

/// The card for an approval request or a question codex sends (bridge.rs `ASKS`), None for any other line. Its id is made of
/// codex's own for the request, which starts at 0 in each process, and of the turn and item it is about.
pub fn card(project: &str, m: &Value) -> Option<Request> {
    let (id, p) = (m.get("id")?, m.get("params")?);
    let mut r = match m["method"].as_str()? {
        "item/commandExecution/requestApproval" => asking(ask_id(true, id), "tool", "Bash", json!({"command": p["command"], "cwd": p["cwd"], "reason": p["reason"]})),
        "item/fileChange/requestApproval" => {
            let ch = &p["changes"]; // from the item it is about (bridge.rs)
            let (_, mut input) = tool_call(&json!({"type": "fileChange", "changes": ch})).unwrap();
            input["reason"] = p["reason"].clone();
            input["grantRoot"] = p["grantRoot"].clone();
            // every file it changes, for Relay's guard (the card shows the first)
            input["paths"] = ch.as_array().into_iter().flatten().map(|c| c["path"].clone()).chain(std::iter::once(p["grantRoot"].clone())).filter(|x| x.is_string()).collect();
            asking(ask_id(true, id), "tool", "Edit", input)
        }
        // the v1 names, still sent by some versions
        "execCommandApproval" => {
            let cmd = p["command"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default();
            asking(ask_id(false, id), "tool", "Bash", json!({"command": cmd, "cwd": p["cwd"], "reason": p["reason"]}))
        }
        "applyPatchApproval" => {
            let files: Vec<&String> = p["fileChanges"].as_object().map(|o| o.keys().collect()).unwrap_or_default();
            let mut input = json!({"file_path": files.first(), "files": files.len(), "reason": p["reason"]});
            input["paths"] = files.iter().map(|f| json!(f)).chain(std::iter::once(p["grantRoot"].clone())).filter(|x| x.is_string()).collect();
            asking(ask_id(false, id), "tool", "Edit", input)
        }
        // the request_user_input tool: the question card, the codex ids kept to answer by
        "item/tool/requestUserInput" => {
            let questions: Vec<Value> = p["questions"].as_array().into_iter().flatten().map(|q| json!({"question": q["question"], "header": q["header"],
                "id": q["id"], "options": q["options"].as_array().cloned().unwrap_or_default(), "multiSelect": false})).collect();
            asking(format!("input:{id}"), "question", "AskUserQuestion", json!({"questions": questions}))
        }
        // an MCP server asks the user: a form of plain fields becomes questions, anything else (a URL to open, a
        // form of codex's own) accept or decline
        "mcpServer/elicitation/request" => {
            let (server, message) = (p["serverName"].as_str().unwrap_or("MCP"), p["message"].as_str().unwrap_or(""));
            match (p["mode"] == "form").then(|| form_questions(message, &p["requestedSchema"])).flatten() {
                Some(questions) => asking(format!("elicit:{id}"), "question", "AskUserQuestion", json!({"questions": questions, "server": server})),
                None => asking(format!("elicit:{id}"), "tool", &format!("mcp__{server}"), json!({"message": message, "url": p["url"]})),
            }
        }
        "item/permissions/requestApproval" => {
            let perms = &p["permissions"];
            let mut r = asking(format!("perm:{id}"), "tool", "Permissions", json!({"reason": p["reason"], "cwd": p["cwd"], "permissions": perms,
                "network": perms["network"]["enabled"], "paths": asked_paths(&perms["fileSystem"])}));
            r.suggestions = vec![json!({"scope": "session"})];
            r
        }
        _ => return None,
    };
    let of = |k: &str| p[k].as_str().unwrap_or("");
    r.id = agent_core::pending::card_id(project, &[&id.to_string(), of("threadId"), of("turnId"), of("itemId"), of("callId")].join(" "));
    (r.project, r.provider) = (project.into(), "codex".into());
    Some(r)
}
fn asking(id: String, kind: &str, tool: &str, input: Value) -> Request {
    let mut r = Request::new(kind, tool, input);
    r.tool_use_id = Some(id);
    r
}

/// Where a line leaves the conversation. What the line alone does not say is on it from the bridge (`Notes`): that it is of a
/// subagent's thread, a turn's last words, the subagents at work.
pub fn standing(project: &str, ev: &Value) -> Standing {
    let (method, p) = (ev["method"].as_str(), &ev["params"]);
    let own = p["beside"] != true;
    Standing {
        remote: None,
        session: ev["result"]["thread"]["id"].as_str().filter(|s| agent_core::safe_id(s)).map(String::from),
        title: (own && method == Some("item/started")).then(|| said(&p["item"])).flatten().and_then(|t| agent_core::headline(&t)),
        running: match method {
            Some("turn/started") if own => Some(true),
            Some("turn/completed") if own => Some(false),
            // a turn that could not start
            None if ev["error"].is_object() && ev["id"] != RELOAD => Some(false),
            _ => None,
        },
        said: p["said"].as_str().map(String::from),
        interrupted: method == Some("turn/completed") && p["turn"]["status"] == agent_core::INTERRUPTED,
        tasks: (method == Some(crate::bridge::TASKS)).then(|| Some(&p["tasks"]).filter(|t| t.as_array().is_some_and(|t| !t.is_empty())).cloned().unwrap_or_default()),
        card: card(project, ev),
        closing: method == Some("serverRequest/resolved"),
    }
}
/// Codex tells when a request is settled: answered, or dropped with its turn.
pub fn closes(card: &Request, ev: &Value) -> bool {
    ev["method"] == "serverRequest/resolved" && card.tool_use_id.as_deref().and_then(|t| t.split_once(':')).is_some_and(|(_, id)| id == ev["params"]["requestId"].to_string())
}
/// The subagents at work ([`Standing::tasks`], null: none).
pub fn tasks(set: &Value) -> Option<Event> { serde_json::from_value::<Option<Vec<Task>>>(set.clone()).ok().map(|t| Event::Tasks { tasks: t.unwrap_or_default() }) }
/// What the user said, of a `userMessage` item; None for another item and for the bridge's own note about a stopped subagent.
fn said(item: &Value) -> Option<String> {
    if item["type"] != "userMessage" { return None; }
    let text: Vec<&str> = item["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
    (!text.first().is_some_and(|t| t.starts_with(crate::bridge::NOTE))).then(|| text.join("\n\n"))
}

/// The answer to an `item/tool/call`, from the MCP server's JSON-RPC reply to that call.
pub fn tool_reply(id: &Value, reply: Result<Value, String>) -> Value {
    let (content, ok) = match &reply {
        Ok(r) if r["result"]["content"].is_array() => (r["result"]["content"].as_array().unwrap().iter().filter_map(|c| c["text"].as_str()).collect(), r["result"]["isError"] != true),
        Ok(r) => (vec![r["error"]["message"].as_str().unwrap_or("no answer")], false),
        Err(e) => (vec![e.as_str()], false),
    };
    let items: Vec<Value> = content.iter().map(|t: &&str| json!({"type": "inputText", "text": t})).collect();
    json!({"id": id, "result": {"contentItems": items, "success": ok}})
}

/// How much of a running command's output each new piece shows, its end: all of it every time grows with the square of
/// the output. The finished item shows the whole.
const RUNNING_OUTPUT: usize = 30_000;
fn running_output(text: &str) -> &str { &text[text.floor_char_boundary(text.len().saturating_sub(RUNNING_OUTPUT))..] }

/// The parser of one process: streamed items become one block each (the first piece starts it, the rest are deltas).
#[derive(Default)]
pub struct State {
    session: Option<String>,
    streamed: HashMap<String, bool>,
    /// file changes by item id, for the approval card of that item when the bridge is from before it put them there itself
    changes: HashMap<String, Value>,
    /// the thread's token total at the last turn end, and the latest total
    base: Option<TurnUsage>,
    total: Option<TurnUsage>,
    /// what each running command printed so far: the app shows a tool's output whole, not in pieces
    output: HashMap<String, String>,
    /// the context in use at the last token update, and before the compaction that runs
    used: Option<u64>,
    pre: Option<u64>,
    /// the subagents' tool calls so far, by their thread
    uses: HashMap<String, u64>,
}

fn minus(a: &TurnUsage, b: &TurnUsage) -> TurnUsage {
    TurnUsage { input: a.input.saturating_sub(b.input), output: a.output.saturating_sub(b.output),
        cache_read: a.cache_read.saturating_sub(b.cache_read), cache_write: a.cache_write.saturating_sub(b.cache_write), cost: None }
}

impl State {
    fn piece(&mut self, item: &str, text: &str, thinking: bool) -> Option<Event> {
        if text.is_empty() { return None; }
        let delta = self.streamed.insert(item.into(), true).is_some();
        Some(if thinking { Event::Thinking { text: text.into(), delta } } else { Event::Text { text: text.into(), delta } })
    }
    fn session(&mut self, id: Option<&str>, out: &mut Vec<Event>) {
        if let Some(id) = id.filter(|i| !i.is_empty() && self.session.as_deref() != Some(i)) {
            self.session = Some(id.into());
            out.push(Event::Session { id: id.into() });
        }
    }

    /// A message of a subagent's own thread, which comes over the same pipe: its steps are not in the conversation (its
    /// page reads them from its rollout), only that it works, and that it is done.
    fn beside(&mut self, thread: &str, method: &str, p: &Value, out: &mut Vec<Event>) {
        match method {
            "turn/completed" => {
                let status = match p["turn"]["status"].as_str() { Some("completed") => "completed", Some("interrupted") => "killed", _ => "failed" };
                out.push(Event::TaskEnded { id: thread.into(), status: status.into() });
            }
            "item/started" => {
                let Some((name, _)) = tool_call(&p["item"]) else { return };
                // for the approval card of that change
                if p["item"]["type"] == "fileChange" { self.changes.insert(p["item"]["id"].as_str().unwrap_or("").into(), p["item"]["changes"].clone()); }
                let uses = self.uses.entry(thread.into()).or_default();
                *uses += 1;
                out.push(Event::TaskProgress { id: thread.into(), tool_uses: Some(*uses), tokens: None, last_tool: Some(name), summary: None });
            }
            "item/completed" => { self.changes.remove(p["item"]["id"].as_str().unwrap_or("")); }
            _ => {}
        }
    }

    pub fn parse(&mut self, line: &str) -> Vec<Event> {
        let Ok(mut m) = serde_json::from_str::<Value>(line) else { return vec![] };
        if m["method"] == "item/fileChange/requestApproval" && m["params"]["changes"].is_null() {
            m["params"]["changes"] = self.changes.get(m["params"]["itemId"].as_str().unwrap_or("")).cloned().unwrap_or_default();
        }
        let mut out = vec![];
        let p = &m["params"];
        let Some(method) = m["method"].as_str() else {
            // the app's reload: skills read anew (bridge.rs takes them for /skill:<name> too); codex answers it mid-turn as well
            if m["id"] == RELOAD {
                if m.get("error").is_none() { out.extend([Event::Reload { busy: false }, Event::Commands { commands: crate::codex_commands(&m["result"]) }]); }
                return out;
            }
            // a response: the thread bridge.rs started or resumed, or an error (a turn that could not start)
            if let Some(e) = m.get("error") {
                let text = e["message"].as_str().unwrap_or("codex error").to_string();
                out.push(Event::Error { text: text.clone() });
                agent_core::limited(Some(&text), &mut out);
                out.push(Event::TurnEnd { ok: false, error: Some(text), usage: None, duration_ms: None });
            }
            self.session(m["result"]["thread"]["id"].as_str(), &mut out);
            if let Some(model) = m["result"]["model"].as_str() {
                out.push(Event::Resolved { model: model.into(), effort: m["result"]["reasoningEffort"].as_str().map(Into::into) });
            }
            return out;
        };
        let ask = m.get("id").filter(|_| m.get("params").is_some()).cloned();
        // what a subagent asks is a card like any other, the rest of its thread is not this conversation
        if let Some(t) = p["threadId"].as_str().filter(|t| ask.is_none() && self.session.as_deref().is_some_and(|s| s != *t)) {
            self.beside(t, method, p, &mut out);
            return out;
        }
        match method {
            crate::bridge::TASKS => out.extend(tasks(&p["tasks"])),
            crate::bridge::ASIDE => out.push(Event::SideAnswer { id: p["id"].as_str().unwrap_or("").into(), text: p["text"].as_str().unwrap_or("").into(), error: p["error"] == true }),
            "thread/started" => self.session(p["thread"]["id"].as_str(), &mut out),
            // a resumed thread reports its old total first: the turn's tokens are what it adds
            "turn/started" => { self.base = self.total.clone(); out.push(Event::Working); },
            "item/agentMessage/delta" => out.extend(self.piece(p["itemId"].as_str().unwrap_or(""), p["delta"].as_str().unwrap_or(""), false)),
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" =>
                out.extend(self.piece(p["itemId"].as_str().unwrap_or(""), p["delta"].as_str().unwrap_or(""), true)),
            "item/started" => {
                let it = &p["item"];
                // a message sent while a turn runs joins it, and that turn's end then answers both
                out.extend(said(it).map(|text| Event::Picked { text }));
                if it["type"] == "fileChange" { self.changes.insert(it["id"].as_str().unwrap_or("").into(), it["changes"].clone()); }
                // the token update codex sends while it compacts is the context's size after it
                if it["type"] == "contextCompaction" { self.pre = self.used.take(); out.push(Event::Compacting); }
                if let Some((name, input)) = tool_call(it) { out.push(Event::ToolCall { id: it["id"].as_str().unwrap_or("").into(), name, input }); }
            }
            "item/commandExecution/outputDelta" => {
                let id = p["itemId"].as_str().unwrap_or("");
                let text = self.output.entry(id.into()).or_default();
                text.push_str(p["delta"].as_str().unwrap_or(""));
                if !text.trim().is_empty() { out.push(Event::ToolOutput { id: id.into(), text: running_output(text).into() }); }
            }
            "item/fileChange/patchUpdated" => { self.changes.insert(p["itemId"].as_str().unwrap_or("").into(), p["changes"].clone()); }
            "item/completed" => {
                let it = &p["item"];
                let id = it["id"].as_str().unwrap_or("");
                match it["type"].as_str().unwrap_or("") {
                    "contextCompaction" => out.push(Event::Compacted { trigger: None, pre_tokens: self.pre.take(), post_tokens: self.used }),
                    "exitedReviewMode" => if let Some(text) = it["review"].as_str() { out.push(Event::Text { text: text.into(), delta: false }); },
                    // not streamed (or only in part): the whole message
                    "agentMessage" if !self.streamed.contains_key(id) => out.extend(self.piece(id, it["text"].as_str().unwrap_or(""), false)),
                    "reasoning" if !self.streamed.contains_key(id) => {
                        let s: Vec<&str> = it["summary"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
                        out.extend(self.piece(id, &s.join("\n\n"), true));
                    }
                    _ if tool_call(it).is_some() => {
                        self.changes.remove(id);
                        let streamed = self.output.remove(id);
                        // shown already, whole
                        let shown = streamed.as_deref().filter(|t| running_output(t).len() == t.len());
                        let whole = it["aggregatedOutput"].as_str().is_some_and(|t| !t.trim().is_empty());
                        out.extend(finished(it).into_iter().filter(|e| !matches!(e, Event::ToolOutput { text, .. } if shown == Some(text.as_str()))));
                        // codex gave no whole output: what it streamed is all there is
                        if let Some(text) = streamed.filter(|t| !whole && running_output(t).len() < t.len()) { out.push(Event::ToolOutput { id: id.into(), text }); }
                    }
                    _ => {}
                }
            }
            // the bridge passes on only calls of the servers this conversation was given
            "item/tool/call" if ask.is_some() => out.push(Event::Control { id: m["id"].clone(), server: p["namespace"].as_str().map(Into::into),
                message: json!({"jsonrpc": "2.0", "id": p["callId"], "method": "tools/call", "params": {"name": p["tool"], "arguments": p["arguments"]}}) }),
            _ if ask.is_some() => out.extend(card("", &m).map(|request| Event::Permission { request })),
            "thread/tokenUsage/updated" => {
                let u = &p["tokenUsage"];
                self.total = Some(tokens(&u["total"]));
                // what the last request read and wrote is what the context holds now
                self.used = u["last"]["totalTokens"].as_u64().filter(|&n| n > 0);
                out.push(Event::Context { used: self.used, window: u["modelContextWindow"].as_u64() });
            }
            "account/rateLimits/updated" => { LIVE_LIMITS.lock().unwrap().insert(p["home"].as_str().unwrap_or("").into(), (agent_core::usage::now_ms(), p["rateLimits"].clone())); }
            "error" if p["willRetry"] != true => out.push(Event::Error { text: p["error"]["message"].as_str().unwrap_or("codex error").into() }),
            "turn/completed" => {
                let t = &p["turn"];
                let ok = t["status"] == "completed";
                let error = (!ok).then(|| t["error"]["message"].as_str().or(t["status"].as_str()).unwrap_or("").to_string());
                let usage = self.total.as_ref().map(|tot| self.base.as_ref().map_or(tot.clone(), |b| minus(tot, b)));
                self.streamed.clear();
                agent_core::limited(error.as_deref(), &mut out);
                out.push(Event::TurnEnd { ok, error, usage, duration_ms: t["durationMs"].as_u64() });
            }
            _ => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::Image;
    const LIVE: &str = include_str!("../tests/fixtures/app-server.jsonl");

    #[test]
    fn a_usage_limit_error_is_a_limited_event_before_the_turn_end() {
        let ended = |msg: &str| json!({"method": "turn/completed", "params": {"turn": {"status": "failed", "error": {"message": msg}}}}).to_string();
        let ev = State::default().parse(&ended("You've hit your usage limit. Try again at 9pm."));
        assert!(matches!(&ev[..], [Event::TurnLimited, Event::TurnEnd { ok: false, .. }]), "{ev:?}");
        assert!(!State::default().parse(&ended("boom")).iter().any(|e| matches!(e, Event::TurnLimited)));
        // a turn that could not start
        let refused = json!({"id": 3, "error": {"message": "usage limit reached"}}).to_string();
        assert!(State::default().parse(&refused).iter().any(|e| matches!(e, Event::TurnLimited)));
    }

    /// Measured with codex-cli 0.179: a turn/start while a turn runs joins it, so one turn/completed follows.
    #[test]
    fn a_message_is_picked_when_codex_takes_it_up() {
        let mut st = State::default();
        st.parse(&json!({"id": 1, "result": {"thread": {"id": "t"}}}).to_string());
        let item = |thread: &str| json!({"method": "item/started", "params": {"threadId": thread, "turnId": "u", "item": {"type": "userMessage", "id": "i", "content": [{"type": "text", "text": "also this"}, {"type": "image", "url": "data:x"}]}}}).to_string();
        assert_eq!(st.parse(&item("t")), [Event::Picked { text: "also this".into() }]);
        assert!(st.parse(&item("another thread")).is_empty());
    }

    /// The live run of codex-cli 0.179 where one subagent ran a command: its words, its steps and its turn end came over
    /// the same pipe, and used to end the conversation's turn.
    #[test]
    fn a_subagents_thread_stays_out_of_the_conversation() {
        let (mut st, id) = (State::default(), "019a0000-bbbb-7000-8000-00000000000b");
        let ev: Vec<Event> = include_str!("../tests/fixtures/subagent-live.jsonl").lines().flat_map(|l| st.parse(l)).collect();
        let said: String = ev.iter().filter_map(|e| if let Event::Text { text, .. } = e { Some(text.as_str()) } else { None }).collect();
        assert_eq!(said, "hello from sub"); // once: the conversation's own answer
        assert_eq!(ev.iter().filter(|e| matches!(e, Event::TurnEnd { .. })).count(), 1);
        assert!(matches!(ev.last(), Some(Event::TurnEnd { ok: true, .. })));
        let calls: Vec<_> = ev.iter().filter_map(|e| if let Event::ToolCall { name, input, .. } = e { Some((name.as_str(), input["description"].as_str())) } else { None }).collect();
        assert_eq!(calls, [("Agent", Some("run echo"))]);
        let tasks: Vec<_> = ev.iter().filter(|e| matches!(e, Event::TaskEnded { .. } | Event::TaskProgress { .. })).cloned().collect();
        assert_eq!(tasks, [Event::TaskProgress { id: id.into(), tool_uses: Some(1), tokens: None, last_tool: Some("Bash".into()), summary: None },
            Event::TaskEnded { id: id.into(), status: "completed".into() }]);
        // which ones are at work, from the bridge
        let task = Task { id: id.into(), kind: "local_agent".into(), description: "run echo".into(), ..Default::default() };
        assert_eq!(st.parse(&json!({"method": crate::bridge::TASKS, "params": {"tasks": [task]}}).to_string()), [Event::Tasks { tasks: vec![task] }]);
        assert_eq!((tasks_of(&Value::Null), tasks_of(&json!([]))), (vec![], vec![]));
    }
    fn tasks_of(set: &Value) -> Vec<Task> { let Some(Event::Tasks { tasks }) = super::tasks(set) else { panic!() }; tasks }

    /// The host of a conversation reads the lines one by one (relay-remote's reducer.rs): the same run as the bridge passes it on.
    #[test]
    fn each_line_says_where_the_conversation_stands() {
        let lines = crate::bridge::noted(include_str!("../tests/fixtures/subagent-live.jsonl"));
        let st: Vec<Standing> = lines.iter().map(|l| standing("c:1", l)).collect();
        assert_eq!(st.iter().filter_map(|s| s.running).collect::<Vec<_>>(), [true, false]); // the subagent's turn is not its
        assert_eq!(st.iter().filter_map(|s| s.said.as_deref()).collect::<Vec<_>>(), ["hello from sub"]);
        assert_eq!(st.iter().filter_map(|s| s.title.clone()).count(), 1);
        let could_not = json!({"id": 12, "error": {"message": "usage limit reached"}});
        assert_eq!(standing("", &could_not).running, Some(false));
        assert_eq!(standing("", &json!({"id": RELOAD, "error": {"message": "x"}})), Standing::default());
        assert_eq!(standing("", &json!({"id": 1, "result": {"thread": {"id": "019a0000-aaaa-7000-8000-000000000001"}}})).session.as_deref(), Some("019a0000-aaaa-7000-8000-000000000001"));
        // null: none, the empty set too
        assert_eq!(standing("", &json!({"method": crate::bridge::TASKS, "params": {"tasks": []}})).tasks, Some(Value::Null));
        assert_eq!(standing("", &json!({"method": crate::bridge::TASKS, "params": {"tasks": [{"id": "x"}]}})).tasks, Some(json!([{"id": "x"}])));
    }
    #[test]
    fn a_card_is_the_same_for_everyone_and_closes_when_codex_settles_it() {
        let ask = |id: Value, turn: &str| json!({"id": id, "method": "item/commandExecution/requestApproval", "params": {"threadId": "t", "turnId": turn, "itemId": "i", "command": "ls", "cwd": "/v"}});
        let c = standing("c:1", &ask(json!(0), "u1")).card.unwrap();
        assert_eq!((c.project.as_str(), c.provider.as_str()), ("c:1", "codex"));
        assert!(agent_core::pending::valid_id(&c.id));
        assert_eq!(standing("c:1", &ask(json!(0), "u1")).card.unwrap().id, c.id);
        // codex counts from 0 again after a restart
        for other in [standing("c:2", &ask(json!(0), "u1")), standing("c:1", &ask(json!(0), "u2")), standing("c:1", &ask(json!(1), "u1"))] { assert_ne!(other.card.unwrap().id, c.id); }
        let done = |id: Value| json!({"method": "serverRequest/resolved", "params": {"threadId": "t", "requestId": id}});
        assert!(standing("c:1", &done(json!(0))).closing && closes(&c, &done(json!(0))));
        assert!(!closes(&c, &done(json!(1))) && !closes(&c, &done(json!("0"))) && !closes(&c, &json!({"method": "turn/completed", "params": {}})));
    }
    #[test]
    fn a_file_changes_card_has_the_change_the_bridge_put_with_it() {
        let ch = json!([{"path": "/v/a.md", "kind": {"type": "add"}, "diff": "hi"}, {"path": "/v/b.md", "kind": {"type": "add"}, "diff": "ho"}]);
        let lines = crate::bridge::noted(&[json!({"method": "item/started", "params": {"threadId": "t", "item": {"type": "fileChange", "id": "f", "changes": ch}}}),
            json!({"id": 3, "method": "item/fileChange/requestApproval", "params": {"threadId": "t", "itemId": "f"}})].map(|l| l.to_string()).join("\n"));
        let r = super::card("", &lines[1]).unwrap();
        assert_eq!((r.input["file_path"].as_str(), r.input["paths"].clone()), (Some("/v/a.md"), json!(["/v/a.md", "/v/b.md"])));
    }
    /// By this name the app knows that a conversation read mail, live and from its history.
    #[test]
    fn a_mail_tool_has_the_name_it_has_for_every_agent() {
        let it = json!({"type": "dynamicToolCall", "id": "x", "namespace": "relay-mail", "tool": "read", "arguments": {"id": "7"}, "status": "completed", "success": true});
        assert_eq!(tool_call(&it), Some(("mcp__relay-mail__read".into(), json!({"id": "7"}))));
        assert_eq!(finished(&it), [Event::ToolResult { id: "x".into(), error: false }]);
    }
    #[test]
    fn a_subagents_approval_is_a_card() {
        let mut st = State::default();
        st.parse(&json!({"id": 1, "result": {"thread": {"id": "t"}}}).to_string());
        st.parse(&json!({"method": "item/started", "params": {"threadId": "s", "item": {"type": "fileChange", "id": "f", "changes": [{"path": "/v/a.md", "kind": {"type": "update"}, "diff": ""}]}}}).to_string());
        let ev = st.parse(&json!({"id": 4, "method": "item/fileChange/requestApproval", "params": {"threadId": "s", "itemId": "f"}}).to_string());
        assert!(matches!(&ev[..], [Event::Permission { request }] if request.input["paths"] == json!(["/v/a.md"])), "{ev:?}");
    }

    #[test]
    fn a_reload_answers_with_the_commands_and_no_turn_end() {
        assert_eq!(serde_json::from_str::<Value>(&reload()).unwrap()["params"], json!({"cwds": [], "forceReload": true}));
        let done = json!({"id": RELOAD, "result": {"data": [{"skills": [{"name": "writer", "description": "Write", "enabled": true}]}]}}).to_string();
        let ev = State::default().parse(&done);
        assert!(matches!(&ev[..], [Event::Reload { busy: false }, Event::Commands { commands }] if commands[2]["name"] == "skill:writer"), "{ev:?}");
        assert!(State::default().parse(&json!({"id": RELOAD, "error": {"message": "x"}}).to_string()).is_empty());
    }

    #[test]
    fn app_server_to_events() {
        let mut st = State::default();
        let ev: Vec<Event> = LIVE.lines().flat_map(|l| st.parse(l)).collect();
        let mut it = ev.iter();
        assert_eq!(it.next(), Some(&Event::Session { id: "019a0000-aaaa-7000-8000-000000000001".into() })); // once, not again for thread/started
        assert_eq!(it.next(), Some(&Event::Resolved { model: "gpt-6.1-sol".into(), effort: Some("medium".into()) }));
        assert_eq!(it.next(), Some(&Event::Working));
        assert_eq!(it.next(), Some(&Event::Thinking { text: "Looking at".into(), delta: false }));
        assert_eq!(it.next(), Some(&Event::Thinking { text: " the notes".into(), delta: true }));
        assert!(matches!(it.next(), Some(Event::ToolCall { id, name, input }) if id == "call_1" && name == "Bash" && input["command"] == "ls -la"));
        let Some(Event::Permission { request: r }) = it.next() else { panic!() };
        assert_eq!((r.kind.as_str(), r.tool_name.as_str(), r.relay, r.tool_use_id.as_deref()), ("tool", "Bash", true, Some("v2:7")));
        assert_eq!(r.input["command"], "ls -la");
        assert_eq!(it.next(), Some(&Event::ToolOutput { id: "call_1".into(), text: "total 8\n".into() }));
        assert_eq!(it.next(), Some(&Event::ToolResult { id: "call_1".into(), error: false }));
        assert!(matches!(it.next(), Some(Event::ToolCall { name, input, .. }) if name == "Edit" && input["file_path"] == "/v/Inbox.md"));
        let Some(Event::Permission { request: r }) = it.next() else { panic!() };
        assert_eq!((r.tool_name.as_str(), r.tool_use_id.as_deref()), ("Edit", Some("v2:\"req-8\"")));
        assert_eq!(r.input["file_path"], "/v/Inbox.md"); // from the item that started before the request
        assert!(r.input["diff"].as_str().unwrap().contains("+- [ ] bel Jelle"));
        assert_eq!(it.next(), Some(&Event::ToolResult { id: "patch_1".into(), error: true })); // declined
        assert!(matches!(it.next(), Some(Event::ToolCall { name, .. }) if name == "mcp__linear__list_issues"));
        assert_eq!(it.next(), Some(&Event::ToolResult { id: "mcp_1".into(), error: false }));
        assert_eq!(it.next(), Some(&Event::Text { text: "Twee".into(), delta: false }));
        assert_eq!(it.next(), Some(&Event::Text { text: " dingen.".into(), delta: true }));
        assert_eq!(it.next(), Some(&Event::Context { used: Some(900), window: Some(272000) }));
        let Some(Event::TurnEnd { ok: true, error: None, usage: Some(u), duration_ms: Some(5100) }) = it.next() else { panic!() };
        assert_eq!((u.input, u.cache_read, u.output), (800, 1200, 150));
        // a second turn: only what it added, a message that came whole, and a failure
        assert_eq!(it.next(), Some(&Event::Working));
        assert_eq!(it.next(), Some(&Event::Text { text: "Klaar.".into(), delta: false }));
        assert_eq!(it.next(), Some(&Event::Context { used: Some(110), window: Some(272000) }));
        let Some(Event::TurnEnd { ok: false, error: Some(e), usage: Some(u), .. }) = it.next() else { panic!() };
        assert_eq!((e.as_str(), u.input, u.output), ("stream disconnected", 100, 10));
        assert_eq!(it.next(), Some(&Event::Error { text: "unknown thread".into() }));
        assert!(matches!(it.next(), Some(Event::TurnEnd { ok: false, .. })));
        assert_eq!(it.next(), None); // deltas of other kinds, retried errors, unknown methods give nothing
        let live = LIVE_LIMITS.lock().unwrap()[""].clone();
        assert_eq!(live.1["primary"]["usedPercent"], 12.0);

        // what codex-cli 0.159.2 wrote in the one live run (README: What ran live)
        let mut st = State::default();
        let ev: Vec<Event> = include_str!("../tests/fixtures/app-server-live.jsonl").lines().flat_map(|l| st.parse(l)).collect();
        assert_eq!(ev[0], Event::Session { id: "01a0f39b-6f2e-7661-9201-994c88076205".into() });
        let text: String = ev.iter().filter_map(|e| if let Event::Text { text, .. } = e { Some(text.as_str()) } else { None }).collect();
        assert_eq!(text, "ok");
        let Some(Event::TurnEnd { ok: true, error: None, usage: Some(u), .. }) = ev.last() else { panic!("{ev:?}") };
        assert_eq!((u.input, u.cache_read, u.output), (14903 - 12288, 12288, 5));
        assert!(!ev.iter().any(|e| matches!(e, Event::Error { .. } | Event::Permission { .. })));
        assert_eq!(LIVE_LIMITS.lock().unwrap()[""].clone().1["primary"]["windowDurationMins"], 10080);

        // the second live run: that thread resumed, a command asked for and declined
        let mut st = State::default();
        let ev: Vec<Event> = include_str!("../tests/fixtures/app-server-live-resume.jsonl").lines().flat_map(|l| st.parse(l)).collect();
        assert_eq!(ev[0], Event::Session { id: "01a0f39b-6f2e-7661-9201-994c88076205".into() });
        let call = ev.iter().position(|e| matches!(e, Event::ToolCall { name, .. } if name == "Bash")).unwrap();
        let Event::Permission { request: r } = &ev[call + 1] else { panic!("{:?}", ev[call + 1]) };
        assert!(r.tool_use_id.as_deref().is_some_and(|i| i.starts_with("v2:")) && r.input["command"].is_string());
        assert!(matches!(&ev[call + 2], Event::ToolResult { error: true, .. }));
        let Some(Event::TurnEnd { ok: true, usage: Some(u), .. }) = ev.last() else { panic!("{ev:?}") };
        // the resumed thread's first total (the first run's 14908) is not this turn's
        let last: Value = include_str!("../tests/fixtures/app-server-live-resume.jsonl").lines().filter(|l| l.contains("thread/tokenUsage/updated"))
            .last().and_then(|l| serde_json::from_str(l).ok()).unwrap();
        assert_eq!(u.input + u.cache_read + u.output, last["params"]["tokenUsage"]["total"]["totalTokens"].as_u64().unwrap() - 14908);
    }

    fn card(m: Value) -> Request {
        let ev = State::default().parse(&m.to_string());
        let Some(Event::Permission { request }) = ev.into_iter().next() else { panic!("no card for {m}") };
        request
    }
    fn answer(r: &Request, d: Value) -> Value { serde_json::from_str(&respond(r, &d).unwrap()).unwrap() }
    fn answered(r: &Request, answers: Value) -> Value {
        let mut input = r.input.clone();
        input["answers"] = answers;
        answer(r, json!({"behavior": "allow", "updatedInput": input}))
    }

    #[test]
    fn request_user_input_is_a_question_answered_by_id() {
        let r = card(json!({"id": 5, "method": "item/tool/requestUserInput", "params": {"threadId": "t", "turnId": "u", "itemId": "i", "isBlocking": true,
            "questions": [{"id": "color", "header": "Color", "question": "Which color?", "options": [{"label": "Red", "description": "warm"}]},
                {"id": "name", "header": "Name", "question": "What name?", "options": null, "isOther": true}]}}));
        assert_eq!((r.kind.as_str(), r.tool_name.as_str(), r.tool_use_id.as_deref()), ("question", "AskUserQuestion", Some("input:5")));
        assert_eq!(r.input["questions"][0]["options"][0]["label"], "Red");
        assert_eq!(r.input["questions"][1]["options"], json!([]));
        // the card's answers by question text, codex's by question id; one left open is left out
        assert_eq!(answered(&r, json!({"Which color?": "Red, a bit darker"})), json!({"id": 5, "result": {"answers": {"color": {"answers": ["Red, a bit darker"]}}}}));
        assert_eq!(answer(&r, json!({"behavior": "deny", "message": "skipped"})), json!({"id": 5, "result": {"answers": {}}}));
        // what codex-cli 0.179 sent in plan mode, and the answer it took ("Blue", which it then said)
        let r = card(serde_json::from_str(include_str!("../tests/fixtures/request-user-input-live.json")).unwrap());
        assert_eq!(answered(&r, json!({"Which colour do you prefer?": "Blue"})), json!({"id": 0, "result": {"answers": {"colour": {"answers": ["Blue"]}}}}));
    }

    #[test]
    fn an_elicitation_form_becomes_questions_and_its_answers_typed_content() {
        let schema = json!({"type": "object", "properties": {
            "repo": {"type": "string", "title": "Repository", "oneOf": [{"const": "r1", "title": "Relay"}, {"const": "r2", "title": "Other"}]},
            "count": {"type": "integer"}, "ok": {"type": "boolean", "description": "really"},
            "tags": {"type": "array", "items": {"type": "string", "enum": ["a", "b"]}}, "note": {"type": "string"}}});
        let r = card(json!({"id": "e1", "method": "mcpServer/elicitation/request", "params": {"threadId": "t", "serverName": "gh", "mode": "form", "message": "Pick", "requestedSchema": schema}}));
        assert_eq!((r.kind.as_str(), r.tool_use_id.as_deref()), ("question", Some("elicit:\"e1\"")));
        let q = r.input["questions"].as_array().unwrap();
        let text = |f: &str| q.iter().find(|q| q["field"] == f).unwrap()["question"].as_str().unwrap().to_string();
        // the message leads the first field (by name: serde_json keeps no order)
        assert!(text("count") == "Pick — count" && text("ok") == "ok (really)" && text("repo") == "Repository");
        let a = answered(&r, json!({text("repo"): "Relay", text("count"): "3", text("ok"): "No", text("tags"): "a, b", text("note"): "hi"}));
        assert_eq!(a, json!({"id": "e1", "result": {"action": "accept", "content": {"repo": "r1", "count": 3, "ok": false, "tags": ["a", "b"], "note": "hi"}}}));
        assert_eq!(answer(&r, json!({"behavior": "deny", "message": "x"}))["result"], json!({"action": "decline", "content": null}));
        // a URL to open, or a form that is not plain fields: accept or decline
        let u = card(json!({"id": 6, "method": "mcpServer/elicitation/request", "params": {"threadId": "t", "serverName": "gh", "mode": "url", "message": "Log in", "url": "https://x", "elicitationId": "x"}}));
        assert_eq!((u.kind.as_str(), u.tool_name.as_str(), u.input["url"].as_str()), ("tool", "mcp__gh", Some("https://x")));
        assert_eq!(answer(&u, json!({"behavior": "allow", "updatedInput": u.input}))["result"], json!({"action": "accept", "content": null}));
        let nested = json!({"type": "object", "properties": {"x": {"type": "object"}}});
        assert_eq!(card(json!({"id": 7, "method": "mcpServer/elicitation/request", "params": {"serverName": "gh", "mode": "form", "message": "m", "requestedSchema": nested}})).kind, "tool");
    }

    #[test]
    fn a_permissions_request_grants_what_it_asked() {
        let perms = json!({"network": {"enabled": true}, "fileSystem": {"write": ["/v/out"], "entries": [{"access": "read", "path": {"type": "special", "value": {"kind": "root"}}}]}});
        let r = card(json!({"id": 9, "method": "item/permissions/requestApproval", "params": {"threadId": "t", "turnId": "u", "itemId": "i", "cwd": "/v", "startedAtMs": 1, "reason": "build", "permissions": perms}}));
        assert_eq!((r.kind.as_str(), r.tool_name.as_str(), r.input["network"].as_bool()), ("tool", "Permissions", Some(true)));
        assert_eq!(r.input["paths"], json!(["/v/out", "/"])); // what Relay's guard checks
        assert_eq!(answer(&r, json!({"behavior": "allow", "updatedInput": r.input})), json!({"id": 9, "result": {"permissions": perms, "scope": "turn"}}));
        assert_eq!(answer(&r, json!({"behavior": "allow", "updatedInput": r.input, "updatedPermissions": r.suggestions}))["result"]["scope"], "session");
        assert_eq!(answer(&r, json!({"behavior": "deny", "message": "no"}))["result"], json!({"permissions": {}}));
    }

    #[test]
    fn live_commands_edits_and_a_compaction() {
        // codex-cli 0.179 (README: What ran live): a command, a cat, an edit, a command writing a file, then thread/compact/start
        let mut st = State::default();
        let ev: Vec<Event> = include_str!("../tests/fixtures/app-server-live-tools.jsonl").lines().flat_map(|l| st.parse(l)).collect();
        let outputs: Vec<&str> = ev.iter().filter_map(|e| if let Event::ToolOutput { text, .. } = e { Some(text.as_str()) } else { None }).collect();
        // the deltas began at "tick 2": the completed item's whole output comes after them
        assert_eq!(outputs, ["tick 2\n", "tick 2\ntick 3\n", "tick 1\ntick 2\ntick 3\n", "line one\nline two\nline three\n"]);
        let patch = ev.iter().find_map(|e| if let Event::Patch { id, hunks } = e { Some((id, hunks)) } else { None }).unwrap();
        assert_eq!(patch.0, "exec-2a084a33-869e-4d7c-932c-50236442143a");
        assert_eq!(patch.1, &vec![Hunk { old_start: 1, new_start: 1, lines: vec![" line one".into(), "-line two".into(), "+line 2".into(), " line three".into(), "+line four".into()] }]);
        assert!(ev.contains(&Event::Context { used: Some(12044), window: Some(258400) }));
        let c = ev.iter().position(|e| *e == Event::Compacting).unwrap();
        // the token update codex sends while compacting is the size after it
        assert_eq!(ev[c + 1..].iter().filter(|e| !matches!(e, Event::Context { .. })).next(),
            Some(&Event::Compacted { trigger: None, pre_tokens: Some(12044), post_tokens: Some(14521) }));
        assert!(!ev.iter().any(|e| matches!(e, Event::Text { text, .. } if text.contains("compacted"))));
    }

    #[test]
    fn a_long_output_shows_its_end_while_the_command_runs_and_whole_when_it_is_done() {
        let run = |last: Value| {
            let mut st = State::default();
            let piece = json!({"method": "item/commandExecution/outputDelta", "params": {"itemId": "c1", "delta": "é".repeat(5_000)}}).to_string();
            let mut ev: Vec<Event> = (0..20).flat_map(|_| st.parse(&piece)).collect();
            let end = json!({"method": "item/commandExecution/outputDelta", "params": {"itemId": "c1", "delta": "x done"}}).to_string();
            ev.extend(st.parse(&end));
            let item = json!({"id": "c1", "type": "commandExecution", "status": "completed", "exitCode": 0, "aggregatedOutput": last});
            ev.extend(st.parse(&json!({"method": "item/completed", "params": {"item": item}}).to_string()));
            ev.into_iter().filter_map(|e| if let Event::ToolOutput { text, .. } = e { Some(text) } else { None }).collect::<Vec<_>>()
        };
        let whole = format!("{}x done", "é".repeat(100_000));
        // with codex's own whole output, and without one
        for last in [json!(whole), Value::Null, json!("")] {
            let out = run(last);
            assert_eq!(out.len(), 22, "every piece shows at once");
            assert!(out[..21].iter().all(|t| t.len() <= RUNNING_OUTPUT + 1) && out[20].ends_with("x done"));
            assert_eq!(out[21], whole);
        }
    }

    #[test]
    fn file_changes_as_hunks() {
        let ch = |kind: &str, diff: &str| hunks(&json!({"path": "/v/a.md", "kind": {"type": kind}, "diff": diff}));
        assert_eq!(ch("add", "a\nb\n"), [Hunk { old_start: 0, new_start: 1, lines: vec!["+a".into(), "+b".into()] }]);
        assert_eq!(ch("delete", "a\n"), [Hunk { old_start: 1, new_start: 0, lines: vec!["-a".into()] }]);
        assert_eq!(ch("update", "@@ -1 +1,2 @@\n # Inbox\n+x\n@@ -9,2 +10 @@\n-y\n z\n"), [
            Hunk { old_start: 1, new_start: 1, lines: vec![" # Inbox".into(), "+x".into()] },
            Hunk { old_start: 9, new_start: 10, lines: vec!["-y".into(), " z".into()] }]);
    }

    #[test]
    fn turns_and_answers() {
        let t = Turn { text: "kijk".into(), images: vec![Image { media_type: "image/png".into(), data: "AA==".into() }, Image { media_type: "text/html".into(), data: "x".into() }], human: false };
        let m = turn_start(&t);
        assert_eq!(m["params"]["threadId"], "");
        assert_eq!(m["params"]["input"][0], json!({"type": "text", "text": "kijk", "text_elements": []}));
        assert_eq!(m["params"]["input"][1], json!({"type": "image", "url": "data:image/png;base64,AA=="}));
        assert_eq!(m["params"]["input"].as_array().unwrap().len(), 2);
        let mut r = Request::new("tool", "Bash", json!({}));
        r.tool_use_id = Some("v2:7".into());
        let a: Value = serde_json::from_str(&respond(&r, &json!({"behavior": "allow", "updatedInput": {}})).unwrap()).unwrap();
        assert_eq!(a, json!({"id": 7, "result": {"decision": "accept"}}));
        r.tool_use_id = Some("v2:\"req-8\"".into());
        let a: Value = serde_json::from_str(&respond(&r, &json!({"behavior": "deny", "message": "no"})).unwrap()).unwrap();
        assert_eq!(a, json!({"id": "req-8", "result": {"decision": "decline"}}));
        r.tool_use_id = Some("v1:3".into());
        let a: Value = serde_json::from_str(&respond(&r, &json!({"behavior": "deny", "message": "no"})).unwrap()).unwrap();
        assert_eq!(a["result"]["decision"], json!({"denied": {"rejection": "no"}}));
        r.tool_use_id = None;
        assert!(respond(&r, &json!({"behavior": "allow"})).is_none());
    }
}
