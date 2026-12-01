//! Notion on the backend: an internal integration's token in the keychain (vault-app.notion/token), sent as a Bearer
//! header with a fixed `Notion-Version` to api.notion.com. The integration only sees the pages a workspace admin
//! shared with it; on top of that the allowlist below lets through search, reading pages and a data source's schema,
//! and one write: a new page under a page or in a data source. Nothing is changed or deleted. Not a board: the
//! settings' side is src/application/settings/notion.ts, publishing a meeting src/application/calendar/notion.ts.

use board_core::{arg, read, t, write, Action, Provider, Req, Text};
use serde_json::{json, Value};

const TEXT: Text = &[
    ("auth", ["Notion refused the token. Check it under Vault › Settings… › Integrations › Notion.", "Notion weigert het token. Controleer het bij Vault › Instellingen… › Integraties › Notion.", "Notion refuse le jeton. Vérifiez-le dans Vault › Réglages… › Intégrations › Notion.", "Notion lehnt das Token ab. Prüf es unter Vault › Einstellungen… › Integrationen › Notion."]),
    ("none", ["Add a Notion workspace under Vault › Settings… › Integrations › Notion.", "Voeg een Notion-workspace toe bij Vault › Instellingen… › Integraties › Notion.", "Ajoutez un espace de travail Notion dans Vault › Réglages… › Intégrations › Notion.", "Füg unter Vault › Einstellungen… › Integrationen › Notion einen Notion-Workspace hinzu."]),
    ("rate", ["Notion's rate limit is reached. Wait a minute, then try again.", "De limiet van Notion is bereikt. Wacht een minuut en probeer opnieuw.", "La limite de requêtes de Notion est atteinte. Attendez une minute, puis réessayez.", "Das Anfragelimit von Notion ist erreicht. Warte eine Minute und versuch es erneut."]),
    ("shared", ["Notion can't find that page: share it with the Relay integration (••• › Connections) first.", "Notion vindt die pagina niet: deel ze eerst met de Relay-integratie (••• › Verbindingen).", "Notion ne trouve pas cette page : partagez-la d'abord avec l'intégration Relay (••• › Connexions).", "Notion findet diese Seite nicht: teil sie zuerst mit der Relay-Integration (••• › Verbindungen)."]),
];

const API: &str = "https://api.notion.com";
/// The API version every call names; Notion keeps old versions working, so this changes only on purpose.
pub const VERSION: &str = "2026-03-11";
/// Whether a call's error is Notion refusing the token (401): an OAuth token is then refreshed once.
pub fn is_auth_error(e: &str) -> bool { e == t(TEXT, "auth") }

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

/// A page's new content: only `replace_content` with the markdown (Notion keeps child pages and databases, as it does
/// unless `allow_deleting_content` is true, which is refused here).
fn replace_ok(b: &Value) -> bool {
    let Some(o) = b.as_object() else { return false };
    let r = &b["replace_content"];
    o.keys().all(|k| ["type", "replace_content", "markdown_version"].contains(&k.as_str()))
        && b["type"] == "replace_content" && b["markdown_version"].as_str().is_none_or(|v| v == "v2")
        && r.as_object().is_some_and(|r| r.keys().all(|k| k == "new_str")) && r["new_str"].is_string()
}
/// A new page's parent: exactly `{ page_id }` or `{ data_source_id }` (with Notion's optional `type`), a valid id.
fn parent_ok(p: &Value) -> bool {
    let Some(o) = p.as_object() else { return false };
    let key = if o.contains_key("page_id") { "page_id" } else { "data_source_id" };
    o.keys().all(|k| k == key || k == "type") && p["type"].as_str().is_none_or(|t| t == key) && p[key].as_str().is_some_and(id_ok)
}
/// What a call may be: POST /v1/search with a body, GET a page, GET a page as Notion-flavored markdown (v2), GET a data
/// source (its schema), GET the token's own bot user, POST a new page whose parent is a page or a data source, PATCH a
/// page's markdown with `replace_content` only.
fn allowed(method: &str, path: &str, body: &Option<Value>) -> bool {
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    let no_body = body.as_ref().is_none_or(Value::is_null);
    let parts: Vec<&str> = p.split('/').collect();
    match (method, &parts[..]) {
        ("POST", ["", "v1", "search"]) => q.is_empty() && body.as_ref().is_some_and(Value::is_object),
        ("GET", ["", "v1", "pages", id]) => q.is_empty() && no_body && id_ok(id),
        ("GET", ["", "v1", "pages", id, "markdown"]) => q == "markdown_version=v2" && no_body && id_ok(id),
        // a published meeting's content replaced by its summary as it is now
        ("PATCH", ["", "v1", "pages", id, "markdown"]) => q.is_empty() && id_ok(id) && body.as_ref().is_some_and(replace_ok),
        ("GET", ["", "v1", "data_sources", id]) => q.is_empty() && no_body && id_ok(id),
        // a database's rows, e.g. the meetings related to a project's page (a read, despite the POST)
        ("POST", ["", "v1", "data_sources", id, "query"]) => q.is_empty() && id_ok(id) && body.as_ref().is_some_and(Value::is_object),
        // which integration and workspace a token is, when it is added
        ("GET", ["", "v1", "users", "me"]) => q.is_empty() && no_body,
        ("POST", ["", "v1", "pages"]) => q.is_empty() && body.as_ref().is_some_and(|b| parent_ok(&b["parent"])),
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
/// The body of a new page: under a page (its title is `title`) or in a data source (its title property is `title_key`),
/// the content as Notion-flavored markdown. A title longer than Notion's 2,000 characters per text is cut.
pub fn new_page(parent: (&str, &str), title_key: &str, title: &str, markdown: &str) -> Value {
    let (key, id) = parent;
    let title: String = title.chars().take(2000).collect();
    json!({ "parent": { key: id }, "properties": { title_key: { "title": [{ "text": { "content": title } }] } },
        "markdown": markdown, "markdown_version": "v2" })
}
/// A data source's title property: every data source has exactly one.
pub fn title_key(source: &Value) -> Option<String> {
    source["properties"].as_object()?.iter().find(|(_, p)| p["type"] == "title").map(|(k, _)| k.clone())
}

// ---------- agent actions (`relay notion.search`, `relay notion.read`): reads through `PROVIDER.url`, so the allowlist is the only way out.

const WS: &str = "Notion workspace name, the first one connected when omitted (a project's link names its own)";
fn get(c: &Value, path: String) -> Result<Req, String> {
    (PROVIDER.url)(c, "GET", &path, &None).map(|url| Req { method: "GET", url, body: None }).ok_or_else(|| "Notion: that read is not on the allowlist".into())
}
const ACTIONS: &[Action] = &[
    read("search", "Search the Notion pages and databases shared with Relay by title, most recently edited first: id, kind, title, url.",
        &[("query", "words from the title"), ("limit?", "1 to 50, default 20"), ("workspace?", WS)],
        |c, a| {
            let limit = arg(a, "limit").and_then(|l| l.parse::<u8>().ok()).filter(|l| (1..=50).contains(l)).unwrap_or(20);
            let body = json!({ "query": arg(a, "query").unwrap_or_default(), "page_size": limit, "sort": { "direction": "descending", "timestamp": "last_edited_time" } });
            let body = Some(body);
            (PROVIDER.url)(c, "POST", "/v1/search", &body).map(|url| Req { method: "POST", url, body }).ok_or_else(|| "Notion: search is not on the allowlist".into())
        },
        |v| Value::Array(v["results"].as_array().map_or(&[][..], Vec::as_slice).iter().map(hit).collect())),
    read("read", "A Notion page's content as Notion-flavored markdown. Give a page id or link, or the vault project linked to a Notion page; a truncated page lists the ids of the parts left out, read those the same way.",
        &[("page?", "page id, a Notion link, or an id from unknown_block_ids"), ("project?", "vault project name, linked to a Notion page in Settings"), ("workspace?", WS)],
        |c, a| {
            if arg(a, "data_source").is_some() { return Err("that project is linked to a Notion database: find its pages with notion.search".into()); }
            let Some(page) = arg(a, "page") else { return Err("give page (an id or link), or project (a vault project linked to a Notion page)".into()) };
            let id = page_id(&page).ok_or("'page' is not a Notion page id or link")?;
            get(c, format!("/v1/pages/{id}/markdown?markdown_version=v2"))
        },
        |v| json!({ "markdown": v["markdown"], "truncated": v["truncated"], "unknown_block_ids": v["unknown_block_ids"] })),
    write("publish", "Create a new Notion page from markdown: under the page or in the database linked to a vault project, or under a page you give. Nothing existing is changed.",
        &[("title", "the new page's title"), ("markdown", "its content, Notion-flavored markdown"), ("project?", "vault project linked to a Notion page or database in Settings"), ("page?", "parent page id or link"), ("workspace?", WS)],
        |c, a| {
            // a database first needs its title property's name: then() makes the page once that is read
            if let Some(ds) = arg(a, "data_source").filter(|s| id_ok(s)) { return get(c, format!("/v1/data_sources/{ds}")); }
            let parent = arg(a, "page").as_deref().and_then(page_id).ok_or("give project (linked to a Notion page or database), or page (the parent page's id or link)")?;
            post_page(c, new_page(("page_id", &parent), "title", &arg(a, "title").unwrap_or_default(), &arg(a, "markdown").unwrap_or_default()))
        },
        |v| json!({ "id": v["id"], "url": v["url"] }))
        .then(|c, a, first| {
            if first["object"] != "data_source" { return Ok(None); }
            let key = title_key(first).ok_or("that Notion database has no title property")?;
            let ds = arg(a, "data_source").unwrap_or_default();
            post_page(c, new_page(("data_source_id", &ds), &key, &arg(a, "title").unwrap_or_default(), &arg(a, "markdown").unwrap_or_default())).map(Some)
        }),
];
fn post_page(c: &Value, body: Value) -> Result<Req, String> {
    let body = Some(body);
    (PROVIDER.url)(c, "POST", "/v1/pages", &body).map(|url| Req { method: "POST", url, body }).ok_or_else(|| "Notion: that page is not on the allowlist".into())
}

pub const PROVIDER: Provider = Provider {
    id: "notion",
    name: "Notion",
    text: TEXT,
    defaults: |c| { if !c["on"].is_boolean() { c["on"] = json!(false); } },
    check: |_| Ok(()),
    // one token per workspace, kept by the app (src-tauri/src/notion.rs): ready once one is added
    ready: |c| c["workspaces"].as_array().is_some_and(|w| !w.is_empty()),
    not_ready: "none",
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
        assert!(url("GET", &format!("/v1/data_sources/{UUID}"), None).is_some());
        assert!(url("POST", &format!("/v1/data_sources/{ID}/query"), Some(json!({ "page_size": 5 }))).is_some());
        assert!(url("POST", &format!("/v1/data_sources/{ID}/query"), None).is_none() && url("PATCH", &format!("/v1/data_sources/{ID}/query"), Some(json!({}))).is_none());
        assert!(url("PATCH", &format!("/v1/pages/{ID}/markdown"), Some(json!({ "type": "replace_content", "replace_content": { "new_str": "- x" }, "markdown_version": "v2" }))).is_some());
        assert!(url("GET", "/v1/users/me", None).is_some() && url("GET", "/v1/users", None).is_none() && url("GET", "/v1/users/me?x=1", None).is_none());
        assert!(url("POST", "/v1/pages", Some(json!({ "parent": { "page_id": ID }, "markdown": "x" }))).is_some());
        assert!(url("POST", "/v1/pages", Some(json!({ "parent": { "type": "data_source_id", "data_source_id": UUID } }))).is_some());
        for (m, p, b) in [("GET", "/v1/search", None), ("POST", "/v1/search", None), ("POST", "/v1/search?x=1", Some(json!({}))),
            ("POST", "/v1/pages", Some(json!({}))), ("POST", "/v1/pages", Some(json!({ "parent": { "page_id": "x" } }))),
            ("POST", "/v1/pages", Some(json!({ "parent": { "database_id": ID } }))), ("POST", "/v1/pages", Some(json!({ "parent": { "page_id": ID, "workspace": true } }))),
            ("POST", "/v1/pages", Some(json!({ "parent": { "type": "data_source_id", "page_id": ID } }))), ("POST", "/v1/pages", None),
            ("PATCH", &format!("/v1/data_sources/{ID}") as &str, Some(json!({}))), ("PATCH", &format!("/v1/pages/{ID}") as &str, Some(json!({}))),
            ("PATCH", &format!("/v1/blocks/{ID}/children"), Some(json!({}))),
            ("PATCH", &format!("/v1/pages/{ID}/markdown"), Some(json!({ "type": "replace_content", "replace_content": { "new_str": "x", "allow_deleting_content": true } }))),
            ("PATCH", &format!("/v1/pages/{ID}/markdown"), Some(json!({ "type": "update_content", "update_content": {} }))),
            ("PATCH", &format!("/v1/pages/{ID}/markdown"), Some(json!({ "type": "replace_content", "replace_content": { "new_str": "x" }, "allow_async": true }))),
            ("PATCH", &format!("/v1/pages/{ID}/markdown?x=1"), Some(json!({ "type": "replace_content", "replace_content": { "new_str": "x" } }))), ("DELETE", &format!("/v1/blocks/{ID}"), None),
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
        assert!(ACTIONS[..2].iter().all(|a| !a.write && a.default == board_core::Policy::Auto));
        assert!(ACTIONS[2].write && ACTIONS[2].default == board_core::Policy::Ask, "publishing asks first");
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
    fn publish_makes_a_page_under_a_page_or_in_a_database() {
        let c = json!({});
        let a = json!({ "title": "2026-09-30 Kickoff", "markdown": "- Scope agreed", "page": ID });
        board_core::check_args(ACTIONS[2].args, &a).unwrap();
        let r = (ACTIONS[2].build)(&c, &a).unwrap();
        assert_eq!((r.method, r.url.as_str()), ("POST", "https://api.notion.com/v1/pages"));
        assert_eq!(r.body.unwrap(), json!({ "parent": { "page_id": ID }, "properties": { "title": { "title": [{ "text": { "content": "2026-09-30 Kickoff" } }] } },
            "markdown": "- Scope agreed", "markdown_version": "v2" }));
        assert!((ACTIONS[2].then.unwrap())(&c, &a, &json!({ "object": "page", "id": UUID })).unwrap().is_none(), "the page is the answer");
        // linked to a database (actions.rs sets data_source): its schema first, then the row with its title property
        let d = json!({ "title": "Kickoff", "markdown": "x", "data_source": UUID });
        assert_eq!((ACTIONS[2].build)(&c, &d).unwrap().url, format!("https://api.notion.com/v1/data_sources/{UUID}"));
        let schema = json!({ "object": "data_source", "properties": { "Date": { "type": "date" }, "Meeting": { "type": "title" } } });
        let r = (ACTIONS[2].then.unwrap())(&c, &d, &schema).unwrap().unwrap();
        assert_eq!(r.body.unwrap()["properties"], json!({ "Meeting": { "title": [{ "text": { "content": "Kickoff" } }] } }));
        assert!((ACTIONS[2].then.unwrap())(&c, &d, &json!({ "object": "data_source", "properties": {} })).is_err());
        assert!((ACTIONS[2].build)(&c, &json!({ "title": "x", "markdown": "y" })).is_err(), "no parent, no page");
        assert!(board_core::check_args(ACTIONS[2].args, &json!({ "title": "x", "markdown": "y", "data_source": UUID })).is_err(), "only a project link gives a database");
        assert_eq!(new_page(("page_id", ID), "title", &"x".repeat(2500), "")["properties"]["title"]["title"][0]["text"]["content"].as_str().unwrap().len(), 2000);
        assert_eq!((ACTIONS[2].out)(&json!({ "id": UUID, "url": "https://app.notion.com/p/x", "properties": {} })), json!({ "id": UUID, "url": "https://app.notion.com/p/x" }));
    }
    #[test]
    fn ready_once_a_workspace_is_added() {
        assert!(!(PROVIDER.ready)(&json!({})) && !(PROVIDER.ready)(&json!({ "workspaces": [] })));
        assert!((PROVIDER.ready)(&json!({ "workspaces": [{ "id": ID, "name": "Acme" }] })));
        assert!(ACTIONS.iter().all(|a| a.args.iter().any(|(n, _)| *n == "workspace?")));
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
