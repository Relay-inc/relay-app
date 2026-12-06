//! The phones' UnifiedPush endpoints (the app registers with a distributor such as ntfy and sends us the URL it got):
//! one file per device, `push/<ns>/<device fingerprint>.json`, kept apart from the laptop's profile. A permission card
//! or a finished turn is POSTed to every endpoint of the device's namespace as a small JSON (the phone's app makes
//! the notification itself, so ntfy shows nothing of its own). A phone that gave its Web Push keys gets the push sealed
//! for it alone (webpush.rs), and only then with what was said: the conversation's title, the question, the answer.

use agent_core::pending::Request;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::fs;

fn dir(data: &Path, ns: &str) -> PathBuf { data.join("push").join(ns) }

/// Only a web URL: it is handed to curl.
pub fn valid(url: &str) -> bool { url.starts_with("https://") || url.starts_with("http://") }

/// The phone's Web Push keys, decoded: its public key (uncompressed P-256, 65 bytes) and auth secret (16 bytes).
fn decode_keys(p256dh: &str, auth: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let (p, a) = (B64.decode(p256dh).ok()?, B64.decode(auth).ok()?);
    (p.len() == 65 && p[0] == 4 && a.len() == 16).then_some((p, a))
}

/// Store the device's endpoint, with its Web Push keys (base64url) when it gave them; an empty `url` removes it.
pub fn put(data: &Path, ns: &str, fp: &str, url: &str, keys: Option<(&str, &str)>) -> Result<(), String> {
    let file = dir(data, ns).join(format!("{fp}.json"));
    if url.is_empty() { fs::remove_file(&file).ok(); return Ok(()); }
    if !valid(url) { return Err("not a web address".into()); }
    let mut v = json!({"url": url});
    if let Some((p, a)) = keys {
        if decode_keys(p, a).is_none() { return Err("not Web Push keys".into()); }
        v["p256dh"] = json!(p);
        v["auth"] = json!(a);
    }
    crate::write_private(&file, &v.to_string()).map_err(|e| e.to_string())
}

/// A device's endpoint: its fingerprint, URL and Web Push keys (None: it gets the plain, content-free push).
#[derive(Debug, PartialEq)]
pub struct Endpoint { pub fp: String, pub url: String, pub keys: Option<(Vec<u8>, Vec<u8>)> }

/// The endpoints of a namespace.
pub fn all(data: &Path, ns: &str) -> Vec<Endpoint> {
    fs::read_dir(dir(data, ns)).into_iter().flatten().flatten().filter_map(|e| {
        let fp = e.path().file_stem()?.to_str()?.to_string();
        let v: Value = serde_json::from_str(&fs::read_to_string(e.path()).ok()?).ok()?;
        let url = v["url"].as_str().filter(|u| valid(u))?.to_string();
        let keys = decode_keys(v["p256dh"].as_str().unwrap_or(""), v["auth"].as_str().unwrap_or(""));
        Some(Endpoint { fp, url, keys })
    }).collect()
}

/// What the endpoint receives. `key` is the conversation's key without the device's namespace. A card the phone can
/// answer from the notification adds `kind` ("tool": Allow/Deny, "question": Reply or its options) and `card` (its id),
/// see [`answerable`]. A permission card's text is its [`summary`] (tool and a short command); a question's text never
/// has the question: this goes through the distributor (ntfy), on a private topic.
pub fn body(text: &str, key: &str, card: Option<&Request>) -> String {
    let mut v = json!({"text": text, "key": key});
    if let Some(c) = card.filter(|c| c.kind == "tool") { v["text"] = json!(summary(c)); }
    if let Some((c, kind, options)) = card.and_then(|c| answerable(c).map(|(k, o)| (c, k, o))) {
        v["kind"] = json!(kind);
        v["card"] = json!(c.id);
        if !options.is_empty() { v["options"] = json!(options); }
    }
    v.to_string()
}

/// The longest text of what was said that a sealed push carries, in characters (one push is one 4 KB record).
const SAID_MAX: usize = 1200;

fn cut(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max).collect::<String>().trim_end()) }
}

/// The sealed push: [`body`] and what was said, for a phone whose keys seal it. `title`: the conversation's; `said`: the
/// answer that ended the turn; a question's text comes from its card (the first question).
pub fn private_body(text: &str, key: &str, card: Option<&Request>, title: Option<&str>, said: Option<&str>) -> String {
    let mut v: Value = serde_json::from_str(&body(text, key, card)).expect("json");
    if let Some(t) = title.filter(|t| !t.trim().is_empty()) { v["title"] = json!(cut(t, 80)); }
    if let Some(s) = said.filter(|s| !s.trim().is_empty()) { v["said"] = json!(cut(s, SAID_MAX)); }
    if let Some(q) = card.filter(|c| c.kind == "question").and_then(|c| c.input["questions"][0]["question"].as_str()) {
        v["question"] = json!(cut(q, SAID_MAX));
    }
    v.to_string()
}

/// The longest command or path a push shows, in characters.
const TARGET_MAX: usize = 60;

/// What a permission card asks, for its notification: the tool and a short command or target, "Bash: git push origin
/// main" or "Edit: src/a.php", cut with an ellipsis; the tool alone when its input has none.
pub fn summary(card: &Request) -> String {
    let target = ["command", "file_path", "path", "url", "pattern"].iter().filter_map(|k| card.input[k].as_str())
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).find(|t| !t.is_empty());
    match target {
        None => card.tool_name.clone(),
        Some(t) if t.chars().count() > TARGET_MAX => format!("{}: {}…", card.tool_name, t.chars().take(TARGET_MAX).collect::<String>().trim_end()),
        Some(t) => format!("{}: {t}", card.tool_name),
    }
}

/// The longest option label that goes into a push: a button's worth.
const OPTION_MAX: usize = 24;

/// How a card is answered from a notification: its kind and, for a question, the 2-3 short options that become the
/// buttons (else a free reply). A card with several questions is left to the app.
fn answerable(card: &Request) -> Option<(&'static str, Vec<String>)> {
    match card.kind.as_str() {
        "tool" => Some(("tool", vec![])),
        "question" => {
            let qs = card.input["questions"].as_array().filter(|q| q.len() == 1)?;
            let opts: Vec<String> = qs[0]["options"].as_array().into_iter().flatten().filter_map(|o| o["label"].as_str()).map(String::from).collect();
            let fit = qs[0]["multiSelect"] != true && (2..=3).contains(&opts.len()) && opts.iter().all(|o| !o.is_empty() && o.chars().count() <= OPTION_MAX);
            Some(("question", if fit { opts } else { vec![] }))
        }
        _ => None,
    }
}

/// Whether the push service says the endpoint is gone for good (404, 410). 507 is "no subscriber yet": kept.
pub fn gone(status: u32) -> bool { status == 404 || status == 410 }

/// POST to an endpoint with curl, the body on its stdin (a sealed one is bytes); the HTTP status, 0 when curl got none.
pub fn send(url: &str, body: &[u8], sealed: bool) -> u32 {
    use std::io::Write;
    use std::process::Stdio;
    let kind = if sealed { "Content-Type: application/octet-stream" } else { "Content-Type: application/json" };
    let mut args = vec!["-sS", "-m", "10", "-o", "/dev/null", "-w", "%{http_code}", "-H", kind, "--data-binary", "@-"];
    if sealed { args.extend(["-H", "Content-Encoding: aes128gcm", "-H", "TTL: 86400"]); }
    let Ok(mut child) = crate::cmd("curl").args(&args).arg(url).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return 0 };
    if let Some(mut stdin) = child.stdin.take() { stdin.write_all(body).ok(); }
    child.wait_with_output().ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()).unwrap_or(0)
}

/// Notify every endpoint of a namespace but those of the devices in `skip` (they follow the conversation now),
/// dropping the ones that are gone. `card`: the permission card or question that waits, when there is one; `title` and
/// `said` go only to a phone whose keys seal the push.
pub fn notify(data: &Path, ns: &str, text: &str, key: &str, card: Option<&Request>, title: Option<&str>, said: Option<&str>, skip: &[String]) {
    let plain = body(text, key, card);
    let private = private_body(text, key, card, title, said);
    for Endpoint { fp, url, keys } in all(data, ns).into_iter().filter(|e| !skip.contains(&e.fp)) {
        // a phone with keys never gets the plain body: sealing fails only on a bad key, which `put` refused
        let status = match &keys {
            Some((p, a)) => match crate::webpush::encrypt(p, a, private.as_bytes()) {
                Ok(sealed) => send(&url, &sealed, true),
                Err(e) => { eprintln!("relay-server: a push could not be sealed: {e}"); continue }
            },
            None => send(&url, plain.as_bytes(), false),
        };
        if gone(status) { put(data, ns, &fp, "", None).ok(); eprintln!("relay-server: dropped a gone push endpoint ({status})"); }
        else if !(200..300).contains(&status) && status != 507 { eprintln!("relay-server: a push to a device failed ({status})"); }
    }
}

/// A revoked device's endpoint goes with it (a laptop's own namespace goes whole).
pub fn forget(data: &Path, ns: &str, fp: &str, linked: bool) {
    if linked { put(data, ns, fp, "", None).ok(); } else { fs::remove_dir_all(dir(data, ns)).ok(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    // a phone's keys (RFC 8291 Appendix A's user agent)
    const UA_PUB: &str = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
    const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";

    fn tmp(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("relay-push-{n}-{}", std::process::id())); fs::remove_dir_all(&d).ok(); d }

    #[test]
    fn endpoints_are_stored_per_device_and_removed_when_empty() {
        let d = tmp("store");
        put(&d, "ns", "aa", "https://up.example/abc", None).unwrap();
        put(&d, "ns", "bb", "http://up.example/def", Some((UA_PUB, AUTH))).unwrap();
        assert!(put(&d, "ns", "cc", "ftp://x", None).is_err());
        assert!(put(&d, "ns", "cc", "https://up.example/x", Some(("bad", AUTH))).is_err(), "keys are checked");
        let mut v = all(&d, "ns");
        v.sort_by(|a, b| a.fp.cmp(&b.fp));
        assert_eq!(v, [
            Endpoint { fp: "aa".into(), url: "https://up.example/abc".into(), keys: None },
            Endpoint { fp: "bb".into(), url: "http://up.example/def".into(), keys: decode_keys(UA_PUB, AUTH) },
        ]);
        put(&d, "ns", "aa", "", None).unwrap();
        assert_eq!(all(&d, "ns").len(), 1);
        assert!(all(&d, "other").is_empty());
        fs::remove_dir_all(d).ok();
    }

    #[test]
    fn the_body_has_text_and_key_only() {
        let v: Value = serde_json::from_str(&body("Claude finished on box", "c:1", None)).unwrap();
        assert_eq!(v, json!({"text": "Claude finished on box", "key": "c:1"}));
    }

    fn card(kind: &str, input: Value) -> Request {
        let mut r = Request::new(kind, if kind == "tool" { "Bash" } else { "AskUserQuestion" }, input);
        r.id = "abc123abc123".into();
        r
    }
    fn pushed(c: &Request) -> Value { serde_json::from_str(&body("t", "c:1", Some(c))).unwrap() }
    fn ask(options: Value, multi: bool) -> Value { json!({"questions": [{"question": "Which?", "multiSelect": multi, "options": options}]}) }

    #[test]
    fn a_permission_card_shows_its_tool_and_command() {
        let v = pushed(&card("tool", json!({"command": "git push origin fix/portal-redirect"})));
        assert_eq!(v, json!({"text": "Bash: git push origin fix/portal-redirect", "key": "c:1", "kind": "tool", "card": "abc123abc123"}));
    }

    #[test]
    fn a_long_command_is_cut_and_a_tool_without_one_shows_its_name() {
        let long = format!("echo {}\nnext", "x".repeat(100));
        let t = summary(&card("tool", json!({"command": long})));
        assert_eq!(t.chars().count(), "Bash: ".len() + TARGET_MAX + 1);
        assert!(t.starts_with("Bash: echo xxx") && t.ends_with('…') && !t.contains('\n'), "{t}");
        assert_eq!(summary(&card("tool", json!({"file_path": "src/CartTotals.php"}))), "Bash: src/CartTotals.php");
        assert_eq!(summary(&card("tool", json!({"x": 1}))), "Bash");
        assert_eq!(summary(&card("tool", json!({"command": "  "}))), "Bash");
    }

    #[test]
    fn a_question_adds_short_options_only_when_they_fit_buttons() {
        let opt = |l: &str| json!({"label": l, "description": "long text that stays home"});
        let v = pushed(&card("question", ask(json!([opt("Red"), opt("Blue")]), false)));
        assert_eq!(v, json!({"text": "t", "key": "c:1", "kind": "question", "card": "abc123abc123", "options": ["Red", "Blue"]}));
        // one, four, a long label or a multi-select: a reply instead of buttons
        for o in [ask(json!([opt("Red")]), false), ask(json!([opt("a"), opt("b"), opt("c"), opt("d")]), false),
                  ask(json!([opt("Red"), opt("a label far too long for a button")]), false), ask(json!([opt("Red"), opt("Blue")]), true)] {
            let v = pushed(&card("question", o));
            assert_eq!((v["kind"].as_str(), v.get("options")), (Some("question"), None), "{v}");
        }
    }

    #[test]
    fn a_card_with_several_questions_is_left_to_the_app() {
        let two = json!({"questions": [{"question": "A?", "options": []}, {"question": "B?", "options": []}]});
        assert_eq!(pushed(&card("question", two)), json!({"text": "t", "key": "c:1"}));
    }

    /// A one-shot server answering `status`; returns its URL and the request it got.
    fn answer(status: u32) -> (String, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/up", l.local_addr().unwrap());
        (url, std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap();
            write!(s, "HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            String::from_utf8_lossy(&buf[..n]).into()
        }))
    }

    #[test]
    fn a_gone_endpoint_is_dropped_and_a_missing_subscriber_is_kept() {
        for (status, kept) in [(410, false), (404, false), (507, true), (201, true)] {
            let d = tmp(&format!("drop{status}"));
            let (url, got) = answer(status);
            put(&d, "ns", "aa", &url, None).unwrap();
            notify(&d, "ns", "Claude finished on box", "c:1", None, None, None, &[]);
            let req = got.join().unwrap();
            assert!(req.contains("\"key\":\"c:1\""), "{req}");
            assert_eq!(all(&d, "ns").len(), kept as usize, "status {status}");
            fs::remove_dir_all(d).ok();
        }
    }

    #[test]
    fn a_device_that_follows_gets_no_push_the_others_do() {
        let d = tmp("skip");
        let (url, got) = answer(201);
        put(&d, "ns", "phone", &url, None).unwrap();
        put(&d, "ns", "laptop", "http://127.0.0.1:9/never", None).unwrap();
        notify(&d, "ns", "Claude is waiting for your answer on box", "c:1", None, None, None, &["laptop".to_string()]);
        assert!(got.join().unwrap().contains("\"key\":\"c:1\""));
        assert_eq!(all(&d, "ns").len(), 2, "the skipped endpoint is kept");
        fs::remove_dir_all(d).ok();
    }

    #[test]
    fn what_was_said_goes_only_into_the_sealed_body() {
        let q = card("question", ask(json!([]), false));
        let v: Value = serde_json::from_str(&private_body("t", "c:1", Some(&q), Some("Invoice export"), None)).unwrap();
        assert_eq!((v["title"].as_str(), v["question"].as_str(), v.get("said")), (Some("Invoice export"), Some("Which?"), None));
        let long = "word ".repeat(400);
        let v: Value = serde_json::from_str(&private_body("Claude finished", "c:1", None, None, Some(&long))).unwrap();
        assert!(v["said"].as_str().unwrap().chars().count() <= SAID_MAX + 1);
        assert!(!body("t", "c:1", Some(&q)).contains("Which?"), "the plain body never has the question");
    }

    #[test]
    fn a_phone_with_keys_gets_ciphertext() {
        let d = tmp("sealed");
        let (url, got) = answer(201);
        put(&d, "ns", "phone", &url, Some((UA_PUB, AUTH))).unwrap();
        notify(&d, "ns", "Claude finished on box", "c:1", None, Some("Secret plan"), Some("the answer"), &[]);
        let req = got.join().unwrap();
        assert!(req.contains("Content-Encoding: aes128gcm"), "{req}");
        assert!(!req.contains("Secret plan") && !req.contains("c:1"), "nothing readable on the wire");
        fs::remove_dir_all(d).ok();
    }
}
