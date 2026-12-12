//! Relay's link to a Slack workspace, one Slack app per person: the app manifest Relay writes for it (manifest), the
//! Web API calls (`call`, over curl like the app's other integrations) and the Socket Mode client (socket), which opens
//! the WebSocket itself, so nothing needs a public URL. No Tauri in here: the app runs it now, relay-server later.
//!
//! The tokens are the caller's to keep (the app's keychain); nothing here stores, logs or prints one. Slack's text is
//! untrusted: this crate only parses envelopes and hands them on.

pub mod socket;

use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

/// The bot scopes the app asks for: mentions and DMs read (#710), replies and DMs written (#711, #712), people's names
/// for Who can ask, and channel names (public and private) for Channels and projects.
pub const SCOPES: &[&str] = &["app_mentions:read", "chat:write", "im:history", "im:write", "users:read", "channels:read", "groups:read"];
/// The events the app subscribes to: a mention in a channel, a message in its DM.
pub const EVENTS: &[&str] = &["app_mention", "message.im"];

/// The team bot's scopes (relay-server's hub, one bot for the workspace): mentions and DMs read, replies written, its
/// DM with a person opened, and who someone is by email (users.info, users.lookupByEmail) to find their team account.
pub const TEAM_SCOPES: &[&str] = &["app_mentions:read", "channels:read", "chat:write", "groups:read", "im:history", "im:write", "users:read", "users:read.email"];

/// The app manifest for `name` (the user's name), as JSON for Slack's "From an app manifest". Socket Mode and
/// interactivity on, so the buttons of #712 come over the same socket; the Messages tab on, or nobody can DM the bot.
pub fn manifest(name: &str) -> Value {
    let name = words(name);
    let title = if name.is_empty() { "Relay".into() } else { format!("Relay · {name}") };
    app(&title, &format!("relay-{name}"), "Your Relay: mention it in a channel or send it a message.", SCOPES)
}

/// The manifest of the team's shared bot (`relay-server slack manifest`): one app for the workspace, named `name`
/// ("Relay" when empty), with the scopes the hub calls.
pub fn team_manifest(name: &str) -> Value {
    let name = Some(words(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Relay".into());
    app(&name, &name, "Relay for the team: mention it in a channel or send it a message, and your own Relay answers.", TEAM_SCOPES)
}

fn words(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }

fn app(title: &str, handle: &str, description: &str, scopes: &[&str]) -> Value {
    // Slack caps an app's name at 35 characters
    let title: String = title.chars().take(35).collect();
    // the bot's handle: lowercase letters, digits, - _ and . only
    let handle: String = handle.to_lowercase().chars()
        .map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '-' }).collect::<String>()
        .split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-").chars().take(80).collect();
    json!({
        "display_information": { "name": title, "description": description },
        "features": {
            "app_home": { "home_tab_enabled": false, "messages_tab_enabled": true, "messages_tab_read_only_enabled": false },
            "bot_user": { "display_name": handle, "always_online": true }
        },
        "oauth_config": { "scopes": { "bot": scopes } },
        "settings": {
            "event_subscriptions": { "bot_events": EVENTS },
            "interactivity": { "is_enabled": true },
            "org_deploy_enabled": false,
            "socket_mode_enabled": true,
            "token_rotation_enabled": false
        }
    })
}

/// A Web API method with its form parameters, authorised by `token` (the app-level `xapp-` one for
/// apps.connections.open, the bot's `xoxb-` one for the rest). The token and the values go to curl over stdin, never
/// as an argument. Slack's own error (`invalid_auth`, `missing_scope`, …) comes back as the Err.
pub fn call(token: &str, method: &str, params: &[(&str, &str)]) -> Result<Value, String> {
    if method.is_empty() || !method.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') { return Err("invalid Slack method".into()); }
    if token.chars().any(char::is_control) || params.iter().any(|(k, v)| !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || v.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))) {
        return Err("invalid Slack parameter".into());
    }
    // curl's config reads \n, \r and \t inside quotes, so a message keeps its lines
    let q = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t"));
    let mut conf = format!("url = {}\nrequest = POST\nheader = {}\n", q(&format!("https://slack.com/api/{method}")), q(&format!("Authorization: Bearer {token}")));
    // without a parameter curl would send no body, and Slack wants the form type on a POST
    if params.is_empty() { conf += "data = \"\"\n"; }
    for (k, v) in params { conf += &format!("data-urlencode = {}\n", q(&format!("{k}={v}"))); }
    let curl = if cfg!(windows) { "curl.exe" } else { "/usr/bin/curl" };
    let mut ch = Command::new(curl).args(["-sS", "--proto", "=https", "--max-time", "20", "-K", "-"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("curl: {e}"))?;
    ch.stdin.take().unwrap().write_all(conf.as_bytes()).map_err(|e| e.to_string())?;
    let out = ch.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() { return Err(format!("slack.com: {}", String::from_utf8_lossy(&out.stderr).trim())); }
    answer(&out.stdout)
}

/// A Web API answer: the body when `ok`, else Slack's error code.
fn answer(body: &[u8]) -> Result<Value, String> {
    let v: Value = serde_json::from_slice(body).map_err(|_| "slack.com: not a JSON answer".to_string())?;
    if v["ok"] == true { Ok(v) } else { Err(v["error"].as_str().unwrap_or("unknown_error").to_string()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_has_socket_mode_the_events_and_only_the_scopes() {
        let m = manifest("Kristof  Feys");
        assert_eq!(m["display_information"]["name"], "Relay · Kristof Feys");
        assert_eq!(m["features"]["bot_user"]["display_name"], "relay-kristof-feys");
        assert_eq!(m["settings"]["socket_mode_enabled"], true);
        assert_eq!(m["settings"]["interactivity"]["is_enabled"], true);
        assert_eq!(m["settings"]["event_subscriptions"]["bot_events"], json!(["app_mention", "message.im"]));
        assert_eq!(m["oauth_config"]["scopes"]["bot"], json!(SCOPES));
        assert_eq!(m["features"]["app_home"]["messages_tab_enabled"], true);
        // no request URL anywhere: Socket Mode needs none
        assert!(!m.to_string().contains("request_url"));
    }

    #[test]
    fn the_manifest_names_stay_within_slacks_limits() {
        let m = manifest("Ünïcode Name With A Very Long Surname Indeed");
        assert!(m["display_information"]["name"].as_str().unwrap().chars().count() <= 35);
        let handle = m["features"]["bot_user"]["display_name"].as_str().unwrap();
        assert!(handle.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.".contains(c)), "{handle}");
        assert_eq!(manifest("")["display_information"]["name"], "Relay");
        assert_eq!(manifest("")["features"]["bot_user"]["display_name"], "relay");
    }

    #[test]
    fn the_team_manifest_is_the_same_app_with_the_team_scopes() {
        let m = team_manifest("  ");
        assert_eq!(m["display_information"]["name"], "Relay");
        assert_eq!(m["features"]["bot_user"]["display_name"], "relay");
        assert_eq!(m["oauth_config"]["scopes"]["bot"], json!(TEAM_SCOPES));
        assert_eq!(m["settings"], manifest("x")["settings"]);
        assert_eq!(team_manifest("Acme Relay")["features"]["bot_user"]["display_name"], "acme-relay");
    }

    #[test]
    fn an_answer_is_its_body_or_slacks_error() {
        assert_eq!(answer(br#"{"ok":true,"url":"wss://x"}"#).unwrap()["url"], "wss://x");
        assert_eq!(answer(br#"{"ok":false,"error":"invalid_auth"}"#).unwrap_err(), "invalid_auth");
        assert!(answer(b"<html>").is_err());
    }

    #[test]
    fn a_method_or_value_that_could_break_the_curl_config_is_refused() {
        assert!(call("xoxb-1", "auth.test\nurl", &[]).is_err());
        assert!(call("xoxb-1", "users.info", &[("user", "U1\nheader = x")]).is_err());
        assert!(call("xoxb-1\n", "auth.test", &[]).is_err());
    }
}
