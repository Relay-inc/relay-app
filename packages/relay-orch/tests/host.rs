//! The orchestrator without the app: a host that only writes down what it is asked, as relay-server's would run it.

use relay_orch::{Destination, Handle, Host, Origin, OriginKind, Shared, COORD};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::Duration;

struct Fake { root: PathBuf, lock: Mutex<()>, busy: Mutex<Vec<String>>, turns: Mutex<Vec<(String, String, bool)>>, replies: Mutex<mpsc::Sender<Value>> }
impl Host for Fake {
    fn data(&self) -> PathBuf { self.root.clone() }
    fn lock(&self) -> MutexGuard<'_, ()> { self.lock.lock().unwrap() }
    fn settings(&self) -> Value { json!({"agents": {"default": "claude", "providers": {"claude": {"on": true}}}}) }
    fn vault(&self) -> Result<String, String> { Ok(self.root.join("vault").to_string_lossy().into_owned()) }
    fn shared(&self, _: &str) -> Shared { Shared { files: vec![], dirs: vec![] } }
    fn repo_projects(&self, _: &str) -> HashMap<String, String> { HashMap::new() }
    fn path(&self) -> String { std::env::var("PATH").unwrap_or_default() }
    fn emit(&self, _: Value) {}
    fn provider(&self, _: &str, asked: &str) -> &'static dyn agent_core::AgentProvider { agent_registry::get_or_first(Some(asked)) }
    fn processes(&self) -> Vec<(String, bool)> { self.busy.lock().unwrap().iter().map(|k| (k.clone(), true)).collect() }
    fn process_tainted(&self, _: &str) -> bool { false }
    fn turn(&self, key: &str, _: &str, _: &str, taint: bool, text: &str) -> Result<bool, String> {
        let mut busy = self.busy.lock().unwrap();
        if busy.iter().any(|k| k == key) { return Ok(false); }
        busy.push(key.into());
        self.turns.lock().unwrap().push((key.into(), text.into(), taint));
        Ok(true)
    }
    fn kill(&self, key: &str) { self.busy.lock().unwrap().retain(|k| k != key); }
    fn forget_session(&self, _: &str) {}
    fn reply(&self, _: &str, _: u32, _: &Value, reply: Value) { self.replies.lock().unwrap().send(reply).unwrap(); }
    fn confirm(&self, _: &str, _: u32, _: &str, _: &Value) -> Result<(), String> { Err("nobody to ask".into()) }
    fn board(&self, _: &str, _: &str, _: &Value) -> Result<String, String> { Err("no board".into()) }
    fn post_answer(&self, _: &Value, _: &str) {}
    fn turn_over(&self, _: &Value) {}
    fn gh(&self, _: &[&str]) -> Result<String, String> { Err("no gh".into()) }
    fn review(&self, _: Option<&str>, _: &str, _: &str, _: &str) -> Result<String, String> { Err("unsupported".into()) }
    fn write(&self, _: Option<&str>, _: &str, _: &str) -> Result<String, String> { Err("no agent".into()) }
}

#[test]
fn workers_run_and_report_without_the_app() {
    let root = std::env::temp_dir().join(format!("relay-orch-host-{}", std::process::id()));
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("vault")).unwrap();
    let (tx, rx) = mpsc::channel();
    let fake = Arc::new(Fake { root: root.clone(), lock: Mutex::new(()), busy: Mutex::default(), turns: Mutex::default(), replies: Mutex::new(tx) });
    let host: Handle = fake.clone();
    let turns = || fake.turns.lock().unwrap().clone();
    // a tool call as the agent makes it, and the text it gets back
    let call = |key: &str, tool: &str, args: Value| {
        relay_orch::control(&host, key, 1, json!("r"), &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}}));
        let r = rx.recv_timeout(Duration::from_secs(10)).expect("an answer")["result"].clone();
        (r["content"][0]["text"].as_str().unwrap_or("").to_string(), r["isError"] == true)
    };
    let state = |key: &str| relay_orch::load(&host).into_iter().find(|w| w.key == key).unwrap().state;

    // a scheduled run: started, its end kept, nobody written to
    let origin = Origin { kind: OriginKind::Schedule, reference: json!("triage") };
    let run = relay_orch::start_routed(&host, "Triage".into(), "Look around".into(), "Acme".into(), None, "claude".into(), None, origin, Destination::Waiting).unwrap();
    assert!(turns()[0].1.contains("A scheduled run of an automation") && turns()[0].1.ends_with("Look around"));
    assert_eq!(state(&run.key), "running");
    assert!(!call(&run.key, "report", json!({"status": "nothing", "summary": "All quiet"})).1);
    assert_eq!((state(&run.key).as_str(), turns().len()), ("done", 1));
    fake.kill(&run.key);

    // the coordinator's worker: its report is the coordinator's next turn, held until the running one ends
    fake.busy.lock().unwrap().push(COORD.into());
    std::thread::sleep(Duration::from_millis(2)); // a worker's key is its start in milliseconds
    let (said, failed) = call(COORD, "dispatch", json!({"title": "Notes", "task": "Tidy the notes", "project": "Acme"}));
    assert!(!failed, "{said}");
    let worker = relay_orch::load(&host).last().unwrap().key.clone();
    let (said, failed) = call(COORD, "dispatch", json!({"title": "More", "task": "The same notes", "project": "Acme"}));
    assert!(failed && said.contains("already working in project Acme"), "{said}");
    assert!(!call(&worker, "report", json!({"status": "done", "summary": "Tidied"})).1);
    assert!(!turns().iter().any(|t| t.0 == COORD), "not into a running turn");
    fake.kill(COORD);
    relay_orch::flush(&host, COORD);
    let last = turns().pop().unwrap();
    assert!(last.0 == COORD && last.1.starts_with("[Relay] Report from worker") && last.1.contains("Tidied"), "{}", last.1);
    std::fs::remove_dir_all(&root).ok();
}
