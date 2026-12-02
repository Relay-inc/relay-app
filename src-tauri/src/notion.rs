// Notion's workspaces: one connection per Notion workspace, each with its own token (pasted, or from Sign in with Notion). The tokens are in the
// keychain under vault-app.notion, account `ws.<id>` (the id is the integration's bot user, from GET /v1/users/me), and
// settings.json `integrations.notion.workspaces` lists `{ id, name }` in the order the user added them. A call names
// its workspace by id or name; without one it goes to the first. The tokens go only to curl over stdin and only to
// api.notion.com (the provider's allowlist), never back to a webview.

use integration_notion as notion;
use serde_json::{json, Value};

use crate::providers;

fn account(id: &str) -> String { format!("ws.{id}") }
fn ws_ok(id: &str) -> bool { notion::id_ok(id) }

/// The workspaces in the settings, as (id, name).
pub fn workspaces(cfg: &Value) -> Vec<(String, String)> {
    cfg["workspaces"].as_array().map_or(&[][..], Vec::as_slice).iter()
        .filter_map(|w| Some((w["id"].as_str().filter(|i| ws_ok(i))?.to_string(), w["name"].as_str().unwrap_or("").to_string())))
        .collect()
}
/// The workspace a call goes to: the one `which` names (its id or its name, case aside), or the first.
pub fn pick(cfg: &Value, which: Option<&str>) -> Result<String, String> {
    let all = workspaces(cfg);
    let found = match which.map(str::trim).filter(|w| !w.is_empty()) {
        Some(w) => all.iter().find(|(id, name)| id == w || name.eq_ignore_ascii_case(w)),
        None => all.first(),
    };
    found.map(|(id, _)| id.clone()).ok_or_else(|| match which {
        Some(w) if !all.is_empty() => format!("no Notion workspace '{w}', connected: {}", all.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ")),
        _ => "Notion is not connected: Vault › Settings › Integrations › Notion".into(),
    })
}
/// The token of the workspace `which` names (or the first).
pub fn token(cfg: &Value, which: Option<&str>) -> Result<String, String> {
    let id = pick(cfg, which)?;
    providers::keychain_get("vault-app.notion", &account(&id)).ok_or_else(|| format!("the token of Notion workspace {id} is not in the keychain: add it again in Settings"))
}
/// Whether some workspace in the settings has its token.
pub fn connected(cfg: &Value) -> bool { workspaces(cfg).iter().any(|(id, _)| providers::keychain_get("vault-app.notion", &account(id)).is_some()) }

/// Check a pasted token with Notion (GET /v1/users/me) and keep it under the integration's id: the workspace to add.
pub fn add(cfg: &Value, token: &str) -> Result<Value, String> {
    let p = &notion::PROVIDER;
    let token = token.trim();
    if token.is_empty() || token.len() > 200 || !token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') { return Err("that is not a Notion token".into()); }
    let me = providers::call_with(p, cfg, "GET", "/v1/users/me", None, &[token.to_string()])?;
    let id = me["id"].as_str().map(|i| i.replace('-', "")).filter(|i| ws_ok(i)).ok_or("Notion did not say which integration this token is")?;
    let name = me["bot"]["workspace_name"].as_str().filter(|n| !n.trim().is_empty()).or(me["name"].as_str()).unwrap_or("Notion").trim().to_string();
    providers::keychain_set("vault-app.notion", &account(&id), token)?;
    Ok(json!({ "id": id, "name": name }))
}
/// Forget a workspace's token (the settings drop it on their side).
pub fn remove(id: &str) -> Result<(), String> {
    if !ws_ok(id) { return Err("not a Notion workspace id".into()); }
    providers::keychain_set("vault-app.notion", &account(id), "")
}

/// The relation of the Meetings database that holds a project's page: the one picked in Settings (`fields.relation`),
/// else the one pointing at the database the page is in (`source`, from the page's parent). None when there is none
/// (a field left empty never gets here, `meetings` refuses it first).
pub fn relation(schema: &Value, picked: &Value, source: Option<&str>) -> Option<String> {
    let props = schema["properties"].as_object()?;
    let is_rel = |n: &str| props.get(n).is_some_and(|p| p["type"] == "relation");
    match picked {
        Value::String(n) => is_rel(n).then(|| n.clone()),
        _ => {
            let source = source?.replace('-', "");
            props.iter().find(|(_, p)| p["type"] == "relation" && p["relation"]["data_source_id"].as_str().map(|d| d.replace('-', "")) == Some(source.clone())).map(|(n, _)| n.clone())
        }
    }
}

/// `relay notion.meetings`: the rows of the Meetings database (Settings › Integrations › Notion › Meetings) related to a
/// vault project's Notion page, newest first: what the team published about that client, whoever published it.
pub fn meetings(s: &Value, args: &Value) -> Result<Value, String> {
    let cfg = &s["integrations"]["notion"];
    let target = &cfg["meetings"];
    let Some(db) = target["id"].as_str().filter(|_| target["kind"] == "data_source") else { return Err("no Meetings database is set: Vault › Settings › Integrations › Notion › Meetings".into()) };
    let project = board_core::arg(args, "project").ok_or("give project, a vault project linked to its Notion page")?;
    let link = &s["notion"][&project];
    let Some(page) = link["id"].as_str().filter(|_| link["kind"] == "page") else { return Err(format!("'{project}' is not linked to a Notion page: Vault › Settings › Projects")) };
    if link["workspace"].as_str().unwrap_or("") != target["workspace"].as_str().unwrap_or("") { return Err(format!("'{project}' is linked to a page in another Notion workspace than the Meetings database")); }
    let ws = target["workspace"].as_str();
    let get = |path: String| call(cfg, ws, "GET", &path, None);
    let picked = &target["fields"]["relation"];
    // left empty in Settings: no relation to look along
    if target["fields"].get("relation").is_some_and(Value::is_null) { return Err("the Meetings database's project field is set to Leave empty in Settings".into()); }
    let source = if picked.is_string() { None } else { get(format!("/v1/pages/{page}"))?["parent"]["data_source_id"].as_str().map(str::to_string) };
    let schema = get(format!("/v1/data_sources/{db}"))?;
    let rel = relation(&schema, picked, source.as_deref()).ok_or("the Meetings database has no relation to the database this project's page is in")?;
    let limit = board_core::arg(args, "limit").and_then(|l| l.parse::<u8>().ok()).filter(|l| (1..=50).contains(l)).unwrap_or(10);
    let body = json!({ "filter": { "property": rel, "relation": { "contains": page } }, "sorts": [{ "timestamp": "created_time", "direction": "descending" }], "page_size": limit });
    let rows = call(cfg, ws, "POST", &format!("/v1/data_sources/{db}/query"), Some(body))?;
    Ok(Value::Array(rows["results"].as_array().map_or(&[][..], Vec::as_slice).iter().map(|r| json!({
        "id": r["id"], "title": notion::title(r), "url": r["url"], "created": r["created_time"], "edited": r["last_edited_time"],
    })).collect()))
}

// ---------- signing in with Notion (OAuth). The user creates their own OAuth connection in Notion (Relay is a public repo,
// so no client secret ships with it) with the redirect URI `REDIRECT`, and keeps its client id and secret here (keychain
// vault-app.notion, oauth.client_id / oauth.client_secret). Sign in opens Notion's authorize page in the browser. Notion
// takes only web addresses as redirect URIs (no IP, no custom scheme), so it sends the browser to `REDIRECT`, a static
// page on the repo's GitHub Pages (branch gh-pages, notion/callback.html) that hands the query on to `CALLBACK`; lib.rs's
// deep-link handler gives that to `finish`:
// the code is exchanged for a token (POST /v1/oauth/token, the client as HTTP Basic, curl over stdin), kept like a
// pasted token (ws.<bot id>) with its refresh token (rt.<bot id>), and the workspace added to the settings.

/// The redirect URI the OAuth connection in Notion must list.
pub const REDIRECT: &str = "https://relay-inc.github.io/relay-app/notion/callback.html";
/// What the redirect page opens: the code and state as Notion sent them.
const CALLBACK: &str = "relay://notion/callback";
const SERVICE: &str = "vault-app.notion";
const TOKEN_URL: &str = "https://api.notion.com/v1/oauth/token";
/// The `state` of the sign-in under way: a callback with another (or none) is refused.
static PENDING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn client() -> Option<(String, String)> {
    Some((providers::keychain_get(SERVICE, "oauth.client_id")?, providers::keychain_get(SERVICE, "oauth.client_secret")?))
}
/// Whether an OAuth client is kept.
pub fn has_client() -> bool { client().is_some() }
/// Keep the OAuth connection's client id and secret; "" for both forgets them.
pub fn set_client(id: &str, secret: &str) -> Result<(), String> {
    let (id, secret) = (id.trim(), secret.trim());
    let ok = |s: &str, max| s.len() <= max && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    if !ok(id, 100) || !ok(secret, 200) || id.is_empty() != secret.is_empty() { return Err("that is not a Notion OAuth client id and secret".into()); }
    providers::keychain_set(SERVICE, "oauth.client_id", id)?;
    providers::keychain_set(SERVICE, "oauth.client_secret", secret)
}
/// The authorize page to open: Notion's page picker for the signed-in user, back to `REDIRECT` with a fresh state.
pub fn authorize_url() -> Result<String, String> {
    let (id, _) = client().ok_or("add the OAuth connection's client ID and secret first")?;
    let state = relay_remote::tls::random_secret();
    *PENDING.lock().unwrap() = Some(state.clone());
    Ok(authorize(&id, &state))
}
fn authorize(id: &str, state: &str) -> String {
    let q = board_core::query_text;
    format!("https://api.notion.com/v1/oauth/authorize?client_id={}&response_type=code&owner=user&redirect_uri={}&state={state}", q(id), q(REDIRECT))
}
/// Whether a link that opened Relay is Notion coming back from a sign-in.
pub fn is_callback(url: &str) -> bool { url.starts_with(CALLBACK) }
/// The code from a callback whose state is the pending one (taken, so a link works once); Notion's own refusal as an error.
fn code_of(url: &str, pending: Option<String>) -> Result<String, String> {
    let u = url::Url::parse(url).map_err(|_| "Notion sent back a link Relay can't read".to_string())?;
    let q: std::collections::HashMap<String, String> = u.query_pairs().into_owned().collect();
    if let Some(e) = q.get("error") { return Err(if e == "access_denied" { "Sign in with Notion was cancelled".into() } else { format!("Notion refused the sign-in: {e}") }); }
    match (pending, q.get("state")) {
        (Some(p), Some(s)) if &p == s => {}
        _ => return Err("this Notion sign-in was not started from Relay (or already used): start it again in Settings".into()),
    }
    q.get("code").filter(|c| !c.is_empty() && c.len() < 500).cloned().ok_or_else(|| "Notion sent back no code".into())
}
/// POST to Notion's token endpoint with the client as HTTP Basic; the JSON answer.
fn token_call(body: Value) -> Result<Value, String> {
    use base64::Engine;
    use std::io::Write;
    let (id, secret) = client().ok_or("the OAuth client is no longer in the keychain")?;
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("{id}:{secret}"));
    let conf = format!("url = {}\nrequest = POST\nheader = {}\nheader = {}\nheader = {}\ndata-binary = {}\n", providers::curl_quote(TOKEN_URL),
        providers::curl_quote(&format!("Authorization: Basic {basic}")), providers::curl_quote("Content-Type: application/json"),
        providers::curl_quote(&format!("Notion-Version: {}", notion::VERSION)), providers::curl_quote(&body.to_string()));
    let mut ch = std::process::Command::new("/usr/bin/curl").args(["-sS", "--max-time", "20", "-K", "-", "-w", "\n%{http_code}"])
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    ch.stdin.take().unwrap().write_all(conf.as_bytes()).map_err(|e| e.to_string())?;
    let o = ch.wait_with_output().map_err(|e| e.to_string())?;
    if !o.status.success() { return Err(format!("Notion can't be reached: {}", String::from_utf8_lossy(&o.stderr).trim())); }
    let out = String::from_utf8_lossy(&o.stdout);
    let (text, code) = out.rsplit_once('\n').unwrap_or(("", &out));
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    if code.starts_with('2') && v["access_token"].is_string() { Ok(v) } else { Err(format!("Notion {code}: {}", v["message"].as_str().or(v["error"].as_str()).unwrap_or("the token exchange failed"))) }
}
/// Keep a token answer's access and refresh token under the bot id; the workspace it is, as `{ id, name }`.
fn keep(v: &Value) -> Result<Value, String> {
    let id = v["bot_id"].as_str().map(|i| i.replace('-', "")).filter(|i| ws_ok(i)).ok_or("Notion did not say which connection this is")?;
    providers::keychain_set(SERVICE, &account(&id), v["access_token"].as_str().unwrap_or(""))?;
    if let Some(r) = v["refresh_token"].as_str() { providers::keychain_set(SERVICE, &format!("rt.{id}"), r)?; }
    let name = v["workspace_name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Notion");
    Ok(json!({ "id": id, "name": name }))
}
/// A callback that opened Relay: the code exchanged, the token kept; the workspace to add.
pub fn finish(url: &str) -> Result<Value, String> {
    let code = code_of(url, PENDING.lock().unwrap().take())?;
    keep(&token_call(json!({ "grant_type": "authorization_code", "code": code, "redirect_uri": REDIRECT }))?)
}
/// A signed-in workspace's token renewed with its refresh token (Notion answers a new pair); false when it has none,
/// as a pasted API token never does.
pub fn refresh(cfg: &Value, which: Option<&str>) -> Result<bool, String> {
    let id = pick(cfg, which)?;
    let Some(r) = providers::keychain_get(SERVICE, &format!("rt.{id}")) else { return Ok(false) };
    keep(&token_call(json!({ "grant_type": "refresh_token", "refresh_token": r }))?)?;
    Ok(true)
}
/// A call with the workspace's token; when Notion refuses the token and the workspace signed in with OAuth, once more
/// after a refresh.
pub fn call(cfg: &Value, which: Option<&str>, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let p = &notion::PROVIDER;
    match providers::call_with(p, cfg, method, path, body.clone(), &[token(cfg, which)?]) {
        Err(e) if notion::is_auth_error(&e) && refresh(cfg, which)? => providers::call_with(p, cfg, method, path, body, &[token(cfg, which)?]),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = "0b1d2e3f4a5b6c7d8e9f0011223344aa";
    const B: &str = "0b1d2e3f4a5b6c7d8e9f0011223344bb";
    #[test]
    fn the_meetings_relation_is_the_picked_one_or_the_one_to_the_projects_database() {
        let schema = json!({ "properties": { "Name": { "type": "title" }, "Client": { "type": "relation", "relation": { "data_source_id": "0b1d2e3f-4a5b-6c7d-8e9f-001122334459" } },
            "Team": { "type": "relation", "relation": { "data_source_id": "cccc" } }, "Notes": { "type": "rich_text" } } });
        assert_eq!(relation(&schema, &Value::Null, Some("0b1d2e3f4a5b6c7d8e9f001122334459")).as_deref(), Some("Client"));
        assert_eq!(relation(&schema, &json!("Team"), None).as_deref(), Some("Team"));
        assert_eq!(relation(&schema, &json!("Notes"), None), None, "a picked field that is no relation");
        assert_eq!(relation(&schema, &Value::Null, Some("ffff")), None);
        assert_eq!(relation(&schema, &Value::Null, None), None);
    }
    #[test]
    fn a_sign_in_comes_back_once_with_its_own_state() {
        let ok = format!("{CALLBACK}?code=abc-123&state=s1");
        assert_eq!(code_of(&ok, Some("s1".into())).unwrap(), "abc-123");
        assert!(code_of(&ok, Some("s2".into())).is_err(), "another sign-in's state");
        assert!(code_of(&ok, None).is_err(), "none under way, or already used");
        assert!(code_of(&format!("{CALLBACK}?error=access_denied&state=s1"), Some("s1".into())).unwrap_err().contains("cancelled"));
        assert!(code_of(&format!("{CALLBACK}?state=s1"), Some("s1".into())).is_err());
        assert!(is_callback(&ok) && !is_callback("relay://meeting?do=prep"));
        let url = authorize("client 1", "s1");
        assert!(url.starts_with("https://api.notion.com/v1/oauth/authorize?client_id=client%201&response_type=code&owner=user&redirect_uri=https%3A%2F%2Frelay-inc.github.io%2Frelay-app%2Fnotion%2Fcallback.html&state=s1"), "{url}");
    }
    #[test]
    fn a_call_goes_to_the_named_workspace_or_the_first() {
        let cfg = json!({ "workspaces": [{ "id": A, "name": "Acme" }, { "id": B, "name": "Northwind Studio" }, { "id": "../x", "name": "Bad" }] });
        assert_eq!(workspaces(&cfg).len(), 2, "a malformed id is dropped");
        assert_eq!(pick(&cfg, None).unwrap(), A);
        assert_eq!(pick(&cfg, Some("northwind studio")).unwrap(), B);
        assert_eq!(pick(&cfg, Some(B)).unwrap(), B);
        assert!(pick(&cfg, Some("Other")).unwrap_err().contains("Acme, Northwind Studio"));
        assert!(pick(&cfg, Some("Bad")).is_err());
        assert!(pick(&json!({}), None).unwrap_err().contains("Settings › Integrations › Notion"));
        assert_eq!(account(A), format!("ws.{A}"));
    }
}
