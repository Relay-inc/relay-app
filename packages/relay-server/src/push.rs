//! The phones' UnifiedPush endpoints (the app registers with a distributor such as ntfy and sends us the URL it got):
//! one file per device, `push/<ns>/<device fingerprint>.json`, kept apart from the laptop's profile. A permission card
//! or a finished turn is POSTed to every endpoint of the device's namespace as a small JSON (the phone's app makes
//! the notification itself, so ntfy shows nothing of its own).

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

/// What the endpoint receives. `key` is the conversation's key without the device's namespace.
pub fn body(text: &str, key: &str) -> String { json!({"text": text, "key": key}).to_string() }

/// Whether the push service says the endpoint is gone for good (404, 410). 507 is "no subscriber yet": kept.
pub fn gone(status: u32) -> bool { status == 404 || status == 410 }

/// POST to an endpoint with curl; the HTTP status, 0 when curl got none.
pub fn send(url: &str, body: &str) -> u32 {
    let out = crate::cmd("curl").args(["-sS", "-m", "10", "-o", "/dev/null", "-w", "%{http_code}", "-H", "Content-Type: application/json", "-d", body, url])
        .stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
    out.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()).unwrap_or(0)
}

/// Notify every endpoint of a namespace but those of the devices in `skip` (they follow the conversation now),
/// dropping the ones that are gone.
pub fn notify(data: &Path, ns: &str, text: &str, key: &str, skip: &[String]) {
    let body = body(text, key);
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
        let v: Value = serde_json::from_str(&body("Claude finished on box", "c:1")).unwrap();
        assert_eq!(v, json!({"text": "Claude finished on box", "key": "c:1"}));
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
            notify(&d, "ns", "Claude finished on box", "c:1", &[]);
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
        notify(&d, "ns", "Claude is waiting for your answer on box", "c:1", &["laptop".to_string()]);
        assert!(got.join().unwrap().contains("\"key\":\"c:1\""));
        assert_eq!(all(&d, "ns").len(), 2, "the skipped endpoint is kept");
        fs::remove_dir_all(d).ok();
    }
}
