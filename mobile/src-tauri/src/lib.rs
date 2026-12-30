//! Relay on a phone: a remote control for the conversations on a relay-server, paired as a device of the laptop
//! (Settings › Machines › Add phone). The commands and the `agent` events have the desktop app's names and shapes
//! (src-tauri/src/lib.rs), so the webview's conversation code runs on both; only what a phone does is here. Every
//! conversation runs on the server: the phone follows it (several devices at once, see relay-remote's broker), sends
//! messages and answers its cards. An agent's lines are read with the same parser as on the laptop (agent-registry).
//! A conversation the laptop shares from its own Mac (`/share-phone`) is listed and followed the same way; the server
//! passes it through to the Mac, and relay-remote signs every line this phone sends to it (relay_remote::share).

use agent_core::{pending, AgentProvider, Event, Image, Turn};
use relay_remote::broker::{frame, Frame};
use relay_remote::client::{self, Client};
use relay_remote::link::{host_cards, held, rp, told, Link, Opened, NO_ANSWER, NO_MESSAGE, WAIT};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use std::{fs, thread};
use tauri::{AppHandle, Emitter, Manager, State};

// only Android calls it (through JNI); its tests run everywhere
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod headless;
mod progress;
mod back;
mod lock;
mod push;
mod record;
mod share;
mod speech;
// the counts for JNI are only called on Android; its tests run everywhere
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod widget;
mod sealed;

/// A conversation this phone follows: what goes to its agent's stdin, its pid there (for stop), and which connection
/// this is (`gen`), so a replaced one ending does not drop its successor.
struct Live { stdin: Box<dyn Write + Send>, pid: u32, gen: u64 }

/// The `stdin` of a conversation followed through its host: what it says goes as commands (`Link::run`), never raw.
struct Commands;
impl Write for Commands {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> { Err(std::io::Error::other("lines go to a hosted conversation as commands")) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

#[derive(Default)]
struct App {
    /// the conversations followed through their host, by key
    links: Mutex<HashMap<String, Arc<Link>>>,
    live: Mutex<HashMap<String, Live>>,
    /// the conversations to follow again when the app comes back (iOS and Android close sockets in the background)
    wanted: Mutex<HashSet<String>>,
    /// the turns in flight per conversation, as this phone saw them
    turns: Mutex<HashMap<String, u32>>,
    /// open permission cards, raised from the conversations' own lines
    cards: Mutex<Vec<pending::Request>>,
    /// how each followed conversation answers its own questions, as its host's state last said ("" asks the user)
    autos: Mutex<HashMap<String, String>>,
    /// the agent of each conversation the server listed or this phone started (`agent`)
    agents: Mutex<HashMap<String, &'static dyn AgentProvider>>,
    /// the conversations the last list said run on the laptop's Mac: never started on the server
    shared: Mutex<HashSet<String>>,
    /// what the server saw at the last list: the cards open in ALL conversations (also those this phone does not
    /// follow) and the conversations whose turn runs
    remote: Mutex<(Vec<pending::Request>, HashSet<String>)>,
    /// the cards this phone answered: the server may list them until the conversation's next line closes them
    answered: Mutex<HashSet<String>>,
    /// the last connection number handed out (Live::gen)
    gen: std::sync::atomic::AtomicU64,
    /// what the phone read of its conversations' transcripts
    transcripts: relay_remote::transcripts::Transcripts,
    /// the conversation opened last: followed again before the others
    front: Mutex<String>,
    /// when the app went to the background. A SystemTime: an Instant stands still while the phone sleeps
    left: Mutex<Option<SystemTime>>,
    /// the server's logins with their limits as last read, and when: each read is a request to Anthropic per login
    usage: Mutex<Option<(std::time::Instant, Vec<Value>)>>,
}

impl App {
    fn link(&self, key: &str) -> Option<Arc<Link>> { held(&self.links).get(key).cloned() }
    /// The agent conversation `key` runs on: Claude Code until the server or a start said another.
    fn agent(&self, key: &str) -> &'static dyn AgentProvider { self.agents.lock().unwrap().get(key).copied().unwrap_or(agent_registry::PROVIDERS[0]) }
}

/// The server's cards of the conversations this phone does not follow through their host: for those the host's state is
/// the truth, and the server's list is only as old as its last poll.
fn unhosted(remote: &[pending::Request], links: &HashMap<String, Arc<Link>>) -> Vec<pending::Request> {
    remote.iter().filter(|r| !links.contains_key(&r.project)).cloned().collect()
}

/// The cards the phone shows: the ones raised in conversations it follows (its own lines, the ones it can answer), plus
/// the server's, so a card whose line went with a dead connection shows too, and the list says what waits before any is
/// opened. Not the ones answered here, which the server may still list. The server's old cards (not answered through
/// the pipe) never count.
fn merged_cards(mut local: Vec<pending::Request>, remote: &[pending::Request], answered: &HashSet<String>) -> Vec<pending::Request> {
    for r in remote {
        if r.relay && !answered.contains(&r.id) && !local.iter().any(|l| l.id == r.id) { local.push(r.clone()); }
    }
    local.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    local
}

/// The card to answer by id: one of this phone's own, else one only the server knows (a conversation not followed yet).
fn find_card(local: &[pending::Request], remote: &[pending::Request], id: &str) -> Option<pending::Request> {
    local.iter().chain(remote.iter().filter(|r| r.relay)).find(|r| r.id == id).cloned()
}

/// The server's conversations (`Client::listing`), the agent of each kept: a line is written and read by its own agent's rules.
type Listing = (Vec<relay_remote::broker::Meta>, HashMap<String, String>, HashMap<String, String>, Vec<String>);
fn listing(app: &AppHandle, c: &Client) -> Result<Listing, String> {
    let l = c.listing()?;
    l.0.iter().for_each(|m| knows(app, &m.key, &m.provider));
    Ok(l)
}
fn knows(app: &AppHandle, key: &str, provider: &str) {
    let agent = agent_registry::get_or_first(Some(provider));
    app.state::<App>().agents.lock().unwrap().insert(key.into(), agent);
    progress::agent(app, key, agent);
}

/// What a conversation's next line says about its open cards (`AgentProvider::closes`, the rule the Mac and
/// relay-server use too). This is how a card answered on another device (the laptop) goes away here.
fn close_cards(agent: &dyn AgentProvider, cards: &mut Vec<pending::Request>, key: &str, ev: &Value, replay: bool) {
    if agent.standing(key, ev).closing { cards.retain(|c| c.project != key || !agent.closes(c, ev, replay)); }
}

/// The app's data folder: the sealed secrets (sealed.rs) and where the paired server is (`server.json`, no secret).
fn dir(app: &AppHandle) -> Result<PathBuf, String> { app.path().app_data_dir().map_err(|e| e.to_string()) }

fn saved(app: &AppHandle) -> Result<Value, String> {
    serde_json::from_str(&fs::read_to_string(dir(app)?.join("server.json")).map_err(|_| "not paired yet")?).map_err(|e| e.to_string())
}
fn server(app: &AppHandle) -> Result<Client, String> { Ok(client_of(&saved(app)?, sealed::load(app, &dir(app)?)?)) }
fn client_of(s: &Value, secrets: sealed::Secrets) -> Client {
    Client::with_hosts(&hosts_of(s), s["port"].as_u64().unwrap_or(0) as u16, s["fp"].as_str().unwrap_or(""), secrets.id).with_link(secrets.link)
}
/// The server's addresses in the order they are tried: `hosts`, or `host` in a server.json from before there were several.
fn hosts_of(s: &Value) -> Vec<String> {
    match s["hosts"].as_array() {
        Some(a) => a.iter().filter_map(|h| h.as_str().map(String::from)).collect(),
        None => s["host"].as_str().map(String::from).into_iter().collect(),
    }
}
/// The mirrored vault on the server, where the conversations run (their transcripts are found by it).
fn vault_there(c: &Client) -> Result<String, String> { Ok(format!("{}/vault", c.info()?.work)) }

// The commands that talk to the server are `async`: a plain command runs on the main thread, and a slow or
// unreachable server froze the app for the whole timeout (no spinner, no error until it gave up).

/// Pair with the line Relay on the laptop made for this phone (Settings › Machines › Add phone), and keep where the
/// server is and the key to the laptop's mirror there.
#[tauri::command(async)]
fn pair(app: AppHandle, line: String, name: String) -> Result<Value, String> {
    let d = dir(&app)?;
    let mut secrets = sealed::load_to_pair(&app, &d)?;
    let (l, info) = client::pair(&line, &secrets.id, &name).inspect_err(|e| eprintln!("relay: pairing failed: {e}"))?;
    secrets.mirror = l.key.clone();
    secrets.link = l.link.clone();
    sealed::save(&app, &d, &secrets)?;
    let s = json!({"hosts": l.hosts(), "port": l.port, "fp": l.fp});
    fs::write(d.join("server.json"), s.to_string()).map_err(|e| e.to_string())?;
    app.state::<App>().transcripts.clear();
    Ok(json!({"server": s, "info": info}))
}

/// Where the paired server is: `hosts` in the order they are tried, its `port`, and `via`, the one that answered last
/// (null before any did), and `ntfy`, the topic its notifications go to (null without the mirror's key).
#[tauri::command]
fn machine(app: AppHandle) -> Result<Value, String> {
    let ntfy = sealed::load(&app, &dir(&app)?)?.mirror.map(|k| relay_remote::sync::ntfy_url(&k));
    let s = saved(&app)?;
    let (hosts, port) = (hosts_of(&s), s["port"].as_u64().unwrap_or(0) as u16);
    let used = s["fp"].as_str().and_then(client::last_good);
    let via = hosts.iter().find(|h| Some(relay_remote::proto::addr(h, port)) == used);
    Ok(json!({"hosts": hosts, "port": port, "via": via, "ntfy": ntfy}))
}

/// Replace the addresses of the paired server (at least one, each as a pairing line carries them). The certificate
/// stays pinned, so an address that is not the server fails to connect instead of being trusted.
#[tauri::command]
fn set_hosts(app: AppHandle, hosts: Vec<String>) -> Result<(), String> {
    if hosts.is_empty() || !hosts.iter().all(|h| relay_remote::proto::valid_host(h)) { return Err("not an address".into()); }
    let mut s = saved(&app)?;
    s["hosts"] = json!(hosts);
    s.as_object_mut().map(|o| o.remove("host"));
    fs::write(dir(&app)?.join("server.json"), s.to_string()).map_err(|e| e.to_string())
}

/// What the server says about itself. A locked mirror (the server restarted, the laptop is closed) is opened with the
/// key from pairing, so conversations there can start again.
#[tauri::command(async)]
fn info(app: AppHandle) -> Result<Value, String> {
    let c = server(&app)?;
    let info = c.info()?;
    if info.mirror_open { return Ok(json!(info)); }
    let Some(key) = sealed::load(&app, &dir(&app)?)?.mirror else { return Ok(json!(info)) };
    c.unlock(&key)?;
    Ok(json!(c.info()?))
}

/// The server's relay-server version, also when it speaks another protocol, and whether it takes this phone's version
/// (`target`) as an update: one that is older, on Linux (relay-server upgrade.rs install_release) or Relay on a Mac
/// (`update_app`).
#[tauri::command(async)]
fn server_version(app: AppHandle) -> Result<Value, String> {
    let i = server(&app)?.info_any()?;
    let target = app.package_info().version.to_string();
    Ok(json!({"version": i.version, "target": target, "update": (i.app_update || i.update && i.os == "linux") && newer(&target, &i.version)}))
}
/// The server updated to this phone's version: it downloads the official release itself and restarts. Resolves with
/// {version} once the server answers with it. Relay on a Mac goes to the newest release, and answers {busy}, how many
/// conversations work there, instead of stopping them without `force`.
#[tauri::command(async)]
fn server_update(app: AppHandle, force: bool) -> Result<Value, String> {
    use relay_remote::client::Updating;
    let c = server(&app)?;
    let target = app.package_info().version.to_string();
    match c.update_release(&target, force)? {
        Updating::Busy(n) => Ok(json!({"busy": n})),
        Updating::To(v) if c.back_with(&v) => Ok(json!({"version": v})),
        Updating::To(v) => Err(format!("the server took {v} but did not come back with it")),
    }
}
/// `a` is a later version than `b` ("0.0.10" after "0.0.9"), as relay-server's upgrade.rs compares them.
fn newer(a: &str, b: &str) -> bool {
    let parse = |v: &str| v.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parse(a) > parse(b)
}

/// The laptop's conversations on the server: [{key, title, provider, model, effort, sid, shared, busy}], `sid` and
/// `title` (the first thing said in it) where the server saw them, `shared` for one that runs on the laptop's Mac,
/// `busy` for a turn that runs now. The cards open in any of them are kept for `pending`.
#[tauri::command(async)]
fn conversations(app: AppHandle, state: State<App>) -> Result<Value, String> {
    let c = server(&app)?;
    let (metas, sids, titles, shared) = listing(&app, &c)?;
    *state.shared.lock().unwrap() = shared.iter().cloned().collect();
    progress::titles(&app, titles.clone());
    // a server that does not track them yet (older) answers without: the list still shows
    if let Ok((cards, busy)) = c.pending_state() {
        *state.remote.lock().unwrap() = (cards.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect(), busy.into_iter().collect());
    }
    let busy = state.remote.lock().unwrap().1.clone();
    Ok(json!(metas.iter().map(|m| json!({"key": m.key, "title": titles.get(&m.key), "provider": m.provider, "model": m.model, "effort": m.effort, "account": m.account,
        "sid": sids.get(&m.key), "shared": shared.contains(&m.key), "busy": busy.contains(&m.key)})).collect::<Vec<_>>()))
}

/// The conversations whose agent runs, with the turns each has in flight as this phone saw them (desktop: `running`).
#[tauri::command(async)]
fn running(app: AppHandle, state: State<App>) -> Result<HashMap<String, u32>, String> {
    let (metas, _, _, shared) = listing(&app, &server(&app)?)?;
    let turns = state.turns.lock().unwrap();
    // a stopped conversation is listed too, with pid 0; one shared from the Mac has none here either
    Ok(metas.into_iter().filter(|m| m.pid > 0 || shared.contains(&m.key)).map(|m| { let n = turns.get(&m.key).copied().unwrap_or(0); (m.key, n) }).collect())
}

/// A message to a conversation: followed first (taken up again, or started on the server from the laptop's profile,
/// resuming its session when there is one), then written to its agent. `provider`: the agent a new one starts on.
#[tauri::command(async)]
fn send(app: AppHandle, state: State<App>, project: String, text: String, images: Option<Vec<Value>>, model: Option<String>, effort: Option<String>, provider: Option<String>) -> Result<(), String> {
    if let Some(p) = provider.filter(|_| !state.agents.lock().unwrap().contains_key(&project)) { knows(&app, &project, &p); }
    follow(&app, &state, &project, model.as_deref().unwrap_or(""), effort.as_deref().unwrap_or(""), false)?;
    progress::title_if_new(&app, &project, &text);
    let images: Vec<Image> = images.unwrap_or_default().into_iter().filter_map(|i| serde_json::from_value(i).ok()).collect();
    let line = state.agent(&project).input(&Turn { text, images, human: true }).ok_or("no input")?;
    if let Some(link) = state.link(&project) {
        told(link.run(WAIT, "input", json!({"line": line}), true), NO_MESSAGE)?;
        *state.turns.lock().unwrap().entry(project).or_default() += 1;
        return Ok(());
    }
    let mut live = state.live.lock().unwrap();
    let x = live.get_mut(&project).ok_or("the conversation went away")?;
    writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).map_err(|e| e.to_string())?;
    *state.turns.lock().unwrap().entry(project).or_default() += 1;
    Ok(())
}

/// Follow a conversation without writing to it (opening it on the phone): what it says from now on comes as events.
#[tauri::command(async)]
fn open(app: AppHandle, state: State<App>, project: String) -> Result<(), String> {
    state.front.lock().unwrap().clone_from(&project);
    follow(&app, &state, &project, "", "", false)
}

/// Stop a conversation's agent on the server, as on the laptop. It stays followed until that worked: one that could not be
/// reached goes on, and what it says still comes. None that runs is stopped already.
#[tauri::command(async)]
fn stop(app: AppHandle, state: State<App>, project: String) -> Result<(), String> {
    let c = server(&app)?;
    let live = state.live.lock().unwrap().get(&project).map(|x| (x.pid, x.gen));
    let pid = match live { Some((pid, _)) => Some(pid), None => headless::agent_pid(&c, &project)? };
    // before the agent's exit comes: nobody wants its successor then
    let wanted = state.wanted.lock().unwrap().remove(&project);
    if let Some(Err(e)) = pid.map(|p| c.kill(&project, p)) {
        if wanted {
            state.wanted.lock().unwrap().insert(project.clone());
            // its connection may have gone meanwhile, when nobody wanted it back
            if !state.live.lock().unwrap().contains_key(&project) { reconnect(app.clone(), project); }
        }
        return Err(e);
    }
    if let Some((_, gen)) = live { release(&mut state.live.lock().unwrap(), &project, gen); }
    Ok(())
}

/// Close a conversation from the list, as the laptop closes one: its agent stops, its session stays. One shared from
/// the laptop's Mac is closed there (signed like every line to it), which stops sharing it; one on the server is
/// forgotten there (stopped, and off the server's list). Neither transcript goes.
#[tauri::command(async)]
fn close(app: AppHandle, state: State<App>, project: String) -> Result<(), String> {
    if !state.shared.lock().unwrap().contains(&project) {
        state.live.lock().unwrap().remove(&project);
        state.wanted.lock().unwrap().remove(&project);
        return server(&app)?.forget(&project);
    }
    state.live.lock().unwrap().remove(&project);
    state.wanted.lock().unwrap().remove(&project);
    server(&app)?.close(&project)
}

/// The desktop's banner for a turn that ended while its window was away (the conversation code asks for it): the
/// phone hears about its conversations from relay-server's notifications (ntfy) instead, so nothing here.
#[tauri::command]
fn notify() {}

/// The board pipelines on the laptop's Mac, as it last published them (relay-server keeps the snapshot): `{rev, work}`,
/// no `work` when `rev` is the one this phone has.
#[tauri::command(async)]
fn work_get(app: AppHandle, rev: Option<u64>) -> Result<Value, String> { server(&app)?.work_get(rev.unwrap_or(0)) }

/// How long the logins' limits stay as read: the desktop asks every 5 minutes as well.
const USAGE_FRESH: Duration = Duration::from_secs(300);
/// The server's Claude logins (`dir` "" is its own) with their limits, as the server read them: the last answer while it
/// is younger than 5 minutes, else a new read (up to 20 s, a request per login). `fresh` reads anyway (a refresh).
#[tauri::command(async)]
fn server_usage(app: AppHandle, state: State<App>, fresh: Option<bool>) -> Result<Vec<Value>, String> {
    if let Some((at, logins)) = state.usage.lock().unwrap().as_ref() {
        if fresh != Some(true) && at.elapsed() < USAGE_FRESH { return Ok(logins.clone()); }
    }
    let logins = server(&app)?.claude_accounts()?;
    *state.usage.lock().unwrap() = Some((std::time::Instant::now(), logins.clone()));
    Ok(logins)
}

/// A command for a pipeline (pause, ignore, answer, change, merge), signed here and checked by the Mac before it does
/// anything (relay_remote::share). `{text}`: what the Mac says it did; "the Mac does not answer" while it is closed.
#[tauri::command(async)]
fn work_cmd(app: AppHandle, cmd: Value) -> Result<Value, String> { server(&app)?.work_cmd(&cmd) }

/// The open cards, as the desktop's `pending` gives them.
#[tauri::command]
fn pending(state: State<App>) -> Vec<Value> {
    let remote = unhosted(&state.remote.lock().unwrap().0, &held(&state.links));
    let cards = merged_cards(state.cards.lock().unwrap().clone(), &remote, &state.answered.lock().unwrap());
    cards.iter().map(|r| serde_json::to_value(r).unwrap_or_default()).collect()
}

/// How a conversation answers its own questions while nobody is there: `{mode, live}`, as the Mac's command of that name.
#[tauri::command]
fn conversation_answers(state: State<App>, key: String) -> Value {
    json!({"mode": state.autos.lock().unwrap().get(&key).cloned().unwrap_or_default(), "live": state.link(&key).is_some()})
}
/// Sets it on the conversation's host (relay-remote's broker keeps it); a command without a result is taken back.
#[tauri::command(async)]
fn set_conversation_answers(state: State<App>, key: String, mode: String) -> Result<(), String> {
    let link = state.link(&key).ok_or("Send a message first: this is set on the running conversation")?;
    told(link.run(WAIT, "auto", json!({"mode": mode}), true), "There is no connection to the conversation right now: nothing was changed")
        .map_err(|why| if why == "unknown command" { "This conversation's agent was started by an older Relay: it takes this once it has restarted".into() } else { why })?;
    state.autos.lock().unwrap().insert(key, mode);
    Ok(())
}

/// Answer a card: its agent's answer line goes to its conversation, which is followed first when it is not (a card only
/// the server listed). The other device's copy of the card closes when the conversation's next line says so (`read`).
#[tauri::command(async)]
fn answer(app: AppHandle, state: State<App>, id: String, decision: Value) -> Result<(), String> {
    let remote = unhosted(&state.remote.lock().unwrap().0, &held(&state.links));
    let r = find_card(&state.cards.lock().unwrap(), &remote, &id).ok_or("no such card")?;
    let line = agent_registry::get_or_first(Some(&r.provider)).respond(&r, &decision).ok_or("no answer for this card")?;
    let followed = follow(&app, &state, &r.project, "", "", false);
    // through its host the card goes away with the host's state, not here. Without a connection the answer is still kept
    // for the next one (`reconnect` is on its way), with no wait for a result that cannot come
    if let Some(link) = state.link(&r.project) {
        return told(link.run(if followed.is_ok() { WAIT } else { Duration::ZERO }, "answer", json!({"id": id, "decision": decision}), false), NO_ANSWER);
    }
    followed?;
    {
        let mut live = state.live.lock().unwrap();
        let x = live.get_mut(&r.project).ok_or("the conversation went away")?;
        writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).map_err(|e| e.to_string())?;
    }
    state.answered.lock().unwrap().insert(id.clone());
    state.cards.lock().unwrap().retain(|c| c.id != id);
    state.remote.lock().unwrap().0.retain(|c| c.id != id);
    Ok(())
}

/// A conversation's whole transcript (desktop: `history`), of which only what this phone has not read yet is downloaded.
#[tauri::command(async)]
fn history(app: AppHandle, state: State<App>, project: String) -> Result<tauri::ipc::Response, String> {
    let c = server(&app)?;
    let shared = state.shared.lock().unwrap().contains(&project);
    // the text goes to the webview as it is: JSON, never parsed and written again here
    state.transcripts.read(&project, |have| match c.history_key(&project, have) {
        Ok(v) if shared || v["sid"].is_string() || v["items"].as_array().is_some_and(|a| !a.is_empty()) => Ok(v),
        Err(e) if shared || e != "no such conversation" => Err(e),
        // nothing was said in it yet, or
        // shortcut: a server from before 0.0.88 does not find a session by its conversation: only the `[]` stays when no
        // server that old can be paired with
        _ => {
            let Some(sid) = c.list_sessions()?.1.remove(&project) else { return Ok(json!({"items": []})) };
            Ok(json!({"items": c.history(&sid, 0, &vault_there(&c)?)?.0}))
        }
    }).map(tauri::ipc::Response::new)
}

/// A transcript by session id from an offset (desktop: `history_sid`): {items, next}.
#[tauri::command(async)]
fn history_sid(app: AppHandle, sid: String, from: Option<u64>) -> Result<Value, String> {
    if !agent_core::safe_id(&sid) { return Ok(json!({"items": [], "next": 0})); }
    let c = server(&app)?;
    let (items, next) = c.history(&sid, from.unwrap_or(0), &vault_there(&c)?)?;
    Ok(json!({"items": items, "next": next}))
}

/// A subagent's transcript from an offset (desktop: `agent_history`): {items, next}. None yet for a conversation shared
/// from the laptop's Mac: the Mac does not pass subagent transcripts on.
#[tauri::command(async)]
fn agent_history(app: AppHandle, key: String, id: String, from: Option<u64>) -> Result<Value, String> {
    let none = json!({"items": [], "next": 0});
    if app.state::<App>().shared.lock().unwrap().contains(&key) { return Ok(none); }
    // the server finds the session from the key, in this laptop's working copy: one request per poll
    let (items, next) = server(&app)?.agent_history(&key, &id, from.unwrap_or(0))?;
    Ok(json!({"items": items, "next": next}))
}

/// Stop one of a followed conversation's background tasks (a subagent, a command), as on the laptop: the control
/// line of its agent, which also passes through to a conversation shared from the Mac (signed like every line).
#[tauri::command(async)]
fn task_stop(state: State<App>, project: String, task: String) -> Result<(), String> {
    let line = state.agent(&project).stop_task(&task).ok_or("this agent cannot stop a task")?;
    if let Some(link) = state.link(&project) { return told(link.run(WAIT, "input", json!({"line": line}), true), "There is no connection to the server right now."); }
    let mut live = state.live.lock().unwrap();
    let x = live.get_mut(&project).ok_or("not running")?;
    writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).map_err(|e| e.to_string())
}

/// The Mac's Today as the server holds it: {snapshot, age, results, queued} (relay-server's today_get).
#[tauri::command(async)]
fn today(app: AppHandle) -> Result<Value, String> { server(&app)?.today_get() }

/// A command for the Mac's Today (check off a reminder, prep, wrap-up ...), queued on the server until the Mac takes it.
#[tauri::command(async)]
fn today_command(app: AppHandle, cmd: Value) -> Result<(), String> { server(&app)?.today_cmd(&cmd) }

/// A file another app shared (share.rs), put in the mirrored vault on the server: the path the agent reads it at. At
/// most 20 MB, the server's own limit.
#[tauri::command(async)]
fn share_upload(app: AppHandle, path: String, name: String) -> Result<String, String> {
    let file = share::shared_file(&path)?;
    if file.metadata().map_err(|e| e.to_string())?.len() > 20 << 20 { return Err("too big".into()); }
    server(&app)?.attach_put(&name, &fs::read(file).map_err(|e| e.to_string())?)
}

/// A photo from the Capture sheet (base64), put in the mirrored vault on the server like `share_upload`'s files: the path
/// the agent reads it at. At most 20 MB, the server's own limit.
#[tauri::command(async)]
fn capture_upload(app: AppHandle, name: String, data: String) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let bytes = STANDARD.decode(data).map_err(|e| e.to_string())?;
    if bytes.len() > 20 << 20 { return Err("too big".into()); }
    server(&app)?.attach_put(&name, &bytes)
}

/// One of a conversation's files, fetched from the machine it runs on (through the server; a conversation shared from
/// the laptop comes from that Mac) into the cache: the local path to show or open. Errors: "offline", "too big",
/// "not found".
#[tauri::command(async)]
fn file_fetch(app: AppHandle, project: String, path: String) -> Result<String, String> {
    // a conversation of the laptop's Mac that the server no longer knows: that Mac is gone
    let from_mac = app.state::<App>().shared.lock().unwrap().contains(&project);
    let bytes = server(&app)?.file_get(Some(&project), "", "", &path)
        .map_err(|e| if from_mac && e.contains("no such conversation") { "offline".into() } else { agent_core::files::why(e) })?;
    let cache = app.path().app_cache_dir().map_err(|e| e.to_string())?;
    agent_core::files::keep(&cache, &path, &bytes).map(|p| p.to_string_lossy().into_owned())
}

/// A picture `file_fetch` kept, as [media type, base64] (desktop: files.rs `read_image`).
#[tauri::command(async)]
fn read_image(app: AppHandle, path: String) -> Result<(String, String), String> {
    let path = kept(&app, &path)?;
    use base64::{engine::general_purpose::STANDARD, Engine};
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mt = match ext.as_str() { "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", _ => return Err("not a picture".into()) };
    Ok((mt.into(), STANDARD.encode(fs::read(&path).map_err(|e| e.to_string())?)))
}

/// A file `file_fetch` kept, in the app the user picks (desktop: files.rs `open_file`; nothing to reveal on a phone).
#[tauri::command(async)]
fn open_file(app: AppHandle, path: String, reveal: bool) -> Result<(), String> {
    let _ = reveal;
    share::open_cached(&app, &kept(&app, &path)?.to_string_lossy())
}

// only what file_fetch kept: the webview never reads or hands out another file of the app
fn kept(app: &AppHandle, path: &str) -> Result<PathBuf, String> {
    let dir = fs::canonicalize(app.path().app_cache_dir().map_err(|e| e.to_string())?.join("conversation-files")).map_err(|_| "not found")?;
    fs::canonicalize(path).ok().filter(|p| p.starts_with(&dir)).ok_or_else(|| "not found".into())
}

/// Follow a conversation unless this phone does already: attach to its agent, or start it when it has none. `again`:
/// a connection that went (the phone slept, changed networks) is replaced, and the webview rereads the transcript,
/// since what was on its way to the old one is lost; the server's broker drops the old one for the new.
fn follow(app: &AppHandle, state: &App, key: &str, model: &str, effort: &str, again: bool) -> Result<(), String> {
    if key.trim().is_empty() { return Err("no conversation".into()); }
    if !again && state.live.lock().unwrap().contains_key(key) { return Ok(()); }
    let c = server(app)?;
    // opened from a notification before the list came: whose lines these are is asked first
    if !state.agents.lock().unwrap().contains_key(key) { listing(app, &c).ok(); }
    let shared = state.shared.lock().unwrap().contains(key);
    // a conversation shared from the Mac is followed through its host there, signed (share.rs), when the Mac and its broker
    // speak the protocol; one that is not on the Mac is never started on the Mac's behalf, here or on the server
    let host = if shared { c.attach_shared_host(key)? } else {
        match c.attach_host(key)? {
            client::Host::Gone => { let sid = c.list_sessions()?.1.remove(key); c.start_host(key, key, state.agent(key).id(), model, effort, sid.as_deref())? }
            h => h,
        }
    };
    match host {
        client::Host::Numbered { pid, r, w } => {
            let device = if shared { c.phone_device()? } else { c.me()[..16].to_string() };
            if follow_host(app, state, key, &device, pid, r, w)? { return Ok(()) }
        }
        client::Host::Gone if shared => return Err("the Mac does not answer: is Relay open on it?".into()),
        client::Host::Gone => return Err("relay-server: no broker".into()),
        client::Host::Old => {}
    }
    // shortcut: a broker from before the numbered protocol is followed by its lines, below (`read`, `close_cards`, the
    // server's cards in `merged_cards`, `answered`): delete it all when no server older than this version can be paired
    // with (brokers outlive a server update by up to GRACE_SECS)
    held(&state.links).remove(key);
    let conn = match c.attach(key)? {
        Some(conn) => conn,
        // the laptop's Mac is not there now: the conversation is its, never forked onto the server
        None if state.shared.lock().unwrap().contains(key) => return Err("the Mac does not answer: is Relay open on it?".into()),
        None => {
            let sid = c.list_sessions()?.1.remove(key);
            c.start(key, key, state.agent(key).id(), model, effort, sid.as_deref())?
        }
    };
    state.wanted.lock().unwrap().insert(key.into());
    let gen = state.gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    state.live.lock().unwrap().insert(key.into(), Live { stdin: conn.stdin, pid: conn.agent.id(), gen });
    let (app, key, frames, backlog) = (app.clone(), key.to_string(), conn.frames, conn.backlog);
    thread::spawn(move || read(&app, &key, frames, backlog, gen, again));
    Ok(())
}

/// `follow` through the host: the hello goes out and, for a conversation not followed before, its state is awaited, since
/// a broker that closes instead has not heard of the protocol (false: follow it by its lines). A connection that went
/// resumes the conversation's subscriber.
fn follow_host(app: &AppHandle, state: &App, key: &str, device: &str, pid: u32, mut r: BufReader<client::HostReader>, mut w: client::HostWriter) -> Result<bool, String> {
    let link = state.link(key).unwrap_or_else(|| Arc::new(Link::new(device)));
    let first = match link.open(&mut r, &mut w)? { Opened::Old => { w.shutdown(); return Ok(false) } Opened::Host(first) => first };
    // only now is the host's state this conversation's truth (`unhosted`)
    held(&state.links).insert(key.into(), link.clone());
    let gen = state.gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    link.attach(w.clone(), gen);
    state.wanted.lock().unwrap().insert(key.into());
    state.live.lock().unwrap().insert(key.into(), Live { stdin: Box::new(Commands), pid, gen });
    let (app, key) = (app.clone(), key.to_string());
    thread::spawn(move || read_host(&app, &key, &link, r, first, w, gen));
    Ok(true)
}

/// The host of `key` said its agent exited: attach once more, without starting anything. A server that is replacing the
/// agent (relay-server's switch.rs) holds that attach until the new one runs, so a running host answers at once and is
/// followed (its first state makes the webview read the conversation again); no host means it really ended, as before,
/// and a server that never replaces an agent answers the same.
fn follow_moved(app: &AppHandle, state: &App, key: &str) -> bool {
    if state.shared.lock().unwrap().contains(key) { return false; }
    let Ok(c) = server(app) else { return false };
    match c.attach_host(key) {
        Ok(client::Host::Numbered { pid, r, w }) => follow_host(app, state, key, &c.me()[..16], pid, r, w).unwrap_or(false),
        _ => false,
    }
}

/// A followed conversation whose connection went while its agent runs on: followed again, first after a second and
/// then every 30 seconds, until it is or nobody wants it (stop, close). In the background this fails until `came_back`.
fn reconnect(app: AppHandle, key: String) {
    thread::spawn(move || {
        for wait in RETRY.into_iter().chain(std::iter::repeat(30)) {
            thread::sleep(std::time::Duration::from_secs(wait));
            let st = app.state::<App>();
            if !st.wanted.lock().unwrap().contains(&key) || st.live.lock().unwrap().contains_key(&key) { return; }
            if follow(&app, &st, &key, "", "", true).is_ok() { return; }
        }
    });
}
/// The waits (seconds) between tries to follow a conversation again: these, then every 30 seconds until `came_back` or a
/// message gets through, or nobody wants the conversation any more.
const RETRY: [u64; 6] = [1, 2, 4, 8, 15, 30];

/// The connection numbered `gen` for `key` ended: no longer followed through it. False when a newer connection
/// replaced it, which goes on (stop and close already took the conversation off, that is not a replacement).
fn release(live: &mut HashMap<String, Live>, key: &str, gen: u64) -> bool {
    if live.get(key).is_some_and(|l| l.gen != gen) { return false; }
    live.remove(key);
    true
}

/// One conversation's lines, as the laptop reads them (src-tauri's session/frames.rs, without the git snapshots of
/// the laptop's checkouts): events to the webview, cards, turns. The first `backlog` came while this phone was away:
/// their cards still count, the webview only hears their turn ends and reads the rest from the transcript.
fn read(app: &AppHandle, key: &str, frames: Box<dyn BufRead + Send>, backlog: usize, gen: u64, again: bool) {
    let st = app.state::<App>();
    let agent = st.agent(key);
    let mut parse = agent.parser();
    let emit = |ev: Value| { app.emit("agent", json!({"project": key, "provider": agent.id(), "event": ev})).ok(); };
    // Claude lists its background tasks only when the set changes: the server's last set brings the ones that started
    // before this phone followed (a replayed list is older, so the replay below still skips it)
    let tasks = server(app).and_then(|c| c.tasks()).map(|mut t| t[key].take()).unwrap_or_default();
    if tasks.is_array() {
        if let Some(ev) = agent.tasks_event(&tasks) { emit(serde_json::to_value(&ev).unwrap_or_default()); }
    }
    let mut exited = false;
    // the webview reads what the replayed frames said from the transcript: told once the backlog is through
    let mut synced = backlog == 0;
    // followed again: a turn's end may have gone with the old connection, so whether the server still runs one goes
    // with the resync (null when it does not say), and a turn this phone counted that ended there is over
    let now = if !again { None } else { server(app).and_then(|c| c.pending_state()).ok() };
    let busy = now.as_ref().map(|(_, b)| b.iter().any(|k| k == key));
    // and the cards whose lines went with it
    if let Some((cards, b)) = now { *st.remote.lock().unwrap() = (cards.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect(), b.into_iter().collect()); }
    if busy == Some(false) { st.turns.lock().unwrap().remove(key); }
    let resync = json!({"type": "resync", "busy": busy});
    if let Some(b) = busy { progress::state(app, key, b); }
    // followed again: lines on their way to the connection that went are in no backlog, only in the transcript
    if again && synced { emit(resync.clone()); }
    for (n, l) in frames.lines().map_while(Result::ok).enumerate() {
        if !synced && n >= backlog { emit(resync.clone()); synced = true; }
        let line = match frame(&l) { Frame::Out(o) => o, Frame::Err(_) | Frame::Other => continue, Frame::Exit => { exited = true; break } };
        let replay = n < backlog;
        // Claude asks for a tool on its pipe (`can_use_tool`): a card, answered with `answer`
        let raw = serde_json::from_str::<Value>(&line).ok();
        if let Some(r) = raw.as_ref().and_then(|v| agent.standing(key, v).card) {
            // a replay after `follow` brings the cards the server listed already
            let mut cards = st.cards.lock().unwrap();
            if !cards.iter().any(|c| c.id == r.id) { cards.push(r.clone()); }
            drop(cards);
            if !replay { progress::card(app, key, &r); }
            emit(json!({"type": "permission", "request": r}));
            continue;
        }
        // the server's copy of a followed conversation's cards is as old as its last list: it closes by the same lines
        if let Some(v) = &raw { close_cards(agent, &mut st.cards.lock().unwrap(), key, v, replay); close_cards(agent, &mut st.remote.lock().unwrap().0, key, v, replay); }
        for ev in parse(&line) {
            match &ev {
                Event::Synthetic | Event::Control { .. } | Event::Limited { .. } | Event::TurnLimited => continue,
                Event::Permission { request } => {
                    let mut r = request.clone();
                    (r.project, r.provider, r.relay) = (key.to_string(), agent.id().into(), true);
                    st.cards.lock().unwrap().push(r);
                }
                Event::TurnEnd { .. } => { if let Some(n) = st.turns.lock().unwrap().get_mut(key) { *n = n.saturating_sub(1); } }
                _ => {}
            }
            if !replay { progress::event(app, key, &ev); }
            if !replay || matches!(ev, Event::TurnEnd { .. }) { emit(serde_json::to_value(&ev).unwrap_or_default()); }
        }
    }
    if !synced { emit(resync); }
    // replaced by a newer connection (back from the background): that one goes on
    if !release(&mut st.live.lock().unwrap(), key, gen) { return; }
    // the agent ended there: done with it; else only the connection went (the phone slept, changed networks) and it is
    // followed again
    if !exited {
        if st.wanted.lock().unwrap().contains(key) { reconnect(app.clone(), key.to_string()); }
    } else {
        st.wanted.lock().unwrap().remove(key);
        st.turns.lock().unwrap().remove(key);
        st.cards.lock().unwrap().retain(|r| r.project != key);
        st.remote.lock().unwrap().0.retain(|r| r.project != key);
        progress::gone(app, key);
        emit(json!({"type": "exit"}));
    }
}

/// `read` for a conversation followed through its host. The webview reads the transcript again (`resync`) when a whole
/// state arrives (the first, or after a reset), and once a resumed connection brought what it missed: what was typed on
/// another device is only in the transcript. Cards are the state's.
fn read_host(app: &AppHandle, key: &str, link: &Arc<Link>, r: BufReader<client::HostReader>, first: Option<String>, mut w: client::HostWriter, gen: u64) {
    let st = app.state::<App>();
    let agent = st.agent(key);
    let mut parse = agent.parser();
    let emit = |ev: Value| { app.emit("agent", json!({"project": key, "provider": agent.id(), "event": ev})).ok(); };
    // `live`: raised now, not one that waited already when this phone came (back) to the conversation
    let cards = |state: &Value, live: bool| {
        st.autos.lock().unwrap().insert(key.into(), state["auto"].as_str().unwrap_or("").into());
        let new = host_cards(&mut st.cards.lock().unwrap(), key, agent.id(), state);
        for r in new {
            if live { progress::card(app, key, &r); }
            emit(json!({"type": "permission", "request": r}));
        }
    };
    // resumed: what it missed comes first, then the answer to any command. The webview reads the transcript again after
    // that, not before: it would show what is replayed twice. (A host answers a command it does not know, too.)
    if first.is_none() {
        let (app, key, link, provider) = (app.clone(), key.to_string(), link.clone(), agent.id());
        thread::spawn(move || {
            link.run(WAIT, "caught_up", json!({}), true);
            app.emit("agent", json!({"project": key, "provider": provider, "event": {"type": "resync"}})).ok();
        });
    }
    let mut exited = false;
    'conn: for l in first.into_iter().chain(r.lines().map_while(Result::ok)) {
        let Some(update) = link.receive(&mut w, &l) else { break 'conn };
        match update {
            Some(rp::Update::State(s)) => {
                cards(&s, false);
                let busy = s["turn"] == "running";
                if !busy { st.turns.lock().unwrap().remove(key); }
                // Claude lists its background tasks only when the set changes: the state has the ones from before
                if s["tasks"].is_array() {
                    if let Some(ev) = agent.tasks_event(&s["tasks"]) { emit(serde_json::to_value(&ev).unwrap_or_default()); }
                }
                progress::state(app, key, busy);
                emit(json!({"type": "resync", "busy": busy}));
            }
            Some(rp::Update::Event(_, e)) => {
                if e["state"].is_object() { cards(&e["state"], true); }
                if let Some(line) = e["out"].as_str() {
                    // the line that opens a card is not read: the state announces it
                    if serde_json::from_str::<Value>(line).ok().is_some_and(|v| agent.standing(key, &v).card.is_some()) { continue; }
                    for ev in parse(line) {
                        match &ev {
                            Event::Synthetic | Event::Control { .. } | Event::Limited { .. } | Event::TurnLimited | Event::Permission { .. } => continue,
                            Event::TurnEnd { .. } => { if let Some(n) = st.turns.lock().unwrap().get_mut(key) { *n = n.saturating_sub(1); } }
                            _ => {}
                        }
                        progress::event(app, key, &ev);
                        emit(serde_json::to_value(&ev).unwrap_or_default());
                    }
                }
                if e["exit"].is_number() { exited = true; break; }
            }
            None => {}
        }
    }
    link.detach(gen);
    w.shutdown();
    // replaced by a newer connection (back from the background): that one goes on
    if !release(&mut st.live.lock().unwrap(), key, gen) { return; }
    if !exited && st.wanted.lock().unwrap().contains(key) { return reconnect(app.clone(), key.to_string()); }
    // an agent the server replaced (another login at a usage limit) ended like any: it runs on, so no exit is shown
    if exited && st.wanted.lock().unwrap().contains(key) && follow_moved(app, &st, key) { return; }
    // ended, or stopped here on a connection that went before the exit came: its cards are nobody's truth any more
    st.wanted.lock().unwrap().remove(key);
    st.turns.lock().unwrap().remove(key);
    st.cards.lock().unwrap().retain(|r| r.project != key);
    st.remote.lock().unwrap().0.retain(|r| r.project != key);
    held(&st.links).remove(key);
    progress::gone(app, key);
    if exited { emit(json!({"type": "exit"})); }
}

/// Away for less than this (a photo picked, a fingerprint asked for) the connections are still good.
const AWAY: Duration = Duration::from_secs(5);
/// Whether the connections have to be made again when the app comes back at `now` after it `left`. Yes when the clock was
/// set back meanwhile.
fn stale(left: Option<SystemTime>, now: SystemTime) -> bool { left.is_some_and(|l| now.duration_since(l).map_or(true, |d| d >= AWAY)) }
/// The conversations to follow again, the one on screen first.
fn in_front_first(mut keys: Vec<String>, front: &str) -> Vec<String> { keys.sort_by_key(|k| k != front); keys }

#[cfg_attr(not(mobile), allow(dead_code))]
fn went_away(app: &AppHandle) { *app.state::<App>().left.lock().unwrap() = Some(SystemTime::now()); }
/// Back from the background: the conversations followed before, on a new connection. The old one may look open and be
/// dead (the OS closed it, the network changed): nothing would arrive on it, and what is asked over it waits for the
/// time limit.
#[cfg_attr(not(mobile), allow(dead_code))]
fn came_back(app: &AppHandle) {
    let st = app.state::<App>();
    if !stale(st.left.lock().unwrap().take(), SystemTime::now()) { return; }
    let since = st.gen.load(std::sync::atomic::Ordering::SeqCst);
    let app = app.clone();
    // off the main thread: connecting may take the server's timeout
    thread::spawn(move || {
        let st = app.state::<App>();
        if let Ok(c) = server(&app) { c.close_session(); }
        let keys = in_front_first(st.wanted.lock().unwrap().iter().cloned().collect(), &st.front.lock().unwrap());
        for k in keys {
            // `reconnect` was first
            if st.live.lock().unwrap().get(&k).is_some_and(|l| l.gen > since) { continue; }
            follow(&app, &st, &k, "", "", true).ok();
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(App::default())
        .manage(Mutex::new(progress::Turns::default()))
        .plugin(sealed::init())
        .plugin(push::init())
        .plugin(progress::init())
        .plugin(speech::init())
        .plugin(record::init())
        .plugin(share::init())
        .plugin(widget::init())
        .plugin(back::init())
        .plugin(lock::init())
        // relay://conversation/<key>: a notification tapped opens its conversation (src/application/mobile)
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            // the camera, for the pairing code the laptop shows (Settings › Machines › Add phone)
            #[cfg(mobile)]
            app.handle().plugin(tauri_plugin_barcode_scanner::init())?;
            // the prompt for a fingerprint, face or the screen lock (lock.rs)
            #[cfg(mobile)]
            app.handle().plugin(tauri_plugin_biometric::init())?;
            let _ = app;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![pair, machine, set_hosts, info, conversations, running, open, send, notify, stop, close, pending, answer, conversation_answers, set_conversation_answers, history, history_sid, agent_history, task_stop, work_get, work_cmd, server_usage, push::push_register, push::push_endpoint, push::push_send, speech::speech_start, speech::speech_stop, speech::speech_cancel, speech::speech_state, speech::speech_speak, speech::speech_hush, speech::speech_buttons, record::record_start, record::record_stop, record::record_state, record::record_meta, record::record_sync, share::share_pending, share::share_finish, widget::widget_set, widget::widget_meeting, back::back_ours, lock::lock_mode, lock::lock_set, share::share_targets, share_upload, capture_upload, today, today_command, file_fetch, read_image, open_file, server_version, server_update])
        .build(tauri::generate_context!())
        .expect("error while running Relay")
        .run(|_app, _ev| {
            // the window's events: RunEvent::Resumed never comes for an app that returns to the screen (Tauri 2.12)
            #[cfg(mobile)]
            match _ev {
                tauri::RunEvent::WindowEvent { event: tauri::WindowEvent::Suspended, .. } => went_away(_app),
                tauri::RunEvent::WindowEvent { event: tauri::WindowEvent::Resumed, .. } => came_back(_app),
                _ => {}
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, project: &str, at: f64, relay: bool) -> pending::Request {
        pending::Request { id: id.into(), project: project.into(), provider: "claude".into(), kind: "tool".into(), tool_name: "Bash".into(),
            input: Value::Null, tool_use_id: None, request_id: None, suggestions: vec![], relay, at }
    }

    #[test]
    fn the_list_knows_cards_of_conversations_it_does_not_follow() {
        let local = vec![card("a", "c:1", 5.0, true)];
        let remote = vec![card("b", "c:2", 3.0, true), card("old", "c:3", 1.0, false)];
        let cards = merged_cards(local, &remote, &HashSet::new());
        // c:2 from the server, oldest first; the server's card of c:3 is a dead one from before
        assert_eq!(cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
    }

    #[test]
    fn a_card_only_the_server_knows_can_be_answered() {
        let (local, remote) = (vec![card("a", "c:1", 5.0, true)], vec![card("b", "c:2", 3.0, true), card("old", "c:3", 1.0, false)]);
        assert_eq!(find_card(&local, &remote, "a").unwrap().project, "c:1");
        assert_eq!(find_card(&local, &remote, "b").unwrap().project, "c:2");
        // the server's dead cards (not answered through the pipe) and unknown ids are not
        assert!(find_card(&local, &remote, "old").is_none());
        assert!(find_card(&local, &remote, "zzz").is_none());
    }

    #[test]
    fn a_card_answered_elsewhere_closes_on_the_next_line() {
        let open = || vec![card("a", "c:1", 1.0, true), card("b", "c:1", 2.0, true), card("c", "c:2", 3.0, true)];
        let ids = |v: &[pending::Request]| v.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
        let mut cards = open();
        close_cards(agent_registry::PROVIDERS[0], &mut cards, "c:1", &json!({"type": "assistant"}), false);
        assert_eq!(ids(&cards), ["a", "b", "c"]);
        // card() has no request id: only the cancel of that request closes its own
        close_cards(agent_registry::PROVIDERS[0], &mut cards, "c:1", &json!({"type": "control_cancel_request", "request_id": "r9"}), false);
        assert_eq!(ids(&cards), ["a", "b", "c"]);
        // a tool result closes the card of its own call only: a subagent's (another id) leaves it open
        let mut cards = vec![card("a", "c:1", 1.0, true), card("b", "c:1", 2.0, true), card("c", "c:2", 3.0, true)];
        (cards[0].tool_use_id, cards[1].tool_use_id) = (Some("t1".into()), Some("t3".into()));
        let result = |id: &str| json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id}]}});
        close_cards(agent_registry::PROVIDERS[0], &mut cards, "c:1", &result("t2"), false);
        assert_eq!(ids(&cards), ["a", "b", "c"]);
        close_cards(agent_registry::PROVIDERS[0], &mut cards, "c:1", &result("t1"), false);
        assert_eq!(ids(&cards), ["b", "c"]);
        // the end of the turn closes the conversation's cards, not another conversation's
        close_cards(agent_registry::PROVIDERS[0], &mut cards, "c:1", &json!({"type": "result"}), false);
        assert_eq!(ids(&cards), ["c"]);
        close_cards(agent_registry::PROVIDERS[0], &mut cards, "c:2", &json!({"type": "result"}), false);
        assert!(cards.is_empty());
    }

    #[test]
    fn an_app_that_was_really_away_connects_again_the_open_conversation_first() {
        let now = SystemTime::now();
        assert!(stale(Some(now - AWAY), now));
        assert!(!stale(Some(now - Duration::from_secs(1)), now), "a photo picked");
        assert!(!stale(None, now), "the app's start");
        assert!(stale(Some(now + Duration::from_secs(60)), now), "the clock was set back");
        assert_eq!(in_front_first(["a", "b", "c"].map(String::from).into(), "b"), ["b", "a", "c"]);
    }

    #[test]
    fn a_replaced_connection_leaves_its_successor_alone() {
        let live = |gen| Live { stdin: Box::new(std::io::sink()), pid: 1, gen };
        let mut m = HashMap::from([("c:1".to_string(), live(2))]);
        // the old connection (1) ends after the new one (2) took over: nothing to release, no reconnect
        assert!(!release(&mut m, "c:1", 1));
        assert!(m.contains_key("c:1"));
        // the current one ends: released, so the conversation is followed again
        assert!(release(&mut m, "c:1", 2));
        assert!(m.is_empty());
        // stopped or closed first (nothing followed any more): it still ends as before, its agent's exit included
        assert!(release(&mut m, "c:1", 2));
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(super::newer("0.0.10", "0.0.9"));
        assert!(!super::newer("0.0.9", "0.0.9"));
        assert!(!super::newer("0.0.8", "0.0.9"));
    }

    #[test]
    fn a_followed_conversation_shows_a_card_only_the_server_knows_until_answered_here() {
        // a card whose line went with a dead connection: only the server has it
        let remote = vec![card("a", "c:1", 5.0, true)];
        assert_eq!(merged_cards(vec![], &remote, &HashSet::new()).len(), 1);
        // one this phone also has shows once
        assert_eq!(merged_cards(vec![card("a", "c:1", 5.0, true)], &remote, &HashSet::new()).len(), 1);
        // answered here: the server may still list it until the conversation says more
        assert!(merged_cards(vec![], &remote, &HashSet::from(["a".to_string()])).is_empty());
    }

    #[test]
    fn the_servers_cards_are_not_shown_for_a_conversation_followed_through_its_host() {
        let remote = vec![card("a", "c:1", 1.0, true), card("b", "c:2", 2.0, true)];
        let links = HashMap::from([("c:1".to_string(), Arc::new(Link::new("phone")))]);
        assert_eq!(unhosted(&remote, &links).iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["b"]);
    }
}
