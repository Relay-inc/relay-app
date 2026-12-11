// Slack in the app (packages/relay-slack): one Slack app per person, connected over Socket Mode, so no public URL.
// The two tokens live in the keychain under `vault-app.slack` (accounts `app` and `bot`), never in settings.json or
// the vault. settings.json keeps the workspace (`slack`: team, the bot's user id, `me`, written only here, like
// sharedVaults), and what Settings › Mentions edits: `slackChannels` (Slack channel id -> its name and the vault
// project it belongs to, next to `boards` and `pipelines`) and `slackTrusted` (the Slack users besides `me` who may ask).
// The client runs while the tokens are there: from the start, after Add workspace, until Disconnect or quit. What it
// receives is logged (kind and channel id only, never text or tokens) to slack.log and kept as the status's `last`;
// #711 and #712 take the events from `on_event`.

use crate::{data_dir, save_settings, sys_name, trc, trc_v, App};
use relay_slack::socket::{Client, Event, Status};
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
        // shortcut: only logged and shown for now; #711 turns mentions and DMs into conversations, #712 handles clicks
        Event::Incoming(i) => {
            log(app, &format!("{} in {}", i.kind.as_str(), i.channel));
            let mut s = STATUS.lock().unwrap().clone().unwrap_or_else(|| json!({"state": "connected"}));
            s["last"] = json!({"kind": i.kind.as_str(), "channel": i.channel, "at": chrono::Utc::now().timestamp_millis()});
            set_status(app, s);
        }
    }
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
}
