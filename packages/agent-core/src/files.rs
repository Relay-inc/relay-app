//! A conversation's files for a device that does not run its agent (the phone, a Mac whose conversation runs on a work
//! machine): only the files the conversation itself names, read on the machine that holds them. Never a path the
//! request alone names.

use serde_json::Value;

/// The most a file may weigh to go over the wire; a bigger one stays where it is.
pub const MAX: u64 = 25 << 20;
// the markers the app puts around attached paths (src/domain/conversations/files.ts `withFiles`)
const FILES_OPEN: &str = "<relay-files>\n";
const FILES_CLOSE: &str = "\n</relay-files>";

/// Every file a conversation's history (agent events as JSON) names: what Claude sent (SendUserFile), the pages it
/// published as Artifacts, and the paths the user attached to a message.
pub fn of(items: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items.as_array().into_iter().flatten() {
        match item["type"].as_str() {
            Some("sent_files") => out.extend(item["files"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from)),
            Some("artifact") => out.extend(item["artifact"]["path"].as_str().map(String::from)),
            Some("user") => out.extend(attached(item["text"].as_str().unwrap_or(""))),
            _ => {}
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

// the attached paths after a message, the first line inside the markers being the note to the agent
fn attached(text: &str) -> Vec<String> {
    let Some(open) = text.rfind(FILES_OPEN) else { return vec![] };
    let inner = &text[open + FILES_OPEN.len()..];
    // at the very end, where the app puts it: a text the user passes on may hold such a block anywhere else
    let Some(close) = inner.find(FILES_CLOSE).filter(|c| inner[c + FILES_CLOSE.len()..].trim().is_empty()) else { return vec![] };
    inner[..close].lines().skip(1).filter(|l| l.starts_with('/')).map(String::from).collect()
}

/// `path`'s bytes when it is one of the conversation's files (as it resolves on disk, links followed), a file and at
/// most [`MAX`]. Errors the app tells apart: "not found", "too big"; anything else is a refusal.
pub fn read(items: &Value, path: &str) -> Result<Vec<u8>, String> {
    let real = std::fs::canonicalize(path).map_err(|_| "not found")?;
    let listed = of(items).iter().any(|p| std::fs::canonicalize(p).is_ok_and(|p| p == real));
    if !listed { return Err("not a file of this conversation".into()); }
    let meta = std::fs::metadata(&real).map_err(|_| "not found")?;
    if !meta.is_file() { return Err("not a file".into()); }
    if meta.len() > MAX { return Err("too big".into()); }
    std::fs::read(&real).map_err(|e| e.to_string())
}

/// A fetched file kept under `dir` (the app's cache) by its name, in a folder per path so two files of one name stay
/// apart: the local path to show or open it from.
pub fn keep(dir: &std::path::Path, path: &str, bytes: &[u8]) -> Result<std::path::PathBuf, String> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    let name = std::path::Path::new(path).file_name().ok_or("not a file")?;
    let folder = dir.join("conversation-files").join(format!("{:016x}", h.finish()));
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let local = folder.join(name);
    std::fs::write(&local, bytes).map_err(|e| e.to_string())?;
    Ok(local)
}

/// A fetch's error as the app tells them apart: "offline" (the machine that holds the file does not answer), "too
/// big", "not found", else as it came.
pub fn why(e: String) -> String {
    if e.contains("does not answer") || e.contains("no answer") || e.contains("connect") { "offline".into() }
    else if e.contains("too big") || e.contains("too large") { "too big".into() }
    else if e.contains("not found") { "not found".into() }
    else { e }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_files_a_conversation_names_can_be_read() {
        let dir = std::env::temp_dir().join(format!("relay-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (sent, page, mine, other) = (dir.join("chart.png"), dir.join("page.html"), dir.join("in.pdf"), dir.join("secret.txt"));
        for f in [&sent, &page, &mine, &other] { std::fs::write(f, b"x").unwrap(); }
        let p = |f: &std::path::Path| f.to_string_lossy().into_owned();
        let items = json!([
            {"type": "user", "text": format!("look\n\n<relay-files>\nAttached files, read them from these paths:\n{}\n</relay-files>", p(&mine))},
            {"type": "sent_files", "id": "s", "files": [p(&sent)]},
            {"type": "artifact", "id": "a", "artifact": {"url": "u", "path": p(&page)}},
            {"type": "assistant", "text": p(&other)},
        ]);
        assert_eq!(of(&items), vec![p(&mine), p(&sent), p(&page)]);
        for f in [&sent, &page, &mine] { assert_eq!(read(&items, &p(f)).unwrap(), b"x"); }
        // a path only the request (or the assistant's text) names, a step out of the folder, a folder, a missing file
        assert!(read(&items, &p(&other)).is_err());
        assert!(read(&items, &format!("{}/../{}/chart.png", p(&dir), dir.file_name().unwrap().to_string_lossy())).is_ok());
        assert_eq!(read(&items, &p(&dir.join("gone.png"))).unwrap_err(), "not found");
        assert!(read(&json!([{"type": "sent_files", "files": [p(&dir)]}]), &p(&dir)).is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
