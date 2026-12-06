//! The phones' UnifiedPush endpoints (the app registers with a distributor such as ntfy and sends us the URL it got):
//! one file per device, `push/<ns>/<device fingerprint>.json`, kept apart from the laptop's profile. A permission card
//! or a finished turn is POSTed to every endpoint of the device's namespace as a small JSON (the phone's app makes
//! the notification itself, so ntfy shows nothing of its own).

use agent_core::pending::Request;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::fs;

fn dir(data: &Path, ns: &str) -> PathBuf { data.join("push").join(ns) }

/// Only a web URL: it is handed to curl.
pub fn valid(url: &str) -> bool { url.starts_with("https://") || url.starts_with("http://") }

/// Store the device's endpoint; an empty `url` removes it.
pub fn put(data: &Path, ns: &str, fp: &str, url: &str) -> Result<(), String> {
    let file = dir(data, ns).join(format!("{fp}.json"));
    if url.is_empty() { fs::remove_file(&file).ok(); return Ok(()); }
    if !valid(url) { return Err("not a web address".into()); }
    crate::write_private(&file, &json!({"url": url}).to_string()).map_err(|e| e.to_string())
}

/// The endpoints of a namespace: (device fingerprint, url).
pub fn all(data: &Path, ns: &str) -> Vec<(String, String)> {
    fs::read_dir(dir(data, ns)).into_iter().flatten().flatten().filter_map(|e| {
        let fp = e.path().file_stem()?.to_str()?.to_string();
        let v: Value = serde_json::from_str(&fs::read_to_string(e.path()).ok()?).ok()?;
        v["url"].as_str().filter(|u| valid(u)).map(|u| (fp, u.to_string()))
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

/// POST to an endpoint with curl; the HTTP status, 0 when curl got none.
pub fn send(url: &str, body: &str) -> u32 {
    let out = crate::cmd("curl").args(["-sS", "-m", "10", "-o", "/dev/null", "-w", "%{http_code}", "-H", "Content-Type: application/json", "-d", body, url])
        .stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
    out.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()).unwrap_or(0)
}

/// Notify every endpoint of a namespace but those of the devices in `skip` (they follow the conversation now),
/// dropping the ones that are gone. `card`: the permission card or question that waits, when there is one.
pub fn notify(data: &Path, ns: &str, text: &str, key: &str, card: Option<&Request>, skip: &[String]) {
    let body = body(text, key, card);
    for (fp, url) in all(data, ns).into_iter().filter(|(fp, _)| !skip.contains(fp)) {
        let status = send(&url, &body);
        if gone(status) { put(data, ns, &fp, "").ok(); eprintln!("relay-server: dropped a gone push endpoint ({status})"); }
        else if !(200..300).contains(&status) && status != 507 { eprintln!("relay-server: a push to a device failed ({status})"); }
    }
}

/// A revoked device's endpoint goes with it (a laptop's own namespace goes whole).
pub fn forget(data: &Path, ns: &str, fp: &str, linked: bool) {
    if linked { put(data, ns, fp, "").ok(); } else { fs::remove_dir_all(dir(data, ns)).ok(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn tmp(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("relay-push-{n}-{}", std::process::id())); fs::remove_dir_all(&d).ok(); d }

    #[test]
    fn endpoints_are_stored_per_device_and_removed_when_empty() {
        let d = tmp("store");
        put(&d, "ns", "aa", "https://up.example/abc").unwrap();
        put(&d, "ns", "bb", "http://up.example/def").unwrap();
        assert!(put(&d, "ns", "cc", "ftp://x").is_err());
        let mut v = all(&d, "ns");
        v.sort();
        assert_eq!(v, [("aa".to_string(), "https://up.example/abc".to_string()), ("bb".to_string(), "http://up.example/def".to_string())]);
        put(&d, "ns", "aa", "").unwrap();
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
            put(&d, "ns", "aa", &url).unwrap();
            notify(&d, "ns", "Claude finished on box", "c:1", None, &[]);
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
        put(&d, "ns", "phone", &url).unwrap();
        put(&d, "ns", "laptop", "http://127.0.0.1:9/never").unwrap();
        notify(&d, "ns", "Claude is waiting for your answer on box", "c:1", None, &["laptop".to_string()]);
        assert!(got.join().unwrap().contains("\"key\":\"c:1\""));
        assert_eq!(all(&d, "ns").len(), 2, "the skipped endpoint is kept");
        fs::remove_dir_all(d).ok();
    }
}
