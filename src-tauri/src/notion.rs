// Notion's workspaces: one internal integration per Notion workspace, each with its own token. The tokens are in the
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
    let p = &notion::PROVIDER;
    let cfg = &s["integrations"]["notion"];
    let target = &cfg["meetings"];
    let Some(db) = target["id"].as_str().filter(|_| target["kind"] == "data_source") else { return Err("no Meetings database is set: Vault › Settings › Integrations › Notion › Meetings".into()) };
    let project = board_core::arg(args, "project").ok_or("give project, a vault project linked to its Notion page")?;
    let link = &s["notion"][&project];
    let Some(page) = link["id"].as_str().filter(|_| link["kind"] == "page") else { return Err(format!("'{project}' is not linked to a Notion page: Vault › Settings › Projects")) };
    if link["workspace"].as_str().unwrap_or("") != target["workspace"].as_str().unwrap_or("") { return Err(format!("'{project}' is linked to a page in another Notion workspace than the Meetings database")); }
    let token = [token(cfg, target["workspace"].as_str())?];
    let get = |path: String| providers::call_with(p, cfg, "GET", &path, None, &token);
    let picked = &target["fields"]["relation"];
    // left empty in Settings: no relation to look along
    if target["fields"].get("relation").is_some_and(Value::is_null) { return Err("the Meetings database's project field is set to Leave empty in Settings".into()); }
    let source = if picked.is_string() { None } else { get(format!("/v1/pages/{page}"))?["parent"]["data_source_id"].as_str().map(str::to_string) };
    let schema = get(format!("/v1/data_sources/{db}"))?;
    let rel = relation(&schema, picked, source.as_deref()).ok_or("the Meetings database has no relation to the database this project's page is in")?;
    let limit = board_core::arg(args, "limit").and_then(|l| l.parse::<u8>().ok()).filter(|l| (1..=50).contains(l)).unwrap_or(10);
    let body = json!({ "filter": { "property": rel, "relation": { "contains": page } }, "sorts": [{ "timestamp": "created_time", "direction": "descending" }], "page_size": limit });
    let rows = providers::call_with(p, cfg, "POST", &format!("/v1/data_sources/{db}/query"), Some(body), &token)?;
    Ok(Value::Array(rows["results"].as_array().map_or(&[][..], Vec::as_slice).iter().map(|r| json!({
        "id": r["id"], "title": notion::title(r), "url": r["url"], "created": r["created_time"], "edited": r["last_edited_time"],
    })).collect()))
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
