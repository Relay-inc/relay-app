//! The phones' UnifiedPush endpoints (the app registers with a distributor such as ntfy and sends us the URL it got):
//! one file per device, `push/<ns>/<device fingerprint>.json`, kept apart from the laptop's profile. A permission card
//! or a finished turn is POSTed to every endpoint of the device's namespace as a small JSON (the phone's app makes
//! the notification itself, so ntfy shows nothing of its own). A phone that gave its Web Push keys gets the push sealed
//! for it alone (webpush.rs), and only then with what was said: the conversation's title, the question, the answer.

use agent_core::notice::{body, private_body};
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

/// Run a push after the ones before it, on the one thread that sends them: the caller reads an agent's lines, and a push
/// service that hangs (10 s an endpoint) would hold those up for every device that follows.
// ponytail: one thread for every device, one each when a slow push service holds up the others' notifications
pub fn queue(job: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    static QUEUE: std::sync::OnceLock<std::sync::mpsc::Sender<Job>> = std::sync::OnceLock::new();
    QUEUE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::spawn(move || for job in rx { std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).ok(); });
        tx
    }).send(Box::new(job)).ok();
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

    #[test]
    fn pushes_wait_for_each_other_and_not_the_caller() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let (a, b) = (tx.clone(), tx);
        queue(move || { wait.recv().unwrap(); a.send(1).unwrap(); });
        queue(|| panic!("a push that fails"));
        queue(move || b.send(2).unwrap());
        assert!(rx.try_recv().is_err(), "queued, the caller goes on");
        go.send(()).unwrap();
        assert_eq!([rx.recv().unwrap(), rx.recv().unwrap()], [1, 2]);
    }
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
