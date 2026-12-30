// Agent actions: what the extensions can do, as `relay <extension>.<action>` for the agent in a conversation, so it
// can create a ticket, book time, add a reminder, read the calendar or save a mail draft with the app's own credentials, whatever
// provider runs it. `relay` is a small script in the app's data folder (bin/relay, first on the agent's PATH) that
// runs this binary as `relay --cli …`; the CLI asks the app over a Unix socket and prints the answer.
//
// Socket, one JSON line each way: `{conversation, cmd: "list"}` or `{conversation, cmd: "call", action, args}`, then
// `{ok: true, result}` or `{ok: false, error}`. The conversation is the agent's RELAY_CONVERSATION; a call from
// anything that is not a running conversation of the app is refused. Besides, `{cmd: "update"}` from this Mac's
// relay-server, when another device updates it (relay-server upgrade.rs `update_app`): the app installs its newest
// release, answers `{version}` and restarts. Not for an agent.
//
// Each extension has agent access on or off (`{"trello": {"access": false}}`: not listed, every call refused), and
// each action a policy: auto (runs), ask (a card in the conversation, like a permission) or deny. The user sets them
// in Settings, each extension's Agent access section, kept in the vault's .relay/config.json `actions` (read on every
// call, so a hand edit applies at once): `{"productive": "auto"}` for a whole extension, or `{"productive": {"*": "ask",
// "time_entries": "auto"}}` per action; without one, reads run and writes ask. Claude Code may not edit that file. Mail only reaches
// Claude Code.

use crate::{providers, reminders};
use board_core::{check_args, Action, Policy, Provider};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use relay_remote::sock::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub const CONVERSATION: &str = "RELAY_CONVERSATION";
/// Next to the brokers' sockets: short, a socket path has a 104-byte limit on macOS.
pub fn sock() -> PathBuf { crate::broker::dir().join("relay.sock") }

/// One command: where it runs and what the user decides about it.
struct Item { ext: &'static str, id: &'static str, about: &'static str, args: &'static [(&'static str, &'static str)], write: bool, default: Policy, run: Run }
enum Run { Board(&'static Provider, &'static Action), Aikido, Notion, Mail, Reminders, Calendar, Comments, Knowledge, SendFile, Window }

const MAIL: &[(&str, &str, &[(&str, &str)], bool)] = &[
    ("search", "Search Gmail (All Mail) with Gmail search syntax, newest first: ids, senders, subjects, dates.", &[("query", "Gmail search"), ("account?", "account email"), ("limit?", "1 to 50, default 20")], false),
    ("read", "Read one mail: headers, attachment list, text body. Does not mark it read.", &[("id", "mail id from search"), ("account?", "account email")], false),
    ("thread", "The whole conversation of a mail, oldest first.", &[("id", "mail id from search"), ("account?", "account email")], false),
    ("attachment", "Save one attachment into ~/Downloads/Relay-mail, returns its path.", &[("id", "mail id"), ("index", "attachment index from read"), ("account?", "account email")], false),
    ("save_draft", "Save a full RFC 5322 message (a reply: In-Reply-To and References from read) as a Gmail draft. Never sent.", &[("raw", "the message"), ("account?", "account email")], true),
];
const REMINDERS: &[(&str, &str, &[(&str, &str)])] = &[
    ("list", "The vault's open reminders, with their ids.", &[]),
    ("add", "Add a reminder to the vault.", &[("text", "what to remember"), ("date", "YYYY-MM-DD, or morgen / +1w / maandag"), ("project?", "vault project name"), ("repeat?", "e.g. weekly")]),
    ("done", "Mark a reminder done (a repeating one moves on).", &[("id", "reminder id from list")]),
    ("push", "Move a reminder to another date.", &[("id", "reminder id from list"), ("date", "YYYY-MM-DD, or morgen / +1w")]),
];

/// What the app's window does, with the same use cases as its buttons (src/application/relay-commands.ts): named in
/// commands/window.json, which the window's side and its tests read too.
#[derive(serde::Deserialize)]
struct InWindow { ext: &'static str, id: &'static str, about: &'static str, args: Vec<(&'static str, &'static str)>, write: bool, default: &'static str, #[serde(default)] always_asks: bool }
static IN_WINDOW: std::sync::LazyLock<Vec<InWindow>> = std::sync::LazyLock::new(|| serde_json::from_str(include_str!("../../commands/window.json")).expect("commands/window.json"));

fn items() -> Vec<Item> {
    let mut out: Vec<Item> = providers::PROVIDERS.iter().flat_map(|p| p.actions.iter().map(move |a|
        Item { ext: p.id, id: a.id, about: a.about, args: a.args, write: a.write, default: a.default, run: Run::Board(p, a) })).collect();
    // what needs the token exchange or the vault's project links, not one request: the same reads the app does
    out.push(Item { ext: "aikido", id: "status", about: "Whether Aikido is on, its region, whether a client is stored (yes or no), whether the token exchange works now, and how many code repos the workspace has.", args: &[], write: false, default: Policy::Auto, run: Run::Aikido });
    out.push(Item { ext: "notion", id: "meetings", about: "The team's meetings about a vault project in the Notion Meetings database (Settings › Integrations › Notion › Meetings), newest first: id, title, url, created. Read one with notion.read page=<id>.", args: &[("project", "vault project name, linked to its Notion page"), ("limit?", "1 to 50, default 10")], write: false, default: Policy::Auto, run: Run::Notion });
    out.push(Item { ext: "aikido", id: "match", about: "A vault project's linked GitHub repos beside Aikido's GitHub repos with their raw URL, to see why one does not match. Matching itself runs in the app.", args: &[("project?", "vault project name, all projects when omitted")], write: false, default: Policy::Auto, run: Run::Aikido });
    // a draft only lands in Drafts: it runs without a card, as relay-mail's save_draft does
    out.extend(MAIL.iter().map(|(id, about, args, write)| Item { ext: "mail", id, about, args, write: *write, default: Policy::Auto, run: Run::Mail }));
    // the vault's own file, every change is in its git history: runs without a card, like a mail draft
    out.extend(REMINDERS.iter().map(|(id, about, args)| Item { ext: "reminders", id, about, args, write: *id != "list",
        default: Policy::Auto, run: Run::Reminders }));
    // the conversation's own workspace's pages: reading runs, a reply is the user's word under their name, so it asks
    out.push(Item { ext: "comments", id: "list", about: "The open comment threads on a page of this conversation's workspace (resolved ones marked), with their ids, quotes and replies.", args: &[("path", "the note's path in the workspace, e.g. Clients/a2a.md")], write: false, default: Policy::Auto, run: Run::Comments });
    out.push(Item { ext: "comments", id: "reply", about: "Reply to a comment thread on a page of this conversation's workspace, as the user.", args: &[("path", "the note's path in the workspace"), ("id", "the thread's id from comments.list"), ("text", "the reply")], write: true, default: Policy::Ask, run: Run::Comments });
    // the knowledge workspaces, read-only from any conversation: a conversation is fenced to its own workspace, so this
    // is the one way in, and it only gives passages (no author, session or time)
    out.push(Item { ext: "knowledge", id: "search", about: "Search the knowledge workspaces (team workspaces without history) for passages, read-only: path, workspace, the matching line, score.", args: &[("query", "words to find, as word prefixes"), ("workspace?", "one knowledge workspace by name"), ("limit?", "1 to 20, default 10")], write: false, default: Policy::Auto, run: Run::Knowledge });
    // shows a file of this Mac in the conversation, on every device, as Claude Code's SendUserFile does: the app only emits the event
    out.push(Item { ext: "conversation", id: "send_file", about: "Send a file to the user: it shows in this conversation, on the Mac and the phone. Call it once per file.", args: &[("path", "absolute path of the file")], write: false, default: Policy::Auto, run: Run::SendFile });
    out.push(Item { ext: "calendar", id: "meetings", about: "Meetings on the user's calendars from an hour ago to 12 hours ahead, or of one whole day, with errors per calendar.", args: &[("date?", "YYYY-MM-DD, a whole local day")], write: false, default: Policy::Auto, run: Run::Calendar });
    out.extend(IN_WINDOW.iter().map(|w| Item { ext: w.ext, id: w.id, about: w.about, args: &w.args, write: w.write, default: Policy::parse(w.default).unwrap_or(Policy::Ask), run: Run::Window }));
    out
}

/// Whether the user lets agents use the extension at all. `acts`: the vault's `actions` (relay_config::actions).
fn access(acts: &Value, ext: &str) -> bool { acts[ext]["access"] != false }

/// The user's policy for an action: the action's own, the extension's `*`, the extension as a whole, else the
/// action's default.
fn chosen(acts: &Value, it: &Item) -> Policy { policy(acts, it.ext, it.id, it.default) }
fn policy(acts: &Value, ext: &str, id: &str, default: Policy) -> Policy {
    let s = &acts[ext];
    let pick = |v: &Value| v.as_str().and_then(Policy::parse);
    pick(&s[id]).or_else(|| pick(&s["*"])).or_else(|| pick(s)).unwrap_or(default)
}

/// A pipeline conversation's action that stops agents or adds to the board (orch.rs pipe_call): a card the user
/// clicks every time, whatever the policies, as the agent's process waits for it.
pub fn confirm(app: &AppHandle, key: &str, pid: u32, action: &str, args: &Value) -> Result<(), String> {
    let provider = conversation(app, key).ok_or(NOT_IN_APP)?;
    ask(app, &|| !app.state::<crate::App>().procs.lock().unwrap().get(key).is_some_and(|p| p.child.id() == pid), key, &provider, action, args)
}
/// Whether mail reaches a conversation of this provider: only through a control pipe, where the app can restrict a
/// session that read mail.
fn mail_allowed(provider: &str) -> bool { crate::agents::get(provider).is_ok_and(|p| p.caps().control) }
/// What applies in this conversation: mail only where `mail_allowed`.
fn effective(acts: &Value, it: &Item, provider: &str) -> Policy {
    if it.ext == "mail" && !mail_allowed(provider) { return Policy::Deny; }
    match chosen(acts, it) { Policy::Auto if always_asks(it) => Policy::Ask, p => p }
}
/// What needs the user each time, also when they let the extension's actions run: the microphone, throwing something away.
fn always_asks(it: &Item) -> bool { IN_WINDOW.iter().any(|w| w.always_asks && w.ext == it.ext && w.id == it.id) }

/// Text of strangers (a mail, a ticket) steers no other conversation on its own: a caller that holds it (`tainted`) asks
/// for each change the window does (conversations, projects, pages), also when the user lets those run.
fn guarded(policy: Policy, it: &Item, tainted: impl FnOnce() -> bool) -> Policy {
    if policy == Policy::Auto && it.write && matches!(it.run, Run::Window) && tainted() { Policy::Ask } else { policy }
}

/// Whether an extension is set up: a board provider with its config and secrets, mail with an account, a calendar, a vault.
fn ready(app: &AppHandle, ext: &str) -> bool {
    let st = app.state::<crate::App>();
    let s = st.settings.lock().unwrap().clone();
    match ext {
        "mail" => crate::mail_on(&s),
        "reminders" => crate::vault_of(&s)["ok"] == true,
        "calendar" => !crate::calendar::feeds(&s).is_empty(),
        "comments" | "page" => crate::files_on(&s),
        "pr" => s["github"]["on"] == true,
        "board" => TRACKERS.iter().any(|t| ready(app, t)),
        "knowledge" => !crate::shared_vaults::knowledge(&s).is_empty(),
        "conversation" | "project" | "today" | "meeting" => true,
        "notion" => s["integrations"]["notion"]["on"] == true && crate::notion::connected(&s["integrations"]["notion"]),
        id => providers::get(id).is_ok_and(|p| (p.ready)(&s["integrations"][p.id]) && providers::token(p).is_some()
            && (!NEEDS_ON.contains(&id) || s["integrations"][p.id]["on"] == true)),
    }
}
/// The trackers with a board (src/shared/plugins.ts PROVIDERS): `board.*` works in each by the same actions.
const TRACKERS: [&str; 4] = ["productive", "trello", "linear", "github-projects"];
/// The read-only integrations that are only in `relay help` while switched on (the boards' ids work as before).
const NEEDS_ON: [&str; 4] = ["buddy", "cloudbuild", "aikido", "notion"];
/// `aikido.status` answers when Aikido is off or has no client: that is what it is for.
fn always(it: &Item) -> bool { it.ext == "aikido" && it.id == "status" }
/// Whether `relay help` lists an action: the extension is open to agents and set up (or the action answers anyway).
fn listed(it: &Item, acts: &Value, ready: impl FnOnce() -> bool) -> bool { access(acts, it.ext) && (always(it) || ready()) }
fn not_set_up(ext: &str) -> String {
    if NEEDS_ON.contains(&ext) {
        let name = providers::get(ext).map_or(ext, |p| p.name);
        format!("{name} is not connected: Vault › Settings › Integrations › {name}")
    } else { format!("{ext} is not set up in Relay (Settings)") }
}

/// buddy, cloudbuild and notion actions take the vault project's name: the settings say which Buddy project, Google
/// Cloud project or Notion page it is linked to (`buddy.<project>`, `cloudbuild.<project>`, `notion.<project>`), and the
/// action gets that instead.
fn linked(s: &Value, ext: &str, args: &Value) -> Result<Value, String> {
    let mut a = args.clone();
    let Some(p) = board_core::arg(args, "project") else { return Ok(a) };
    match ext {
        "buddy" => {
            let r = &s["buddy"][&p];
            let (Some(w), Some(b)) = (r["workspace"].as_str(), r["project"].as_str()) else { return Err(format!("no Buddy project is linked to '{p}': Vault › Settings › Projects")) };
            (a["workspace"], a["buddy_project"]) = (json!(w), json!(b));
        }
        "cloudbuild" => {
            let (g, l) = cloud_ref(s, &p, board_core::arg(args, "gcp_project"), board_core::arg(args, "location"))?;
            (a["gcp_project"], a["location"]) = (json!(g), json!(l));
        }
        "notion" => {
            let r = &s["notion"][&p];
            let Some(id) = r["id"].as_str() else { return Err(format!("no Notion page is linked to '{p}': Vault › Settings › Projects")) };
            // a database is no page: notion.publish makes a row in it, notion.read refuses it
            a[if r["kind"] == "data_source" { "data_source" } else { "page" }] = json!(id);
            if let Some(w) = r["workspace"].as_str() { a["workspace"] = json!(w); }
        }
        _ => {}
    }
    Ok(a)
}
/// The Google Cloud project and location of a vault project to read: the one linked, or among several the one `gcp_project`
/// and `location` pick. Settings from before there could be several hold one {project, location} instead of a list.
fn cloud_ref(s: &Value, p: &str, project: Option<String>, location: Option<String>) -> Result<(String, String), String> {
    let r = &s["cloudbuild"][p];
    let refs: Vec<(String, String)> = r.as_array().map_or_else(|| vec![r.clone()], Clone::clone).iter()
        .filter_map(|r| Some((r["project"].as_str()?.to_string(), r["location"].as_str().filter(|l| !l.is_empty()).unwrap_or("global").to_string())))
        .collect();
    if refs.is_empty() { return Err(format!("no Google Cloud project is linked to '{p}': Vault › Settings › Projects")); }
    let picked: Vec<_> = refs.iter().filter(|(g, l)| project.as_ref().is_none_or(|x| x == g) && location.as_ref().is_none_or(|x| x == l)).collect();
    match picked[..] {
        [one] => Ok(one.clone()),
        _ => Err(format!("'{p}' is linked to {}: pass gcp_project= (and location=) to pick one",
            refs.iter().map(|(g, l)| format!("{g} in {l}")).collect::<Vec<_>>().join(", "))),
    }
}
/// What goes with a board provider's request: the keychain's secrets, gcloud's access token, Aikido's exchanged one, or
/// the token of the Notion workspace the call names (`workspace`, set from a project's link) or of the first one.
fn secrets(app: &AppHandle, p: &Provider, cfg: &Value, args: &Value) -> Result<Vec<String>, String> {
    match p.id {
        "notion" => Ok(vec![crate::notion::token(cfg, board_core::arg(args, "workspace").as_deref())?]),
        "cloudbuild" => Ok(vec![crate::gcloud::token(&app.state::<crate::App>().path)?]),
        "aikido" => Ok(vec![crate::aikido::token(cfg)?]),
        _ => providers::token(p).ok_or_else(|| crate::trc_v("err.no_token", p.name)),
    }
}
fn send(app: &AppHandle, p: &Provider, cfg: &Value, args: &Value, r: board_core::Req) -> Result<Value, String> {
    if !(p.ready)(cfg) { return Err(board_core::t(p.text, p.not_ready)); }
    let out = providers::send_with(p, cfg, r.method, &r.url, r.body.clone(), &secrets(app, p, cfg, args)?);
    // a Notion workspace signed in with OAuth: its token renewed once when Notion refuses it
    if p.id == "notion" && out.as_ref().is_err_and(|e| integration_notion::is_auth_error(e))
        && crate::notion::refresh(cfg, board_core::arg(args, "workspace").as_deref())? {
        return providers::send_with(p, cfg, r.method, &r.url, r.body, &secrets(app, p, cfg, args)?);
    }
    out
}

fn acts(app: &AppHandle) -> Result<Value, String> { crate::relay_config::actions(&crate::vault(&app.state::<crate::App>())) }

/// Every action and the vault's `actions`, for the Agent access sections in Settings.
#[tauri::command]
pub fn action_config(app: AppHandle) -> Result<Value, String> {
    let all = items();
    Ok(json!({ "unavailable": all.iter().any(|it| unproven(it, TRACE_PROVES)),
            "actions": all.iter().filter(|it| !unproven(it, TRACE_PROVES)).map(|it| json!({ "ext": it.ext, "id": it.id, "about": it.about, "write": it.write, "default": it.default.as_str(), "always_asks": always_asks(it) })).collect::<Vec<_>>(),
            "config": acts(&app)? }))
}
/// One extension's access and policies into the vault's .relay/config.json; the vault's `actions` back.
#[tauri::command]
pub fn set_action_config(app: AppHandle, ext: String, entry: Value) -> Result<Value, String> {
    if !items().iter().any(|it| it.ext == ext) { return Err(format!("no extension {ext}")); }
    crate::relay_config::set_actions(&crate::need_vault(&app.state::<crate::App>())?, &ext, &entry)?;
    acts(&app)
}

// ---------- the app's side: the socket

/// The `relay` script on the agent's PATH, and the socket it talks to.
pub fn start(app: &AppHandle) {
    if let Some(bin) = bin_dir(app) {
        let exe = std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let script = format!("#!/bin/sh\nexec '{}' --cli \"$@\"\n", exe.replace('\'', "'\\''"));
        let f = bin.join("relay");
        if std::fs::write(&f, script).is_ok() { set_mode(&f, 0o755); }
        // Windows: `relay` above serves a POSIX shell (Git Bash), `relay.cmd` serves cmd and PowerShell
        #[cfg(windows)]
        std::fs::write(bin.join("relay.cmd"), format!("@\"{}\" --cli %*\r\n", exe.replace('%', "%%"))).ok();
    }
    let path = sock();
    std::fs::create_dir_all(path.parent().unwrap()).ok();
    std::fs::remove_file(&path).ok();
    let Ok(l) = UnixListener::bind(&path) else { return };
    set_mode(&path, 0o600); // only this user's processes
    let app = app.clone();
    std::thread::spawn(move || for c in l.incoming().flatten() { let app = app.clone(); std::thread::spawn(move || serve(&app, c)); });
}
pub fn bin_dir(app: &AppHandle) -> Option<PathBuf> {
    let d = app.path().app_data_dir().ok()?.join("bin");
    std::fs::create_dir_all(&d).ok().map(|_| d)
}
fn set_mode(p: &std::path::Path, mode: u32) { crate::platform::set_mode(p, mode).ok(); }

fn serve(app: &AppHandle, c: UnixStream) {
    let mut line = String::new();
    if BufReader::new(&c).read_line(&mut line).is_err() { return; }
    let req: Value = serde_json::from_str(&line).unwrap_or_default();
    let named = req["conversation"].as_str().unwrap_or("");
    // the conversation is the one the caller runs under, not the one it names: RELAY_CONVERSATION is readable and
    // settable by any process of the user (`ps -E`), so an agent could name a main-vault conversation from a shared one
    let from = caller(app, &c);
    let update = req["cmd"] == "update";
    let res = match (&from, req["cmd"].as_str()) {
        (Some(_), Some("update")) => Err("an agent does not update Relay".into()),
        (None, Some("update")) => tauri::async_runtime::block_on(crate::updater::install_newest(app)).map(|v| json!({ "version": v })),
        (Some(k), _) if !named.is_empty() && named != k => Err("relay answers for the conversation it runs in".into()),
        (_, Some("list")) => list(app, from.as_deref().unwrap_or(named)),
        (_, Some("call")) => call(app, &c, from.as_deref().unwrap_or(named), from.is_some(), req["action"].as_str().unwrap_or(""), &req["args"]),
        _ => Err("unknown command".into()),
    };
    let restart = update && res.is_ok();
    let out = match res { Ok(v) => json!({ "ok": true, "result": v }), Err(e) => json!({ "ok": false, "error": e }) };
    (&c).write_all(format!("{out}\n").as_bytes()).ok();
    if restart { app.request_restart(); }
}

/// Whether tracing proves which conversation calls. Not on Windows: any process of the user may start a child with
/// another process named as its parent (PROC_THREAD_ATTRIBUTE_PARENT_PROCESS), or run code inside another process,
/// so an agent of a shared vault could pass for one of the main vault. There a traced call still picks its
/// conversation, but personal reads are refused for every caller.
// ponytail: refuses personal reads through `relay` on Windows (Claude Code's mail tools over the control pipe are not
// affected). A per-conversation pipe the app hands only to that agent would prove it, if Windows users need the reads
const TRACE_PROVES: bool = cfg!(not(windows));
/// The app conversation a request on the socket comes from: up from the calling process to an agent the app runs.
/// None when it descends from none (a terminal of the user's own) or the platform cannot tell.
fn caller(app: &AppHandle, c: &UnixStream) -> Option<String> {
    let agents: std::collections::HashMap<u32, String> = app.state::<crate::App>().procs.lock().unwrap().iter()
        // a remote agent's pid is one on the work machine: it could match a process here
        .filter(|(_, p)| !p.remote).map(|(k, p)| (p.child.id(), k.clone())).collect();
    #[cfg(unix)]
    let mut pid = agent_core::peer::peer_pid(std::os::fd::AsRawFd::as_raw_fd(c))?;
    // the pid Windows recorded when the CLI opened the pipe
    #[cfg(windows)]
    let mut pid = agent_core::peer::peer_pid(std::os::windows::io::AsRawHandle::as_raw_handle(c))?;
    for _ in 0..64 {
        if let Some(k) = agents.get(&pid) { return Some(k.clone()); }
        pid = agent_core::peer::parent(pid).filter(|p| *p > 1)?;
    }
    None
}

/// The conversation's provider; None when it is not one of the app's running ones.
fn conversation(app: &AppHandle, key: &str) -> Option<String> {
    app.state::<crate::App>().procs.lock().unwrap().get(key).map(|p| p.provider.to_string())
}

fn list(app: &AppHandle, key: &str) -> Result<Value, String> {
    let provider = conversation(app, key).ok_or(NOT_IN_APP)?;
    let s = acts(app)?;
    let mut ready_of = std::collections::HashMap::new();
    Ok(items().iter().filter(|it| listed(it, &s, || *ready_of.entry(it.ext).or_insert_with(|| ready(app, it.ext)))).map(|it| json!({
        "action": format!("{}.{}", it.ext, it.id), "about": it.about, "args": it.args.iter().map(|(n, a)| json!([n, a])).collect::<Vec<_>>(),
        "policy": effective(&s, it, &provider).as_str(),
    })).collect())
}
const NOT_IN_APP: &str = "relay only works inside a conversation of the Relay app";

/// `known`: the caller was traced to `key`'s agent (`caller`); a key it only named gets none of the user's own reads.
fn call(app: &AppHandle, c: &UnixStream, key: &str, known: bool, action: &str, args: &Value) -> Result<Value, String> {
    let provider = conversation(app, key).ok_or(NOT_IN_APP)?;
    let all = items();
    let it = all.iter().find(|it| format!("{}.{}", it.ext, it.id) == action).ok_or_else(|| format!("no action '{action}', `relay help` lists them"))?;
    check_args(it.args, args)?;
    // a shared vault's conversation reads none of the user's own mail, reminders or calendar (it may still write to them)
    if let Some(e) = refused(it, known, || crate::in_shared_vault(&app.state::<crate::App>(), key)) { return Err(e.into()); }
    let s = acts(app)?;
    if !access(&s, it.ext) { return Err(format!("the user switched off agent access to {}", it.ext)); }
    if !always(it) && !ready(app, it.ext) { return Err(not_set_up(it.ext)); }
    // what the user said yes to: the window compares it with how things are when it runs
    let mut shown = Value::Null;
    match guarded(effective(&s, it, &provider), it, || crate::orch::tainted(app, key)) {
        Policy::Deny if it.ext == "mail" && !mail_allowed(&provider) => return Err(format!("mail is not available to {provider} conversations")),
        Policy::Deny => return Err(format!("the user does not allow {action}")),
        // checked before the user is asked, and shown by title instead of key
        Policy::Ask if matches!(it.run, Run::Window) => {
            shown = in_window(app, key, action, args, true, &Value::Null)?["result"].take();
            ask(app, &|| gone(c), key, &provider, action, &shown)?
        }
        Policy::Ask => ask(app, &|| gone(c), key, &provider, action, args)?,
        Policy::Auto => {}
    }
    match it.run {
        Run::Board(p, a) => {
            let s = app.state::<crate::App>().settings.lock().unwrap().clone();
            let (cfg, args) = (s["integrations"][p.id].clone(), linked(&s, p.id, args)?);
            let mut v = send(app, p, &cfg, &args, (a.build)(&cfg, &args)?)?;
            if let Some(f) = a.then { if let Some(r) = f(&cfg, &args, &v)? { v = send(app, p, &cfg, &args, r)?; } }
            Ok((a.out)(&v))
        }
        Run::Notion => {
            let s = app.state::<crate::App>().settings.lock().unwrap().clone();
            crate::notion::meetings(&s, args)
        }
        Run::Aikido => {
            let s = app.state::<crate::App>().settings.lock().unwrap().clone();
            if it.id == "status" { Ok(crate::aikido::status(&s["integrations"]["aikido"])) } else { crate::aikido::matched(&s, args) }
        }
        Run::Mail => mail(app, key, &provider, it.id, args),
        Run::Reminders => reminder(app, it.id, args),
        Run::Comments => comments(app, key, it.id, args),
        Run::SendFile => send_file(app, key, &provider, args),
        Run::Window if it.write => {
            // what a tainted conversation starts or writes to holds that text too (the window marks the conversation)
            if let (true, Some(to)) = (crate::orch::tainted(app, key), board_core::arg(args, "key").filter(|_| it.id == "send")) { taint(app, &to); }
            Ok(in_window(app, key, action, args, false, &shown)?["result"].take())
        }
        Run::Window => {
            let mut answer = in_window(app, key, action, args, false, &shown)?;
            // that text is about to enter this session, as for a mail it reads itself
            if answer["mail"] == true || board_core::arg(args, "key").is_some_and(|k| crate::orch::tainted(app, &k)) {
                if !mail_allowed(&provider) { return Err("that conversation read the user's mail, which only a Claude Code or Codex conversation may".into()); }
                taint(app, key);
            }
            // the window leaves out those it knows about a mail; the backend's record also has one that only just read it
            if action == "conversation.search" { without_mail(&mut answer["result"], |k| crate::orch::tainted(app, k)); }
            Ok(answer["result"].take())
        }
        Run::Knowledge => {
            let spaces = crate::shared_vaults::knowledge(&app.state::<crate::App>().settings.lock().unwrap());
            knowledge(&crate::index_dir(app), &spaces, args)
        }
        Run::Calendar => {
            let s = app.state::<crate::App>().settings.lock().unwrap().clone();
            match args["date"].as_str() {
                Some(d) => crate::calendar::on(&s, chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(|_| "date is YYYY-MM-DD")?),
                None => Ok(crate::calendar::upcoming(&s)),
            }
        }
    }
}

/// What runs only for a caller traced to a conversation (`known`), whatever the user's policy. A shared vault's
/// conversation, or a caller that only named one, reads none of the user's own mail, reminders or calendar (it may still
/// write to them). The knowledge workspaces only for a caller traced to one of the app's agents: a process that found
/// the socket and a running conversation's key (`ps -E`) reads none of them. On Windows that trace (W3, the pipe's pid)
/// does not prove which conversation calls, but every conversation gets the same passages, none of the user's own data,
/// so a traced call is enough there too.
fn refused(it: &Item, known: bool, shared: impl Fn() -> bool) -> Option<&'static str> {
    let personal = matches!(it.ext, "mail" | "reminders" | "calendar");
    // the trace does not prove the caller on Windows (TRACE_PROVES): no personal reads there for any caller. The
    // knowledge workspaces hold no personal data, so a traced caller still searches them there.
    if unproven(it, TRACE_PROVES) { return Some(WINDOWS_NO_READ); }
    if personal && !it.write && (!known || shared()) { return Some(crate::SHARED_NO_READ); }
    if it.ext == "knowledge" && !known { return Some(NOT_TRACED); }
    // the user's conversations: the window gives the caller those of its own workspace, so the caller must be proven
    if matches!(it.run, Run::Window) && !known { return Some(NOT_TRACED); }
    // a page's comments and a sent file go by the workspace of the conversation that asks, so that one is no mere name
    if matches!(it.run, Run::Comments | Run::SendFile) && !known { return Some(NOT_TRACED); }
    // the user's day and pull requests are of every workspace: neither read nor changed from a shared one
    if matches!(it.ext, "today" | "meeting" | "pr") && shared() { return Some(SHARED_NO_DAY); }
    None
}
/// What no caller gets where the trace does not prove who calls: personal reads and what the window answers. Settings
/// leaves these out too (action_config), so no switch there does nothing.
fn unproven(it: &Item, trace_proves: bool) -> bool {
    !trace_proves && ((matches!(it.ext, "mail" | "reminders" | "calendar") && !it.write) || matches!(it.run, Run::Window))
}
const WINDOWS_NO_READ: &str = "on Windows, `relay` does not read the user's own mail, reminders, calendar, conversations, projects, pages, day, pull requests or boards: Relay cannot tell which conversation asks. Writing to the user (a reminder, a mail draft) still works.";
const SHARED_NO_DAY: &str = "Today, the user's meetings and their pull requests are only for conversations in their own vault: they are of every workspace, and what a note in a shared one asks for could end up with the team";
const NOT_TRACED: &str = "relay does this only for a conversation the Relay app runs, not for a command it cannot trace to one";

/// A card in the conversation, as for a permission; blocks until the user answers or the agent stops waiting.
fn ask(app: &AppHandle, stopped: &dyn Fn() -> bool, key: &str, provider: &str, action: &str, args: &Value) -> Result<(), String> {
    use agent_core::pending;
    let dir = crate::pending_dir(app);
    let mut r = pending::Request::new("tool", &format!("relay {action}"), args.clone());
    (r.project, r.provider, r.relay) = (key.into(), provider.into(), false);
    pending::write(&dir, &r).map_err(|e| e.to_string())?;
    let until = Instant::now() + Duration::from_secs(86_400);
    loop {
        if let Some(d) = pending::take(&dir, &r.id) {
            if d["behavior"] != "allow" { return Err(format!("the user declined {action}{}", d["message"].as_str().map(|m| format!(": {m}")).unwrap_or_default())); }
            // the agent may have given up while the card waited: nothing runs for nobody
            return if stopped() { Err("gone".into()) } else { Ok(()) };
        }
        if stopped() || Instant::now() > until {
            pending::answer(&dir, &r.id, &json!({ "behavior": "deny", "message": "the agent stopped waiting" })).ok();
            pending::take(&dir, &r.id);
            return Err("stopped waiting".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}
/// An action of commands/window.json, done by the window used last. It gets the conversation that asks, the vault that
/// one runs in ("" the main one), which bounds what it may see, and whether it holds mail text (`mail`). `check`: nothing
/// is done, the answer is what a card shows. Its answer is `{result, mail}`: `mail` when `result` holds a conversation
/// that read mail.
fn in_window(app: &AppHandle, key: &str, action: &str, args: &Value, check: bool, shown: &Value) -> Result<Value, String> {
    // no record yet: refused, not taken for one of the main vault
    let vault = app.state::<crate::App>().sids.lock().unwrap().get(key).map(|s| s.vault.clone()).ok_or("this conversation is still starting, try again")?;
    let call = json!({ "from": key, "vault": vault, "action": action, "args": args, "mail": crate::orch::tainted(app, key), "check": check, "shown": shown });
    // archiving stops an agent and clears its worktrees first
    let recorder = crate::tray::recorder();
    let to = if action.starts_with("meeting.") && app.get_webview_window(&recorder).is_some() { recorder } else { crate::windows::active() };
    let answer = crate::windows::ask(app, &to, "relay-command", call, Duration::from_secs(120))?;
    serde_json::from_str(&answer).map_err(|e| e.to_string())
}
/// Search results without the conversations that hold mail text, or that have no key to tell by.
fn without_mail(rows: &mut Value, tainted: impl Fn(&str) -> bool) {
    if let Some(rows) = rows.as_array_mut() { rows.retain(|r| r["key"].as_str().is_some_and(|k| !tainted(k))); }
}
/// A conversation that gets mail text: its running session, and its record in the window.
fn taint(app: &AppHandle, key: &str) {
    let st = app.state::<crate::App>();
    if let Some(p) = st.procs.lock().unwrap().get_mut(key).filter(|p| !p.tainted) { p.mark_tainted(); }
    let provider = conversation(app, key).unwrap_or_default();
    app.emit("agent", json!({"project": key, "provider": provider, "event": {"type": "mail_read"}})).ok();
}

/// The CLI closed its end (the agent's command was stopped).
fn gone(c: &UnixStream) -> bool {
    if c.set_nonblocking(true).is_err() { return true; }
    let closed = matches!((&*c).read(&mut [0u8; 1]), Ok(0));
    c.set_nonblocking(false).ok();
    closed
}

fn mail(app: &AppHandle, key: &str, provider: &str, name: &str, args: &Value) -> Result<Value, String> {
    let st = app.state::<crate::App>();
    // mail text is about to enter this session, as for relay-mail: its record keeps the mark after this process
    if name != "save_draft" { taint(app, key); }
    let mut args = args.clone();
    for k in ["limit", "index"] { if let Some(n) = args[k].as_str().and_then(|s| s.parse::<u64>().ok()) { args[k] = json!(n); } }
    let (accts, default) = { let s = st.settings.lock().unwrap(); (crate::mail::accounts(&s["mail"]), s["mail"]["account"].as_str().unwrap_or("").to_string()) };
    let dl = PathBuf::from(crate::home()).join("Downloads/Relay-mail");
    let res = tauri::async_runtime::block_on(st.mail.tool(&accts, &default, name, &args, &dl));
    let text = res["content"][0]["text"].as_str().unwrap_or("").to_string();
    if res["isError"] == true { return Err(text); }
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));
    if name == "save_draft" {
        // the chat shows who the draft is really for, whatever the agent writes about it
        app.emit("agent", json!({"project": key, "provider": provider, "event": {"type": "draft_saved", "folder": v["folder"], "to": v["to"], "cc": v["cc"], "bcc": v["bcc"]}})).ok();
    }
    Ok(v)
}

/// A page's comments in the conversation's own workspace (the vault it runs in), never another's.
fn comments(app: &AppHandle, key: &str, name: &str, args: &Value) -> Result<Value, String> {
    let st = app.state::<crate::App>();
    let a = |k: &str| board_core::arg(args, k).unwrap_or_default();
    let path = a("path");
    if path.starts_with('/') || path.split('/').any(|p| p == "..") { return Err("path is relative to the conversation's workspace".into()); }
    let ws = st.sids.lock().unwrap().get(key).map(|s| s.vault.clone()).filter(|v| !v.is_empty());
    let folder = match ws { Some(v) => v, None => crate::need_vault(&st)? };
    let root = std::path::PathBuf::from(crate::vault::canon(&folder));
    let target = root.join(&path).to_string_lossy().into_owned();
    // a link inside the workspace does not lead an agent into another one
    if !std::fs::canonicalize(&target).is_ok_and(|real| real.starts_with(&root)) { return Err(format!("not a note of this workspace: {path}")); }
    if name == "list" { return tauri::async_runtime::block_on(crate::comments_of(&st, &target)).map(|v| v["threads"].clone()); }
    let id = crate::comment_add(&st, &target, "reply", &a("id"), &a("text"), "", &Value::Null, &[])?;
    Ok(json!({ "id": id }))
}

/// `conversation.send_file`: the file's path to the conversation as a `sent_files` event (what the app shows and the phone
/// fetches). A shared vault's conversation sends only files of its own workspace, as `comments` reads only those.
fn send_file(app: &AppHandle, key: &str, provider: &str, args: &Value) -> Result<Value, String> {
    let path = board_core::arg(args, "path").unwrap_or_default();
    let ws = app.state::<crate::App>().sids.lock().unwrap().get(key).map(|s| s.vault.clone()).filter(|v| !v.is_empty());
    sendable(&path, ws.as_deref())?;
    let id = format!("relay-send-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    app.emit("agent", json!({"project": key, "provider": provider, "event": {"type": "sent_files", "id": id, "files": [path]}})).ok();
    Ok(json!({ "sent": path }))
}
/// An absolute path to a file, inside `workspace` when the conversation has one.
fn sendable(path: &str, workspace: Option<&str>) -> Result<(), String> {
    if !std::path::Path::new(path).is_absolute() { return Err("path is an absolute path".into()); }
    let real = std::fs::canonicalize(path).ok().filter(|p| p.is_file()).ok_or_else(|| format!("not a file: {path}"))?;
    if workspace.is_some_and(|v| !real.starts_with(crate::vault::canon(v))) { return Err("this conversation sends only files of its own workspace".into()); }
    Ok(())
}

const KNOWLEDGE_MAX: usize = 20;
/// `knowledge.search` over `spaces` (shared_vaults::knowledge) with the note index of each (related::passages):
/// [{workspace, path, passage, score}], best first across them, at most `limit` (default 10, at most 20).
// ponytail: bm25 scores of separate indexes compared as they are, fine for a few workspaces. A shared scale if one
// big workspace keeps crowding out a small one.
fn knowledge(dir: &std::path::Path, spaces: &[crate::shared_vaults::Shared], args: &Value) -> Result<Value, String> {
    let a = |k: &str| board_core::arg(args, k);
    let limit = match a("limit") {
        None => 10,
        Some(n) => n.parse::<usize>().ok().filter(|n| (1..=KNOWLEDGE_MAX).contains(n)).ok_or("limit is a number from 1 to 20")?,
    };
    let only = a("workspace");
    let spaces: Vec<_> = spaces.iter().filter(|v| only.as_deref().is_none_or(|w| v.name.eq_ignore_ascii_case(w))).collect();
    if spaces.is_empty() {
        return Err(match only { Some(w) => format!("no knowledge workspace named '{w}' on this Mac"), None => "this Mac is a member of no knowledge workspace".into() });
    }
    let query = a("query").unwrap_or_default();
    let mut out = vec![];
    for v in spaces {
        for mut p in crate::related::passages(dir, &crate::vault::canon(&v.folder), &query, limit)? {
            p["workspace"] = json!(v.name);
            out.push(p);
        }
    }
    out.sort_by(|x, y| y["score"].as_f64().unwrap_or(0.0).total_cmp(&x["score"].as_f64().unwrap_or(0.0)));
    out.truncate(limit);
    Ok(json!(out))
}

fn reminder(app: &AppHandle, name: &str, args: &Value) -> Result<Value, String> {
    let (file, log, lang) = crate::rem_ctx(app)?;
    let a = |k: &str| board_core::arg(args, k);
    let today = chrono::Local::now().date_naive();
    let r = match name {
        "list" => return reminders::list(&file, today).map(|l| json!(l)),
        "add" => reminders::add(&file, &log, &a("text").unwrap_or_default(), &a("date").unwrap_or_default(), a("project").as_deref(), a("repeat").as_deref(), today).map(|id| json!({ "id": id })),
        act => reminders::act(&file, &log, act, &a("id").unwrap_or_default(), a("date").as_deref(), today).map(|d| json!({ "date": d })),
    };
    crate::tray::refresh(app);
    r.map_err(|e| crate::rem_err(lang, e))
}

// ---------- the CLI's side: `relay --cli …`, run by the agent

pub fn cli(args: &[String]) -> i32 {
    let key = std::env::var(CONVERSATION).unwrap_or_default();
    let res = match args.first().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => ask_app(&json!({ "conversation": key, "cmd": "list" })).map(|v| { print!("{}", help(&v)); Value::Null }),
        Some(action) => parse(&args[1..]).and_then(|a| ask_app(&json!({ "conversation": key, "cmd": "call", "action": action, "args": a }))),
    };
    match res {
        Ok(Value::Null) => 0,
        Ok(v) => { println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()); 0 }
        Err(e) => { eprintln!("relay: {e}"); 1 }
    }
}

/// `key=value …`, one JSON object, or `-` for a JSON object on stdin.
fn parse(rest: &[String]) -> Result<Value, String> {
    match rest {
        [one] if one == "-" => { let mut s = String::new(); std::io::stdin().read_to_string(&mut s).map_err(|e| e.to_string())?; serde_json::from_str(&s).map_err(|e| format!("stdin: {e}")) }
        [one] if one.trim_start().starts_with('{') => serde_json::from_str(one).map_err(|e| format!("arguments: {e}")),
        _ => rest.iter().map(|kv| kv.split_once('=').map(|(k, v)| (k.to_string(), json!(v))).ok_or_else(|| format!("'{kv}': arguments are key=value")))
            .collect::<Result<serde_json::Map<_, _>, _>>().map(Value::Object),
    }
}

fn ask_app(req: &Value) -> Result<Value, String> {
    let mut c = UnixStream::connect(sock()).map_err(|_| "the Relay app is not running".to_string())?;
    c.write_all(format!("{req}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&c).read_line(&mut line).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&line).map_err(|_| "no answer from the Relay app".to_string())?;
    if v["ok"] == true { Ok(v["result"].clone()) } else { Err(v["error"].as_str().unwrap_or("failed").to_string()) }
}

fn help(list: &Value) -> String {
    let mut out = String::from("Relay actions in this conversation. Run `relay <action> key=value …` (or one JSON object, or - for JSON on stdin).\nPolicy: auto runs, ask shows the user a card first, deny is refused.\n");
    for a in list.as_array().into_iter().flatten() {
        out += &format!("\n{}  [{}]  {}\n", a["action"].as_str().unwrap_or(""), a["policy"].as_str().unwrap_or(""), a["about"].as_str().unwrap_or(""));
        for x in a["args"].as_array().into_iter().flatten() { out += &format!("    {:<14} {}\n", x[0].as_str().unwrap_or(""), x[1].as_str().unwrap_or("")); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(ext: &str) -> &'static Item { Box::leak(Box::new(items().into_iter().find(|i| i.ext == ext && i.write).unwrap())) }

    #[test]
    fn policy_from_settings_then_default() {
        let w = item("productive");
        assert_eq!(chosen(&json!({}), w), Policy::Ask);
        assert_eq!(chosen(&json!({"productive": "auto"}), w), Policy::Auto);
        assert_eq!(chosen(&json!({"productive": {"*": "deny", w.id: "auto"}}), w), Policy::Auto);
        assert_eq!(chosen(&json!({"productive": {"*": "deny"}}), w), Policy::Deny);
        assert_eq!(chosen(&json!({"productive": "maybe"}), w), Policy::Ask);
        let auto = json!({"productive": "auto"});
        assert_eq!(effective(&auto, w, "codex"), Policy::Auto);
        assert_eq!(effective(&auto, w, "claude"), Policy::Auto);
        let draft = items().into_iter().find(|i| i.ext == "mail" && i.id == "save_draft").unwrap();
        assert_eq!(effective(&json!({}), &draft, "claude"), Policy::Auto);
        assert_eq!(effective(&json!({"mail": "auto"}), &draft, "pi"), Policy::Deny);
    }
    #[test]
    fn only_a_file_of_the_workspace_is_sent() {
        let d = std::env::temp_dir().join(format!("relay-send-{}", std::process::id()));
        let (ws, other) = (d.join("ws"), d.join("other"));
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let (inside, outside) = (ws.join("a.pdf"), other.join("b.pdf"));
        std::fs::write(&inside, "x").unwrap();
        std::fs::write(&outside, "x").unwrap();
        let (inside, outside, ws) = (inside.to_str().unwrap(), outside.to_str().unwrap(), ws.to_str().unwrap());
        assert!(sendable(inside, None).is_ok() && sendable(outside, None).is_ok());
        assert!(sendable(inside, Some(ws)).is_ok());
        assert!(sendable(outside, Some(ws)).is_err());
        assert!(sendable(ws, None).is_err(), "a folder");
        assert!(sendable(&format!("{ws}/missing.pdf"), None).is_err());
        assert!(sendable("a.pdf", None).is_err(), "relative");
        let item = items().into_iter().find(|i| i.ext == "conversation" && i.id == "send_file").unwrap();
        assert_eq!((item.default, item.write), (Policy::Auto, false));
        std::fs::remove_dir_all(d).ok();
    }
    #[test]
    fn access_is_on_unless_switched_off() {
        assert!(access(&json!({}), "trello") && access(&json!({"trello": "auto"}), "trello"));
        assert!(!access(&json!({"trello": {"access": false, "*": "auto"}}), "trello"));
        // the switch is no policy
        assert_eq!(chosen(&json!({"productive": {"access": true}}), item("productive")), Policy::Ask);
    }
    #[test]
    fn integration_reads_are_auto_and_listed_only_when_on() {
        let by = |e: &str, i: &str| items().into_iter().find(|x| x.ext == e && x.id == i).unwrap();
        for (e, i) in [("aikido", "repos"), ("aikido", "groups"), ("aikido", "issues"), ("aikido", "match"), ("buddy", "pipelines"), ("cloudbuild", "builds"), ("notion", "search"), ("notion", "read")] {
            let it = by(e, i);
            assert!(!it.write && it.default == Policy::Auto && effective(&json!({}), &it, "claude") == Policy::Auto, "{e}.{i}");
            assert!(listed(&it, &json!({}), || true) && !listed(&it, &json!({}), || false), "{e}.{i}: listed when set up and on");
            assert!(!listed(&it, &json!({ e: { "access": false } }), || true), "{e}.{i}: the user's switch");
            assert!(it.args.iter().all(|(n, _)| !["gcp_project", "location", "token", "client_id", "client_secret"].contains(n)), "{e}.{i}: no credentials as arguments");
        }
        // status answers when Aikido is off or has no client, unless the user switched agent access off
        let st = by("aikido", "status");
        assert!(listed(&st, &json!({}), || false) && !listed(&st, &json!({ "aikido": { "access": false } }), || true));
        let line = help(&json!([{ "action": "aikido.status", "about": st.about, "args": [], "policy": "auto" }]));
        assert!(line.contains("aikido.status  [auto]"), "{line}");
        assert!(not_set_up("aikido").starts_with("Aikido is not connected: Vault › Settings › Integrations › Aikido"));
        assert!(not_set_up("buddy").contains("Buddy") && not_set_up("cloudbuild").contains("Cloud Build") && not_set_up("trello").contains("not set up"));
    }
    #[test]
    fn a_vault_project_resolves_to_its_buddy_or_cloud_build_link() {
        let s = json!({ "buddy": { "Orchard": { "workspace": "acme", "project": "orchard-web" } }, "cloudbuild": { "Orchard": { "project": "orchard-web", "location": "" } } });
        let b = linked(&s, "buddy", &json!({ "project": "Orchard" })).unwrap();
        assert_eq!((&b["workspace"], &b["buddy_project"]), (&json!("acme"), &json!("orchard-web")));
        let c = linked(&s, "cloudbuild", &json!({ "project": "Orchard" })).unwrap();
        assert_eq!((&c["gcp_project"], &c["location"]), (&json!("orchard-web"), &json!("global")));
        // what the settings say wins over what the call says
        assert_eq!(linked(&s, "buddy", &json!({ "project": "Orchard", "workspace": "evil" })).unwrap()["workspace"], "acme");
        assert!(linked(&s, "buddy", &json!({ "project": "Nope" })).unwrap_err().contains("Vault › Settings › Projects"));
        assert!(linked(&s, "cloudbuild", &json!({ "project": "Nope" })).is_err());
        // several links: the call picks one of them, never one that is not linked
        let s = json!({ "cloudbuild": { "Orchard": [{ "project": "orchard-staging", "location": "europe-west1" }, { "project": "orchard-prod", "location": "europe-west1" }, { "project": "orchard-prod", "location": "us-central1" }] } });
        let err = linked(&s, "cloudbuild", &json!({ "project": "Orchard" })).unwrap_err();
        assert!(err.contains("orchard-staging in europe-west1") && err.contains("gcp_project="), "{err}");
        assert!(linked(&s, "cloudbuild", &json!({ "project": "Orchard", "gcp_project": "orchard-prod" })).is_err(), "two locations");
        let c = linked(&s, "cloudbuild", &json!({ "project": "Orchard", "gcp_project": "orchard-prod", "location": "us-central1" })).unwrap();
        assert_eq!((&c["gcp_project"], &c["location"]), (&json!("orchard-prod"), &json!("us-central1")));
        assert_eq!(linked(&s, "cloudbuild", &json!({ "project": "Orchard", "gcp_project": "orchard-staging" })).unwrap()["location"], "europe-west1");
        assert!(linked(&s, "cloudbuild", &json!({ "project": "Orchard", "gcp_project": "evil-project" })).is_err());
        let n = json!({ "notion": { "Orchard": { "id": "0b1d2e3f4a5b6c7d8e9f001122334450", "kind": "page", "title": "Orchard" }, "Beacon": { "id": "0b1d2e3f4a5b6c7d8e9f001122334451", "kind": "data_source", "title": "Meetings" } } });
        assert_eq!(linked(&n, "notion", &json!({ "project": "Orchard", "page": "evil" })).unwrap()["page"], "0b1d2e3f4a5b6c7d8e9f001122334450");
        let w = json!({ "notion": { "Orchard": { "id": "0b1d2e3f4a5b6c7d8e9f001122334450", "kind": "page", "title": "Orchard", "workspace": "0b1d2e3f4a5b6c7d8e9f0011223344bb" } } });
        assert_eq!(linked(&w, "notion", &json!({ "project": "Orchard", "workspace": "Other" })).unwrap()["workspace"], "0b1d2e3f4a5b6c7d8e9f0011223344bb", "the link's workspace wins");
        assert_eq!(linked(&n, "notion", &json!({ "project": "Beacon" })).unwrap()["data_source"], "0b1d2e3f4a5b6c7d8e9f001122334451");
        assert!(linked(&n, "notion", &json!({ "project": "Nope" })).unwrap_err().contains("Vault › Settings › Projects"));
        // other extensions' arguments pass untouched
        assert_eq!(linked(&s, "productive", &json!({ "project": "7" })).unwrap(), json!({ "project": "7" }));
        assert_eq!(linked(&s, "buddy", &json!({ "workspace": "acme", "buddy_project": "x" })).unwrap(), json!({ "workspace": "acme", "buddy_project": "x" }));
    }
    #[test]
    fn a_search_gives_no_line_of_a_conversation_that_read_mail() {
        let mut rows = json!([{"key": "c:login", "said": "the login form"}, {"key": "c:mail", "said": "Dear Sofie"}, {"said": "no key"}]);
        without_mail(&mut rows, |k| k == "c:mail");
        assert_eq!(rows, json!([{"key": "c:login", "said": "the login form"}]));
    }

    #[test]
    fn a_conversation_with_mail_text_asks_before_it_changes_another() {
        let all = items();
        let it = |id: &str| all.iter().find(|i| i.ext == "conversation" && i.id == id).unwrap();
        assert_eq!(effective(&json!({}), it("send"), "claude"), Policy::Ask);
        assert_eq!(guarded(Policy::Auto, it("send"), || true), Policy::Ask);
        // the microphone and throwing a recording away: a card each time, whatever the user's policy
        let (meeting, runs) = (|id: &str| all.iter().find(|i| i.ext == "meeting" && i.id == id).unwrap(), json!({"meeting": {"*": "auto", "record": "auto"}}));
        assert_eq!(effective(&runs, meeting("record"), "claude"), Policy::Ask);
        assert_eq!(effective(&runs, meeting("cancel_recording"), "claude"), Policy::Ask);
        assert_eq!(effective(&runs, meeting("stop_recording"), "claude"), Policy::Auto);
        for id in ["review", "merge"] {
            assert_eq!(effective(&json!({"pr": "auto"}), all.iter().find(|i| i.ext == "pr" && i.id == id).unwrap(), "claude"), Policy::Ask);
        }
        assert_eq!(effective(&json!({"meeting": "deny"}), meeting("record"), "claude"), Policy::Deny);
        assert_eq!(guarded(Policy::Auto, it("send"), || false), Policy::Auto);
        assert_eq!(guarded(Policy::Deny, it("send"), || true), Policy::Deny);
        assert_eq!(guarded(Policy::Auto, it("list"), || true), Policy::Auto);
    }
    #[test]
    fn the_inventory_names_actions_that_exist() {
        let v: Value = serde_json::from_str(include_str!("../../commands/coverage.json")).unwrap();
        for name in v["has"].as_object().unwrap().keys() {
            assert!(items().iter().any(|i| format!("{}.{}", i.ext, i.id) == *name), "{name}");
        }
        assert!(IN_WINDOW.iter().all(|w| Policy::parse(w.default).is_some() && (!w.write || w.default == "ask") && (!w.always_asks || w.write)));
    }
    #[test]
    fn every_action_has_a_unique_name() {
        let names: Vec<String> = items().iter().map(|i| format!("{}.{}", i.ext, i.id)).collect();
        let mut d = names.clone(); d.sort(); d.dedup();
        assert_eq!(d.len(), names.len());
        assert!(names.contains(&"productive.add_time".into()) && names.contains(&"reminders.add".into()) && names.contains(&"calendar.meetings".into()) && names.contains(&"trello.create_card".into()));
    }
    #[test]
    fn knowledge_search_gives_passages_only_of_the_flagged_workspaces() {
        let d = std::env::temp_dir().join(format!("relay-knowledge-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        let (data, dir) = (d.join("data"), d.join("data/index"));
        std::fs::create_dir_all(&data).unwrap();
        let space = |id: &str, name: &str, team: bool, nohistory: bool| json!({"id": id, "name": name, "host": "h", "port": 1, "fp": "f", "folder": d.join(name).to_string_lossy(), "team": team, "nohistory": nohistory});
        let s = json!({"vault": d.join("Own").to_string_lossy(), "sharedVaults": [space("0000000000000001", "Know", true, true), space("0000000000000002", "Client", true, false), space("0000000000000003", "Nokey", false, false)]});
        for w in ["Own", "Know", "Client", "Nokey"] {
            std::fs::create_dir_all(d.join(w).join("Notes")).unwrap();
            std::fs::write(d.join(w).join("Notes/Rates.md"), format!("---\ntype: Document\nauthor: someone\n---\nIntro.\nThe zebracache rate limit in {w} is 60 per minute\n")).unwrap();
        }
        for i in 0..25 { std::fs::write(d.join(format!("Know/Notes/More {i}.md")), format!("zebracache note {i}\n")).unwrap(); }
        // only the team workspace without history, never the own vault, one with history or a personal shared one
        let spaces = crate::shared_vaults::knowledge(&s);
        assert_eq!(spaces.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), vec!["Know"]);
        let run = |a: Value| knowledge(&dir, &spaces, &a);
        let hits = run(json!({"query": "zebracache rate"})).unwrap();
        let first = &hits[0];
        assert_eq!(first["path"], "Notes/Rates.md");
        assert_eq!(first["workspace"], "Know");
        assert_eq!(first["passage"], "The zebracache rate limit in Know is 60 per minute");
        assert!(first["score"].as_f64().unwrap() > 0.0);
        // nothing on who or when: exactly these four fields, on every hit
        for h in run(json!({"query": "zebracache"})).unwrap().as_array().unwrap() {
            let mut keys: Vec<&str> = h.as_object().unwrap().keys().map(String::as_str).collect();
            keys.sort();
            assert_eq!(keys, ["passage", "path", "score", "workspace"]);
        }
        // the limit: 10 by default, at most 20
        assert_eq!(run(json!({"query": "zebracache"})).unwrap().as_array().unwrap().len(), 10);
        assert_eq!(run(json!({"query": "zebracache", "limit": "20"})).unwrap().as_array().unwrap().len(), 20);
        assert_eq!(run(json!({"query": "zebracache", "limit": 3})).unwrap().as_array().unwrap().len(), 3);
        assert!(run(json!({"query": "zebracache", "limit": "21"})).is_err() && run(json!({"query": "zebracache", "limit": "0"})).is_err());
        // an empty query: refused by the arguments' check, and a query without words finds nothing
        let it = items().into_iter().find(|i| i.ext == "knowledge").unwrap();
        assert!(!it.write && it.default == Policy::Auto);
        assert!(check_args(it.args, &json!({"query": ""})).is_err());
        assert_eq!(run(json!({"query": " ?! "})).unwrap(), json!([]));
        // one workspace by name, an unknown or unflagged one is refused
        assert_eq!(run(json!({"query": "zebracache", "workspace": "know", "limit": 1})).unwrap()[0]["workspace"], "Know");
        assert!(run(json!({"query": "zebracache", "workspace": "Client"})).unwrap_err().contains("no knowledge workspace"));
        assert!(knowledge(&dir, &[], &json!({"query": "zebracache"})).unwrap_err().contains("no knowledge workspace"));
        std::fs::remove_dir_all(&d).ok();
    }
    #[test]
    fn settings_leaves_out_what_windows_refuses_everyone() {
        let all = items();
        assert!(all.iter().all(|it| !unproven(it, true)));
        let left_out = |ext: &str, id: &str| unproven(all.iter().find(|i| i.ext == ext && i.id == id).unwrap(), false);
        assert!(left_out("conversation", "read") && left_out("pr", "merge") && left_out("calendar", "meetings"));
        assert!(!left_out("reminders", "add") && !left_out("knowledge", "search"));
    }
    #[test]
    fn only_a_traced_caller_searches_the_knowledge_workspaces() {
        let all = items();
        let it = |ext: &str, write: bool| all.iter().find(|i| i.ext == ext && i.write == write).unwrap();
        // a process that only named a running conversation: no knowledge, none of the user's own reads
        assert_eq!(refused(it("knowledge", false), false, || false), Some(NOT_TRACED));
        let own = |shared_no_read| if TRACE_PROVES { shared_no_read } else { Some(WINDOWS_NO_READ) };
        assert_eq!(refused(it("reminders", false), false, || false), own(Some(crate::SHARED_NO_READ)));
        // traced: the knowledge workspaces from any conversation, also one in a shared vault
        assert_eq!(refused(it("knowledge", false), true, || true), None);
        assert_eq!(refused(it("reminders", false), true, || true), own(Some(crate::SHARED_NO_READ)));
        assert_eq!(refused(it("reminders", false), true, || false), own(None));
        // the user's conversations: only for a proven caller, the window keeps them to its own workspace
        let read = all.iter().find(|i| i.ext == "conversation" && i.id == "read").unwrap();
        assert_eq!(refused(read, false, || false), if TRACE_PROVES { Some(NOT_TRACED) } else { Some(WINDOWS_NO_READ) });
        assert_eq!(refused(read, true, || true), if TRACE_PROVES { None } else { Some(WINDOWS_NO_READ) });
        // the user's day and pull requests: never from a shared vault, to read or to change
        for (ext, id) in [("today", "queue"), ("today", "snooze"), ("pr", "read"), ("pr", "merge")] {
            let day = all.iter().find(|i| i.ext == ext && i.id == id).unwrap();
            assert_eq!(refused(day, true, || true), if TRACE_PROVES { Some(SHARED_NO_DAY) } else { Some(WINDOWS_NO_READ) });
            assert_eq!(refused(day, true, || false), if TRACE_PROVES { None } else { Some(WINDOWS_NO_READ) });
        }
        // writing to the user and the other actions are as before
        assert_eq!(refused(it("reminders", true), false, || true), None);
        assert_eq!(refused(it("comments", false), false, || false), Some(NOT_TRACED));
        assert_eq!(refused(it("comments", false), true, || true), None);
    }
    #[test]
    fn cli_arguments() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(parse(&s(&["title=Fix it", "project=3"])).unwrap(), json!({"title": "Fix it", "project": "3"}));
        assert_eq!(parse(&s(&["note=a=b"])).unwrap(), json!({"note": "a=b"}));
        assert_eq!(parse(&s(&[r#"{"minutes": 90}"#])).unwrap(), json!({"minutes": 90}));
        assert_eq!(parse(&[]).unwrap(), json!({}));
        assert!(parse(&s(&["oops"])).is_err());
        let h = help(&json!([{"action": "trello.create_card", "policy": "ask", "about": "Create", "args": [["list", "list id"]]}]));
        assert!(h.contains("trello.create_card  [ask]  Create") && h.contains("    list           list id"));
    }
}
