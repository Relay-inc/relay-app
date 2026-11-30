//! Notion on the backend: an internal integration's token in the keychain (vault-app.notion/token), sent as a Bearer
//! header with a fixed `Notion-Version` to api.notion.com. The integration only sees the pages a workspace admin
//! shared with it; on top of that the allowlist below lets through search and reading pages, nothing else. Not a
//! board: the settings' side is src/application/settings/notion.ts.

use board_core::{arg, read, t, Action, Provider, Req, Text};
use serde_json::{json, Value};

const TEXT: Text = &[
    ("auth", ["Notion refused the token. Check it under Vault › Settings… › Integrations › Notion.", "Notion weigert het token. Controleer het bij Vault › Instellingen… › Integraties › Notion.", "Notion refuse le jeton. Vérifiez-le dans Vault › Réglages… › Intégrations › Notion.", "Notion lehnt das Token ab. Prüf es unter Vault › Einstellungen… › Integrationen › Notion."]),
    ("rate", ["Notion's rate limit is reached. Wait a minute, then try again.", "De limiet van Notion is bereikt. Wacht een minuut en probeer opnieuw.", "La limite de requêtes de Notion est atteinte. Attendez une minute, puis réessayez.", "Das Anfragelimit von Notion ist erreicht. Warte eine Minute und versuch es erneut."]),
    ("shared", ["Notion can't find that page: share it with the Relay integration (••• › Connections) first.", "Notion vindt die pagina niet: deel ze eerst met de Relay-integratie (••• › Verbindingen).", "Notion ne trouve pas cette page : partagez-la d'abord avec l'intégration Relay (••• › Connexions).", "Notion findet diese Seite nicht: teil sie zuerst mit der Relay-Integration (••• › Verbindungen)."]),
];

const API: &str = "https://api.notion.com";
/// The API version every call names; Notion keeps old versions working, so this changes only on purpose.
pub const VERSION: &str = "2026-03-11";

/// A Notion id as it goes into a path: 32 hex digits, with or without the dashes of a UUID.
pub fn id_ok(s: &str) -> bool {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    hex.len() == 32 && hex.chars().all(|c| c.is_ascii_hexdigit()) && (s.len() == 32 || s.len() == 36)
}
/// The page id of what was given: an id, or a Notion link (notion.so, app.notion.com, a workspace's notion.site)
/// whose last path segment ends in one, as "Copy link" gives it. None for anything else.
pub fn page_id(s: &str) -> Option<String> {
    let s = s.trim();
    if id_ok(s) { return Some(s.replace('-', "")); }
    let rest = s.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    let notion = host == "notion.so" || host == "www.notion.so" || host == "app.notion.com" || host.ends_with(".notion.site");
    let last = path.split(['?', '#']).next()?.rsplit('/').next()?;
    let tail: String = last.chars().rev().take(32).collect::<Vec<_>>().into_iter().rev().collect();
    (notion && id_ok(&tail)).then_some(tail)
}

/// What a call may be: POST /v1/search with a body, GET a page, GET a page as Notion-flavored markdown (v2).
fn allowed(method: &str, path: &str, body: &Option<Value>) -> bool {
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    let no_body = body.as_ref().is_none_or(Value::is_null);
    let parts: Vec<&str> = p.split('/').collect();
    match (method, &parts[..]) {
        ("POST", ["", "v1", "search"]) => q.is_empty() && body.as_ref().is_some_and(Value::is_object),
        ("GET", ["", "v1", "pages", id]) => q.is_empty() && no_body && id_ok(id),
        ("GET", ["", "v1", "pages", id, "markdown"]) => q == "markdown_version=v2" && no_body && id_ok(id),
        _ => false,
    }
}

// ---------- what an answer reduces to

fn plain(rich: &Value) -> String {
    rich.as_array().map_or(&[][..], Vec::as_slice).iter().filter_map(|r| r["plain_text"].as_str()).collect()
}
/// A page's or a data source's title: the property of type `title` (a page), or `title` itself (a data source).
pub fn title(v: &Value) -> String {
    if v["title"].is_array() { return plain(&v["title"]); }
    v["properties"].as_object().and_then(|ps| ps.values().find(|p| p["type"] == "title")).map(|p| plain(&p["title"])).unwrap_or_default()
}
/// One search result as the agent and the settings get it.
pub fn hit(v: &Value) -> Value {
    json!({ "id": v["id"], "kind": v["object"], "title": title(v), "url": v["url"], "edited": v["last_edited_time"] })
}
// ---------- agent actions (`relay notion.search`, `relay notion.read`): reads through `PROVIDER.url`, so the allowlist is the only way out.

fn get(c: &Value, path: String) -> Result<Req, String> {
    (PROVIDER.url)(c, "GET", &path, &None).map(|url| Req { method: "GET", url, body: None }).ok_or_else(|| "Notion: that read is not on the allowlist".into())
}
const ACTIONS: &[Action] = &[
    read("search", "Search the Notion pages and databases shared with Relay by title, most recently edited first: id, kind, title, url.",
        &[("query", "words from the title"), ("limit?", "1 to 50, default 20")],
        |c, a| {
            let limit = arg(a, "limit").and_then(|l| l.parse::<u8>().ok()).filter(|l| (1..=50).contains(l)).unwrap_or(20);
            let body = json!({ "query": arg(a, "query").unwrap_or_default(), "page_size": limit, "sort": { "direction": "descending", "timestamp": "last_edited_time" } });
            let body = Some(body);
            (PROVIDER.url)(c, "POST", "/v1/search", &body).map(|url| Req { method: "POST", url, body }).ok_or_else(|| "Notion: search is not on the allowlist".into())
        },
        |v| Value::Array(v["results"].as_array().map_or(&[][..], Vec::as_slice).iter().map(hit).collect())),
    read("read", "A Notion page's content as Notion-flavored markdown. Give a page id or link, or the vault project linked to a Notion page; a truncated page lists the ids of the parts left out, read those the same way.",
        &[("page?", "page id, a Notion link, or an id from unknown_block_ids"), ("project?", "vault project name, linked to a Notion page in Settings")],
        |c, a| {
            let Some(page) = arg(a, "page") else { return Err("give page (an id or link), or project (a vault project linked to a Notion page)".into()) };
            let id = page_id(&page).ok_or("'page' is not a Notion page id or link")?;
            get(c, format!("/v1/pages/{id}/markdown?markdown_version=v2"))
        },
        |v| json!({ "markdown": v["markdown"], "truncated": v["truncated"], "unknown_block_ids": v["unknown_block_ids"] })),
];

pub const PROVIDER: Provider = Provider {
    id: "notion",
    name: "Notion",
    text: TEXT,
    defaults: |c| { if !c["on"].is_boolean() { c["on"] = json!(false); } },
    check: |_| Ok(()),
    ready: |_| true,
    not_ready: "auth",
    secrets: &["token"],
    url: |_, method, path, body| allowed(method, path, body).then(|| format!("{API}{path}")),
    headers: |_, s| vec![format!("Authorization: Bearer {}", s[0]), format!("Notion-Version: {VERSION}"), "Content-Type: application/json".into()],
    upload: |_| false,
    upload_kind: board_core::UploadKind::Form,
    thumb: |_| false,
    original: |_| false,
    ok: |v| v["object"] != "error",
    error: |code, v| {
        if code == "401" { return t(TEXT, "auth"); }
        if code == "429" { return t(TEXT, "rate"); }
        if code == "404" || v["code"] == "object_not_found" { return t(TEXT, "shared"); }
        format!("Notion {code}: {}", board_core::message(v["message"].as_str()))
    },
    mcp: None,
    actions: ACTIONS,
};

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "3cff7e9662ea80178b9bd296706de9a1";
    const UUID: &str = "3cff7e96-62ea-8017-8b9b-d296706de9a1";

    #[test]
    fn only_search_and_page_reads_go_through() {
        let c = json!({});
        let url = |m: &str, p: &str, b: Option<Value>| (PROVIDER.url)(&c, m, p, &b);
        assert_eq!(url("POST", "/v1/search", Some(json!({ "query": "x" }))).as_deref(), Some("https://api.notion.com/v1/search"));
        assert!(url("GET", &format!("/v1/pages/{ID}"), None).is_some());
        assert!(url("GET", &format!("/v1/pages/{UUID}"), None).is_some());
        assert!(url("GET", &format!("/v1/pages/{ID}/markdown?markdown_version=v2"), None).is_some());
        for (m, p, b) in [("GET", "/v1/search", None), ("POST", "/v1/search", None), ("POST", "/v1/search?x=1", Some(json!({}))),
            ("POST", "/v1/pages", Some(json!({}))), ("PATCH", &format!("/v1/pages/{ID}") as &str, Some(json!({}))),
            ("PATCH", &format!("/v1/blocks/{ID}/children"), Some(json!({}))), ("DELETE", &format!("/v1/blocks/{ID}"), None),
            ("GET", "/v1/users", None), ("GET", "/v1/pages/../users", None), ("GET", "/v1/pages/abc", None),
            ("GET", &format!("/v1/pages/{ID}/markdown"), None), ("GET", &format!("/v1/pages/{ID}/markdown?markdown_version=v2&include_transcript=true"), None),
            ("GET", &format!("/v1/blocks/{ID}/children"), None), ("PATCH", &format!("/v1/pages/{ID}/markdown"), Some(json!({}))), ("GET", &format!("/v1/pages/{ID}"), Some(json!({ "x": 1 }))),
            ("get", &format!("/v1/pages/{ID}"), None), ("GET", "//evil.com/v1/search", None)] {
            assert!(url(m, p, b.clone()).is_none(), "{m} {p}");
        }
    }
    #[test]
    fn ids_and_links_give_the_page_id() {
        assert_eq!(page_id(ID).as_deref(), Some(ID));
        assert_eq!(page_id(UUID).as_deref(), Some(ID));
        assert_eq!(page_id(&format!("https://app.notion.com/p/acme/Overdracht-websites-{ID}?source=copy_link")).as_deref(), Some(ID));
        assert_eq!(page_id(&format!("https://www.notion.so/acme/{ID}?v=28bf7e9662ea801dae90000c262cce63")).as_deref(), Some(ID));
        assert_eq!(page_id(&format!("https://acme.notion.site/Page-{ID}")).as_deref(), Some(ID));
        for s in ["", "abc", &format!("https://evil.com/{ID}"), &format!("http://notion.so/{ID}"), &format!("{ID}0"), "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"] {
            assert!(page_id(s).is_none(), "{s}");
        }
    }
    #[test]
    fn the_actions_are_reads_through_the_allowlist() {
        let run = |i: usize, a: Value| { board_core::check_args(ACTIONS[i].args, &a)?; (ACTIONS[i].build)(&json!({}), &a) };
        assert!(ACTIONS.iter().all(|a| !a.write && a.default == board_core::Policy::Auto));
        let r = run(0, json!({ "query": "Smappee", "limit": "5" })).unwrap();
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://api.notion.com/v1/search"));
        assert_eq!(r.body.as_ref().unwrap()["page_size"], 5);
        assert_eq!(run(0, json!({ "query": "x", "limit": "500" })).unwrap().body.unwrap()["page_size"], 20);
        let r = run(1, json!({ "page": format!("https://app.notion.com/p/acme/Agenda-{ID}") })).unwrap();
        assert_eq!(r.url, format!("https://api.notion.com/v1/pages/{ID}/markdown?markdown_version=v2"));
        for a in [json!({}), json!({ "project": "Orchard" }), json!({ "page": "../users" }), json!({ "page": ID, "other": 1 })] {
            assert!(run(1, a.clone()).is_err(), "{a}");
        }
    }
    #[test]
    fn answers_reduce_to_text() {
        let page = json!({ "object": "page", "id": UUID, "url": "https://www.notion.so/x", "last_edited_time": "2026-11-20T10:00:00.000Z",
            "properties": { "Status": { "type": "select" }, "Name": { "type": "title", "title": [{ "plain_text": "Bi-weekly " }, { "plain_text": "sales" }] } } });
        assert_eq!(hit(&page)["title"], "Bi-weekly sales");
        assert_eq!(title(&json!({ "object": "data_source", "title": [{ "plain_text": "Meetings" }] })), "Meetings");
        let md = json!({ "object": "page_markdown", "id": UUID, "markdown": "## Agenda\n- [x] Prijzen", "truncated": false, "unknown_block_ids": [], "secret": "x" });
        assert_eq!((ACTIONS[1].out)(&md), json!({ "markdown": "## Agenda\n- [x] Prijzen", "truncated": false, "unknown_block_ids": [] }));
    }
    #[test]
    fn the_token_goes_only_to_notion_and_errors_read_as_one_line() {
        assert_eq!((PROVIDER.headers)(&json!({}), &["secret_x".into()])[..2], ["Authorization: Bearer secret_x".to_string(), format!("Notion-Version: {VERSION}")]);
        assert_eq!((PROVIDER.error)("401", &Value::Null), t(TEXT, "auth"));
        assert_eq!((PROVIDER.error)("404", &json!({ "code": "object_not_found" })), t(TEXT, "shared"));
        assert_eq!((PROVIDER.error)("400", &json!({ "object": "error", "message": "body failed validation" })), "Notion 400: body failed validation");
        assert!(!(PROVIDER.ok)(&json!({ "object": "error" })) && (PROVIDER.ok)(&json!({ "object": "list" })));
    }
}
