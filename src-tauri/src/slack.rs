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

pub mod approve;

use crate::{data_dir, save_settings, sys_name, trc, trc_v, App};
use crate::orch::{self, Origin, OriginKind};
use relay_slack::socket::{Client, Event, Incoming, Kind, Status};
use serde_json::{json, Value};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

const SERVICE: &str = "vault-app.slack";
static CLIENT: Mutex<Option<Client>> = Mutex::new(None);
/// What Settings › Mentions shows: `state` off, connecting, connected or error (with `reason`), the machine it runs on,
/// and the last event received.
static STATUS: Mutex<Option<Value>> = Mutex::new(None);

fn tokens() -> Option<(String, String)> { Some((crate::secrets::get(SERVICE, "app")?, crate::secrets::get(SERVICE, "bot")?)) }

/// Connect when the tokens are there and Mentions is on in Labs (at the start, after Add workspace, on the switch),
/// replacing a client that runs.
pub fn start(app: &AppHandle) {
    stop();
    // Mentions is beta, behind its switch in Settings › Labs: off, nothing connects
    if !crate::mentions_on(&app.state::<App>().settings.lock().unwrap()) { return set_status(app, json!({"state": "off"})); }
    let Some((app_token, _)) = tokens() else { return set_status(app, json!({"state": "off"})) };
    let h = app.clone();
    *CLIENT.lock().unwrap() = Some(Client::start(app_token, move |e| on_event(&h, e)));
}

/// Close the connection (Disconnect, quit).
pub fn stop() { if let Some(c) = CLIENT.lock().unwrap().take() { c.stop(); } }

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
            if i.kind == Kind::Interactive { std::thread::spawn(move || approve::clicked(&h, &i.payload, &i.user)); }
            else { std::thread::spawn(move || asked(&h, i)); }
        }
    }
}

/// Who may ask: the user (`me`) or a trusted person, by name; anyone else None.
fn asker(s: &Value, user: &str) -> Option<(String, bool)> {
    if user.is_empty() { return None; }
    if s["slack"]["me"]["id"] == user { return Some((s["slack"]["me"]["name"].as_str().unwrap_or(user).to_string(), true)); }
    s["slackTrusted"].as_array()?.iter().find(|p| p["id"] == user).map(|p| (p["name"].as_str().unwrap_or(user).to_string(), false))
}
/// Grants are fixed when a conversation starts, so a trusted person may only follow up in a guest conversation:
/// one the user started runs with the user's permissions.
fn may_follow(o: orch::Origin, me: bool) -> bool { me || orch::guest(&o) }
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

/// A mention or a DM: refused, a new conversation for its thread, or the next message of the one that answers it.
fn asked(app: &AppHandle, i: Incoming) {
    let Some((_, bot)) = tokens() else { return };
    let e = &i.payload["event"];
    let Some((thread, ts)) = thread_of(e) else { return };
    if i.channel.is_empty() || !first_time(format!("{}:{ts}", i.channel)) { return; }
    let s = app.state::<App>().settings.lock().unwrap().clone();
    let say = |t: &str| if let Err(e) = relay_slack::call(&bot, "chat.postMessage", &[("channel", &i.channel), ("thread_ts", &thread), ("text", t)]) { log(app, &format!("post failed: {e}")); };
    let Some((name, me)) = asker(&s, &i.user) else {
        log(app, &format!("refused a {} in {}", i.kind.as_str(), i.channel));
        return say(&trc_v("slack.only", s["slack"]["me"]["name"].as_str().unwrap_or("?")));
    };
    let text = clean(e["text"].as_str().unwrap_or(""), s["slack"]["bot"].as_str().unwrap_or(""));
    if text.is_empty() { return; }
    let all = orch::load(app);
    if let Some(key) = orch::thread_of(&all, &i.channel, &thread) {
        if !may_follow(all.iter().find(|w| w.key == key).map(|w| w.origin()).unwrap_or_default(), me) {
            log(app, &format!("refused {name}'s follow-up in {}: the conversation runs with the owner's permissions", i.channel));
            return say(&trc("slack.ownThread"));
        }
        if let Err(e) = orch::thread_say(app, &key, &text) { log(app, &format!("follow-up failed: {e}")); say(&trc_v("slack.failed", &e)); }
        return;
    }
    let channel = &s["slackChannels"][&i.channel];
    let project = channel["project"].as_str().map(String::from);
    say(&trc_v("slack.looking", project.as_deref().unwrap_or(&trc("slack.general"))));
    let link = relay_slack::call(&bot, "chat.getPermalink", &[("channel", &i.channel), ("message_ts", &thread)]).ok()
        .and_then(|v| v["permalink"].as_str().map(String::from))
        .unwrap_or_else(|| format!("slack://channel?team={}&id={}", s["slack"]["team"]["id"].as_str().unwrap_or(""), i.channel));
    let reference = json!({"channel": i.channel, "channelName": channel["name"], "dm": i.kind == Kind::DirectMessage, "thread": thread,
        "user": i.user, "name": name, "me": me, "link": link, "post": true});
    let title: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
    if let Err(e) = orch::start_thread(app, title, text, project, Origin { kind: OriginKind::Thread, reference }) {
        log(app, &format!("start failed: {e}"));
        say(&trc_v("slack.failed", &e));
    }
}

/// A turn's end in its Slack thread, unless the conversation's "Post answer to thread" is off: Markdown made Slack's
/// mrkdwn, a long one cut. Nothing goes to Slack while Mentions (beta) is off in Labs.
pub fn post_answer(app: &AppHandle, r: &Value, md: &str) {
    if r["post"] == false || !crate::mentions_on(&app.state::<App>().settings.lock().unwrap()) { return; }
    let (Some((_, bot)), Some(channel), Some(thread)) = (tokens(), r["channel"].as_str(), r["thread"].as_str()) else { return };
    let text = cut(&mrkdwn(md), MAX_POST, &trc("slack.cut"));
    if let Err(e) = relay_slack::call(&bot, "chat.postMessage", &[("channel", channel), ("thread_ts", thread), ("text", &text)]) { log(app, &format!("post failed: {e}")); }
}
/// Slack shows up to 40,000 characters, but a wall of text in a thread helps nobody: the rest stays in Relay.
const MAX_POST: usize = 3500;
fn cut(t: &str, max: usize, more: &str) -> String {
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
    let mut s = state.settings.lock().unwrap().clone();
    // another workspace's channel ids mean nothing here
    if s["slack"]["team"]["id"] != team["id"] { s["slackChannels"] = json!({}); s["slackTrusted"] = json!([]); }
    s["slack"] = json!({"team": {"id": team["id"], "name": team["name"]}, "bot": team["bot"], "me": person});
    save_settings(&app, &s)?;
    *state.settings.lock().unwrap() = s.clone();
    start(&app);
    Ok(s)
}

/// Disconnect: close the connection, forget the tokens, the workspace and its channels and people.
#[tauri::command]
pub fn slack_disconnect(app: AppHandle, state: State<App>) -> Result<Value, String> {
    stop();
    crate::secrets::delete(SERVICE, "app")?;
    crate::secrets::delete(SERVICE, "bot")?;
    let mut s = state.settings.lock().unwrap().clone();
    if let Some(o) = s.as_object_mut() { for k in ["slack", "slackChannels", "slackTrusted"] { o.remove(k); } }
    norm(&mut s);
    save_settings(&app, &s)?;
    *state.settings.lock().unwrap() = s.clone();
    set_status(&app, json!({"state": "off"}));
    Ok(s)
}

/// The channels the bot is in, public and private, by name: where a mention can come from.
#[tauri::command]
pub async fn slack_channels() -> Result<Vec<Value>, String> {
    let (_, bot) = tokens().ok_or_else(|| trc("err.slack_tokens"))?;
    tauri::async_runtime::spawn_blocking(move || {
        let r = relay_slack::call(&bot, "users.conversations", &[("types", "public_channel,private_channel"), ("exclude_archived", "true"), ("limit", "200")]).map_err(|e| trc_v("err.slack", &e))?;
        let mut list: Vec<Value> = r["channels"].as_array().into_iter().flatten().map(|c| json!({"id": c["id"], "name": c["name"]})).collect();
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
    std::thread::spawn(move || { if tokens().is_some() { start(&h); } });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_user_follows_up_in_their_own_conversation() {
        let o = |me: bool| orch::Origin { kind: orch::OriginKind::Thread, reference: json!({"me": me}) };
        assert!(may_follow(o(true), true) && may_follow(o(false), true) && may_follow(o(false), false));
        assert!(!may_follow(o(true), false));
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
        assert_eq!(asker(&s, "U1"), Some(("Kristof".into(), true)));
        assert_eq!(asker(&s, "U2"), Some(("Sam".into(), false)));
        assert_eq!(asker(&s, "U3"), None);
        assert_eq!(asker(&s, ""), None);
        assert_eq!(asker(&json!({}), "U1"), None, "no workspace: nobody");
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
