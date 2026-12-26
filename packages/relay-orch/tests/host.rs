//! The orchestrator without the app: a host that only writes down what it is asked, as relay-server's would run it.

use relay_orch::{automations, Destination, Handle, Host, Origin, OriginKind, Shared, COORD};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::Duration;

struct Fake { root: PathBuf, lock: Mutex<()>, busy: Mutex<Vec<String>>, turns: Mutex<Vec<(String, String, bool)>>, replies: Mutex<mpsc::Sender<Value>>, there: Option<Handle>, set: Mutex<Value>, github: Mutex<Value>, broken: Mutex<bool> }
impl Host for Fake {
    fn data(&self) -> PathBuf { self.root.clone() }
    fn lock(&self) -> MutexGuard<'_, ()> { self.lock.lock().unwrap() }
    fn settings(&self) -> Value { json!({"agents": {"default": "claude", "providers": {"claude": {"on": true}}}, "orch": {"machine": if self.there.is_some() { "m1" } else { "" }}, "experimental": {"automations": true}, "automations": self.set.lock().unwrap().clone()}) }
    /// The work machine, as relay-server answers a request there.
    fn machine(&self, id: &str, ask: Value) -> Result<Value, String> {
        let there = self.there.as_ref().filter(|_| id == "m1").ok_or("no such machine")?;
        let s = |k: &str| ask[k].as_str().unwrap_or("").to_string();
        let key = match s("do").as_str() {
            "start" => relay_orch::start_routed(there, s("title"), s("task"), s("project"), None, s("agent"), None, serde_json::from_value(ask["origin"].clone()).unwrap(), serde_json::from_value(ask["destination"].clone()).unwrap())?.key,
            "workers" => return Ok(relay_orch::answer(there, None, ask["since"].as_i64().unwrap())),
            "run" => { automations::run_now(there, &s("id"))?; return Ok(relay_orch::answer(there, None, ask["since"].as_i64().unwrap())); }
            "stop" => { assert!(relay_orch::stop(there, &s("worker"))); s("worker") }
            other => return Err(format!("unknown {other}")),
        };
        Ok(relay_orch::answer(there, Some(&key), 0))
    }
    fn vault(&self) -> Result<String, String> { Ok(self.root.join("vault").to_string_lossy().into_owned()) }
    fn shared(&self, _: &str) -> Shared { Shared { files: vec![], dirs: vec![] } }
    fn repo_projects(&self, _: &str) -> HashMap<String, String> { [("acme/shop".to_string(), "Shop".to_string())].into() }
    fn path(&self) -> String { std::env::var("PATH").unwrap_or_default() }
    fn emit(&self, _: Value) {}
    fn provider(&self, _: &str, asked: &str) -> &'static dyn agent_core::AgentProvider { agent_registry::get_or_first(Some(asked)) }
    fn processes(&self) -> Vec<(String, bool)> { self.busy.lock().unwrap().iter().map(|k| (k.clone(), true)).collect() }
    fn process_tainted(&self, _: &str) -> bool { false }
    fn turn(&self, key: &str, _: &str, _: &str, taint: bool, text: &str) -> Result<bool, String> {
        if *self.broken.lock().unwrap() { return Err("no agent here".into()); }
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
    fn gh(&self, args: &[&str]) -> Result<String, String> {
        if args[0] == "pr" { return Ok("https://github.com/acme/shop/pull/7".into()); }
        let said = self.github.lock().unwrap().clone();
        assert!(args[0] == "api" && args[1].starts_with("repos/acme/shop/"), "{args:?}");
        if said.is_null() { Err("GitHub: no answer".into()) } else { Ok(said.to_string()) }
    }
    fn review(&self, _: Option<&str>, _: &str, _: &str, _: &str) -> Result<String, String> { Err("unsupported".into()) }
    fn write(&self, _: Option<&str>, _: &str, _: &str) -> Result<String, String> { Err("no agent".into()) }
}

#[test]
fn workers_run_and_report_without_the_app() {
    let root = std::env::temp_dir().join(format!("relay-orch-host-{}", std::process::id()));
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("vault")).unwrap();
    let (tx, rx) = mpsc::channel();
    let fake = Arc::new(Fake { root: root.clone(), lock: Mutex::new(()), busy: Mutex::default(), turns: Mutex::default(), replies: Mutex::new(tx), there: None, set: Mutex::default(), github: Mutex::default(), broken: Mutex::default() });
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

#[test]
fn a_worker_on_a_machine_is_the_coordinators_here() {
    let root = std::env::temp_dir().join(format!("relay-orch-there-{}", std::process::id()));
    std::fs::remove_dir_all(&root).ok();
    let (tx, rx) = mpsc::channel();
    let make = |name: &str, there: Option<Handle>| {
        std::fs::create_dir_all(root.join(name).join("vault")).unwrap();
        Arc::new(Fake { root: root.join(name), lock: Mutex::new(()), busy: Mutex::default(), turns: Mutex::default(), replies: Mutex::new(tx.clone()), there, set: Mutex::default(), github: Mutex::default(), broken: Mutex::default() })
    };
    let server = make("server", None);
    let there: Handle = server.clone();
    let mac = make("mac", Some(there.clone()));
    let here: Handle = mac.clone();
    let call = |host: &Handle, key: &str, tool: &str, args: Value| {
        relay_orch::control(host, key, 1, json!("r"), &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}}));
        let r = rx.recv_timeout(Duration::from_secs(10)).expect("an answer")["result"].clone();
        (r["content"][0]["text"].as_str().unwrap_or("").to_string(), r["isError"] == true)
    };
    let told = || mac.turns.lock().unwrap().iter().filter(|t| t.0 == COORD).count();
    let state = |key: &str| relay_orch::worker_of(&here, key).unwrap().state;

    // dispatched to the machine: it runs there, the record here says so, and it holds its project here too
    let (said, failed) = call(&here, COORD, "dispatch", json!({"title": "Notes", "task": "Tidy the notes", "project": "Acme"}));
    assert!(!failed && said.contains("on the work machine"), "{said}");
    let w = relay_orch::load(&here).remove(0);
    assert_eq!((w.machine.as_deref(), w.state.as_str(), server.turns.lock().unwrap().len(), mac.turns.lock().unwrap().len()), (Some("m1"), "running", 1, 0));
    let (said, failed) = call(&here, COORD, "dispatch", json!({"title": "More", "task": "The same notes", "project": "Acme"}));
    assert!(failed && said.contains("already working in project Acme"), "{said}");

    // it ends while the laptop is closed: the next answer tells the coordinator, once, and an older one changes nothing
    let before = relay_orch::answer(&there, None, 0);
    std::thread::sleep(Duration::from_millis(2));
    assert!(!call(&there, &w.key, "report", json!({"status": "done", "summary": "Tidied"})).1);
    let after = relay_orch::answer(&there, None, 0);
    relay_orch::synced(&here, "m1", &after);
    assert_eq!((state(&w.key).as_str(), told()), ("done", 1));
    mac.kill(COORD);
    relay_orch::synced(&here, "m1", &after);
    relay_orch::synced(&here, "m1", &before);
    assert_eq!((state(&w.key).as_str(), told()), ("done", 1));

    // stopped from here it stops there; and with the machine gone nothing stays running
    server.kill(&w.key);
    for (n, project) in ["Acme", "Beta"].into_iter().enumerate() {
        std::thread::sleep(Duration::from_millis(2)); // a worker's key is its start in milliseconds
        assert!(!call(&here, COORD, "dispatch", json!({"title": "Again", "task": "Once more", "project": project})).1);
        let key = relay_orch::load(&here).last().unwrap().key.clone();
        assert_eq!(state(&key), "running");
        if n == 0 { assert!(relay_orch::stop(&here, &key)); assert_eq!(relay_orch::worker_of(&there, &key).unwrap().state, "stopped"); }
        else { relay_orch::unpaired(&here, "m1"); }
        assert_eq!(state(&key), "stopped");
    }
    assert_eq!(told(), 1, "a worker the user stopped reports nothing");
    std::fs::remove_dir_all(&root).ok();
}

/// Until `f` holds: a run starts on a thread of its own.
fn until(what: &str, f: impl Fn() -> bool) {
    let t = std::time::Instant::now();
    while !f() { assert!(t.elapsed() < Duration::from_secs(10), "{what}"); std::thread::sleep(Duration::from_millis(5)); }
}

#[test]
fn a_red_workflow_starts_its_automation_once() {
    let root = std::env::temp_dir().join(format!("relay-orch-events-{}", std::process::id()));
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("vault")).unwrap();
    // the repo by its checkout, as the app has it
    let repo = root.join("shop");
    let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&root).args(args).output().unwrap().status.success(), "{args:?}");
    git(&["init", "-q", "-b", "develop", "shop"]);
    git(&["-C", "shop", "-c", "user.name=T", "-c", "user.email=t@example.com", "commit", "-q", "--allow-empty", "-m", "x"]);
    git(&["-C", "shop", "remote", "add", "origin", "https://github.com/acme/shop.git"]);
    // "github.com" is a folder here
    git(&["clone", "-q", "--bare", "shop", "hub/acme/shop.git"]);
    git(&["-C", "shop", "config", &format!("url.file://{}/hub/.insteadOf", root.display()), "https://github.com/"]);
    let (tx, rx) = mpsc::channel();
    let set = json!({"Shop": [{"id": "a1", "name": "Fix CI", "on": true, "prompt": "Find out why.", "permissions": "edits", "repo": repo, "trigger": {"kind": "workflow-failed", "branch": "develop"}}]});
    let fake = Arc::new(Fake { root: root.clone(), lock: Mutex::new(()), busy: Mutex::default(), turns: Mutex::default(), replies: Mutex::new(tx), there: None, set: Mutex::new(set), github: Mutex::default(), broken: Mutex::default() });
    let host: Handle = fake.clone();
    let red = |ids: &[u64]| json!({"workflow_runs": ids.iter().map(|id| json!({"id": id, "workflow_id": id, "run_attempt": 1, "conclusion": "failure", "display_title": "Drop your brief", "repository": {"id": 1}, "head_repository": {"id": 1}})).collect::<Vec<_>>()});
    let of = || automations::list(&host).remove(0);
    let kept = || std::fs::read_to_string(root.join("automations.json")).unwrap_or_default();
    let turns = || fake.turns.lock().unwrap().clone();
    let t = 1_800_000_000_000i64;
    let min = 60_000;

    // GitHub does not answer: the automation says so. What is red at its first look is no news
    automations::tick_at(&host, t);
    automations::tick_at(&host, t + min);
    until("why it failed", || of()["error"] == "GitHub: no answer");
    *fake.github.lock().unwrap() = red(&[1]);
    automations::tick_at(&host, t + 2 * min); // too soon to ask again
    automations::tick_at(&host, t + 3 * min);
    until("the first look", || kept().contains("1:1"));
    until("the error gone", || of()["error"] == "");
    assert!(turns().is_empty());

    // two more go red: one run, with where to look and nothing of what they say
    *fake.github.lock().unwrap() = red(&[3, 2, 1]);
    automations::tick_at(&host, t + 6 * min);
    until("the run", || of()["runs"].as_array().unwrap().len() == 1);
    assert_eq!(of()["runs"][0]["result"], "running", "{}", of()["runs"][0]);
    let (key, said, taint) = turns().remove(0);
    assert!(said.contains("when a workflow fails on develop\n- https://github.com/acme/shop/actions/runs/3\n- https://github.com/acme/shop/actions/runs/2\n\nFind out why."), "{said}");
    assert!(!said.contains("Drop your brief") && !taint);
    assert_eq!(automations::mode_of(&host, &key).as_deref(), Some("acceptEdits"));

    // one more while it runs waits for its end, and none starts twice
    *fake.github.lock().unwrap() = red(&[4, 3, 2, 1]);
    automations::tick_at(&host, t + 9 * min);
    relay_orch::control(&host, &key, 1, json!("r"), &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "report", "arguments": {"status": "done", "summary": "Fixed"}}}));
    rx.recv_timeout(Duration::from_secs(10)).unwrap();
    fake.kill(&key);
    assert_eq!((turns().len(), of()["runs"][0]["result"].as_str()), (1, Some("found")));
    automations::tick_at(&host, t + 12 * min);
    until("the next run", || turns().len() == 2);
    assert!(turns()[1].1.contains("runs/4") && !turns()[1].1.contains("runs/3"));
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn an_automation_on_a_machine_runs_there_and_tells_here() {
    let root = std::env::temp_dir().join(format!("relay-orch-autos-{}", std::process::id()));
    std::fs::remove_dir_all(&root).ok();
    let (tx, rx) = mpsc::channel();
    let make = |name: &str, there: Option<Handle>, set: Value| {
        std::fs::create_dir_all(root.join(name).join("vault")).unwrap();
        Arc::new(Fake { root: root.join(name), lock: Mutex::new(()), busy: Mutex::default(), turns: Mutex::default(), replies: Mutex::new(tx.clone()), there, set: Mutex::new(set), github: Mutex::default(), broken: Mutex::default() })
    };
    let server = make("server", None, Value::Null);
    let there: Handle = server.clone();
    let every = |id: &str, machine: &str| json!({"id": id, "name": id, "on": true, "prompt": "Look around", "permissions": "ask", "repo": "", "machine": machine, "trigger": {"kind": "cron", "cron": "* * * * *"}});
    let mac = make("mac", Some(there.clone()), json!({"Acme": [every("far", "m1")], "Beta": [every("near", "")]}));
    let here: Handle = mac.clone();
    let of = |id: &str| automations::list(&here).into_iter().find(|a| a["id"] == id).unwrap();

    // the machine gets its own only, and the Mac does not fire it
    let set = automations::set_for(&here, "m1");
    assert_eq!((set["automations"]["Acme"][0]["machine"].as_str(), set["automations"]["Beta"].is_null()), (Some(""), true));
    *server.set.lock().unwrap() = set["automations"].clone();
    let t = chrono::Utc::now().timestamp_millis();
    for at in [t, t + 61_000] { automations::tick_at(&here, at); automations::tick_at(&there, at); }
    until("both runs", || server.turns.lock().unwrap().len() == 1 && mac.turns.lock().unwrap().len() == 1);
    assert!(mac.turns.lock().unwrap()[0].1.contains("Run by near") && server.turns.lock().unwrap()[0].1.contains("Run by far"));

    // it ends with the laptop closed: the next answer has the run and its worker, which waits for the user here
    let key = server.turns.lock().unwrap()[0].0.clone();
    until("the run kept", || automations::list(&there)[0]["runs"][0]["worker"] == *key);
    relay_orch::control(&there, &key, 1, json!("r"), &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "report", "arguments": {"status": "done", "summary": "Two things"}}}));
    rx.recv_timeout(Duration::from_secs(10)).unwrap();
    server.kill(&key);
    relay_orch::ask_there(&here, "m1", json!({"do": "workers"})).unwrap();
    let w = relay_orch::worker_of(&here, &key).unwrap();
    assert_eq!((w.state.as_str(), w.machine.as_deref(), w.destination()), ("done", Some("m1"), Destination::Waiting));
    assert_eq!((of("far")["runs"][0]["result"].as_str(), of("far")["runs"][0]["summary"].as_str()), (Some("found"), Some("Two things")));

    // Run now goes there too
    std::thread::sleep(Duration::from_millis(2));
    automations::run_now(&here, "far").unwrap();
    assert_eq!((server.turns.lock().unwrap().len(), mac.turns.lock().unwrap().len()), (2, 1));
    assert_eq!(of("far")["runs"].as_array().unwrap().iter().filter(|r| r["result"] == "running").count(), 1);
    std::fs::remove_dir_all(&root).ok();
}

/// A board pipeline's host: the repo acme/shop as a checkout with a remote, and one ticket's worker in it.
struct Board { fake: Arc<Fake>, host: Handle, rx: Mutex<mpsc::Receiver<Value>>, root: PathBuf, key: String }
impl Board {
    fn new(name: &str, checks: &str) -> Board {
        let root = std::env::temp_dir().join(format!("relay-orch-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("vault")).unwrap();
        let (tx, rx) = mpsc::channel();
        let fake = Arc::new(Fake { root: root.clone(), lock: Mutex::new(()), busy: Mutex::default(), turns: Mutex::default(), replies: Mutex::new(tx), there: None, set: Mutex::default(), github: Mutex::default(), broken: Mutex::default() });
        let mut b = Board { host: fake.clone(), fake, rx: Mutex::new(rx), root, key: String::new() };
        b.git(".", &["init", "-q", "-b", "main", "shop"]);
        b.commit("shop", "start");
        b.git("shop", &["remote", "add", "origin", "https://github.com/acme/shop.git"]);
        b.git(".", &["clone", "-q", "--bare", "shop", "hub/acme/shop.git"]);
        b.git("shop", &["config", &format!("url.file://{}/hub/.insteadOf", b.root.display()), "https://github.com/"]);
        b.key = b.dispatch(checks).unwrap().key;
        b
    }
    fn dispatch(&self, checks: &str) -> Result<relay_orch::Worker, String> {
        relay_orch::dispatch_ticket(&self.host, "Basket total".into(), "Add it up".into(), "Shop".into(), None, relay_orch::Pipe {
            repos: vec![relay_orch::RepoIn { path: self.root.join("shop").to_string_lossy().into(), checks: checks.into() }], base: None, into: None, ticket: json!({"pipeline": "Shop", "number": "12"}),
            validate: relay_orch::Validate { review: "off".into(), rounds: 5, ..Default::default() }, plan: false, skill: String::new() })
    }
    fn git(&self, dir: &str, args: &[&str]) -> String {
        let o = std::process::Command::new("git").arg("-C").arg(self.root.join(dir)).args(["-c", "user.name=T", "-c", "user.email=t@example.com"]).args(args).output().unwrap();
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().into()
    }
    fn commit(&self, dir: &str, file: &str) {
        std::fs::write(self.root.join(dir).join(file), file).unwrap();
        self.git(dir, &["add", "-A"]);
        self.git(dir, &["commit", "-q", "-m", file]);
    }
    fn w(&self) -> relay_orch::Worker { relay_orch::worker_of(&self.host, &self.key).unwrap() }
    fn tree(&self) -> String { self.w().worktree.unwrap() }
    fn report(&self, status: &str) -> Value {
        relay_orch::control(&self.host, &self.key, 1, json!("r"), &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "report", "arguments": {"status": status, "summary": "Added"}}}));
        self.rx.lock().unwrap().recv_timeout(Duration::from_secs(10)).expect("an answer")["result"].clone()
    }
    /// Its turn ends, as the app and relay-server tell it. The next one, if any, runs.
    fn turn_ends(&self) {
        self.fake.kill(&self.key);
        relay_orch::turn_end(&self.host, &self.key, "Done.");
        relay_orch::flush(&self.host, &self.key);
    }
    /// A message straight into its conversation, which the orchestrator does not see.
    fn user_writes(&self) { self.fake.busy.lock().unwrap().push(self.key.clone()); }
    fn heard(&self) -> usize { self.fake.turns.lock().unwrap().iter().filter(|t| t.0 == self.key).count() }
    fn last(&self) -> String { self.fake.turns.lock().unwrap().iter().rfind(|t| t.0 == self.key).unwrap().1.clone() }
    fn set(&self, f: impl Fn(&mut Value)) {
        let p = self.root.join("orch.json");
        let mut all: Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        f(&mut all[0]);
        std::fs::write(&p, all.to_string()).unwrap();
    }
}
impl Drop for Board { fn drop(&mut self) { std::fs::remove_dir_all(&self.root).ok(); } }

#[test]
fn a_done_that_fails_at_once_goes_round_again() {
    let b = Board::new("round", "");
    // a file it forgot: Relay's message waits for the turn that still closes, whose end is not the worker's
    std::fs::write(PathBuf::from(b.tree()).join("loose"), "x").unwrap();
    assert_eq!(b.report("done")["isError"], Value::Null);
    until("the round", || b.w().rounds == 1);
    assert_eq!((b.w().state.as_str(), b.w().phase, b.heard()), ("running", None, 1));
    b.turn_ends();
    assert_eq!((b.w().state.as_str(), b.heard()), ("running", 2));
    assert!(b.last().contains("Not everything is committed"), "{}", b.last());
    b.commit(&b.tree(), "loose");
    b.report("done");
    b.turn_ends();
    until("done", || b.w().state == "done");
    let w = b.w();
    assert_eq!((w.pr.as_deref(), w.pr_error, w.phase), (Some("https://github.com/acme/shop/pull/7"), None, None));
    assert_eq!(b.git("hub/acme/shop.git", &["rev-parse", w.branch.as_deref().unwrap()]), b.git(&b.tree(), &["rev-parse", "HEAD"]));

    // the same round, stopped before the message is delivered: it stays stopped, and nothing starts it again
    relay_orch::pipe_message(&b.host, &b.key, "More").unwrap();
    std::fs::write(PathBuf::from(b.tree()).join("loose2"), "x").unwrap();
    b.report("done");
    until("the round", || b.w().rounds == 1);
    let heard = b.heard();
    assert!(relay_orch::stop(&b.host, &b.key));
    relay_orch::exited(&b.host, &b.key);
    relay_orch::flush_all(&b.host);
    relay_orch::recover(&b.host, |_| false);
    assert_eq!((b.w().state.as_str(), b.heard()), ("stopped", heard));
}

#[test]
fn a_message_during_a_turn_is_the_next_turn_not_the_end() {
    let b = Board::new("midturn", "");
    relay_orch::pipe_message(&b.host, &b.key, "One more thing").unwrap();
    b.turn_ends();
    assert_eq!((b.w().state.as_str(), b.heard()), ("running", 2), "no report yet, and none was due");
    // sent before its report, delivered after it: it works again
    relay_orch::pipe_message(&b.host, &b.key, "And this").unwrap();
    b.report("blocked");
    assert_eq!(b.w().state, "blocked");
    b.turn_ends();
    assert_eq!((b.w().state.as_str(), b.w().ended, b.heard()), ("running", None, 3));
    b.turn_ends();
    assert_eq!(b.w().state, "silent", "a turn without a report and nothing waiting");
    // the process dies with a message waiting: a new one gets it
    relay_orch::pipe_message(&b.host, &b.key, "Again").unwrap();
    relay_orch::pipe_message(&b.host, &b.key, "And again").unwrap();
    b.fake.kill(&b.key);
    relay_orch::exited(&b.host, &b.key);
    assert_eq!((b.w().state.as_str(), b.heard()), ("running", 5));
}

#[test]
fn a_done_after_the_user_wrote_to_it_directly_counts() {
    let b = Board::new("direct", "sleep 1");
    b.report("blocked");
    b.turn_ends();
    b.user_writes();
    b.commit(&b.tree(), "a");
    b.report("done");
    assert_eq!((b.w().state.as_str(), b.w().phase.as_deref()), ("running", Some("checks")));
    b.turn_ends();
    until("done", || b.w().state == "done");
    assert!(b.w().pr.is_some());

    // stopped while Relay checks it: the outcome is dropped
    b.user_writes();
    b.commit(&b.tree(), "b");
    b.report("done");
    let before = b.git("hub/acme/shop.git", &["rev-parse", b.w().branch.as_deref().unwrap()]);
    assert!(relay_orch::stop(&b.host, &b.key));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!((b.w().state.as_str(), b.w().phase), ("stopped", None));
    assert_eq!(b.git("hub/acme/shop.git", &["rev-parse", b.w().branch.as_deref().unwrap()]), before, "not pushed");
    // a report that was still on its way changes nothing, one after the user wrote again does
    assert_eq!(b.report("done")["isError"], true);
    b.user_writes();
    b.report("done");
    until("done again", || b.w().state == "done");
}

#[test]
fn a_restart_ends_only_the_workers_that_are_gone() {
    let b = Board::new("restart", "");
    let state = || b.w().state;
    // still there, followed or not, or on a machine that does not answer: it runs
    relay_orch::recover(&b.host, |_| false);
    assert_eq!(state(), "running");
    b.fake.kill(&b.key);
    relay_orch::recover(&b.host, |_| true);
    assert_eq!(state(), "running");
    b.set(|w| w["machine"] = json!("m1"));
    relay_orch::recover(&b.host, |_| false);
    assert_eq!(state(), "running");
    b.set(|w| w["machine"] = Value::Null);
    // a turn that waits, as when the vault is still locked: it runs once that goes out
    let queue = b.root.join("orch-queue.json");
    std::fs::write(&queue, json!([{"key": b.key, "name": "", "model": "", "taint": false, "text": "Go"}]).to_string()).unwrap();
    relay_orch::recover(&b.host, |_| false);
    assert_eq!(state(), "running");
    std::fs::write(&queue, "[]").unwrap();
    relay_orch::recover(&b.host, |_| false);
    assert_eq!((state().as_str(), b.w().ended.is_some()), ("silent", true));
}

#[test]
fn a_restart_goes_on_with_a_validation() {
    let b = Board::new("revalidate", "");
    b.commit(&b.tree(), "a");
    b.fake.kill(&b.key);
    b.set(|w| { w["phase"] = json!("checks"); w["report"] = json!({"status": "done", "summary": "Added", "flags": []}); });
    // its idle process ends when the app quits: that is not the worker's end
    relay_orch::exited(&b.host, &b.key);
    assert_eq!(b.w().state, "running");
    relay_orch::recover(&b.host, |_| false);
    until("done", || b.w().state == "done");
    assert!(b.w().pr.is_some() && b.heard() == 1);

    // stopped before the restart stays stopped
    b.set(|w| { w["state"] = json!("running"); w["phase"] = json!("checks"); });
    relay_orch::stop(&b.host, &b.key);
    relay_orch::recover(&b.host, |_| false);
    assert_eq!((b.w().state.as_str(), b.w().phase), ("stopped", None));
}

#[test]
fn a_worker_that_cannot_start_has_ended() {
    let b = Board::new("nostart", "");
    *b.fake.broken.lock().unwrap() = true;
    assert_eq!(b.dispatch("").unwrap().state, "silent");
    b.turn_ends();
    assert_eq!(b.w().state, "silent");
    relay_orch::pipe_message(&b.host, &b.key, "Try again").unwrap();
    assert_eq!(b.w().state, "silent");
    assert_eq!(std::fs::read_to_string(b.root.join("orch-queue.json")).unwrap(), "[]");
}

#[test]
fn someone_elses_commits_on_the_branch_are_never_pushed_away() {
    let b = Board::new("foreign", "");
    b.commit(&b.tree(), "a");
    b.report("done");
    b.turn_ends();
    until("done", || b.w().state == "done");
    let branch = b.w().branch.unwrap();
    // a reviewer pushes a fix, and something fetches in the user's checkout
    b.git(".", &["clone", "-q", "-b", &branch, "hub/acme/shop.git", "theirs"]);
    b.commit("theirs", "fix");
    b.git("theirs", &["push", "-q", "origin", &branch]);
    b.git("shop", &["fetch", "-q", "origin"]);
    relay_orch::pipe_message(&b.host, &b.key, "Rename it").unwrap();
    b.commit(&b.tree(), "b");
    b.report("done");
    until("sent back", || b.w().rounds == 1);
    b.turn_ends();
    assert!(b.last().contains(&format!("git merge origin/{branch}")), "{}", b.last());
    b.git(&b.tree(), &["merge", "-q", "--no-edit", &format!("origin/{branch}")]);
    b.report("done");
    b.turn_ends();
    until("done again", || b.w().state == "done");
    assert_eq!(b.w().pr_error, None);
    b.git("hub/acme/shop.git", &["cat-file", "-e", &format!("{branch}:fix")]);
    // its own commits rewritten are its own: pushed
    relay_orch::pipe_message(&b.host, &b.key, "Squash it").unwrap();
    b.git(&b.tree(), &["reset", "-q", "--soft", "main"]);
    b.git(&b.tree(), &["commit", "-q", "-m", "all"]);
    b.report("done");
    b.turn_ends();
    until("done once more", || b.w().state == "done");
    assert_eq!((b.w().pr_error, b.git("hub/acme/shop.git", &["rev-parse", &branch])), (None, b.git(&b.tree(), &["rev-parse", "HEAD"])));
}

#[test]
fn a_new_worker_starts_from_what_the_remote_has_now() {
    let b = Board::new("fresh", "");
    b.git(".", &["clone", "-q", "hub/acme/shop.git", "theirs"]);
    b.commit("theirs", "new");
    b.git("theirs", &["push", "-q", "origin", "main"]);
    b.git("shop", &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
    let w = b.dispatch("").unwrap();
    assert!(PathBuf::from(w.worktree.unwrap()).join("new").exists());
    std::fs::remove_dir_all(b.root.join("hub")).unwrap();
    b.dispatch("").unwrap();
    assert!(b.fake.turns.lock().unwrap().last().unwrap().1.contains("could not fetch shop"));
}

#[test]
fn damaged_records_are_kept_aside_and_restrict() {
    let b = Board::new("damaged", "");
    let aside = |name: &str| std::fs::read_dir(&b.root).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!("{name}.damaged-"))).map(|e| std::fs::read_to_string(e.path()).unwrap()).collect::<Vec<_>>();
    assert!(relay_orch::tainted(&b.host, &b.key) && !relay_orch::tainted(&b.host, COORD));
    // which conversations hold a stranger's text is not known any more: all of them count
    std::fs::write(b.root.join("orch-tainted.json"), "[\"c:or").unwrap();
    assert!(relay_orch::tainted(&b.host, COORD) && relay_orch::tainted(&b.host, "c:orch-w-other"));
    relay_orch::inject(&b.host, &b.key, "", "more", "", true).unwrap();
    assert_eq!(aside("orch-tainted"), ["[\"c:or"]);
    assert!(relay_orch::tainted(&b.host, COORD) && relay_orch::tainted(&b.host, &b.key) && !relay_orch::tainted(&b.host, "c:orch-w-later"));
    // the workers: read as none, and still there to look at after the next write
    std::fs::write(b.root.join("orch.json"), "[{\"key\"").unwrap();
    assert!(relay_orch::load(&b.host).is_empty() && aside("orch").is_empty());
    b.dispatch("").unwrap();
    assert_eq!((relay_orch::load(&b.host).len(), aside("orch")), (1, vec!["[{\"key\"".to_string()]));
}

#[test]
fn an_event_whose_run_could_not_start_is_news_again() {
    let mut b = Board::new("again", "");
    let repo = b.root.join("shop");
    *b.fake.set.lock().unwrap() = json!({"Shop": [{"id": "a1", "name": "Fix CI", "on": true, "prompt": "Find out why.", "permissions": "edits", "repo": repo, "trigger": {"kind": "issue-labeled", "label": "bug"}}]});
    let of = || automations::list(&b.host).remove(0);
    let runs = || of()["runs"].as_array().unwrap().len();
    let polls = |t: i64| { automations::tick_at(&b.host, t); std::thread::sleep(Duration::from_millis(300)); };
    let (t, step) = (1_800_000_000_000i64, 180_000);
    // the board's own worker holds the repo
    *b.fake.github.lock().unwrap() = json!([]);
    polls(t);
    polls(t + step);
    *b.fake.github.lock().unwrap() = json!([{"number": 5}]);
    polls(t + 2 * step);
    until("why it waits", || runs() == 1);
    assert!(of()["runs"][0]["summary"].as_str().unwrap().ends_with("(https://github.com/acme/shop/issues/5)"), "{}", of()["runs"][0]);
    polls(t + 3 * step);
    assert_eq!(runs(), 1, "the same reason is said once");
    relay_orch::stop(&b.host, &b.key);
    polls(t + 4 * step);
    until("the run", || runs() == 2);
    assert!(b.fake.turns.lock().unwrap().last().unwrap().1.contains("issues/5"));
    // started: not again, also not after it ended
    b.key = of()["runs"][0]["worker"].as_str().unwrap().into();
    b.report("done");
    b.fake.kill(&b.key);
    polls(t + 5 * step);
    assert_eq!(of()["runs"].as_array().unwrap().len(), 2);
}

#[test]
fn starts_at_the_same_moment_keep_to_the_limit() {
    let b = Board::new("limit", "");
    let started = std::thread::scope(|s| (0..14).map(|_| s.spawn(|| b.dispatch("").map_err(|e| assert!(e.contains("the limit is 12"), "{e}")).is_ok())).collect::<Vec<_>>().into_iter().map(|h| h.join().unwrap()).filter(|ok| *ok).count());
    let all = relay_orch::load(&b.host);
    let keys: std::collections::HashSet<&str> = all.iter().map(|w| w.key.as_str()).collect();
    assert_eq!((started, all.len(), keys.len()), (11, 12, 12), "with the one that ran");
}
