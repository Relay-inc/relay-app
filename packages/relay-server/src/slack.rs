//! The team's shared Slack bot: one Relay bot per workspace, its Socket Mode connection held here, on the team server,
//! because Slack spreads a socket app's events over all its open connections. The hub routes each mention, DM and
//! button click to the sender's own Relay; it runs no agent and keeps no queue.
//!
//! Who is who: the sender's Slack ID → their email (`users.info`, scope users:read.email) → the team account with that
//! address. A sender with no account is told so in the thread; an account with no device listening, that it's offline.
//! A device signed in to the account keeps `slack_listen` open and gets its account's events; with several online,
//! the first `slack_claim` of an event wins, and that device keeps the conversation (the thread, or the DM thread):
//! later events in it go to that device alone while it listens, so a follow-up lands in the same Relay conversation,
//! vault and repos. When it doesn't listen, or doesn't claim within STICKY_WAIT, the account's other devices get the
//! event as before and the one that claims it keeps the conversation from then on. It answers with `slack_post` / `slack_update`, as the bot, only in a
//! thread routed to its account or in the account's own DM with the bot. `slack_thread` reads such a thread's earlier
//! messages (conversations.replies), so the Relay that answers a mention knows what was said before it.
//!
//! The tokens are in `slack.json` (0600) in the data folder, next to team.json and the server's key, set with
//! `relay-server slack set`. Message text passes through in plaintext, a thread's too when its owner reads it; the log
//! keeps kinds and channel IDs only.

use crate::{now, write_private};
use relay_remote::proto;
use relay_remote::tls;
use relay_slack::socket::{Client, Event, Incoming, Kind, Status};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The app-level token (`xapp-`, opens the socket), the bot token (`xoxb-`, everything else), and the workspace and
/// bot user they belong to (auth.test at `set`).
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq)]
pub struct Tokens { pub app: String, pub bot: String, #[serde(default)] pub team: String, #[serde(default)] pub bot_user: String }

fn file(data: &Path) -> PathBuf { data.join("slack.json") }
pub fn tokens(data: &Path) -> Option<Tokens> { std::fs::read_to_string(file(data)).ok().and_then(|s| serde_json::from_str(&s).ok()) }

/// `relay-server slack set`: both tokens checked with Slack, then kept. The running server picks them up (`sync`).
pub fn set(data: &Path, app: &str, bot: &str) -> Result<Tokens, String> {
    if !crate::team::is_team(data) { return Err("the shared Slack bot runs on a team server only".into()); }
    let (app, bot) = (app.trim(), bot.trim());
    if !app.starts_with("xapp-") || !bot.starts_with("xoxb-") { return Err("an app-level token starts with xapp-, a bot token with xoxb-".into()); }
    let auth = relay_slack::call(bot, "auth.test", &[]).map_err(|e| format!("bot token: {e}"))?;
    relay_slack::call(app, "apps.connections.open", &[]).map_err(|e| format!("app-level token: {e}"))?;
    let t = Tokens { app: app.into(), bot: bot.into(), team: auth["team"].as_str().unwrap_or("").into(), bot_user: auth["user_id"].as_str().unwrap_or("").into() };
    write_private(&file(data), &serde_json::to_string(&t).unwrap()).map_err(|e| e.to_string())?;
    Ok(t)
}
pub fn unset(data: &Path) -> Result<(), String> {
    std::fs::remove_file(file(data)).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e.to_string()) })?;
    std::fs::remove_file(data.join("slack-status.json")).ok();
    Ok(())
}
/// What the running server last said about its connection (`slack-status.json`, no secrets in it), for `slack status`.
/// What Relay's Organisations and servers and Settings › Mentions ask about the shared bot (lib.rs), from device `fp`:
/// `slack_bot` its state, for any account here (a member's Mentions page offers Team bot only when it is set); the
/// rest only for an organisation admin, the same as `relay-server slack manifest|set|unset` on the box. The tokens
/// come in over the pinned channel, are checked with Slack and kept as `set` keeps them; no reply carries them back.
pub fn bot_op(data: &Path, fp: &str, op: &str, req: &Value) -> Result<Value, String> {
    let me = crate::team::load(data);
    let admin = me.admin_of(fp)?;
    if op != "slack_bot" && !admin { return Err("only an organisation admin sets the team's Slack bot".into()); }
    match op {
        "slack_bot_manifest" => {
            let name = req["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or(&me.name);
            return Ok(json!({"manifest": relay_slack::team_manifest(name)}));
        }
        "slack_bot_set" => { set(data, req["app"].as_str().unwrap_or(""), req["bot"].as_str().unwrap_or(""))?; }
        "slack_bot_unset" => unset(data)?,
        _ => {}
    }
    Ok(bot_state(data))
}
/// The shared bot as Relay shows it: whether it is set, its workspace and bot user, the connection state the running
/// hub last wrote (`slack-status.json`), never the tokens.
fn bot_state(data: &Path) -> Value {
    let Some(t) = tokens(data) else { return json!({"set": false}) };
    let s = status(data);
    json!({"set": true, "team": t.team, "botUser": t.bot_user, "state": s["state"].as_str().unwrap_or("starting"), "reason": s["reason"]})
}

pub fn status(data: &Path) -> Value { std::fs::read_to_string(data.join("slack-status.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null) }

/// Where an event goes.
#[derive(Debug, PartialEq)]
pub(crate) enum Route { NotLinked, Offline, To(String), Drop }

/// The routing state, kept apart from Slack and the sockets so it's testable: who owns which thread and DM, what each
/// account posted, the events seen, and the claims open. Threads, DMs and posts are kept in `slack-routes.json`, so an
/// answer still lands in its thread after a restart, and so are the devices that keep a conversation (`devices`, by
/// channel, thread and account: two people asking in one thread each keep their own device); the events seen and the
/// claims open are in memory only.
#[derive(Default)]
pub(crate) struct Routes { threads: HashMap<(String, String), Vec<String>>, dms: HashMap<String, String>, posts: HashMap<(String, String), String>,
    devices: HashMap<Conv, String>, seen: VecDeque<String>, claims: HashMap<String, Claim> }
/// A conversation of one account: (channel, thread, email). In a DM the thread is the DM thread the event is in.
type Conv = (String, String, String);
/// An event offered to an account's devices: whose, whether a device took it, and its conversation (none: the panel
/// opening, which belongs to no conversation).
struct Claim { email: String, taken: bool, conv: Option<Conv> }
const SEEN: usize = 1000;
const CLAIMS: usize = 1000;
/// How long the device that keeps a conversation has to claim an event before the account's other devices get it.
const STICKY_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// How long a thread stays routed and a post updatable, by its Slack ts.
const KEEP_SECS: u64 = 30 * 24 * 3600;
fn routes_file(data: &Path) -> PathBuf { data.join("slack-routes.json") }

/// The thread a message is in: its thread_ts, or its own ts when it starts one.
fn thread_of(m: &Value) -> String { m["thread_ts"].as_str().filter(|t| !t.is_empty()).or(m["ts"].as_str()).unwrap_or("").into() }

impl Routes {
    /// Whether event `key` is new: Slack sends one again when an ack was late, and a mention in a DM comes as both kinds.
    fn first(&mut self, key: &str) -> bool {
        if self.seen.iter().any(|k| k == key) { return false; }
        if self.seen.len() >= SEEN { self.seen.pop_front(); }
        self.seen.push_back(key.into());
        true
    }
    /// Where `i` goes: `email` is the sender's address per Slack (None: none), `account` whether that's an account here
    /// that is on, `online` whether one of its devices listens. A mention or DM makes its thread (a DM: the whole DM)
    /// the account's. A click counts only from the account that owns the conversation it is in; "Ask Relay" (a message
    /// shortcut) goes to whoever clicked it, wherever, as a question does, and makes nothing theirs: its answer goes
    /// back through the click's response_url, not through the hub.
    fn route(&mut self, i: &Incoming, email: Option<&str>, account: impl Fn(&str) -> bool, online: impl Fn(&str) -> bool) -> Route {
        let ask = relay_slack::is_ask(&i.payload);
        // a click or the panel opening by someone not linked gets no reply: only a message (or Ask Relay) is answered
        let Some(email) = email.filter(|e| account(e)) else { return if matches!(i.kind, Kind::Interactive | Kind::Opened) && !ask { Route::Drop } else { Route::NotLinked } };
        if i.kind == Kind::Interactive {
            if !ask && !self.owns(email, &i.channel, &thread_of(&i.payload["message"])) { return Route::Drop; }
        } else {
            if matches!(i.kind, Kind::DirectMessage | Kind::Opened) { self.dms.insert(i.channel.clone(), email.into()); }
            // the panel opening is in the DM, no thread of its own; an offline Relay just sets no prompts
            if i.kind == Kind::Opened { return if online(email) { Route::To(email.into()) } else { Route::Drop }; }
            let thread = thread_of(&i.payload["event"]);
            // a thread where two people asked is both of theirs: each one's Relay answers its own question there
            let owners = self.threads.entry((i.channel.clone(), thread)).or_default();
            if !owners.iter().any(|o| o == email) { owners.push(email.into()); }
        }
        if online(email) { Route::To(email.into()) } else { Route::Offline }
    }
    /// The conversation (`channel`, `thread`) is `email`'s: its DM with the bot, or a thread routed to it.
    fn owns(&self, email: &str, channel: &str, thread: &str) -> bool {
        self.dms.get(channel).is_some_and(|e| e == email) || self.threads.get(&(channel.into(), thread.into())).is_some_and(|o| o.iter().any(|e| e == email))
    }
    /// The message (`channel`, `ts`) was posted through the hub by `email`: the only ones it may update.
    fn posted(&self, email: &str, channel: &str, ts: &str) -> bool { self.posts.get(&(channel.into(), ts.into())).is_some_and(|e| e == email) }
    /// An event offered to `email`'s devices, by the id they claim it with; `conv` its conversation, which the device
    /// that claims it keeps.
    fn offer(&mut self, id: &str, email: &str, conv: Option<Conv>) {
        if self.claims.len() >= CLAIMS { self.claims.retain(|_, c| !c.taken); }
        if self.claims.len() >= CLAIMS { self.claims.clear(); }
        self.claims.insert(id.into(), Claim { email: email.into(), taken: false, conv });
    }
    /// The first claim of an offered event by a device of its account wins, and that device (`fp`) keeps the event's
    /// conversation; every other claim loses.
    fn claim(&mut self, id: &str, email: &str, fp: &str) -> bool {
        let Some(c) = self.claims.get_mut(id).filter(|c| c.email == email && !c.taken) else { return false };
        c.taken = true;
        if let Some(conv) = c.conv.clone() { self.devices.insert(conv, fp.into()); }
        true
    }
    fn taken(&self, id: &str) -> bool { self.claims.get(id).is_some_and(|c| c.taken) }
    /// The device that keeps `conv`, if one claimed an event in it.
    fn device(&self, conv: &Conv) -> Option<&str> { self.devices.get(conv).map(String::as_str) }
    /// Threads and posts older than KEEP_SECS dropped (a ts is Slack's seconds.micros), then kept in the data folder.
    /// DMs stay: one per person.
    fn save(&mut self, data: &Path, now: u64) {
        let fresh = |ts: &str| ts.split('.').next().and_then(|s| s.parse::<u64>().ok()).is_some_and(|t| t + KEEP_SECS >= now);
        self.threads.retain(|(_, t), _| fresh(t));
        self.posts.retain(|(_, t), _| fresh(t));
        self.devices.retain(|(_, t, _), _| fresh(t));
        let threads: Vec<_> = self.threads.iter().map(|((c, t), o)| (c, t, o)).collect();
        let posts: Vec<_> = self.posts.iter().map(|((c, t), e)| (c, t, e)).collect();
        let devices: Vec<_> = self.devices.iter().map(|((c, t, e), fp)| (c, t, e, fp)).collect();
        if let Err(e) = write_private(&routes_file(data), &json!({"threads": threads, "dms": self.dms, "posts": posts, "devices": devices}).to_string()) { eprintln!("relay-server: slack routes: {e}"); }
    }
    fn load(data: &Path) -> Routes {
        #[derive(serde::Deserialize, Default)]
        struct Saved { threads: Vec<(String, String, Vec<String>)>, dms: HashMap<String, String>, posts: Vec<(String, String, String)>,
            #[serde(default)] devices: Vec<(String, String, String, String)> }
        let s: Saved = std::fs::read_to_string(routes_file(data)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Routes { threads: s.threads.into_iter().map(|(c, t, o)| ((c, t), o)).collect(), dms: s.dms, posts: s.posts.into_iter().map(|(c, t, e)| ((c, t), e)).collect(),
            devices: s.devices.into_iter().map(|(c, t, e, fp)| ((c, t, e), fp)).collect(), ..Default::default() }
    }
}

/// The public and private channels the bot is in, as [{id, name}], every page of users.conversations.
fn channels(bot: &str) -> Result<Vec<Value>, String> {
    let (mut list, mut cursor) = (Vec::new(), String::new());
    loop {
        let mut p = vec![("types", "public_channel,private_channel"), ("exclude_archived", "true"), ("limit", "200")];
        if !cursor.is_empty() { p.push(("cursor", &cursor)); }
        let v = relay_slack::call(bot, "users.conversations", &p)?;
        list.extend(v["channels"].as_array().into_iter().flatten().map(|c| json!({"id": c["id"], "name": c["name"]})));
        cursor = v["response_metadata"]["next_cursor"].as_str().unwrap_or("").to_string();
        if cursor.is_empty() { return Ok(list); }
    }
}

/// A device's open `slack_listen`: its account, its certificate's fingerprint (`fp`), and `gen` to tell two apart.
struct Listener { email: String, fp: String, w: tls::Writer, gen: u64 }

/// Who gets an event first: the device that keeps its conversation, when it listens (Some), else every device of the
/// account at once (None).
fn first_wave(keeper: Option<&str>, listening: &[String]) -> Option<String> { keeper.filter(|k| listening.iter().any(|l| l == k)).map(String::from) }

/// The conversation an event is in, for account `email`: a mention's or DM's thread, a click's message's thread. The
/// panel opening has none.
fn conv_of(i: &Incoming, email: &str) -> Option<Conv> {
    let thread = match i.kind { Kind::Opened => return None, Kind::Interactive => thread_of(&i.payload["message"]), _ => thread_of(&i.payload["event"]) };
    (!thread.is_empty()).then(|| (i.channel.clone(), thread, email.into()))
}

/// The hub: the socket client while tokens are set on a team server, the routes and the listening devices.
pub struct Hub { data: PathBuf, running: Mutex<Option<(Tokens, Client)>>, routes: Mutex<Routes>, listeners: Mutex<Vec<Listener>>,
    /// Slack ID → (email, name), from users.info; an email → Slack ID from users.lookupByEmail lands here too
    people: Mutex<HashMap<String, (String, String)>>, gen: Mutex<u64> }

impl Hub {
    pub fn new(data: &Path) -> Arc<Hub> {
        Arc::new(Hub { data: data.into(), running: Mutex::default(), routes: Mutex::new(Routes::load(data)), listeners: Mutex::default(), people: Mutex::default(), gen: Mutex::default() })
    }
    fn bot(&self) -> Option<Tokens> { self.running.lock().unwrap().as_ref().map(|(t, _)| t.clone()) }

    /// Connect, reconnect with new tokens, or stop, as slack.json says now (at the start and every few seconds).
    pub fn sync(self: &Arc<Self>) {
        let want = tokens(&self.data).filter(|_| crate::team::is_team(&self.data));
        let mut running = self.running.lock().unwrap();
        if running.as_ref().map(|(t, _)| t) == want.as_ref() { return; }
        if let Some((_, c)) = running.take() { c.stop(); }
        let Some(t) = want else { return };
        let me = self.clone();
        *running = Some((t.clone(), Client::start(t.app.clone(), move |e| me.on_event(e))));
    }

    fn on_event(self: &Arc<Self>, e: Event) {
        match e {
            Event::Status(s) => {
                let (state, reason) = match s { Status::Connecting => ("connecting", None), Status::Connected => ("connected", None), Status::Error(r) => ("error", Some(r)) };
                eprintln!("relay-server: slack {state}{}", reason.as_deref().map(|r| format!(": {r}")).unwrap_or_default());
                write_private(&self.data.join("slack-status.json"), &json!({"state": state, "reason": reason, "at": now()}).to_string()).ok();
            }
            // off the socket's thread: users.info and a reply take a moment, the socket keeps reading
            Event::Incoming(i) => { let me = self.clone(); std::thread::spawn(move || me.incoming(i)); }
        }
    }

    fn incoming(&self, i: Incoming) {
        let Some(t) = self.bot() else { return };
        let e = &i.payload["event"];
        let key = match i.kind {
            Kind::Interactive => i.payload["trigger_id"].as_str().unwrap_or("").to_string(),
            Kind::Opened => format!("opened:{}:{}", i.channel, e["event_ts"].as_str().unwrap_or("")),
            _ => format!("{}:{}", i.channel, e["ts"].as_str().unwrap_or("")),
        };
        if key.is_empty() || key.ends_with(':') || !self.routes.lock().unwrap().first(&key) { return; }
        // once more: "not linked" to somebody who is, because Slack was slow, sends them to their admin for nothing
        let person = self.person(&t.bot, &i.user).or_else(|_| { std::thread::sleep(std::time::Duration::from_secs(1)); self.person(&t.bot, &i.user) });
        let (person, unknown) = match person { Ok(p) => (p, false), Err(_) => (None, true) };
        let email = person.as_ref().map(|p| p.0.clone());
        let route = {
            let listeners = self.listeners.lock().unwrap();
            let mut routes = self.routes.lock().unwrap();
            let route = routes.route(&i, email.as_deref(), |e| crate::team::is_on(&self.data, e), |e| listeners.iter().any(|l| l.email == e));
            routes.save(&self.data, now());
            route
        };
        eprintln!("relay-server: slack {} in {}: {route:?}", i.kind.as_str(), i.channel);
        let name = person.map(|p| p.1).unwrap_or_default();
        match route {
            Route::Drop => {}
            Route::NotLinked if unknown => self.say(&t.bot, &i, "Slack didn't answer when Relay asked who you are: try again in a moment."),
            Route::NotLinked => self.say(&t.bot, &i, "You're not linked to Relay: ask your Relay admin for an account with your Slack email address."),
            Route::Offline => self.say(&t.bot, &i, &format!("{name}'s Relay is offline: open Relay on your Mac and try again.")),
            Route::To(email) => if !self.deliver(&email, &i) && i.kind != Kind::Opened { self.say(&t.bot, &i, &format!("{name}'s Relay is offline: open Relay on your Mac and try again.")) },
        }
    }
    /// A reply in the event's thread (a click: in the conversation it was in).
    fn say(&self, bot: &str, i: &Incoming, text: &str) {
        // Ask Relay may be in a DM the bot isn't in: only the one who clicked sees the reply
        if relay_slack::is_ask(&i.payload) {
            if let Err(e) = relay_slack::respond(i.payload["response_url"].as_str().unwrap_or(""), text) { eprintln!("relay-server: slack reply failed: {e}"); }
            return;
        }
        let thread = thread_of(if i.kind == Kind::Interactive { &i.payload["message"] } else { &i.payload["event"] });
        if let Err(e) = relay_slack::call(bot, "chat.postMessage", &[("channel", &i.channel), ("thread_ts", &thread), ("text", text)]) { eprintln!("relay-server: slack reply failed: {e}"); }
    }
    /// The event to `email`'s devices that listen, as one line with the id to claim it by: first to the device that
    /// keeps its conversation alone, and to the others only when that one doesn't listen or doesn't claim it within
    /// STICKY_WAIT (this runs on the event's own thread, so the wait holds up nothing else). False when none claimed it: a
    /// Mac that sleeps still has its connection, so a line written is not a line read.
    fn deliver(&self, email: &str, i: &Incoming) -> bool {
        let id = tls::random_secret()[..16].to_string();
        let conv = conv_of(i, email);
        let keeper = {
            let mut routes = self.routes.lock().unwrap();
            routes.offer(&id, email, conv.clone());
            conv.as_ref().and_then(|c| routes.device(c)).map(String::from)
        };
        let line = format!("{}\n", json!({"event": {"id": id, "kind": i.kind.as_str(), "channel": i.channel, "user": i.user, "payload": i.payload}}));
        let listening: Vec<String> = self.listeners.lock().unwrap().iter().filter(|l| l.email == email).map(|l| l.fp.clone()).collect();
        if let Some(fp) = first_wave(keeper.as_deref(), &listening) {
            if self.send(email, &line, |l| l.fp == fp) {
                if self.claimed(&id) { return true; }
                eprintln!("relay-server: slack: the conversation's device did not claim in time, offering it to the account's others");
                return self.send(email, &line, |l| l.fp != fp) && self.claimed(&id) || self.give_up(&id);
            }
        }
        self.send(email, &line, |_| true) && self.claimed(&id) || self.give_up(&id)
    }
    /// Whether a device claims event `id` within STICKY_WAIT.
    fn claimed(&self, id: &str) -> bool {
        let until = std::time::Instant::now() + STICKY_WAIT;
        loop {
            if self.routes.lock().unwrap().taken(id) { return true; }
            if std::time::Instant::now() >= until { return false; }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    /// The sender is told to try again, so no device may still take event `id`; true when one just did.
    fn give_up(&self, id: &str) -> bool {
        let mut routes = self.routes.lock().unwrap();
        let taken = routes.taken(id);
        if !taken { routes.claims.remove(id); }
        taken
    }
    /// `line` to each listener of `email` that `pick` takes; one that can't be written to is dropped. False when none
    /// got it.
    fn send(&self, email: &str, line: &str, pick: impl Fn(&Listener) -> bool) -> bool {
        let mut listeners = self.listeners.lock().unwrap();
        let mut sent = false;
        listeners.retain_mut(|l| {
            if l.email != email || !pick(l) { return true; }
            let ok = l.w.write_all(line.as_bytes()).is_ok();
            if !ok { l.w.shutdown(); }
            sent |= ok;
            ok
        });
        sent
    }

    /// Slack user `id` → (email, name), cached; None without an email (a bot, a guest without one, nobody
    /// Slack knows), an error when the lookup failed.
    fn person(&self, bot: &str, id: &str) -> Result<Option<(String, String)>, String> {
        if id.is_empty() { return Ok(None); }
        if let Some(p) = self.people.lock().unwrap().get(id) { return Ok(Some(p.clone())); }
        let u = match relay_slack::call(bot, "users.info", &[("user", id)]) {
            Ok(u) => u,
            Err(e) => { eprintln!("relay-server: slack users.info: {e}"); return if e.starts_with("user_not_") { Ok(None) } else { Err(e) }; }
        };
        let Some(email) = u["user"]["profile"]["email"].as_str() else { return Ok(None) };
        let p = (&u["user"], email.trim().to_lowercase());
        let name = [&p.0["real_name"], &p.0["profile"]["display_name"], &p.0["name"]].into_iter().filter_map(|n| n.as_str()).find(|n| !n.is_empty()).unwrap_or(id).to_string();
        self.people.lock().unwrap().insert(id.into(), (p.1.clone(), name.clone()));
        Ok(Some((p.1, name)))
    }
    /// The Slack ID of account `email`: from the senders seen, else users.lookupByEmail. "" when Slack has none.
    fn slack_id(&self, bot: &str, email: &str) -> String {
        if let Some((id, _)) = self.people.lock().unwrap().iter().find(|(_, p)| p.0 == email) { return id.clone(); }
        let Ok(u) = relay_slack::call(bot, "users.lookupByEmail", &[("email", email)]) else { return String::new() };
        let id = u["user"]["id"].as_str().unwrap_or("").to_string();
        if !id.is_empty() { self.people.lock().unwrap().insert(id.clone(), (email.into(), u["user"]["real_name"].as_str().unwrap_or("").into())); }
        id
    }

    /// `slack_listen` from device `fp` of `email`: a hello with the bot's and the account's Slack IDs, then an `event` line
    /// per mention, DM or click of the account, until the device goes.
    pub fn listen(&self, email: &str, fp: &str, mut r: BufReader<tls::Reader>, mut w: tls::Writer) -> io::Result<()> {
        let Some(t) = self.bot() else { return crate::reply(&mut w, Err("no Slack bot on this team server".into())) };
        let me = self.slack_id(&t.bot, email);
        // a device that stops reading must not hold up the others' events (deliver writes under the listeners' lock)
        w.set_write_timeout(std::time::Duration::from_secs(10))?;
        proto::write_json(&mut w, &json!({"ok": true, "bot": t.bot_user, "team": t.team, "me": me}))?;
        let gen = { let mut g = self.gen.lock().unwrap(); *g += 1; *g };
        self.listeners.lock().unwrap().push(Listener { email: email.into(), fp: fp.into(), w: w.clone(), gen });
        // the device sends nothing more: its end ends the listen
        io::copy(&mut r, &mut io::sink()).ok();
        self.listeners.lock().unwrap().retain(|l| l.gen != gen);
        w.shutdown();
        Ok(())
    }

    /// `slack_claim`, `slack_post`, `slack_update`, `slack_channels`, `slack_thread` and the agent panel's
    /// `slack_status`, `slack_title` and `slack_prompts` from device `fp` of `email`.
    pub fn op(&self, email: &str, fp: &str, op: &str, req: &Value) -> Result<Value, String> {
        let s = |k: &str| req[k].as_str().unwrap_or("").to_string();
        if op == "slack_claim" {
            let mut routes = self.routes.lock().unwrap();
            let claimed = routes.claim(&s("id"), email, fp);
            // the device that keeps the conversation is kept across a restart, as its thread is
            if claimed { routes.save(&self.data, now()); }
            return Ok(json!({"claimed": claimed}));
        }
        let t = self.bot().ok_or("no Slack bot on this team server")?;
        if op == "slack_channels" { return channels(&t.bot).map(|c| json!({"channels": c})); }
        if op == "slack_thread" {
            // only a thread routed to this account: one it was tagged in, never any channel's history
            let (channel, thread) = (s("channel"), s("thread"));
            if thread.is_empty() || !self.routes.lock().unwrap().owns(email, &channel, &thread) { return Err("not a conversation of this account".into()); }
            return relay_slack::thread(&t.bot, &channel, &thread, &s("before")).map(|m| json!({"messages": m}));
        }
        // the agent experience: the working status in a conversation of the account (its DM, a thread routed to it); the
        // panel's title and prompts in its DM only
        if matches!(op, "slack_status" | "slack_title" | "slack_prompts") {
            let channel = s("channel");
            let mine = { let r = self.routes.lock().unwrap(); if op == "slack_status" { r.owns(email, &channel, &s("thread")) } else { r.dms.get(&channel).is_some_and(|e| e == email) } };
            if !mine { return Err("not a conversation of this account".into()); }
            return match op {
                "slack_status" => relay_slack::session_status(&t.bot, &channel, &s("thread"), &s("status")),
                "slack_title" => relay_slack::session_title(&t.bot, &channel, &s("thread"), &s("title")),
                _ => relay_slack::suggest(&t.bot, &channel, &s("title"), req["prompts"].as_array().map(Vec::as_slice).unwrap_or(&[])),
            }.map(|_| json!({}));
        }
        let blocks = if req["blocks"].is_null() { String::new() } else { req["blocks"].to_string() };
        let mut params = vec![("text", s("text"))];
        if !blocks.is_empty() { params.push(("blocks", blocks)); }
        let (channel, at) = match op {
            "slack_post" => {
                let mut channel = s("channel");
                // "dm": the account's own DM with the bot, opened for it (an approval before it ever wrote the bot)
                if channel == "dm" {
                    let me = Some(self.slack_id(&t.bot, email)).filter(|m| !m.is_empty()).ok_or("Slack has no user with this account's email address")?;
                    channel = relay_slack::call(&t.bot, "conversations.open", &[("users", &me)])?["channel"]["id"].as_str().unwrap_or("").to_string();
                    self.routes.lock().unwrap().dms.insert(channel.clone(), email.into());
                }
                if !self.routes.lock().unwrap().owns(email, &channel, &s("thread")) { return Err("not a conversation of this account".into()); }
                if !s("thread").is_empty() { params.push(("thread_ts", s("thread"))); }
                (channel, "chat.postMessage")
            }
            "slack_update" => {
                if !self.routes.lock().unwrap().posted(email, &s("channel"), &s("ts")) { return Err("not a message this account posted".into()); }
                params.push(("ts", s("ts")));
                (s("channel"), "chat.update")
            }
            _ => return Err(format!("unknown request {op:?}")),
        };
        params.push(("channel", channel.clone()));
        let p: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let v = relay_slack::call(&t.bot, at, &p)?;
        let ts = v["ts"].as_str().unwrap_or("").to_string();
        let mut routes = self.routes.lock().unwrap();
        routes.posts.insert((channel.clone(), ts.clone()), email.into());
        routes.save(&self.data, now());
        Ok(json!({"channel": channel, "ts": ts}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mention(user: &str, channel: &str, ts: &str, thread: Option<&str>) -> Incoming {
        Incoming { kind: Kind::Mention, channel: channel.into(), user: user.into(), payload: json!({"event": {"type": "app_mention", "ts": ts, "thread_ts": thread}}) }
    }
    fn click(user: &str, channel: &str, ts: &str) -> Incoming {
        Incoming { kind: Kind::Interactive, channel: channel.into(), user: user.into(), payload: json!({"type": "block_actions", "message": {"ts": ts}}) }
    }
    const ON: fn(&str) -> bool = |e| e == "ann@x.be" || e == "bob@x.be";

    /// A Mac that sleeps with its connection open is written to and claims nothing: the sender hears so, and that Mac
    /// waking up later does not take the event after all.
    #[test]
    fn an_event_nobody_claims_is_not_delivered() {
        let d = std::env::temp_dir().join(format!("relay-slack-claim-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        let hub = Hub::new(&d);
        let (srv, mac) = (tls::Identity::generate().unwrap(), tls::Identity::generate().unwrap());
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (addr, fp, acc) = (l.local_addr().unwrap(), srv.fingerprint(), tls::Acceptor::new(&srv));
        let c = std::thread::spawn(move || tls::connect(&addr.to_string(), &mac, &fp, std::time::Duration::from_secs(5)).unwrap().split());
        let (duplex, _) = acc.accept(l.accept().unwrap().0, std::time::Duration::from_secs(5), Arc::new(|_| true)).unwrap();
        let ((_r, w), (r, _w)) = (duplex.split(), c.join().unwrap());
        hub.listeners.lock().unwrap().push(Listener { email: "ann@x.be".into(), fp: "A".into(), w, gen: 1 });
        assert!(!hub.deliver("ann@x.be", &mention("U1", "C1", "1.1", None)));
        assert!(hub.routes.lock().unwrap().claims.is_empty(), "too late to claim");
        // awake: it claims the next one
        let h2 = hub.clone();
        let t = std::thread::spawn(move || {
            let mut r = std::io::BufReader::new(r);
            for n in 0..2 {
                let mut line = String::new();
                std::io::BufRead::read_line(&mut r, &mut line).unwrap();
                let v: Value = serde_json::from_str(&line).unwrap();
                if n == 1 { h2.routes.lock().unwrap().claims.get_mut(v["event"]["id"].as_str().unwrap()).unwrap().taken = true; }
            }
        });
        assert!(hub.deliver("ann@x.be", &mention("U1", "C1", "2.1", None)));
        t.join().unwrap();
    }

    /// From Relay: a member reads whether there is a bot, only an organisation admin gets the manifest or sets it, and
    /// no reply carries the tokens back.
    #[test]
    fn only_an_organisation_admin_sets_the_bot_from_relay() {
        let d = std::env::temp_dir().join(format!("relay-slack-bot-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("team.json"), r#"{"name":"Bluebird","accounts":[{"email":"ann@x.be","admin":true,"added":1},{"email":"bob@x.be","admin":false,"added":1}],
            "sessions":[{"fp":"A","email":"ann@x.be","added":1},{"fp":"B","email":"bob@x.be","added":1}],"invites":[],"workspaces":{}}"#).unwrap();
        assert_eq!(bot_op(&d, "B", "slack_bot", &json!({})).unwrap(), json!({"set": false}));
        for op in ["slack_bot_manifest", "slack_bot_set", "slack_bot_unset"] {
            assert!(bot_op(&d, "B", op, &json!({"app": "xapp-1", "bot": "xoxb-1"})).is_err(), "{op} by a member");
        }
        assert!(bot_op(&d, "nobody", "slack_bot", &json!({})).is_err(), "a device without a session");
        let m = bot_op(&d, "A", "slack_bot_manifest", &json!({})).unwrap();
        assert_eq!(m["manifest"]["display_information"]["name"], "Bluebird", "named after the organisation");
        // tokens are checked before anything is kept: a wrong prefix never reaches Slack or the disk
        assert!(bot_op(&d, "A", "slack_bot_set", &json!({"app": "xoxb-1", "bot": "xapp-1"})).is_err());
        assert!(!d.join("slack.json").exists());
        // set as the CLI sets it: the state shows the workspace, never a token
        let t = Tokens { app: "xapp-secret".into(), bot: "xoxb-secret".into(), team: "Bluebird".into(), bot_user: "U1".into() };
        write_private(&file(&d), &serde_json::to_string(&t).unwrap()).unwrap();
        let state = bot_op(&d, "B", "slack_bot", &json!({})).unwrap();
        assert_eq!((state["set"].clone(), state["team"].clone()), (json!(true), json!("Bluebird")));
        assert!(!state.to_string().contains("secret"));
        assert_eq!(bot_op(&d, "A", "slack_bot_unset", &json!({})).unwrap(), json!({"set": false}));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn the_team_manifest_has_a_scope_for_every_method_the_hub_calls() {
        // the bot-token methods with the scope each needs; auth.test needs none, apps.connections.open is the app-level token's
        let need = [("auth.test", ""), ("apps.connections.open", ""), ("chat.postMessage", "chat:write"), ("chat.update", "chat:write"),
            ("users.info", "users:read"), ("users.lookupByEmail", "users:read.email"), ("conversations.open", "im:write"),
            ("users.conversations", "channels:read"), ("users.conversations", "groups:read")];
        let src = include_str!("slack.rs");
        let src = &src[..src.find("#[cfg(test)]").unwrap()];
        // every "word.word" literal outside the tests that isn't a file name is a method the hub calls
        for lit in src.split('"').skip(1).step_by(2) {
            let method = lit.split('.').count() > 1 && !lit.ends_with(".json") && lit.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphabetic()));
            if method { assert!(need.iter().any(|(m, _)| *m == lit), "{lit} is called but not listed here with its scope"); }
        }
        let scopes = relay_slack::team_manifest("")["oauth_config"]["scopes"]["bot"].clone();
        for (m, scope) in need.iter().filter(|(_, s)| !s.is_empty()) { assert!(scopes.as_array().unwrap().iter().any(|s| s == scope), "{m} needs {scope}"); }
        // the events: app_mention needs app_mentions:read, message.im im:history; in relay_slack: slack_thread's
        // conversations.replies channels:history and groups:history, the panel's agents.sessions.* chat:write and
        // assistant.threads.setSuggestedPrompts assistant:write
        for scope in ["app_mentions:read", "im:history", "channels:history", "groups:history", "chat:write", "assistant:write"] { assert!(scopes.as_array().unwrap().iter().any(|s| s == scope), "{scope}"); }
    }

    #[test]
    fn a_mention_goes_to_the_senders_account_and_makes_the_thread_theirs() {
        let mut r = Routes::default();
        assert_eq!(r.route(&mention("U1", "C1", "1.0", None), Some("ann@x.be"), ON, |_| true), Route::To("ann@x.be".into()));
        assert!(r.owns("ann@x.be", "C1", "1.0") && !r.owns("bob@x.be", "C1", "1.0"));
        // Bob asking in Ann's thread goes to Bob's Relay, which may then answer there too
        assert_eq!(r.route(&mention("U2", "C1", "2.0", Some("1.0")), Some("bob@x.be"), ON, |_| true), Route::To("bob@x.be".into()));
        assert!(r.owns("ann@x.be", "C1", "1.0") && r.owns("bob@x.be", "C1", "1.0"));
    }

    #[test]
    fn a_stranger_is_not_linked_and_an_account_without_a_device_is_offline() {
        let mut r = Routes::default();
        assert_eq!(r.route(&mention("U9", "C1", "1.0", None), None, ON, |_| true), Route::NotLinked, "no email from Slack");
        assert_eq!(r.route(&mention("U9", "C1", "2.0", None), Some("eve@y.be"), ON, |_| true), Route::NotLinked, "no account");
        assert_eq!(r.route(&mention("U1", "C1", "3.0", None), Some("ann@x.be"), ON, |_| false), Route::Offline);
        assert_eq!(r.route(&click("U9", "D1", "1.0"), None, ON, |_| true), Route::Drop, "a stranger's click gets no reply");
    }

    #[test]
    fn a_click_counts_only_from_the_owner_of_the_conversation() {
        let mut r = Routes::default();
        let dm = Incoming { kind: Kind::DirectMessage, channel: "D1".into(), user: "U1".into(), payload: json!({"event": {"ts": "1.0"}}) };
        r.route(&dm, Some("ann@x.be"), ON, |_| true);
        assert_eq!(r.route(&click("U1", "D1", "5.0"), Some("ann@x.be"), ON, |_| true), Route::To("ann@x.be".into()), "any message in her DM");
        assert_eq!(r.route(&click("U2", "D1", "5.0"), Some("bob@x.be"), ON, |_| true), Route::Drop);
        assert_eq!(r.route(&click("U1", "C7", "5.0"), Some("ann@x.be"), ON, |_| true), Route::Drop, "a conversation never routed");
    }

    #[test]
    fn ask_relay_goes_to_whoever_clicked_it_and_makes_nothing_theirs() {
        let mut r = Routes::default();
        let ask = |user: &str| Incoming { kind: Kind::Interactive, channel: "D5".into(), user: user.into(), payload: json!({"type": "message_action", "callback_id": relay_slack::ASK, "trigger_id": "t", "message": {"ts": "1.0"}}) };
        assert_eq!(r.route(&ask("U1"), Some("ann@x.be"), ON, |_| true), Route::To("ann@x.be".into()), "a DM between two people the bot isn't in");
        assert!(!r.owns("ann@x.be", "D5", "1.0"), "posting there stays refused");
        assert_eq!(r.route(&ask("U1"), Some("ann@x.be"), ON, |_| false), Route::Offline);
        assert_eq!(r.route(&ask("U9"), None, ON, |_| true), Route::NotLinked, "told, unlike a click");
    }

    #[test]
    fn the_panel_opening_goes_to_its_account_quietly() {
        let mut r = Routes::default();
        let opened = |user: &str| Incoming { kind: Kind::Opened, channel: "D1".into(), user: user.into(), payload: json!({"event": {"type": "app_home_opened", "tab": "messages", "event_ts": "1.0"}}) };
        assert_eq!(r.route(&opened("U9"), None, ON, |_| true), Route::Drop, "not linked: no reply for opening a panel");
        assert_eq!(r.route(&opened("U1"), Some("ann@x.be"), ON, |_| false), Route::Drop, "offline: no prompts, no reply");
        assert_eq!(r.route(&opened("U1"), Some("ann@x.be"), ON, |_| true), Route::To("ann@x.be".into()));
        assert!(r.owns("ann@x.be", "D1", "") && !r.owns("bob@x.be", "D1", ""), "her DM, for the panel's status, title and prompts");
    }

    #[test]
    fn the_first_claim_of_two_devices_wins() {
        let mut r = Routes::default();
        r.offer("e1", "ann@x.be", None);
        assert!(!r.claim("e1", "bob@x.be", "BOB"), "another account's device");
        assert!(r.claim("e1", "ann@x.be", "LAPTOP"), "Ann's laptop");
        assert!(!r.claim("e1", "ann@x.be", "MINI"), "Ann's second Mac drops it");
        assert!(!r.claim("e2", "ann@x.be", "LAPTOP"), "never offered");
    }

    #[test]
    fn a_follow_up_goes_to_the_device_that_claimed_the_thread() {
        let mut r = Routes::default();
        let first = mention("U1", "C1", "1.0", None);
        r.route(&first, Some("ann@x.be"), ON, |_| true);
        let conv = conv_of(&first, "ann@x.be");
        assert_eq!(conv, Some(("C1".into(), "1.0".into(), "ann@x.be".into())), "a new mention starts its own thread");
        assert_eq!(r.device(conv.as_ref().unwrap()), None, "nobody keeps it yet: every device gets it");
        r.offer("e1", "ann@x.be", conv.clone());
        assert!(r.claim("e1", "ann@x.be", "LAPTOP") && !r.claim("e1", "ann@x.be", "MINI"));
        // the follow-up in that thread, and a click on a message in it, are the same conversation
        let follow = mention("U1", "C1", "2.0", Some("1.0"));
        assert_eq!(conv_of(&follow, "ann@x.be"), conv);
        assert_eq!(conv_of(&click("U1", "C1", "1.0"), "ann@x.be"), conv);
        let listening = ["LAPTOP".to_string(), "MINI".to_string()];
        assert_eq!(first_wave(r.device(conv.as_ref().unwrap()), &listening).as_deref(), Some("LAPTOP"), "the laptop alone gets it first");
        // Bob in Ann's thread is his own conversation, kept by his own device
        assert_eq!(r.device(&("C1".into(), "1.0".into(), "bob@x.be".into())), None);
        // a new top-level mention in the same channel is a new conversation: every device again
        assert_eq!(r.device(conv_of(&mention("U1", "C1", "3.0", None), "ann@x.be").as_ref().unwrap()), None);
        // the panel opening belongs to no conversation
        let opened = Incoming { kind: Kind::Opened, channel: "D1".into(), user: "U1".into(), payload: json!({"event": {"event_ts": "1.0"}}) };
        assert_eq!(conv_of(&opened, "ann@x.be"), None);
    }

    #[test]
    fn a_follow_up_falls_back_to_the_other_devices_when_the_keeper_is_gone() {
        let mut r = Routes::default();
        let conv: Conv = ("C1".into(), "1.0".into(), "ann@x.be".into());
        r.offer("e1", "ann@x.be", Some(conv.clone()));
        r.claim("e1", "ann@x.be", "LAPTOP");
        assert_eq!(first_wave(r.device(&conv), &["MINI".to_string()]), None, "the laptop doesn't listen: every device at once");
        assert_eq!(first_wave(None, &["MINI".to_string()]), None);
        // the Mac mini claims the next one and keeps the conversation from then on
        r.offer("e2", "ann@x.be", Some(conv.clone()));
        assert!(r.claim("e2", "ann@x.be", "MINI"));
        assert_eq!(r.device(&conv), Some("MINI"));
        assert_eq!(first_wave(r.device(&conv), &["LAPTOP".to_string(), "MINI".to_string()]).as_deref(), Some("MINI"));
    }

    #[test]
    fn posting_is_refused_outside_the_accounts_threads_and_dm() {
        let mut r = Routes::default();
        r.route(&mention("U1", "C1", "1.0", None), Some("ann@x.be"), ON, |_| true);
        r.dms.insert("D1".into(), "ann@x.be".into());
        assert!(r.owns("ann@x.be", "C1", "1.0") && r.owns("ann@x.be", "D1", "") && r.owns("ann@x.be", "D1", "9.0"));
        assert!(!r.owns("bob@x.be", "C1", "1.0") && !r.owns("bob@x.be", "D1", ""), "Ann's thread and DM");
        assert!(!r.owns("ann@x.be", "C1", "") && !r.owns("ann@x.be", "C1", "2.0") && !r.owns("ann@x.be", "C2", "1.0"), "the channel itself, another thread");
        r.posts.insert(("C1".into(), "1.5".into()), "ann@x.be".into());
        assert!(r.posted("ann@x.be", "C1", "1.5") && !r.posted("bob@x.be", "C1", "1.5") && !r.posted("ann@x.be", "C1", "1.0"));
    }

    #[test]
    fn an_event_sent_again_is_routed_once() {
        let mut r = Routes::default();
        assert!(r.first("C1:1.0") && !r.first("C1:1.0") && r.first("C1:2.0"));
    }

    #[test]
    fn routes_survive_a_restart_and_old_ones_are_dropped() {
        let data = std::env::temp_dir().join(format!("relay-slack-routes-{}", std::process::id()));
        let now = 1_800_000_000;
        let mut r = Routes::default();
        r.route(&mention("U1", "C1", &format!("{now}.000100"), None), Some("ann@x.be"), ON, |_| true);
        r.route(&mention("U1", "C1", "1700000000.000100", None), Some("ann@x.be"), ON, |_| true);
        r.dms.insert("D1".into(), "ann@x.be".into());
        r.posts.insert(("C1".into(), format!("{now}.000200")), "ann@x.be".into());
        r.posts.insert(("C1".into(), "1700000000.000200".into()), "ann@x.be".into());
        r.offer("e1", "ann@x.be", Some(("C1".into(), format!("{now}.000100"), "ann@x.be".into())));
        r.claim("e1", "ann@x.be", "LAPTOP");
        r.offer("e2", "ann@x.be", Some(("C1".into(), "1700000000.000100".into(), "ann@x.be".into())));
        r.claim("e2", "ann@x.be", "LAPTOP");
        r.save(&data, now);
        let r = Routes::load(&data);
        std::fs::remove_dir_all(&data).ok();
        assert!(r.owns("ann@x.be", "C1", &format!("{now}.000100")) && r.owns("ann@x.be", "D1", "") && r.posted("ann@x.be", "C1", &format!("{now}.000200")));
        assert!(!r.owns("ann@x.be", "C1", "1700000000.000100") && !r.posted("ann@x.be", "C1", "1700000000.000200"), "older than 30 days");
        assert_eq!(r.device(&("C1".into(), format!("{now}.000100"), "ann@x.be".into())), Some("LAPTOP"), "the thread's device too");
        assert_eq!(r.device(&("C1".into(), "1700000000.000100".into(), "ann@x.be".into())), None, "and dropped with its thread");
    }
}
