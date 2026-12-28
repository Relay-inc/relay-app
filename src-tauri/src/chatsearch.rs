//! Full-text search over what was said in the conversations of this Mac: an SQLite FTS5 index of the user's messages and
//! the agents' answers (no tool calls, output or thinking), one row per message. Each search first reads what the
//! transcripts gained since the last one, so only the first search reads them whole.
use crate::related::{fts, hit_line, terms};
use agent_core::Event;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Mutex;

/// A conversation: its key and its agent's session id.
pub type Session = (String, String);
/// The events of the nth session from an offset, and the offset to go on from (`AgentProvider::history`).
pub type Read<'a> = &'a dyn Fn(usize, u64) -> (Vec<Event>, u64);

// one search or update at a time: two would read the same transcripts
static ONE: Mutex<()> = Mutex::new(());

fn open(dir: &Path) -> Result<Connection, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let c = Connection::open(dir.join("conversations.db")).map_err(|e| e.to_string())?;
    c.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS said USING fts5(key UNINDEXED, body, tokenize = 'unicode61 remove_diacritics 2');
         CREATE TABLE IF NOT EXISTS upto (key TEXT PRIMARY KEY, sid TEXT, at INTEGER);",
    ).map_err(|e| e.to_string())?;
    Ok(c)
}

fn drop_key(c: &Connection, key: &str) -> rusqlite::Result<()> {
    c.execute("DELETE FROM said WHERE key = ?1", [key])?;
    c.execute("DELETE FROM upto WHERE key = ?1", [key])?;
    Ok(())
}

fn sync(c: &mut Connection, sessions: &[Session], read: Read) -> rusqlite::Result<()> {
    let mut known: HashMap<String, (String, i64)> = c.prepare("SELECT key, sid, at FROM upto")?
        .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?.collect::<rusqlite::Result<_>>()?;
    for (i, (key, sid)) in sessions.iter().enumerate() {
        let old = known.remove(key);
        let from = old.as_ref().filter(|(s, _)| s == sid).map_or(0, |(_, at)| *at as u64);
        let (mut events, mut end) = read(i, from);
        // another session, or a transcript that is gone or was written again: what was read of it no longer counts
        let again = old.as_ref().is_some_and(|(s, _)| s != sid) || end < from;
        if end < from { (events, end) = read(i, 0); }
        if !again && end == from { continue; }
        let tx = c.transaction()?;
        if again { drop_key(&tx, key)?; }
        for e in events {
            if let Event::User { text: body, .. } | Event::Text { text: body, .. } = e {
                if !body.trim().is_empty() { tx.execute("INSERT INTO said (key, body) VALUES (?1, ?2)", params![key, body])?; }
            }
        }
        tx.execute("INSERT OR REPLACE INTO upto (key, sid, at) VALUES (?1, ?2, ?3)", params![key, sid, end as i64])?;
        tx.commit()?;
    }
    for gone in known.keys() { drop_key(c, gone)?; }
    Ok(())
}

/// The conversations of `keys` in which one message has every word of `query` (each the start of a word), best first:
/// `{key, before, hit, after}`, the line of that message around the words. A query without a word only brings the index
/// up to date.
pub fn search(dir: &Path, sessions: &[Session], read: Read, query: &str, keys: &[String], limit: usize) -> Result<Vec<Value>, String> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = open(dir)?;
    sync(&mut c, sessions, read).map_err(|e| e.to_string())?;
    let words = terms(query);
    if words.is_empty() { return Ok(vec![]); }
    found(&c, &words, keys, limit).map_err(|e| e.to_string())
}
fn found(c: &Connection, words: &[String], keys: &[String], limit: usize) -> rusqlite::Result<Vec<Value>> {
    let mut wanted: HashSet<&str> = keys.iter().map(String::as_str).collect();
    let mut st = c.prepare("SELECT key, body FROM said WHERE said MATCH ?1 ORDER BY rank")?;
    let mut rows = st.query([fts("body", words)])?;
    let mut out = vec![];
    while let Some(r) = rows.next()? {
        if out.len() == limit || wanted.is_empty() { break; }
        let key: String = r.get(0)?;
        if !wanted.remove(key.as_str()) { continue; }
        let (_, before, hit, after) = hit_line(&r.get::<_, String>(1)?, words).unwrap_or_default();
        out.push(json!({"key": key, "before": before, "hit": hit, "after": after}));
    }
    Ok(out)
}

/// A deleted conversation leaves the index at once, not with the next search.
pub fn forget(dir: &Path, key: &str) -> Result<(), String> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    drop_key(&open(dir)?, key).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn user(text: &str) -> Event { Event::User { text: text.into(), images: vec![] } }
    fn agent(text: &str) -> Event { Event::Text { text: text.into(), delta: false } }
    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("relay-chatsearch-{name}-{}", std::process::id()));
        fs::remove_dir_all(&d).ok();
        d
    }

    /// Transcripts in memory, one event per offset.
    struct Mac { dir: std::path::PathBuf, sessions: Vec<Session>, said: RefCell<Vec<Vec<Event>>>, reads: RefCell<Vec<(usize, u64)>> }
    impl Mac {
        fn find(&self, query: &str) -> Vec<(String, String)> {
            let keys: Vec<String> = self.sessions.iter().map(|s| s.0.clone()).collect();
            self.find_in(query, &keys)
        }
        fn find_in(&self, query: &str, keys: &[String]) -> Vec<(String, String)> {
            let read = |i: usize, from: u64| {
                self.reads.borrow_mut().push((i, from));
                let said = &self.said.borrow()[i];
                (said.get(from as usize..).unwrap_or(&[]).to_vec(), said.len() as u64)
            };
            search(&self.dir, &self.sessions, &read, query, keys, 10).unwrap().iter()
                .map(|h| (h["key"].as_str().unwrap().into(), format!("{}[{}]{}", h["before"].as_str().unwrap(), h["hit"].as_str().unwrap(), h["after"].as_str().unwrap()))).collect()
        }
    }
    fn mac(name: &str) -> Mac {
        Mac {
            dir: temp(name),
            sessions: vec![("c:login".into(), "s1".into()), ("c:invoice".into(), "s2".into())],
            said: RefCell::new(vec![
                vec![user("The login form of the orchard shop is broken"), Event::ToolOutput { id: "1".into(), text: "secret tool output".into() }, agent("First line.\nThe café session cookie expired too early.")],
                vec![user("Make the invoice export faster"), agent("Done, the export streams now.")],
            ]),
            reads: RefCell::default(),
        }
    }

    #[test]
    fn finds_what_the_user_and_the_agent_said_not_what_a_tool_printed() {
        let m = mac("said");
        assert_eq!(m.find("orch shop"), [("c:login".into(), "The login form of the [orchard shop] is broken".into())]);
        assert_eq!(m.find("cookie"), [("c:login".into(), "The café session [cookie] expired too early.".into())]);
        assert_eq!(m.find("cafe cookie").len(), 1, "accents do not matter");
        assert!(m.find("secret").is_empty());
        assert!(m.find("orchard cookie").is_empty(), "the words are in two messages");
        assert_eq!(m.find("export").len(), 1, "a conversation is listed once");
        assert!(m.find("export\" OR \"login").is_empty() && m.find("\"*(").is_empty(), "FTS5's own syntax is not read");
        assert!(m.find_in("orchard", &["c:invoice".into()]).is_empty(), "only among the keys asked for");
        fs::remove_dir_all(&m.dir).ok();
    }

    #[test]
    fn reads_only_what_was_added_and_forgets_what_is_gone() {
        let mut m = mac("sync");
        m.find("");
        m.said.borrow_mut()[1].push(user("Also as a spreadsheet"));
        m.reads.borrow_mut().clear();
        assert_eq!(m.find("spreadsheet").len(), 1);
        assert_eq!(*m.reads.borrow(), [(0, 3), (1, 2)]);
        assert_eq!(m.find("invoice").len(), 1);

        // the agent cleaned the transcript up, or it was written again and is shorter
        m.said.borrow_mut()[1] = vec![user("Something else")];
        assert!(m.find("invoice").is_empty());
        assert_eq!(m.find("something").len(), 1);
        // the same conversation went on in another session
        m.sessions[1].1 = "s3".into();
        m.said.borrow_mut()[1] = vec![user("A fresh start")];
        assert!(m.find("something").is_empty());
        assert_eq!(m.find("fresh").len(), 1);
        // it is no longer on this Mac
        let all = ["c:login".to_string(), "c:invoice".to_string()];
        m.sessions.pop();
        assert!(m.find_in("fresh", &all).is_empty());

        let left = || open(&m.dir).unwrap().query_row("SELECT count(*) FROM said", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(left(), 2);
        forget(&m.dir, "c:login").unwrap();
        assert_eq!(left(), 0);
        fs::remove_dir_all(&m.dir).ok();
    }
    /// cargo test real_conversations -- --ignored --nocapture: this Mac's own, index in a temp folder
    #[test]
    #[ignore]
    fn real_conversations() {
        let home = std::env::var("HOME").unwrap();
        let file = format!("{home}/Library/Application Support/be.laurentmeersman.relay/sessions.json");
        let all: HashMap<String, Value> = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        let sessions: Vec<Session> = all.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str().or(v["sid"].as_str())?.to_string()))).collect();
        let keys: Vec<String> = sessions.iter().map(|s| s.0.clone()).collect();
        let vault = std::env::var("RELAY_VAULT").unwrap_or(format!("{home}/vault"));
        let grants = agent_core::Grants::default();
        let (opts, pending) = (json!({}), Path::new("/nonexistent").to_path_buf());
        let claude = crate::agents::get("claude").unwrap();
        let env = agent_core::Env { home: &home, vault: &vault, path: "", bin: "", pending: &pending, grants: &grants, opts: &opts };
        let read = |i: usize, from: u64| claude.history(&env, &sessions[i].1, from);
        let dir = temp("real");
        for query in ["", "", "the", "worktree conversation", "browser"] {
            let t = std::time::Instant::now();
            let n = search(&dir, &sessions, &read, query, &keys, 100).unwrap().len();
            println!("{query:?}: {n} in {:?}", t.elapsed());
        }
        println!("{} KB", fs::metadata(dir.join("conversations.db")).unwrap().len() / 1024);
        fs::remove_dir_all(&dir).ok();
    }
}
