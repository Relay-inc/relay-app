//! What a phone read of its conversations' transcripts, so opening one again or following it after a pause asks only for
//! what came since. In memory only.

use serde_json::Value;
use std::collections::HashSet;
use std::sync::Mutex;

/// What is kept of all conversations together, as JSON text: the ones read last.
const KEPT: usize = 40 << 20;
/// What may be added to one before it is read whole again: each answer brings its own newest pictures
/// (agent_core::SENT_IMAGES), and only a whole read drops the older ones.
const ADDED: usize = agent_core::SENT_IMAGES;

/// `items`: the events as JSON, without the brackets around them; `added`: the bytes that came after the whole read;
/// `quiet`: the tool calls that are not commands.
struct Kept { key: String, sid: String, next: u64, items: String, added: usize, quiet: HashSet<String> }
/// The last read goes last.
#[derive(Default)]
pub struct Transcripts(Mutex<Vec<Kept>>);

impl Transcripts {
    /// Conversation `key`'s events as a JSON array. `ask` gets them from a session's offset on, None for all of them, as
    /// Client::history_key answers.
    pub fn read(&self, key: &str, ask: impl Fn(Option<(&str, u64)>) -> Result<Value, String>) -> Result<String, String> {
        // taken out while it is read: a second read meanwhile asks for everything instead of adding the same twice
        let mut had = { let mut all = self.all(); all.iter().position(|k| k.key == key).map(|i| all.remove(i)) };
        let mut v = match ask(had.as_ref().map(|k| (k.sid.as_str(), k.next))) {
            Ok(v) => v,
            Err(e) => { if let Some(k) = had { self.keep(k); } return Err(e) }
        };
        // a server from before `from` in its answers does not check whose offset it is
        if had.is_some() && !v["from"].is_u64() { had = None; v = ask(None)?; }
        let had = had.filter(|k| v["from"] == k.next);
        let mut quiet = HashSet::new();
        if let Some(new) = v["items"].as_array_mut() {
            // only a command shows what it printed; a piece that starts between a call and its result cannot tell
            if let Some(k) = &had { new.retain(|e| e["type"] != "tool_output" || !e["id"].as_str().is_some_and(|id| k.quiet.contains(id))); }
            quiet.extend(new.iter().filter(|e| e["type"] == "tool_call" && e["name"] != "Bash").filter_map(|e| e["id"].as_str().map(String::from)));
        }
        let new = v["items"].to_string();
        let new = new.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or("");
        let (items, added) = match had {
            Some(k) => {
                quiet.extend(k.quiet);
                let comma = if k.items.is_empty() || new.is_empty() { "" } else { "," };
                (k.items + comma + new, k.added + new.len())
            }
            None => (new.to_string(), 0),
        };
        let out = format!("[{items}]");
        if let (Some(sid), Some(next), true) = (v["sid"].as_str(), v["next"].as_u64(), added <= ADDED) { self.keep(Kept { key: key.into(), sid: sid.into(), next, items, added, quiet }); }
        Ok(out)
    }
    /// Forget everything (another machine was paired).
    pub fn clear(&self) { self.all().clear(); }
    fn keep(&self, k: Kept) {
        let mut all = self.all();
        all.retain(|o| o.key != k.key);
        all.push(k);
        while all.iter().map(|k| k.items.len()).sum::<usize>() > KEPT { all.remove(0); }
    }
    fn all(&self) -> std::sync::MutexGuard<'_, Vec<Kept>> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    /// A server whose session `sid` has `lines`, an offset being a count of them, and what it was asked.
    struct Server { sid: &'static str, lines: Vec<Value>, asked: RefCell<Vec<Option<u64>>>, old: bool }
    impl Server {
        fn answer(&self, have: Option<(&str, u64)>) -> Result<Value, String> {
            self.asked.borrow_mut().push(have.map(|h| h.1));
            let from = have.filter(|(of, n)| self.old || (*of == self.sid && *n as usize <= self.lines.len())).map_or(0, |h| h.1);
            let (items, next) = (json!(self.lines[from as usize..]), self.lines.len());
            Ok(if self.old { json!({"items": items, "next": next}) } else { json!({"items": items, "next": next, "sid": self.sid, "from": from}) })
        }
    }

    #[test]
    fn a_conversation_read_again_asks_for_what_is_new_and_gives_all_of_it() {
        let kept = Transcripts::default();
        let mut s = Server { sid: "a", lines: vec![], asked: Default::default(), old: false };
        let read = |s: &Server| serde_json::from_str::<Value>(&kept.read("c:1", |have| s.answer(have)).unwrap()).unwrap();
        assert_eq!(read(&s), json!([]));
        for n in [1, 2] { s.lines.push(json!({"type": "text", "text": format!("line, [{n}]")})); assert_eq!(read(&s), json!(s.lines)); }
        assert_eq!(read(&s), json!(s.lines), "nothing new");
        assert_eq!(s.asked.take(), [None, Some(0), Some(1), Some(2)]);
        // a read that fails keeps what there was
        assert_eq!(kept.read("c:1", |_| Err("offline".into())).unwrap_err(), "offline");
        read(&s);
        assert_eq!(s.asked.take(), [Some(2)]);
        // a shorter transcript, another session: whole again
        s.lines.truncate(1);
        assert_eq!(read(&s), json!(s.lines));
        (s.sid, s.lines) = ("b", vec![json!("b1"), json!("b2")]);
        assert_eq!(read(&s), json!(["b1", "b2"]));
        // the server went back to an older version, which would only give the end, then never keeps
        s.old = true;
        s.asked.take();
        assert_eq!(read(&s), json!(["b1", "b2"]));
        assert_eq!(read(&s), json!(["b1", "b2"]));
        assert_eq!(s.asked.take(), [Some(2), None, None]);
    }

    #[test]
    fn a_result_that_comes_later_than_its_call_shows_only_what_a_command_printed() {
        let kept = Transcripts::default();
        let call = |id: &str, name: &str| json!({"type": "tool_call", "id": id, "name": name, "input": {}});
        let out = |id: &str| json!({"type": "tool_output", "id": id, "text": "x"});
        let mut s = Server { sid: "a", lines: vec![call("t1", "Read"), call("t2", "Bash")], asked: Default::default(), old: false };
        kept.read("c:1", |have| s.answer(have)).unwrap();
        s.lines.push(json!({"type": "text", "text": "meanwhile"}));
        kept.read("c:1", |have| s.answer(have)).unwrap();
        s.lines.extend([out("t1"), out("t2")]);
        let all: Value = serde_json::from_str(&kept.read("c:1", |have| s.answer(have)).unwrap()).unwrap();
        assert_eq!(all, json!([s.lines[0], s.lines[1], s.lines[2], out("t2")]));
    }

    #[test]
    fn what_is_kept_has_a_limit() {
        let kept = Transcripts::default();
        let big = |n: usize| json!({"items": ["x".repeat(n)], "next": 1, "sid": "s", "from": 0});
        let had = |key: &str| { let h = std::cell::Cell::new(false); kept.read(key, |have| { h.set(have.is_some()); Ok(json!({"items": [], "next": 1, "sid": "s", "from": have.map_or(0, |h| h.1)})) }).unwrap(); h.get() };
        kept.read("c:1", |_| Ok(big(KEPT / 2))).unwrap();
        kept.read("c:2", |_| Ok(big(KEPT / 2))).unwrap();
        assert!(!had("c:1") && had("c:2"), "the oldest goes");
        kept.read("c:3", |_| Ok(big(KEPT + 1))).unwrap();
        assert!(!had("c:3"));
        // much was added since the whole read: the next one is whole again
        kept.read("c:4", |_| Ok(big(1))).unwrap();
        kept.read("c:4", |_| Ok(json!({"items": ["x".repeat(ADDED)], "next": 2, "sid": "s", "from": 1}))).unwrap();
        assert!(!had("c:4"));
    }
}
