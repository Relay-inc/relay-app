//! The pending folder, for every provider: a permission request or question is `<id>.json`, the app's answer
//! `<id>.answer.json`. Files, not a socket: nothing listens on a port and a waiting question survives an app
//! restart. A provider raises [`crate::Event::Permission`] (or the app does for it, from the pipe); the app then writes
//! the request (relay true) and hands the answer to [`crate::AgentProvider::respond`]. Files with relay false are from
//! before that: nothing reads their answer any more.
//!
//! The decision the app writes: `{"behavior":"allow","updatedInput":{…}}` or `{"behavior":"deny","message":"…"}`.
//! A question (kind "question") has `input.questions: [{question, options: [{label, description}], multiSelect}]`
//! and is answered with `updatedInput.answers: {<question>: "label, label"}`. An allow may carry `updatedPermissions`
//! (the request's `suggestions`: "always allow").

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

fn claude() -> String { "claude".into() }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    /// The app's conversation key.
    #[serde(default)]
    pub project: String,
    /// Requests from before the providers are Claude's.
    #[serde(default = "claude")]
    pub provider: String,
    /// "tool" or "question"; "" in old files, where tool_name AskUserQuestion is a question.
    #[serde(default)]
    pub kind: String,
    pub tool_name: String,
    #[serde(default)]
    pub input: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    /// The provider's own id for the request, for the answer (Claude's control request id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// What the provider offers to remember an allow, as it names it (Claude's `permission_suggestions`). Empty: no
    /// "always allow" on the card.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<Value>,
    /// The app passes the answer to the provider (true), or the provider reads the answer file (false).
    #[serde(default)]
    pub relay: bool,
    /// Seconds since the epoch, for the order of the cards.
    #[serde(default)]
    pub at: f64,
}

impl Request {
    /// A request raised in a provider's own protocol. The app fills in `project` and `provider`.
    pub fn new(kind: &str, tool_name: &str, input: Value) -> Self {
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        Request { id: new_id(), project: String::new(), provider: String::new(), kind: kind.into(), tool_name: tool_name.into(),
            input, tool_use_id: None, request_id: None, suggestions: vec![], relay: true, at }
    }
}

/// The id of a card that everyone who reads the request derives alike: 12 hex digits of the conversation and the CLI's own id
/// for the request. A request seen twice (the broker's replay after a restart, over a card already on disk) is one card.
pub fn card_id(project: &str, request_id: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(format!("{project}\0{request_id}")).iter().take(6).map(|b| format!("{b:02x}")).collect()
}
/// 12 hex digits, unique enough for a folder of open requests.
pub fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    format!("{:012x}", h.finish() & 0xffff_ffff_ffff)
}
pub fn valid_id(id: &str) -> bool { !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit()) }

fn req_path(dir: &Path, id: &str) -> PathBuf { dir.join(format!("{id}.json")) }
fn ans_path(dir: &Path, id: &str) -> PathBuf { dir.join(format!("{id}.answer.json")) }

/// Write a request atomically (a temp file, then a rename).
pub fn write(dir: &Path, r: &Request) -> std::io::Result<()> {
    if !valid_id(&r.id) { return Err(std::io::Error::other("bad id")); }
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{}.json.tmp", r.id));
    fs::write(&tmp, serde_json::to_string(r).unwrap_or_default())?;
    fs::rename(tmp, req_path(dir, &r.id))
}

/// The open requests, unanswered, oldest first, as stored (the webview draws the cards from them).
pub fn list(dir: &Path) -> Vec<Value> {
    let mut out: Vec<Value> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json") && !p.to_string_lossy().ends_with(".answer.json"))
        .filter(|p| !PathBuf::from(p.to_string_lossy().replace(".json", ".answer.json")).exists())
        .filter_map(|p| fs::read_to_string(p).ok()).filter_map(|s| serde_json::from_str(&s).ok()).collect();
    out.sort_by(|a: &Value, b: &Value| a["at"].as_f64().unwrap_or(0.0).partial_cmp(&b["at"].as_f64().unwrap_or(0.0)).unwrap_or(std::cmp::Ordering::Equal));
    out
}

pub fn read(dir: &Path, id: &str) -> Option<Request> {
    if !valid_id(id) { return None; }
    fs::read_to_string(req_path(dir, id)).ok().and_then(|s| serde_json::from_str(&s).ok())
}

/// Store the user's decision for a request.
pub fn answer(dir: &Path, id: &str, decision: &Value) -> Result<(), String> {
    if !valid_id(id) { return Err("bad id".into()); }
    fs::write(ans_path(dir, id), decision.to_string()).map_err(|e| e.to_string())
}

/// The decision for a request once there is one, removing both files.
pub fn take(dir: &Path, id: &str) -> Option<Value> {
    if !valid_id(id) { return None; }
    let d = fs::read_to_string(ans_path(dir, id)).ok().and_then(|s| serde_json::from_str(&s).ok())?;
    fs::remove_file(req_path(dir, id)).ok();
    fs::remove_file(ans_path(dir, id)).ok();
    Some(d)
}

/// Remove a request and its answer without a decision: it was settled elsewhere.
pub fn discard(dir: &Path, id: &str) {
    if !valid_id(id) { return; }
    fs::remove_file(req_path(dir, id)).ok();
    fs::remove_file(ans_path(dir, id)).ok();
}

/// The ways a conversation answers its own questions while nobody is there (its "…" menu): `decide` hands the choice
/// back to the agent, `recommended` picks the option the agent marked as recommended, `first` each first option.
pub const AUTO_MODES: [&str; 3] = ["decide", "recommended", "first"];
const AWAY: &str = "Nobody is here to answer: the user switched on automatic answers for this conversation. Decide this yourself: take what you would recommend, say in your reply which assumption you made, and go on with the work. If nothing is left to do, or the choice cannot be undone or costs money, end your turn instead.";

/// The decision Relay gives a question in `mode` (one of [`AUTO_MODES`]) without asking anyone. None: not a question, or
/// no such mode. A question `recommended` or `first` cannot pick for goes back to the agent, as `decide` does.
pub fn auto_answer(mode: &str, r: &Request) -> Option<Value> {
    if !AUTO_MODES.contains(&mode) || !(r.kind == "question" || r.kind.is_empty() && r.tool_name == "AskUserQuestion") { return None; }
    let pick = |q: &Value| -> Option<(String, String)> {
        let mut labels = q["options"].as_array()?.iter().filter_map(|o| o["label"].as_str()).filter(|l| !l.is_empty());
        let label = if mode == "first" { labels.next() } else { labels.find(|l| l.to_lowercase().contains("recommended")) }?;
        Some((q["question"].as_str()?.to_string(), label.to_string()))
    };
    let answers: Option<serde_json::Map<String, Value>> = match mode {
        "decide" => None,
        _ => r.input["questions"].as_array().filter(|q| !q.is_empty()).and_then(|qs| qs.iter().map(|q| pick(q).map(|(k, v)| (k, Value::String(v)))).collect()),
    };
    Some(match answers {
        Some(a) => { let mut input = r.input.clone(); input["answers"] = Value::Object(a); serde_json::json!({"behavior": "allow", "updatedInput": input}) }
        None => serde_json::json!({"behavior": "deny", "message": AWAY}),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_and_old_files() {
        let d = std::env::temp_dir().join(format!("vault-pending-{}", std::process::id()));
        let mut r = Request::new("tool", "Bash", serde_json::json!({"command": "ls"}));
        r.project = "c:1".into(); r.provider = "codex".into();
        write(&d, &r).unwrap();
        // a file the Claude permission server wrote before the providers: no provider, kind or relay
        fs::write(d.join("abc123.json"), r#"{"id":"abc123","project":"p","at":1.0,"tool_name":"AskUserQuestion","input":{}}"#).unwrap();
        let open = list(&d);
        assert_eq!(open.len(), 2);
        assert_eq!(open[0]["id"], "abc123");
        let old = read(&d, "abc123").unwrap();
        assert_eq!((old.provider.as_str(), old.kind.as_str(), old.relay), ("claude", "", false));
        assert_eq!(read(&d, &r.id).unwrap(), r);
        assert!(take(&d, &r.id).is_none());
        answer(&d, &r.id, &serde_json::json!({"behavior": "allow"})).unwrap();
        assert_eq!(list(&d).len(), 1);
        assert_eq!(take(&d, &r.id).unwrap()["behavior"], "allow");
        assert!(read(&d, &r.id).is_none());
        assert!(answer(&d, "../x", &Value::Null).is_err());
        fs::remove_dir_all(d).ok();
    }
    #[test]
    fn auto_answers_only_questions() {
        let q = |opts: &[&str]| Request::new("question", "AskUserQuestion", serde_json::json!({"questions": [
            {"question": "Which?", "options": opts.iter().map(|l| serde_json::json!({"label": l})).collect::<Vec<_>>(), "multiSelect": false}]}));
        let ask = q(&["Red", "Blue (Recommended)"]);
        assert_eq!(auto_answer("first", &ask).unwrap()["updatedInput"]["answers"]["Which?"], "Red");
        assert_eq!(auto_answer("recommended", &ask).unwrap()["updatedInput"]["answers"]["Which?"], "Blue (Recommended)");
        // the question itself stays in the answer, as a card's answer has it
        assert_eq!(auto_answer("first", &ask).unwrap()["updatedInput"]["questions"], ask.input["questions"]);
        let decide = auto_answer("decide", &ask).unwrap();
        assert_eq!(decide["behavior"], "deny");
        assert!(decide["message"].as_str().unwrap().contains("Decide this yourself"));
        // nothing marked, or nothing to pick from: the agent decides
        assert_eq!(auto_answer("recommended", &q(&["Red", "Blue"])).unwrap()["behavior"], "deny");
        assert_eq!(auto_answer("first", &q(&[])).unwrap()["behavior"], "deny");
        // a tool's permission card is never answered, and neither is anything in an unknown mode
        assert!(auto_answer("first", &Request::new("tool", "Bash", serde_json::json!({"command": "ls"}))).is_none());
        assert!(auto_answer("", &ask).is_none());
        assert!(auto_answer("always", &ask).is_none());
    }
}
