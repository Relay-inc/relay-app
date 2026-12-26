// Slack in the app (packages/relay-slack): one Slack app per person, connected over Socket Mode, so no public URL.
// The two tokens live in the keychain under `vault-app.slack` (accounts `app` and `bot`), never in settings.json or
// the vault. settings.json keeps the workspace (`slack`: team, the bot's user id, `me`, written only here, like
// sharedVaults), and what Settings › Mentions edits: `slackChannels` (Slack channel id -> its name and the vault
// project it belongs to, next to `boards` and `pipelines`) and `slackTrusted` (the Slack users besides `me` who may ask).
// The client runs while the tokens are there: from the start, after Add workspace, until Disconnect or quit. What it
// receives is logged (kind and channel id only, never text or tokens) to slack.log and kept as the status's `last`.
// A mention or a DM from the user or a trusted person starts a conversation for its thread (orch.rs thread_conv) or
// continues it; anyone else is told who can ask. A guest's permission card goes to the user's DM (approve.rs), whose
// buttons come back here.
// A mention inside a thread brings the thread with it (`earlier`): a new conversation gets what was said before the
// mention, a follow-up what was said since the bot last posted there. Read only when tagged (channels:history,
// groups:history); an app installed before those scopes goes on without it until it is reinstalled.
// The agent experience (`agent_view` in the manifest): while a turn runs, Slack shows the conversation as working, in
// the panel (DM threads) and in a channel's thread, instead of a "Looking into it" post, until the answer is posted
// (`post_answer` sets it active again). A panel conversation is titled after its first message and gets the project of
// the channel the person is viewing, by the channel map. Without a mapped channel, a project the question (or the
// thread before it) names is taken. Opening the panel (`opened`) sets suggested prompts for that
// project. An app without the agent experience gets the post, as before.
//
// Team bot mode (#732): `slackHub` in the settings names a team server (its fp) whose shared bot this Mac listens to
// instead (packages/relay-server/src/slack.rs). Its events come over `slack_listen` and are claimed first, then take
// the same path; everything posted goes through the hub (`Via`). The hub routes only this account's own events, so
// the sender is always the owner there: no trusted people, no guests. The channel map stays this Mac's.

pub mod approve;

use crate::{data_dir, save_settings, sys_name, trc, trc_v, App};
use crate::orch::{self, Origin, OriginKind};
use relay_slack::socket::{Client, Event, Incoming, Kind, Status};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::BufRead;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

const SERVICE: &str = "vault-app.slack";
static CLIENT: Mutex<Option<Client>> = Mutex::new(None);
/// What Settings › Mentions shows: `state` off, connecting, connected or error (with `reason`), the machine it runs on,
/// and the last event received.
static STATUS: Mutex<Option<Value>> = Mutex::new(None);

fn tokens() -> Option<(String, String)> { Some((crate::secrets::get(SERVICE, "app")?, crate::secrets::get(SERVICE, "bot")?)) }

/// The team server whose shared bot this Mac uses (team bot mode), by fp; None: the own Slack app.
fn hub_of(s: &Value) -> Option<String> { s["slackHub"].as_str().filter(|f| !f.is_empty()).map(String::from) }
/// The hub listener's generation: `stop` bumps it and the running one ends.
static HUB: AtomicU64 = AtomicU64::new(0);
/// The hub's hello of the open listen: `bot`, `team` (its name) and `me`, this account's Slack id.
static HELLO: Mutex<Option<Value>> = Mutex::new(None);

/// Where Slack calls go: the own app's bot token (with the owner's Slack id, for "dm"), or the team server's bot.
pub(crate) enum Via { Own(String, String), Hub(relay_remote::client::Client) }
pub(crate) fn via(app: &AppHandle) -> Option<Via> {
    let st = app.state::<App>();
    let s = st.settings.lock().unwrap().clone();
    match hub_of(&s) {
        Some(fp) => crate::team::client_for(&st, &fp).ok().map(Via::Hub),
        None => tokens().map(|(_, bot)| Via::Own(bot, s["slack"]["me"]["id"].as_str().unwrap_or("").into())),
    }
}
impl Via {
    /// chat.postMessage in `channel` ("dm": the owner's DM with the bot), in `thread` ("" none), `blocks` Null none:
    /// (channel, ts).
    pub(crate) fn post(&self, channel: &str, thread: &str, text: &str, blocks: &Value) -> Result<(String, String), String> {
        let (bot, me) = match self { Via::Hub(c) => return c.slack_post(channel, thread, text, blocks), Via::Own(b, m) => (b, m) };
        let channel = if channel != "dm" { channel.to_string() } else {
            if me.is_empty() { return Err("no Slack member id".into()); }
            relay_slack::call(bot, "conversations.open", &[("users", me)])?["channel"]["id"].as_str().ok_or("no channel")?.to_string()
        };
        let b = if blocks.is_null() { String::new() } else { blocks.to_string() };
        let mut p = vec![("channel", channel.as_str()), ("text", text)];
        if !thread.is_empty() { p.push(("thread_ts", thread)); }
        if !b.is_empty() { p.push(("blocks", &b)); }
        let v = relay_slack::call(bot, "chat.postMessage", &p)?;
        Ok((channel.clone(), v["ts"].as_str().ok_or("no ts")?.to_string()))
    }
    /// The thread's messages before `before`, oldest first (relay_slack::thread): the own app reads them itself, the
    /// team bot only in a thread routed to this account.
    pub(crate) fn thread(&self, channel: &str, thread: &str, before: &str) -> Result<Vec<Value>, String> {
        match self {
            Via::Hub(c) => c.slack_thread(channel, thread, before),
            Via::Own(bot, _) => relay_slack::thread(bot, channel, thread, before),
        }
    }
    /// The agent panel's conversation `thread` in DM `channel`: "processing" while a turn runs, "active" after.
    pub(crate) fn status(&self, channel: &str, thread: &str, status: &str) -> Result<(), String> {
        match self { Via::Hub(c) => c.slack_status(channel, thread, status), Via::Own(bot, _) => relay_slack::session_status(bot, channel, thread, status) }
    }
    /// A panel conversation's title.
    pub(crate) fn title(&self, channel: &str, thread: &str, title: &str) -> Result<(), String> {
        match self { Via::Hub(c) => c.slack_title(channel, thread, title), Via::Own(bot, _) => relay_slack::session_title(bot, channel, thread, title) }
    }
    /// The panel's suggested prompts in DM `channel`.
    pub(crate) fn prompts(&self, channel: &str, title: &str, prompts: &[Value]) -> Result<(), String> {
        match self { Via::Hub(c) => c.slack_prompts(channel, title, prompts), Via::Own(bot, _) => relay_slack::suggest(bot, channel, title, prompts) }
    }
    /// chat.update of a message posted with `post`.
    pub(crate) fn update(&self, channel: &str, ts: &str, text: &str, blocks: &Value) -> Result<(), String> {
        match self {
            Via::Hub(c) => c.slack_update(channel, ts, text, blocks),
            Via::Own(bot, _) => relay_slack::call(bot, "chat.update", &[("channel", channel), ("ts", ts), ("text", text), ("blocks", &blocks.to_string())]).map(|_| ()),
        }
    }
}
/// The owner as Slack knows them, {id, name}: the own app's `me`, or the hub's for this account.
pub(crate) fn me(app: &AppHandle) -> Value {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    if hub_of(&s).is_none() { return s["slack"]["me"].clone(); }
    json!({"id": HELLO.lock().unwrap().as_ref().map(|h| h["me"].clone()).unwrap_or_default(), "name": first_name()})
}

/// Connect when the tokens are there and Mentions is on in Labs (at the start, after Add workspace, on the switch),
/// replacing a client that runs.
pub fn start(app: &AppHandle) {
    stop();
    // Mentions is beta, behind its switch in Settings › Labs: off, nothing connects
    let s = app.state::<App>().settings.lock().unwrap().clone();
    if !crate::mentions_on(&s) { return set_status(app, json!({"state": "off"})); }
    if let Some(fp) = hub_of(&s) {
        let (h, gen) = (app.clone(), HUB.load(Ordering::SeqCst));
        std::thread::spawn(move || hold(&h, &fp, gen));
        return;
    }
    let Some((app_token, _)) = tokens() else { return set_status(app, json!({"state": "off"})) };
    let h = app.clone();
    *CLIENT.lock().unwrap() = Some(Client::start(app_token, move |e| on_event(&h, e)));
}

/// Close the connection (Disconnect, quit).
pub fn stop() { HUB.fetch_add(1, Ordering::SeqCst); *HELLO.lock().unwrap() = None; if let Some(c) = CLIENT.lock().unwrap().take() { c.stop(); } }

/// Team bot mode: keep `slack_listen` open on team server `fp` until `stop`, and claim each event before handling it.
/// Replaced every minute (a link that died quietly says nothing), the new listen open before the old one closes so
/// no event finds this Mac offline; lost, again with backoff.
fn hold(app: &AppHandle, fp: &str, gen: u64) {
    let live = || HUB.load(Ordering::SeqCst) == gen;
    let (mut failures, mut old) = (0u32, None::<(relay_remote::tls::Writer, std::thread::JoinHandle<()>)>);
    let close = |o: Option<(relay_remote::tls::Writer, std::thread::JoinHandle<()>)>| if let Some((w, r)) = o { w.shutdown(); r.join().ok(); };
    while live() {
        if old.is_none() { on_event(app, Event::Status(Status::Connecting)); }
        let listened = crate::team::client_for(&app.state::<App>(), fp).and_then(|c| c.slack_listen().map(|l| (c, l)));
        let (c, (hello, r, w)) = match listened {
            Ok(x) => x,
            Err(e) => {
                close(old.take());
                failures += 1;
                on_event(app, Event::Status(Status::Error(e)));
                let until = Instant::now() + Duration::from_secs((1u64 << failures.min(6)).min(60));
                while Instant::now() < until && live() { std::thread::sleep(Duration::from_millis(200)); }
                continue;
            }
        };
        failures = 0;
        *HELLO.lock().unwrap() = Some(hello);
        let was = old.is_some();
        close(old.take());
        if !was { on_event(app, Event::Status(Status::Connected)); }
        let h = app.clone();
        let reader = std::thread::spawn(move || for l in r.lines().map_while(Result::ok) {
            let Some((id, i)) = hub_event(&l) else { continue };
            let (h, c) = (h.clone(), c.clone());
            // off the reader: the claim is a round trip; another Mac of this account may have it
            std::thread::spawn(move || if c.slack_claim(&id) == Ok(true) { on_event(&h, Event::Incoming(i)); });
        });
        let since = Instant::now();
        while !reader.is_finished() && since.elapsed() < Duration::from_secs(60) && live() { std::thread::sleep(Duration::from_millis(200)); }
        if reader.is_finished() || !live() { close(Some((w, reader))); } else { old = Some((w, reader)); }
    }
    close(old);
}
/// One line of `slack_listen`: the event's id to claim it by, and the event.
fn hub_event(line: &str) -> Option<(String, Incoming)> {
    let e = serde_json::from_str::<Value>(line).ok()?["event"].take();
    let kind = match e["kind"].as_str()? { "app_mention" => Kind::Mention, "message.im" => Kind::DirectMessage, "interactive" => Kind::Interactive, "app_home_opened" => Kind::Opened, _ => return None };
    let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
    Some((s("id"), Incoming { kind, channel: s("channel"), user: s("user"), payload: e["payload"].clone() }))
}

fn on_event(app: &AppHandle, e: Event) {
    match e {
        Event::Status(s) => {
            let (state, reason) = match s { Status::Connecting => ("connecting", None), Status::Connected => ("connected", None), Status::Error(r) => ("error", Some(r)) };
            if let Some(r) = &reason { log(app, &format!("error: {r}")); } else { log(app, state); }
            let last = STATUS.lock().unwrap().as_ref().map(|s| s["last"].clone()).unwrap_or(Value::Null);
            set_status(app, json!({"state": state, "reason": reason, "last": last}));
        }
        Event::Incoming(i) => {
            log(app, &format!("{} in {}", i.kind.as_str(), i.channel));
            let mut s = STATUS.lock().unwrap().clone().unwrap_or_else(|| json!({"state": "connected"}));
            s["last"] = json!({"kind": i.kind.as_str(), "channel": i.channel, "at": chrono::Utc::now().timestamp_millis()});
            set_status(app, s);
            // off the socket's thread: the Web API calls and the start take seconds, the socket must keep reading
            let h = app.clone();
            match i.kind {
                Kind::Interactive if relay_slack::is_ask(&i.payload) => { std::thread::spawn(move || ask(&h, i)); }
                Kind::Interactive => { std::thread::spawn(move || approve::clicked(&h, &i.payload, &i.user)); }
                Kind::Opened => { std::thread::spawn(move || opened(&h, i)); }
                _ => { std::thread::spawn(move || asked(&h, i)); }
            }
        }
    }
}

/// Who may ask: the user (`me`) or a trusted person, by name; anyone else None. Over the team bot only the owner's
/// own events come, under `name`.
fn asker(s: &Value, user: &str, hub: Option<&str>) -> Option<(String, bool)> {
    if user.is_empty() { return None; }
    if let Some(name) = hub { return Some((name.to_string(), true)); }
    if s["slack"]["me"]["id"] == user { return Some((s["slack"]["me"]["name"].as_str().unwrap_or(user).to_string(), true)); }
    s["slackTrusted"].as_array()?.iter().find(|p| p["id"] == user).map(|p| (p["name"].as_str().unwrap_or(user).to_string(), false))
}
/// The thread a message belongs to: its thread_ts, or its own ts when it starts one (a DM too: one conversation per
/// DM thread). With the message's own ts.
fn thread_of(e: &Value) -> Option<(String, String)> {
    let ts = e["ts"].as_str().filter(|t| !t.is_empty())?;
    Some((e["thread_ts"].as_str().filter(|t| !t.is_empty()).unwrap_or(ts).to_string(), ts.to_string()))
}
/// The message without the bot's own tag.
fn clean(text: &str, bot: &str) -> String { text.replace(&format!("<@{bot}>"), "").trim().to_string() }

/// Messages handled lately, by channel and ts: Slack sends an event again when it thinks the ack was late, and a
/// mention in a DM can come as both kinds.
static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn first_time(id: String) -> bool {
    let mut seen = SEEN.lock().unwrap();
    if seen.contains(&id) { return false; }
    seen.push(id);
    let n = seen.len();
    if n > 200 { seen.drain(..n - 200); }
    true
}

/// The lock of a thread (`id`), held while a message looks for its conversation or starts it: a second message right
/// after the first waits and becomes its follow-up.
fn turn(id: String) -> Arc<Mutex<()>> {
    static THREADS: Mutex<BTreeMap<String, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());
    let mut all = THREADS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|_, l| Arc::strong_count(l) > 1);
    all.entry(id).or_default().clone()
}

/// What the agent is told about a message's attachments, which Relay can't open: "" when it has none.
fn attached(e: &Value) -> String {
    let names: Vec<&str> = e["files"].as_array().into_iter().flatten().map(|f| f["name"].as_str().unwrap_or("file")).take(10).collect();
    if names.is_empty() { return String::new(); }
    format!("\n\n[Attached in Slack, not readable for you: {}. Say so when the answer depends on it.]", names.join(", ").replace(char::is_control, " "))
}

/// A mention or a DM: refused, a new conversation for its thread, or the next message of the one that answers it.
fn asked(app: &AppHandle, i: Incoming) {
    let Some(via) = via(app) else { return };
    let e = &i.payload["event"];
    let Some((thread, ts)) = thread_of(e) else { return };
    if i.channel.is_empty() || !first_time(format!("{}:{ts}", i.channel)) { return; }
    let s = app.state::<App>().settings.lock().unwrap().clone();
    let hub = matches!(via, Via::Hub(_)).then(|| HELLO.lock().unwrap().clone().unwrap_or_default());
    let say = |t: &str| if let Err(e) = via.post(&i.channel, &thread, t, &Value::Null) { log(app, &format!("post failed: {e}")); };
    let Some((name, me)) = asker(&s, &i.user, hub.as_ref().map(|_| first_name()).as_deref()) else {
        log(app, &format!("refused a {} in {}", i.kind.as_str(), i.channel));
        return say(&trc_v("slack.only", s["slack"]["me"]["name"].as_str().unwrap_or("?")));
    };
    let bot = hub.as_ref().map_or(&s["slack"]["bot"], |h| &h["bot"]).as_str().unwrap_or("");
    let text = clean(e["text"].as_str().unwrap_or(""), bot);
    let files = attached(e);
    if text.is_empty() {
        if !files.is_empty() { say(&trc("slack.fileOnly")); }
        return;
    }
    let asked = format!("{text}{files}");
    let turn = turn(format!("{}:{thread}", i.channel));
    let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
    // what was said in the thread before this message: a mention in a channel thread only (a DM's messages all come)
    // and whether someone else than who asks wrote in it: that text is a stranger's to the agent
    let context = |follow_up: bool| -> (String, bool) {
        if i.kind != Kind::Mention || thread == ts { return Default::default(); }
        match via.thread(&i.channel, &thread, &ts) {
            Ok(m) => (earlier(&m, bot, follow_up), others(&m, bot, &i.user)),
            Err(e) => { log(app, &format!("thread of {} not read: {e}{}", i.channel, if e == "missing_scope" { " (update the Slack app's manifest and reinstall it)" } else { "" })); Default::default() }
        }
    };
    // Slack shows the conversation as working (until post_answer), in the panel and in a channel's thread; false when
    // the app is no agent (or the team server too old), and then a post says it instead
    let busy = || via.status(&i.channel, &thread, "processing").map_err(|e| log(app, &format!("working status in {}: {e}", i.channel))).is_ok();
    let all = orch::load(app);
    if let Some(key) = orch::thread_of(&all, "slack", &i.channel, &thread) {
        if !orch::may_follow(all.iter().find(|w| w.key == key).map(|w| w.origin()).unwrap_or_default(), me) {
            log(app, &format!("refused {name}'s follow-up in {}: the conversation runs with the owner's permissions", i.channel));
            return say(&trc("slack.ownThread"));
        }
        let (earlier, others) = context(true);
        let text = with_context(&earlier, &name, &asked);
        if let Err(e) = orch::thread_say(app, &key, &text, others) { log(app, &format!("follow-up failed: {e}")); say(&trc_v("slack.failed", &e)); }
        else { busy(); }
        return;
    }
    let channel = &s["slackChannels"][&i.channel];
    let (earlier, others) = context(false);
    // the project: the channel's in the channel map; in the panel the one of the channel the person is looking at;
    // else the one project the question names, or the thread before it (two or more: the agent works it out)
    let project = channel["project"].as_str().map(String::from)
        .or_else(|| (i.kind == Kind::DirectMessage).then(|| relay_slack::viewed(e).and_then(|c| s["slackChannels"][&c]["project"].as_str().map(String::from))).flatten())
        .or_else(|| {
            let state = app.state::<App>();
            [text.as_str(), earlier.as_str()].into_iter().find_map(|t| Some(crate::projects_named(&state, t)).filter(|n| n.len() == 1).map(|mut n| n.remove(0)))
        });
    if !busy() { say(&trc_v("slack.looking", project.as_deref().unwrap_or(&trc("slack.general")))); }
    // the hub has no chat.getPermalink: the channel's app link then, its team id from the event
    let link = match &via { Via::Own(bot, _) => relay_slack::call(bot, "chat.getPermalink", &[("channel", &i.channel), ("message_ts", &thread)]).ok(), Via::Hub(_) => None }
        .and_then(|v| v["permalink"].as_str().map(String::from))
        .unwrap_or_else(|| format!("slack://channel?team={}&id={}", s["slack"]["team"]["id"].as_str().or(i.payload["team_id"].as_str()).unwrap_or(""), i.channel));
    let reference = json!({"channel": i.channel, "channelName": channel["name"], "dm": i.kind == Kind::DirectMessage, "thread": thread,
        "user": i.user, "name": name, "me": me, "link": link, "post": true, "others": others});
    let title: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
    let text = with_context(&earlier, &name, &asked);
    if i.kind == Kind::DirectMessage { if let Err(e) = via.title(&i.channel, &thread, &title) { log(app, &format!("panel title in {}: {e}", i.channel)); } }
    if let Err(e) = orch::start_thread(app, title, text, project, Origin { kind: OriginKind::Thread, reference }) {
        log(app, &format!("start failed: {e}"));
        idle(app, &via, &json!({"dm": i.kind == Kind::DirectMessage, "channel": i.channel, "thread": thread}));
        say(&trc_v("slack.failed", &e));
    }
}

/// "Ask Relay" on a message (the message shortcut), in any conversation, a DM between two people too, where the bot
/// can't read or post: the message comes with the click, and every answer goes back through the click's response_url,
/// shown only to the one who clicked (`responseUrl` in the ref, no `thread`, so no mention ever continues it). A new
/// conversation each time; a follow-up goes on in Relay.
fn ask(app: &AppHandle, i: Incoming) {
    let p = &i.payload;
    let url = p["response_url"].as_str().unwrap_or("").to_string();
    let say = |t: &str| if let Err(e) = relay_slack::respond(&url, t) { log(app, &format!("Ask Relay reply failed: {e}")); };
    let Some(via) = via(app) else { return };
    if i.channel.is_empty() || !first_time(format!("ask:{}", p["trigger_id"].as_str().unwrap_or(""))) { return; }
    let s = app.state::<App>().settings.lock().unwrap().clone();
    let hub = matches!(via, Via::Hub(_)).then(first_name);
    let Some((name, me)) = asker(&s, &i.user, hub.as_deref()) else {
        log(app, &format!("refused Ask Relay in {}", i.channel));
        return say(&trc_v("slack.only", s["slack"]["me"]["name"].as_str().unwrap_or("?")));
    };
    let text = p["message"]["text"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() { return say(&trc_v("slack.failed", "the message has no text")); }
    let project = s["slackChannels"][&i.channel]["project"].as_str().map(String::from)
        .or_else(|| Some(crate::projects_named(&app.state::<App>(), &text)).filter(|n| n.len() == 1).map(|mut n| n.remove(0)));
    say(&trc_v("slack.looking", project.as_deref().unwrap_or(&trc("slack.general"))));
    let link = format!("slack://channel?team={}&id={}", p["team"]["id"].as_str().unwrap_or(""), i.channel);
    let reference = json!({"channel": i.channel, "channelName": p["channel"]["name"], "dm": i.channel.starts_with('D'),
        "user": i.user, "name": name, "me": me, "link": link, "post": true, "shortcut": true, "responseUrl": url});
    let title: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
    if let Err(e) = orch::start_thread(app, title, text, project, Origin { kind: OriginKind::Thread, reference }) {
        log(app, &format!("Ask Relay start failed: {e}"));
        say(&trc_v("slack.failed", &e));
    }
}

/// The thread's earlier messages (`m`, oldest first, before the mention) as lines for the agent, "" when none: all of
/// them for a new conversation, for a follow-up only those since the bot (`bot`, its user id) last posted, without the
/// ones that tag it (each of those comes as its own message). Bot tags in the text read @Relay.
fn earlier(m: &[Value], bot: &str, follow_up: bool) -> String {
    let tag = format!("<@{bot}>");
    let ours = |x: &Value| !bot.is_empty() && x["user"] == bot;
    let from = if follow_up { m.iter().rposition(ours).map_or(0, |p| p + 1) } else { 0 };
    m[from..].iter()
        .filter(|x| !(follow_up && !bot.is_empty() && x["text"].as_str().is_some_and(|t| t.contains(&tag))))
        .map(|x| {
            let who = if ours(x) { "Relay" } else { x["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("?") };
            let text = x["text"].as_str().unwrap_or("").replace(&tag, "@Relay");
            format!("{who}: {}", text.trim().replace('\n', "\n  "))
        })
        .collect::<Vec<_>>().join("\n")
}
/// Whether the thread holds a message of someone else than `asker` and Relay itself.
fn others(m: &[Value], bot: &str, asker: &str) -> bool { m.iter().any(|x| x["user"] != asker && (bot.is_empty() || x["user"] != bot)) }
/// The message as the agent gets it: the thread before it, when there is any, then the question.
fn with_context(earlier: &str, name: &str, text: &str) -> String {
    if earlier.is_empty() { return text.to_string(); }
    format!("Earlier in this Slack thread, oldest first:\n{earlier}\n\n{name} tagged you with:\n{text}")
}

/// Run `send`, again after a while when Slack never got it (relay_slack::never_sent), then `after`. The first try is
/// here, the later ones on a thread: the caller is the end of an agent's turn.
fn deliver(app: &AppHandle, what: &'static str, send: impl Fn() -> Result<(), String> + Send + 'static, after: impl FnOnce(&AppHandle) + Send + 'static) {
    let failed = |app: &AppHandle, e: &str| log(app, &format!("{what} failed: {e}"));
    match send() {
        Err(e) if relay_slack::never_sent(&e) => {
            failed(app, &format!("{e}, trying again"));
            let app = app.clone();
            std::thread::spawn(move || {
                for (n, wait) in RETRY.iter().enumerate() {
                    std::thread::sleep(Duration::from_secs(*wait));
                    match send() {
                        Err(e) if relay_slack::never_sent(&e) && n + 1 < RETRY.len() => {}
                        Err(e) => { log(&app, &format!("{what} failed: {e}")); break; }
                        Ok(()) => { log(&app, &format!("{what}: sent after {} more tries", n + 1)); break; }
                    }
                }
                after(&app);
            });
            return;
        }
        Err(e) => failed(app, &e),
        Ok(()) => {}
    }
    after(app);
}
/// The waits before each next try, in seconds: some five minutes in all, a network that comes back or Slack's limit.
const RETRY: [u64; 4] = [5, 30, 90, 180];

/// A turn's end in its Slack thread, unless the conversation's "Post answer to thread" is off: Markdown made Slack's
/// mrkdwn, a long one cut. Nothing goes to Slack while Mentions (beta) is off in Labs.
pub fn post_answer(app: &AppHandle, r: &Value, md: &str) {
    if !crate::mentions_on(&app.state::<App>().settings.lock().unwrap()) { return; }
    // Ask Relay: only the one who asked sees it, for 30 minutes after the click (Slack's limit, then it is refused)
    if let Some(url) = r["responseUrl"].as_str() {
        if r["post"] == false { return; }
        let (url, text) = (url.to_string(), cut(&mrkdwn(md), MAX_POST, &trc("slack.cut")));
        return deliver(app, "Ask Relay answer", move || relay_slack::respond(&url, &text), |_| {});
    }
    let (Some(via), Some(channel), Some(thread)) = (via(app), r["channel"].as_str(), r["thread"].as_str()) else { return };
    // the turn is over: the panel stops showing it as processing, posted or not
    if r["post"] == false { return idle(app, &via, r); }
    let (channel, thread, text) = (channel.to_string(), thread.to_string(), cut(&mrkdwn(md), MAX_POST, &trc("slack.cut")));
    let (via, r) = (Arc::new(via), r.clone());
    let v = via.clone();
    deliver(app, "post", move || v.post(&channel, &thread, &text, &Value::Null).map(|_| ()), move |app| idle(app, &via, &r));
}
/// A turn of a Slack conversation ended without a post: the panel shows it as active again.
pub fn turn_over(app: &AppHandle, r: &Value) {
    // Ask Relay has no panel or thread of the bot's to show as working
    if r["responseUrl"].is_string() || !crate::mentions_on(&app.state::<App>().settings.lock().unwrap()) { return; }
    if let Some(via) = via(app) { idle(app, &via, r); }
}
/// A conversation (a panel's DM thread, a channel's thread) no longer shown as working. Slack doesn't do it on a reply,
/// and only gives up after an hour.
fn idle(app: &AppHandle, via: &Via, r: &Value) {
    let (Some(channel), Some(thread)) = (r["channel"].as_str(), r["thread"].as_str()) else { return };
    if let Err(e) = via.status(channel, thread, "active") { if e != "not_agent_app" { log(app, &format!("working status in {channel}: {e}")); } }
}

/// The panel opened (the DM's Messages tab): suggested prompts for the project of the channel the person is looking
/// at, or general ones. Only for whoever may ask; a failure (an app without the agent experience) is only logged.
fn opened(app: &AppHandle, i: Incoming) {
    let Some(via) = via(app) else { return };
    let s = app.state::<App>().settings.lock().unwrap().clone();
    let hub = matches!(via, Via::Hub(_)).then(first_name);
    if i.channel.is_empty() || asker(&s, &i.user, hub.as_deref()).is_none() { return; }
    let project = relay_slack::viewed(&i.payload["event"]).and_then(|c| s["slackChannels"][&c]["project"].as_str().map(String::from));
    let (title, prompts) = suggestions(project.as_deref());
    if let Err(e) = via.prompts(&i.channel, &title, &prompts) { log(app, &format!("panel prompts in {}: {e}", i.channel)); }
}
/// The panel's heading and prompts, in the app's language: about `project`, or the day and week in general.
fn suggestions(project: Option<&str>) -> (String, Vec<Value>) {
    let p = |key: &str, v: &str| { let t = trc_v(key, v); json!({"title": t, "message": t}) };
    match project {
        Some(name) => (trc_v("slack.p.title", name), ["slack.p.open", "slack.p.week", "slack.p.next"].iter().map(|k| p(k, name)).collect()),
        None => (trc("slack.p.titleAll"), ["slack.p.today", "slack.p.waiting", "slack.p.weekAll"].iter().map(|k| p(k, "")).collect()),
    }
}
/// Slack shows up to 40,000 characters, but a wall of text in a thread helps nobody: the rest stays in Relay.
const MAX_POST: usize = 3500;
pub(crate) fn cut(t: &str, max: usize, more: &str) -> String {
    if t.chars().count() <= max { return t.to_string(); }
    format!("{}…\n\n_{more}_", t.chars().take(max).collect::<String>().trim_end())
}
/// The Markdown an agent writes as Slack's mrkdwn, the common parts only: &, < and > escaped, **bold** and __bold__ to
/// *bold*, [text](url) to <url|text>, headings to bold lines, - and * bullets to •. Code stays as it is.
fn mrkdwn(md: &str) -> String {
    let mut out = Vec::new();
    let mut code = false;
    for line in md.lines() {
        if line.trim_start().starts_with("```") { code = !code; out.push(line.to_string()); continue; }
        let line = line.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        if code { out.push(line); continue; }
        let t = line.trim_start();
        let indent = &line[..line.len() - t.len()];
        let line = if let Some(h) = t.strip_prefix('#').map(|h| h.trim_start_matches('#').trim()) { format!("**{h}**") }
            else if let Some(b) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) { format!("{indent}• {b}") }
            else { line.clone() };
        out.push(links(&line.replace("**", "*").replace("__", "*")));
    }
    out.join("\n")
}
/// [text](url) as <url|text>, for http(s) links only.
fn links(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('[') {
        let after = &rest[a + 1..];
        let found = after.find("](").and_then(|m| after[m + 2..].find(')').map(|e| (m, e)));
        match found {
            Some((m, e)) if after[m + 2..m + 2 + e].starts_with("http") && !after[..m].contains('[') => {
                out.push_str(&rest[..a]);
                out.push_str(&format!("<{}|{}>", &after[m + 2..m + 2 + e], &after[..m]));
                rest = &after[m + 2 + e + 1..];
            }
            _ => { out.push_str(&rest[..=a]); rest = after; }
        }
    }
    out + rest
}

/// The conversation's "Post answer to thread": the worker as it is now.
#[tauri::command]
pub fn slack_post(app: AppHandle, key: String, on: bool) -> Result<orch::Worker, String> {
    orch::set_post(&app, &key, on).ok_or_else(|| format!("no worker {key}"))
}

fn set_status(app: &AppHandle, mut s: Value) {
    s["machine"] = json!(sys_name());
    *STATUS.lock().unwrap() = Some(s.clone());
    app.emit("slack-status", s).ok();
}

fn log(app: &AppHandle, text: &str) {
    eprintln!("slack: {text}");
    crate::uilog::append(&data_dir(app).join("slack.log"), "slack", text, 1_000_000);
}

/// settings.json's Slack keys in shape: the channel map's entries with a name and a project, the trusted people with
/// an id and a name, each a Slack id. Called from `norm`.
pub fn norm(v: &mut Value) {
    let id = |s: &str| (2..=20).contains(&s.len()) && s.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    if !v["slackChannels"].is_object() { v["slackChannels"] = json!({}); }
    v["slackChannels"].as_object_mut().unwrap().retain(|k, c| id(k) && c["name"].as_str().is_some_and(|n| n.len() <= 80) && c["project"].as_str().is_some_and(|p| !p.is_empty() && p.len() <= 200));
    if !v["slackHub"].is_string() { if let Some(o) = v.as_object_mut() { o.remove("slackHub"); } }
    if !v["slackTrusted"].is_array() { v["slackTrusted"] = json!([]); }
    v["slackTrusted"].as_array_mut().unwrap().retain(|p| p["id"].as_str().is_some_and(id) && p["name"].as_str().is_some_and(|n| n.len() <= 100));
}

/// The manifest for this person's Slack app, as Slack's "From an app manifest" takes it.
#[tauri::command]
pub fn slack_manifest() -> String { serde_json::to_string_pretty(&relay_slack::manifest(&first_name())).unwrap() }

/// The first name of the account on this computer: the app is "Relay · <name>".
fn first_name() -> String {
    #[cfg(target_os = "macos")]
    let full = std::process::Command::new("/usr/bin/id").arg("-F").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    #[cfg(not(target_os = "macos"))]
    let full: Option<String> = None;
    full.filter(|n| !n.is_empty()).or_else(|| std::env::var("USER").or_else(|_| std::env::var("USERNAME")).ok())
        .and_then(|n| n.split_whitespace().next().map(String::from)).unwrap_or_default()
}

#[tauri::command]
pub fn slack_status() -> Value { STATUS.lock().unwrap().clone().unwrap_or_else(|| json!({"state": "off", "machine": sys_name()})) }

/// Add workspace: check the two tokens and the member id with Slack, keep the tokens in the keychain and the
/// workspace in the settings, and connect. Returns the saved settings.
#[tauri::command]
pub async fn slack_connect(app: AppHandle, state: State<'_, App>, app_token: String, bot_token: String, me: String) -> Result<Value, String> {
    let (app_token, bot_token, me) = (app_token.trim().to_string(), bot_token.trim().to_string(), me.trim().to_uppercase());
    if !app_token.starts_with("xapp-") || !bot_token.starts_with("xoxb-") { return Err(trc("err.slack_tokens")); }
    if !(me.starts_with('U') || me.starts_with('W')) || me.len() > 20 || !me.chars().all(|c| c.is_ascii_alphanumeric()) { return Err(trc("err.slack_me")); }
    let (a, b, m) = (app_token.clone(), bot_token.clone(), me.clone());
    let (team, person) = tauri::async_runtime::spawn_blocking(move || -> Result<(Value, Value), String> {
        let slack = |e: String| trc_v("err.slack", &e);
        let auth = relay_slack::call(&b, "auth.test", &[]).map_err(slack)?;
        // the app token opens a connection: checked here so a wrong one says so now, not as a status later
        relay_slack::call(&a, "apps.connections.open", &[]).map_err(slack)?;
        let person = person(&b, &m).map_err(slack)?;
        Ok((json!({"id": auth["team_id"], "name": auth["team"], "bot": auth["user_id"]}), person))
    }).await.map_err(|e| e.to_string())??;
    crate::secrets::set(SERVICE, "app", &app_token)?;
    crate::secrets::set(SERVICE, "bot", &bot_token)?;
    // read, saved and set under one lock: a change saved meanwhile stays
    let mut cur = state.settings.lock().unwrap();
    let mut s = cur.clone();
    // another workspace's channel ids mean nothing here
    if s["slack"]["team"]["id"] != team["id"] { s["slackChannels"] = json!({}); s["slackTrusted"] = json!([]); }
    s["slack"] = json!({"team": {"id": team["id"], "name": team["name"]}, "bot": team["bot"], "me": person});
    save_settings(&app, &s)?;
    *cur = s.clone();
    drop(cur);
    start(&app);
    Ok(s)
}

/// Disconnect: close the connection, forget the tokens, the workspace and its channels and people.
#[tauri::command]
pub fn slack_disconnect(app: AppHandle, state: State<App>) -> Result<Value, String> {
    stop();
    crate::secrets::delete(SERVICE, "app")?;
    crate::secrets::delete(SERVICE, "bot")?;
    let mut cur = state.settings.lock().unwrap();
    let mut s = cur.clone();
    if let Some(o) = s.as_object_mut() { for k in ["slack", "slackChannels", "slackTrusted"] { o.remove(k); } }
    norm(&mut s);
    save_settings(&app, &s)?;
    *cur = s.clone();
    drop(cur);
    set_status(&app, json!({"state": "off"}));
    Ok(s)
}

/// The channels the bot is in, public and private, by name: where a mention can come from.
#[tauri::command]
pub async fn slack_channels(state: State<'_, App>) -> Result<Vec<Value>, String> {
    let s = state.settings.lock().unwrap().clone();
    // the team bot: the team server asks Slack with its bot's token
    let hub = match hub_of(&s) { Some(fp) => Some(crate::team::client_for(&state, &fp)?), None => None };
    let bot = if hub.is_some() { String::new() } else { tokens().ok_or_else(|| trc("err.slack_tokens"))?.1 };
    tauri::async_runtime::spawn_blocking(move || {
        let mut list = match hub {
            Some(c) => c.slack_channels().map_err(|e| trc_v("err.slack", &e))?,
            None => relay_slack::channels(&bot).map_err(|e| trc_v("err.slack", &e))?,
        };
        list.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        Ok(list)
    }).await.map_err(|e| e.to_string())?
}

/// A Slack user by member id, with the name to show: for Add person.
#[tauri::command]
pub async fn slack_person(id: String) -> Result<Value, String> {
    let (_, bot) = tokens().ok_or_else(|| trc("err.slack_tokens"))?;
    let id = id.trim().to_uppercase();
    if !(id.starts_with('U') || id.starts_with('W')) || id.len() > 20 || !id.chars().all(|c| c.is_ascii_alphanumeric()) { return Err(trc("err.slack_me")); }
    tauri::async_runtime::spawn_blocking(move || person(&bot, &id).map_err(|e| trc_v("err.slack", &e))).await.map_err(|e| e.to_string())?
}

fn person(bot: &str, id: &str) -> Result<Value, String> {
    let u = relay_slack::call(bot, "users.info", &[("user", id)])?;
    let u = &u["user"];
    let name = [&u["real_name"], &u["profile"]["display_name"], &u["name"]].into_iter().filter_map(|n| n.as_str()).find(|n| !n.is_empty()).unwrap_or(id);
    Ok(json!({"id": id, "name": name.chars().take(100).collect::<String>()}))
}

/// Start with the app when the tokens are there: on a thread, the keychain may take a moment.
pub fn boot(app: &AppHandle) {
    let h = app.clone();
    std::thread::spawn(move || { if hub_of(&h.state::<App>().settings.lock().unwrap()).is_some() || tokens().is_some() { start(&h); } });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_user_follows_up_in_their_own_conversation() {
        let o = |me: bool| orch::Origin { kind: orch::OriginKind::Thread, reference: json!({"me": me}) };
        assert!(orch::may_follow(o(true), true) && orch::may_follow(o(false), true) && orch::may_follow(o(false), false));
        assert!(!orch::may_follow(o(true), false));
    }

    #[test]
    fn norm_keeps_only_well_formed_channels_and_people() {
        let mut v = json!({
            "slackChannels": {"C1": {"name": "web", "project": "Portal"}, "c2": {"name": "x", "project": "P"}, "C3": {"name": "x"}},
            "slackTrusted": [{"id": "U1", "name": "Sam"}, {"id": "bad id", "name": "x"}, {"id": "U2"}]
        });
        norm(&mut v);
        assert_eq!(v["slackChannels"], json!({"C1": {"name": "web", "project": "Portal"}}));
        assert_eq!(v["slackTrusted"], json!([{"id": "U1", "name": "Sam"}]));
        let mut empty = json!({});
        norm(&mut empty);
        assert_eq!((empty["slackChannels"].clone(), empty["slackTrusted"].clone()), (json!({}), json!([])));
    }

    #[test]
    fn only_the_user_and_trusted_people_may_ask() {
        let s = json!({"slack": {"me": {"id": "U1", "name": "Kristof"}}, "slackTrusted": [{"id": "U2", "name": "Sam"}]});
        assert_eq!(asker(&s, "U1", None), Some(("Kristof".into(), true)));
        assert_eq!(asker(&s, "U2", None), Some(("Sam".into(), false)));
        assert_eq!(asker(&s, "U3", None), None);
        assert_eq!(asker(&s, "", None), None);
        assert_eq!(asker(&json!({}), "U1", None), None, "no workspace: nobody");
        assert_eq!(asker(&s, "U2", Some("Kristof")), Some(("Kristof".into(), true)), "team bot: always the owner, never a guest");
    }

    #[test]
    fn the_team_bot_is_chosen_by_its_server_and_its_events_parse() {
        assert_eq!(hub_of(&json!({"slackHub": "ab12"})), Some("ab12".into()));
        assert_eq!(hub_of(&json!({"slackHub": ""})), None, "own app");
        assert_eq!(hub_of(&json!({})), None);
        let mut v = json!({"slackHub": 3});
        norm(&mut v);
        assert!(v.get("slackHub").is_none());
        let (id, i) = hub_event(r#"{"event":{"id":"0123456789abcdef","kind":"app_mention","channel":"C1","user":"U1","payload":{"event":{"ts":"1.0"}}}}"#).unwrap();
        assert_eq!((id.as_str(), i.kind, i.channel.as_str(), i.user.as_str(), &i.payload["event"]["ts"]), ("0123456789abcdef", Kind::Mention, "C1", "U1", &json!("1.0")));
        assert_eq!(hub_event(r#"{"event":{"kind":"interactive"}}"#).unwrap().1.kind, Kind::Interactive);
        assert_eq!(hub_event(r#"{"event":{"kind":"app_home_opened","channel":"D1"}}"#).unwrap().1.kind, Kind::Opened);
        assert!(hub_event(r#"{"event":{"kind":"reaction_added"}}"#).is_none() && hub_event("{}").is_none() && hub_event("not json").is_none());
    }

    #[test]
    fn a_message_belongs_to_its_thread_or_starts_one() {
        assert_eq!(thread_of(&json!({"ts": "2.0", "thread_ts": "1.0"})), Some(("1.0".into(), "2.0".into())));
        assert_eq!(thread_of(&json!({"ts": "1.0"})), Some(("1.0".into(), "1.0".into())), "a new thread, also a DM");
        assert_eq!(thread_of(&json!({"thread_ts": "1.0"})), None);
        assert_eq!(clean("<@B1> how far is the import?", "B1"), "how far is the import?");
        assert!(first_time("C1:9.9".into()) && !first_time("C1:9.9".into()), "a resent event runs once");
    }

    #[test]
    fn a_second_message_waits_for_the_first_of_its_thread() {
        let first = turn("C1:1.0".into());
        let held = first.lock().unwrap();
        assert!(turn("C1:1.0".into()).try_lock().is_err(), "the same thread waits");
        assert!(turn("C1:2.0".into()).try_lock().is_ok(), "another one does not");
        drop(held);
        assert!(turn("C1:1.0".into()).try_lock().is_ok());
    }

    #[test]
    fn the_agent_is_told_about_a_file_it_cannot_read() {
        assert_eq!(attached(&json!({"text": "hi"})), "");
        assert!(attached(&json!({"files": [{"name": "error.png"}, {"id": "F2"}]})).contains("error.png, file."));
    }

    #[test]
    fn a_mention_brings_the_thread_before_it() {
        let m = |user: &str, name: &str, text: &str| json!({"user": user, "name": name, "text": text});
        let thread = [m("U1", "Kristof", "Which Node version does the shop use?"), m("U2", "Sam", "No idea\nask <@B1>"),
            m("B1", "relay", "Which project?"), m("U2", "Sam", "not tagged"), m("U1", "Kristof", "<@B1> it's in the question")];
        assert_eq!(earlier(&thread[..2], "B1", false), "Kristof: Which Node version does the shop use?\nSam: No idea\n  ask @Relay");
        assert_eq!(earlier(&thread, "B1", true), "Sam: not tagged", "a follow-up: since the bot's last post, the tagged ones come themselves");
        assert_eq!(earlier(&thread[..3], "B1", true), "");
        assert_eq!(earlier(&[], "B1", false), "");
        let said = |u: &str| json!({"user": u, "text": "x"});
        assert!(!others(&[said("U1"), said("B1")], "B1", "U1") && others(&[said("U1"), said("U2")], "B1", "U1"));
        assert_eq!(with_context("", "Kristof", "can you answer?"), "can you answer?");
        assert_eq!(with_context("Kristof: Which Node?", "Kristof", "can you answer?"),
            "Earlier in this Slack thread, oldest first:\nKristof: Which Node?\n\nKristof tagged you with:\ncan you answer?");
    }

    #[test]
    fn the_panel_suggests_prompts_for_the_viewed_project() {
        let (title, prompts) = suggestions(Some("Spardex"));
        assert!(title.contains("Spardex") && prompts.len() == 3);
        assert!(prompts.iter().all(|p| p["title"] == p["message"] && p["message"].as_str().unwrap().contains("Spardex")));
        let (title, prompts) = suggestions(None);
        assert!(!title.is_empty() && prompts.len() == 3 && prompts.iter().all(|p| !p["message"].as_str().unwrap().contains("{v}")));
    }

    #[test]
    fn markdown_becomes_mrkdwn() {
        assert_eq!(mrkdwn("## Status\n**Done**: see [PR 12](https://github.com/a/b/pull/12)\n- one\n  * two"),
            "*Status*\n*Done*: see <https://github.com/a/b/pull/12|PR 12>\n• one\n  • two");
        assert_eq!(mrkdwn("a < b & c > d"), "a &lt; b &amp; c &gt; d", "Slack's three escapes");
        assert_eq!(mrkdwn("```\n**x** - y\n```"), "```\n**x** - y\n```", "code as it is");
        assert_eq!(mrkdwn("[x](javascript:alert) [y]"), "[x](javascript:alert) [y]", "only web links");
        assert_eq!(cut("abcdef", 3, "more in Relay"), "abc…\n\n_more in Relay_");
        assert_eq!(cut("abc", 3, "x"), "abc");
    }
}
