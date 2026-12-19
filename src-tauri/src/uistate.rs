// ui-state.json is shared by every Relay on this machine (the installed app, a development build next to it, a second
// start). Each keeps it in memory and writes a key whole, so one that never heard of another's change would put its
// older copy back. This follows the file: a key another process changed reaches the windows here as the same
// `ui-state` event they send each other (src/infrastructure/storage.ts), and the stores that watch it take it over.
use notify::{RecursiveMode, Watcher};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex, MutexGuard};
use std::time::Duration;

type State = Map<String, Value>;
/// The file as this process last read or wrote it (None until `follow`), and the lock on changing the file: one
/// change at a time, so two windows never undo each other's keys.
static SEEN: Mutex<Option<State>> = Mutex::new(None);
pub fn lock() -> MutexGuard<'static, Option<State>> { SEEN.lock().unwrap_or_else(|e| e.into_inner()) }

/// The conversation records (`chats`) a new value leaves out of the old one, for ui-state.log: a long list is a stale
/// copy written back, the way conversations lose their record and come back at the next start.
pub fn dropped(key: &str, old: Option<&Value>, new: &str) -> Vec<String> {
    let parse = |s: &str| serde_json::from_str::<State>(s).ok();
    if key != "chats" { return vec![]; }
    let (Some(old), Some(new)) = (old.and_then(Value::as_str).and_then(parse), parse(new)) else { return vec![] };
    old.keys().filter(|k| !new.contains_key(*k)).cloned().collect()
}

/// One key of the file: read, change, write whole. The `chats` records the write dropped (`dropped`).
pub fn set(file: &Path, key: String, value: String) -> Result<Vec<String>, String> {
    let mut seen = lock();
    // a file that is there but cannot be read is not written over with this one key: that would drop every other one
    let mut state: State = match std::fs::read_to_string(file) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("ui-state.json unreadable, not written: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => State::new(),
        Err(e) => return Err(format!("ui-state.json unreadable, not written: {e}")),
    };
    let gone = dropped(&key, state.get(&key), &value);
    state.insert(key.clone(), Value::String(value.clone()));
    relay_remote::sync::write_atomic(file, serde_json::to_string(&state).unwrap().as_bytes(), None).map_err(|e| e.to_string())?;
    // only this key is ours: what another process changed in the meantime is still for the follower to tell
    if let Some(seen) = seen.as_mut() { seen.insert(key, Value::String(value)); }
    Ok(gone)
}

/// The keys of `file` this process has not seen with that value.
fn outside(seen: &State, file: &State) -> Vec<(String, String)> {
    file.iter().filter(|(key, value)| seen.get(*key) != Some(value)).filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string()))).collect()
}

/// Watch `file` on a thread of its own and `tell` each key another process changed, with its new value and the `chats`
/// records it dropped.
pub fn follow(file: PathBuf, tell: impl Fn(String, String, Vec<String>) + Send + 'static) {
    *lock() = Some(crate::util::read_json(&file));
    std::thread::spawn(move || {
        let (tx, rx) = mpsc::channel();
        let name = file.file_name().map(|n| n.to_os_string());
        // the folder, not the file: an atomic write replaces the file, and a watch on it would end there
        let mut watcher = match notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            if e.is_ok_and(|e| e.paths.iter().any(|p| p.file_name() == name.as_deref())) { tx.send(()).ok(); }
        }) {
            Ok(w) => w,
            Err(e) => return eprintln!("ui-state: {e}"),
        };
        let Some(dir) = file.parent() else { return };
        if let Err(e) = watcher.watch(dir, RecursiveMode::NonRecursive) { return eprintln!("ui-state: {e}"); }
        while rx.recv().is_ok() {
            while rx.recv_timeout(Duration::from_millis(100)).is_ok() {} // one write is several events
            let changed = {
                let mut seen = lock();
                let now: State = crate::util::read_json(&file);
                if now.is_empty() { continue; } // gone or unreadable: nothing to take over
                let old = seen.take().unwrap_or_default();
                let changed: Vec<_> = outside(&old, &now).into_iter().map(|(key, value)| { let gone = dropped(&key, old.get(&key), &value); (key, value, gone) }).collect();
                *seen = Some(now);
                changed
            };
            for (key, value, gone) in changed { tell(key, value, gone); }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dropped_lists_the_chats_records_a_write_leaves_out() {
        let old = Value::String(r#"{"c:a":{},"c:b":{},"c:c":{}}"#.into());
        assert_eq!(dropped("chats", Some(&old), r#"{"c:a":{},"c:d":{}}"#), vec!["c:b", "c:c"]);
        assert!(dropped("chats", Some(&old), r#"{"c:a":{},"c:b":{},"c:c":{},"c:d":{}}"#).is_empty());
        assert!(dropped("sel", Some(&old), "{}").is_empty());
        assert!(dropped("chats", None, "{}").is_empty());
    }
    #[test]
    fn an_unreadable_file_is_not_written_over_with_one_key() {
        let dir = std::env::temp_dir().join(format!("relay-uistate-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ui-state.json");
        std::fs::write(&file, r#"{"chats":"{}","sel":"a""#).unwrap(); // cut off
        assert!(set(&file, "sel".into(), "b".into()).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"chats":"{}","sel":"a""#);
        std::fs::remove_file(&file).unwrap();
        set(&file, "sel".into(), "b".into()).unwrap(); // no file yet: written
        assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"sel":"b"}"#);
        std::fs::remove_dir_all(dir).ok();
    }
    #[test]
    fn another_process_change_is_told_and_our_own_is_not() {
        let dir = std::env::temp_dir().join(format!("relay-uistate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.canonicalize().unwrap().join("ui-state.json");
        std::fs::write(&file, r#"{"chats":"old","sel":"a"}"#).unwrap();
        let (tx, rx) = mpsc::channel();
        follow(file.clone(), move |key, value, _| { tx.send((key, value)).ok(); });
        std::thread::sleep(Duration::from_millis(500)); // the watcher is up
        set(&file, "sel".into(), "b".into()).unwrap(); // ours
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_err());
        // another Relay: it read the file, changed `chats` and wrote it whole
        relay_remote::sync::write_atomic(&file, br#"{"chats":"new","sel":"b"}"#, None).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), ("chats".to_string(), "new".to_string()));
        assert!(rx.recv_timeout(Duration::from_secs(1)).is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
