// The frame loop against recorded Claude stream-json lines, with a sink that keeps what the loop did instead of
// a webview. The invariants are the ones the bug fixes since the first release rest on: the turn count, which
// the spinner and quit read (46b06f5 a message joining a running turn, eb47d73 a restart reviving ended turns),
// the account marked spent and what retry hears (0aebdd0), and what a replay after a restart may and may not do.
use super::frames::{Reader, Sink, TurnEnd};
use super::{release, Proc, Turns};
use crate::{agents, broker};
use agent_core::{pending, Event};
use serde_json::{json, Value};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// what after_turn heard: model, limited, hint, fresh, replay, last
type Ended = (String, bool, Option<i64>, bool, bool, String);
type Hook = Box<dyn Fn(&Value) + Send>;

#[derive(Default)]
struct Fake {
    events: Mutex<Vec<Value>>,
    turns: Mutex<Turns>,
    /// what would go to the broker's file
    saved: Mutex<Vec<u32>>,
    spent: Mutex<u32>,
    sessions: Mutex<Vec<String>>,
    cards: Mutex<Vec<pending::Request>>,
    pipes: Mutex<Vec<Value>>,
    committed: Mutex<Vec<Vec<PathBuf>>>,
    worktrees: Mutex<Vec<Vec<String>>>,
    ends: Mutex<Vec<Ended>>,
    /// the background tasks the process would keep as running (Proc::tasks)
    tasks: Mutex<super::Background>,
    closed: Mutex<Vec<bool>>,
    /// the states a conversation's host said (whole or not)
    states: Mutex<Vec<(Value, bool)>>,
    /// how many events the webview had heard each time the replay was through
    caught: Mutex<Vec<usize>>,
    /// what the "agent" does on the disk while the webview hears an event, to be seen by the next snapshot
    on_emit: Mutex<Option<Hook>>,
}

impl Fake {
    /// A conversation whose file says `running` turns are running.
    fn running(running: u32) -> Self { Fake { turns: Mutex::new(Turns::new(running)), ..Default::default() } }
    fn types(&self) -> Vec<String> { self.events.lock().unwrap().iter().map(|e| e["type"].as_str().unwrap_or("").to_string()).collect() }
    fn count(&self) -> u32 { self.turns.lock().unwrap().running }
    fn spent(&self) -> u32 { *self.spent.lock().unwrap() }
    fn save(&self, n: Option<u32>) { if let Some(n) = n { self.saved.lock().unwrap().push(n); } }
}

impl Sink for Fake {
    fn emit(&self, ev: Value) {
        if let Some(f) = &*self.on_emit.lock().unwrap() { f(&ev); }
        self.events.lock().unwrap().push(ev);
    }
    fn spend(&self) { *self.spent.lock().unwrap() += 1; }
    fn control(&self, id: &Value, server: Option<&str>, message: &Value) { self.pipes.lock().unwrap().push(json!({"id": id, "server": server, "message": message})); }
    fn working(&self) { let n = self.turns.lock().unwrap().working(); self.save(n); }
    fn picked(&self) -> bool { self.turns.lock().unwrap().picked() }
    fn turn_ended(&self) -> String { let n = self.turns.lock().unwrap().ended(); self.save(n); "opus".into() }
    fn tasks(&self, tasks: &[agent_core::Task]) { self.tasks.lock().unwrap().set(tasks); }
    fn task_ended(&self, id: &str) { self.tasks.lock().unwrap().ended(id); }
    fn session(&self, sid: &str) { self.sessions.lock().unwrap().push(sid.into()); }
    fn permission(&self, req: &pending::Request) { self.cards.lock().unwrap().push(req.clone()); }
    fn close_cards(&self, closes: &dyn Fn(&pending::Request) -> bool, _: &Value) { self.cards.lock().unwrap().retain(|c| !closes(c)); }
    fn committed(&self, repos: Vec<PathBuf>) { self.committed.lock().unwrap().push(repos); }
    fn worktrees(&self, made: Vec<String>) { self.worktrees.lock().unwrap().push(made); }
    fn after_turn(&self, e: &TurnEnd) { self.ends.lock().unwrap().push((e.model.clone(), e.limited, e.hint, e.fresh, e.replay, e.last.into())); }
    fn closed(&self, exited: bool) { self.closed.lock().unwrap().push(exited); }
    fn state(&self, state: &Value, whole: bool) { self.states.lock().unwrap().push((state.clone(), whole)); }
    fn caught_up(&self) { let n = self.events.lock().unwrap().len(); self.caught.lock().unwrap().push(n); }
}

// ---- frames as the broker sends them: "o <stdout line>", "e <stderr line>", anything else is the exit
fn o(v: Value) -> String { format!("o {v}") }
const EXIT: &str = "x";
fn init() -> String { o(json!({"type": "system", "subtype": "init", "session_id": "36099ce4-d17c-482a-8907-23790cc0e8db", "model": "claude-opus-5-5", "cwd": "/v", "tools": ["Bash", "Read"]})) }
fn text(id: &str, t: &str) -> String { o(json!({"type": "assistant", "message": {"id": id, "role": "assistant", "model": "claude-opus-5-5", "content": [{"type": "text", "text": t}]}})) }
fn tool_use(id: &str, name: &str, input: Value) -> String { o(json!({"type": "assistant", "message": {"id": "m9", "role": "assistant", "model": "claude-opus-5-5", "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}})) }
fn tool_result(id: &str) -> String { o(json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": "ok"}]}})) }
/// Claude's echo of a message it took up (--replay-user-messages)
fn echo(t: &str) -> String { o(json!({"type": "user", "isReplay": true, "parent_tool_use_id": null, "message": {"role": "user", "content": t}})) }
fn done() -> String { o(json!({"type": "result", "subtype": "success", "is_error": false, "duration_ms": 4200, "usage": {"input_tokens": 12, "output_tokens": 30}})) }
fn failed(msg: &str) -> String { o(json!({"type": "result", "subtype": "success", "is_error": true, "result": msg})) }
fn limit_event() -> String { o(json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "resetsAt": 1_760_000_000}})) }
/// The refusal itself, an assistant message of the model "<synthetic>"
fn refusal(t: &str) -> String { o(json!({"type": "assistant", "message": {"id": "m0", "role": "assistant", "model": "<synthetic>", "content": [{"type": "text", "text": t}]}})) }

fn run_with(sink: &Fake, frames: &[String], backlog: usize, root: &Path) {
    let p = agents::get("claude").unwrap();
    let text = frames.join("\n") + "\n";
    Reader::new(p, backlog, (true, false), root.to_path_buf()).run(sink, Cursor::new(text));
}
fn run(sink: &Fake, frames: &[String], backlog: usize) { run_with(sink, frames, backlog, Path::new("/nonexistent")); }

#[test]
fn a_turn_streams_to_the_webview_and_the_count_returns_to_zero() {
    let f = Fake::default();
    // sent by send(): one turn running
    *f.turns.lock().unwrap() = Turns::new(1);
    run(&f, &[init(), text("m1", "Ik kijk even."), tool_use("toolu_1", "Read", json!({"file_path": "/v/a.md"})), tool_result("toolu_1"), text("m2", "Klaar."), done(), EXIT.into()], 0);
    assert_eq!(f.types(), ["session", "resolved", "text", "tool_call", "tool_result", "text", "turn_end"]);
    assert_eq!(f.events.lock().unwrap()[1], json!({"type": "resolved", "model": "claude-opus-5-5", "effort": null, "default_model": true, "default_effort": false}));
    assert_eq!(*f.sessions.lock().unwrap(), ["36099ce4-d17c-482a-8907-23790cc0e8db"]);
    assert_eq!(f.count(), 0);
    assert_eq!(*f.saved.lock().unwrap(), [0], "the file only hears the change");
    // what the turn end says for retry and a worker's report
    assert_eq!(*f.ends.lock().unwrap(), [("opus".to_string(), false, None, false, false, "Klaar.".to_string())]);
    assert_eq!(*f.closed.lock().unwrap(), [true]);
}

// 46b06f5: two messages sent while Claude works join one turn; its single turn end answers both
#[test]
fn one_turn_end_answers_every_message_the_turn_took_up() {
    let f = Fake::running(2);
    run(&f, &[text("m1", "bezig"), echo("and also this"), echo("and this"), text("m2", "ok"), done()], 0);
    assert_eq!(f.count(), 0, "the spinner stops");
    assert_eq!(f.turns.lock().unwrap().picked, 0);
    assert_eq!(f.types().iter().filter(|t| *t == "picked").count(), 2, "the webview moves each message into the conversation");
}

// a message typed on the phone (Remote Control) is echoed too, but Relay sent none for it: it goes into the
// conversation as it is, and the turn end still answers only Relay's own message
#[test]
fn a_message_from_the_phone_is_said_not_picked() {
    let f = Fake::running(1);
    run(&f, &[echo("from the laptop"), echo("from the phone"), text("m1", "ok"), done()], 0);
    assert_eq!(f.count(), 0);
    assert_eq!(f.types().iter().filter(|t| *t == "picked").count(), 1);
    let said: Vec<_> = f.events.lock().unwrap().iter().filter(|e| e["type"] == "said").map(|e| e["text"].clone()).collect();
    assert_eq!(said, [json!("from the phone")]);
    // idle: nothing of ours is running, so the echo is the phone's alone
    let g = Fake::running(0);
    run(&g, &[echo("hello from the phone"), text("m2", "hi"), done()], 0);
    assert_eq!(g.types().iter().filter(|t| *t == "said").count(), 1);
}

// 46b06f5: a turn without an echo (a slash command) answers the oldest message only, and `picked` starts over
#[test]
fn a_turn_without_an_echo_answers_one_message() {
    let f = Fake::running(2);
    run(&f, &[text("m1", "a"), done()], 0);
    assert_eq!(f.count(), 1);
    run(&f, &[text("m2", "b"), echo("second"), done()], 0);
    assert_eq!(f.count(), 0);
    // and an extra turn end never goes below zero
    run(&f, &[done()], 0);
    assert_eq!(f.count(), 0);
}

// eb47d73: the count goes to the broker's file on every change, nothing else
#[test]
fn turns_are_written_to_the_file_when_they_change() {
    let f = Fake::running(0);
    run(&f, &[], 0);
    assert!(f.saved.lock().unwrap().is_empty() && f.count() == 0, "an idle agent that came back stays idle");
    // a turn running when the file was written, its work replayed: nothing changes
    let g = Fake::running(1);
    run(&g, &[text("m1", "a"), tool_use("t1", "Bash", json!({"command": "sleep 9"}))], 2);
    assert!(g.saved.lock().unwrap().is_empty() && g.count() == 1);
    // ... and it ends while the app is away: its replayed turn end ends it
    run(&g, &[tool_result("t1"), done()], 2);
    assert_eq!(*g.saved.lock().unwrap(), [0]);
    assert_eq!(g.types(), ["resync", "turn_end", "resync"], "each backlog ends with a resync");
}

// a work machine's task set is asked once the replay is through, so it lands after the replayed one; without a backlog at once
#[test]
fn the_reader_is_caught_up_once_after_the_backlog() {
    let f = Fake::running(1);
    run(&f, &[init(), text("m1", "hi"), text("m2", "live")], 2);
    assert_eq!(f.types(), ["resync", "text"]);
    assert_eq!(*f.caught.lock().unwrap(), [1], "right after the resync, before the live text");
    let g = Fake::running(1);
    run(&g, &[text("m1", "hi")], 0);
    assert_eq!(*g.caught.lock().unwrap(), [0]);
    let h = Fake::running(1);
    run(&h, &[init()], 5);
    assert_eq!(*h.caught.lock().unwrap(), [1], "a backlog the frames never get past: at the end, after its resync");
}

// eb47d73: a finished turn in the backlog counts up and back down, the conversation is idle after it
#[test]
fn a_replayed_finished_turn_leaves_the_conversation_idle() {
    let f = Fake::running(0);
    run(&f, &[init(), text("m1", "hi"), done()], 3);
    assert_eq!(f.count(), 0);
    assert_eq!(*f.saved.lock().unwrap(), [1, 0]);
}

// what a backlog may do: its effects happen (session id, cards), the webview only hears the turn end
#[test]
fn a_replay_only_shows_the_turn_end_but_keeps_its_effects() {
    let dir = tmp("replay");
    let frames = [init(), tool_use("toolu_1", "Bash", json!({"command": "git commit -m x"})), tool_result("toolu_1"), done(), text("m3", "live")];
    let f = Fake::running(1);
    run_with(&f, &frames, 4, &dir);
    assert_eq!(*f.sessions.lock().unwrap(), ["36099ce4-d17c-482a-8907-23790cc0e8db"]);
    assert_eq!(f.types(), ["turn_end", "resync", "text"], "the replayed init and tool calls stay out, the webview is told to reread the transcript, what is live after the backlog is shown");
    assert!(f.committed.lock().unwrap().is_empty(), "no snapshots around replayed tool calls");
    // the replayed turn end is told as one, so the orchestrator does not flush what it queued for a live one
    assert!(f.ends.lock().unwrap()[0].4);
    assert_eq!(f.count(), 1, "the live text after the backlog starts a turn again");

    // a permission card raised in the provider's own protocol while the app was away is still written
    let g = Fake::running(1);
    let card: agent_core::Parser = Box::new(|_| vec![Event::Permission { request: pending::Request::new("tool", "Bash", json!({"command": "ls"})) }]);
    Reader::with_parser(card, 1, (false, false), dir).run(&g, Cursor::new("o {}\no {}\n"));
    assert_eq!(g.cards.lock().unwrap().len(), 2);
    assert_eq!(g.types(), ["resync", "permission"], "the card is shown for the live one only");
}

// 0aebdd0: a refused turn marks the account spent and tells retry the reset and that nothing was done
#[test]
fn a_rate_limit_marks_the_account_and_reaches_retry() {
    let f = Fake::running(1);
    run(&f, &[limit_event(), refusal("You've hit your limit \u{b7} resets 9pm"), failed("You've hit your limit \u{b7} resets 9pm")], 0);
    assert!(f.spent() >= 1);
    // the reset Claude named, seconds turned into epoch ms; the refusal is no work, so the retry sends the message again
    assert_eq!(*f.ends.lock().unwrap(), [("opus".to_string(), true, Some(1_760_000_000_000), true, false, "You've hit your limit \u{b7} resets 9pm".to_string())]);
    assert_eq!(f.count(), 0);
    // the next turn starts clean: nothing carried over
    run(&f, &[text("m1", "weer bezig"), done()], 0);
    assert_eq!(f.ends.lock().unwrap()[1], ("opus".to_string(), false, None, false, false, "weer bezig".to_string()));
}

// 0aebdd0: a limit that only shows in the turn's own text ("You've hit your weekly limit") counts too, a plain failure does not
#[test]
fn the_limit_text_of_a_turn_end_is_read() {
    let f = Fake::running(1);
    run(&f, &[text("m1", "begonnen"), failed("You've hit your weekly limit \u{b7} resets 9pm")], 0);
    assert_eq!(f.spent(), 1);
    assert_eq!(*f.ends.lock().unwrap(), [("opus".to_string(), true, None, false, false, "begonnen".to_string())], "work was done: retry asks it to continue");
    let g = Fake::running(1);
    run(&g, &[failed("error_max_turns")], 0);
    assert_eq!(g.spent(), 0);
    assert!(!g.ends.lock().unwrap()[0].1);
}

// the pipe: the CLI's control traffic is the app's business, the webview only hears the slash commands
#[test]
fn pipe_traffic_stays_off_the_webview() {
    let f = Fake::running(0);
    let request = json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "mcp_message", "server_name": "relay-mail", "message": {"method": "tools/list"}}});
    let init_ok = json!({"type": "control_response", "response": {"subtype": "success", "request_id": "init", "response": {"commands": [{"name": "/compact"}]}}});
    let model_err = json!({"type": "control_response", "response": {"subtype": "error", "request_id": "model", "error": "nope"}});
    // a tool call that needs the user: a card, never answered over the pipe as unsupported
    let ask = json!({"type": "control_request", "request_id": "r2", "request": {"subtype": "can_use_tool", "tool_name": "Write", "input": {"file_path": "/v/a.md", "content": "x"}, "tool_use_id": "toolu_w"}});
    run(&f, &[o(request.clone()), o(init_ok), o(model_err), o(ask)], 0);
    assert_eq!(*f.pipes.lock().unwrap(), [json!({"id": "r1", "server": "relay-mail", "message": {"method": "tools/list"}})]);
    let cards = f.cards.lock().unwrap();
    assert_eq!((cards.len(), cards[0].tool_name.as_str(), cards[0].request_id.as_deref()), (1, "Write", Some("r2")));
    assert_eq!(f.types(), ["commands", "stderr", "permission"], "the card reaches the webview, the rest of the pipe does not");
    assert_eq!(f.count(), 0, "pipe traffic is no work");
}

// the loop knows no provider: a limit, a synthetic message and a control request are events of the contract
#[test]
fn the_loop_handles_provider_neutral_events() {
    let script = vec![
        vec![Event::Limited { resets_at: Some(1_760_000_000_000) }],
        vec![Event::Synthetic, Event::Text { text: "refused".into(), delta: false }],
        vec![Event::Control { id: json!("r1"), server: Some("relay-mail".into()), message: json!({"method": "ping"}) }, Event::Stderr { text: "x failed".into() }],
        vec![Event::TurnEnd { ok: false, error: Some("refused".into()), usage: None, duration_ms: None }],
    ];
    let mut it = script.into_iter();
    let parse: agent_core::Parser = Box::new(move |_| it.next().unwrap_or_default());
    let f = Fake::running(1);
    Reader::with_parser(parse, 0, (false, false), PathBuf::from("/nonexistent")).run(&f, Cursor::new("o 1\no 2\no 3\no 4\n"));
    assert_eq!(f.spent(), 1);
    assert_eq!(*f.ends.lock().unwrap(), [("opus".to_string(), true, Some(1_760_000_000_000), true, false, "refused".to_string())], "the refusal is no work: retry sends the message again");
    assert_eq!(f.types(), ["text", "stderr", "turn_end"], "limits and control requests stay off the webview");
    assert_eq!(*f.pipes.lock().unwrap(), [json!({"id": "r1", "server": "relay-mail", "message": {"method": "ping"}})]);
}

// a limit event without a reset clears the one an earlier event named
#[test]
fn a_limited_event_without_a_reset_clears_the_hint() {
    let script = vec![vec![Event::Limited { resets_at: Some(5) }], vec![Event::Limited { resets_at: None }], vec![Event::TurnEnd { ok: false, error: None, usage: None, duration_ms: None }]];
    let mut it = script.into_iter();
    let parse: agent_core::Parser = Box::new(move |_| it.next().unwrap_or_default());
    let f = Fake::running(1);
    Reader::with_parser(parse, 0, (false, false), PathBuf::from("/nonexistent")).run(&f, Cursor::new("o 1\no 2\no 3\n"));
    assert_eq!(f.ends.lock().unwrap()[0].2, None);
}

#[test]
fn stderr_comes_out_when_the_agent_ends() {
    let f = Fake::running(1);
    run(&f, &["e boom".into(), "e second line".into(), text("m1", "x"), EXIT.into(), text("m2", "after the exit")], 0);
    assert_eq!(f.types(), ["text", "stderr"]);
    assert_eq!(f.events.lock().unwrap()[1]["text"], "boom\nsecond line");
    assert_eq!(*f.closed.lock().unwrap(), [true]);
    // a connection that just ends is not an exit
    let g = Fake::running(1);
    run(&g, &[text("m1", "x")], 0);
    assert_eq!(*g.closed.lock().unwrap(), [false]);
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("relay-frames-{}-{name}", std::process::id()));
    std::fs::remove_dir_all(&d).ok();
    std::fs::create_dir_all(&d).unwrap();
    d
}

// the git snapshots: a tool call that may commit, a repo whose reflog changed by its result
#[test]
fn a_commit_during_a_tool_call_is_reported_by_its_result() {
    let root = tmp("commit");
    let log = root.join("repo/.git/logs/HEAD");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, "0 1 first\n").unwrap();
    let f = Fake::running(1);
    let l = log.clone();
    *f.on_emit.lock().unwrap() = Some(Box::new(move |ev| { if ev["type"] == "tool_call" { std::fs::write(&l, "0 1 first\n1 2 second commit\n").unwrap(); } }));
    run_with(&f, &[tool_use("t1", "Bash", json!({"command": "git commit -m x"})), tool_result("t1"), tool_use("t2", "Bash", json!({"command": "ls"})), tool_result("t2")], 0, &root);
    assert_eq!(*f.committed.lock().unwrap(), [vec![root.join("repo")]], "only the call that may commit is snapshotted");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn a_worktree_made_by_a_tool_call_is_the_conversations() {
    let root = tmp("worktree");
    std::fs::create_dir_all(root.join("repo/.git")).unwrap();
    let f = Fake::running(1);
    let r = root.clone();
    *f.on_emit.lock().unwrap() = Some(Box::new(move |ev| {
        if ev["type"] == "tool_call" {
            let w = r.join("repo/.git/worktrees/w1");
            std::fs::create_dir_all(&w).unwrap();
            std::fs::write(w.join("gitdir"), "/work/w1/.git\n").unwrap();
        }
    }));
    run_with(&f, &[tool_use("t1", "Bash", json!({"command": "git worktree add ../w1"})), tool_result("t1")], 0, &root);
    assert_eq!(*f.worktrees.lock().unwrap(), [vec!["/work/w1".to_string()]]);
    std::fs::remove_dir_all(&root).ok();
}

// a process replaced for an account or effort switch exits quietly: its successor keeps the slot
#[test]
fn an_old_process_does_not_take_the_slot_of_its_successor() {
    let proc = |pid: u32| Proc { child: broker::Agent::from(pid), stdin: Box::new(std::io::sink()), opts: (String::new(), String::new()), provider: "claude", tainted: false, key: "k".into(), turns: Turns::new(0), account: String::new(), remote: false, tasks: Default::default() };
    let mut procs = std::collections::HashMap::from([("k".to_string(), proc(2))]);
    assert!(!release(&mut procs, "k", 1));
    assert!(procs.contains_key("k"));
    assert!(release(&mut procs, "k", 2));
    assert!(procs.is_empty());
    assert!(release(&mut procs, "k", 2), "a slot that was emptied by a stop still reports the exit");
}

#[test]
fn turns_count_up_and_down_and_report_changes() {
    let mut t = Turns::default();
    assert_eq!(t.sent(), Some(1));
    assert_eq!(t.sent(), Some(2));
    assert_eq!(t.working(), None, "work in a running turn is no new message");
    t.picked();
    assert_eq!(t.ended(), Some(1));
    assert_eq!(t.ended(), Some(0));
    assert_eq!(t.ended(), None);
    assert_eq!(t.working(), Some(1), "work with nothing counted starts a turn (a replay)");
    assert!(t.busy());
}

fn meta(key: &str, pid: u32, turns: u32) -> broker::Meta {
    broker::Meta { key: key.into(), provider: "claude".into(), model: "opus".into(), effort: "".into(), tainted: false, pid, account: "/a".into(), turns, hosted: false }
}

// eb47d73: after a restart a conversation runs the turns its broker file says, not one; every change goes to that file
#[test]
fn a_reattached_process_takes_its_turns_from_the_file_and_writes_changes_back() {
    let dir = tmp("meta");
    std::env::set_var("RELAY_AGENTS_DIR", &dir);
    let mut idle = Proc::of_meta(broker::Agent::from(7), Box::new(std::io::sink()), meta("k-idle", 7, 0), "claude");
    assert!(!idle.turns.busy(), "an agent left idle by an app that did not quit stays idle");
    let mut busy = Proc::of_meta(broker::Agent::from(8), Box::new(std::io::sink()), meta("k-busy", 8, 2), "claude");
    assert_eq!(busy.turns.count(), 2);

    // the file the broker keeps; the process writes its turns into it
    let read = |k: &str| broker::load_meta(&broker::meta_path(k)).unwrap().turns;
    broker::save_meta(&meta("k-busy", 8, 2));
    busy.turn_ended();
    assert_eq!(read("k-busy"), 1);
    busy.sent();
    assert_eq!(read("k-busy"), 2);
    // a file of another pid (a successor process) is left alone
    broker::save_meta(&meta("k-idle", 99, 0));
    idle.sent();
    assert_eq!(read("k-idle"), 0);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_process_starts_with_its_first_turn_only_when_it_has_one() {
    assert_eq!(super::start_turns(Some(&agent_core::Turn { text: "hi".into(), images: vec![], human: false })), 1);
    assert_eq!(super::start_turns(None), 0);
}

#[test]
fn only_an_idle_local_agent_stops_at_quit() {
    let mk = |turns: u32, remote: bool| { let mut p = Proc::of_meta(broker::Agent::from(1), Box::new(std::io::sink()), meta("q", 1, turns), "claude"); p.remote = remote; p };
    assert!(super::dies_at_quit(&mk(0, false)));
    assert!(!super::dies_at_quit(&mk(1, false)), "a running turn keeps its agent");
    assert!(!super::dies_at_quit(&mk(0, true)), "a work machine's agents stay");
}

fn bg_tasks(ids: &[(&str, &str)]) -> String {
    let tasks: Vec<Value> = ids.iter().map(|(id, d)| json!({"task_id": id, "task_type": "local_agent", "subagent_type": "general-purpose", "description": d})).collect();
    o(json!({"type": "system", "subtype": "background_tasks_changed", "tasks": tasks}))
}
fn task_done(id: &str, status: &str) -> String { o(json!({"type": "system", "subtype": "task_updated", "task_id": id, "patch": {"status": status}})) }
fn live(f: &Fake) -> Vec<String> { f.tasks.lock().unwrap().live().iter().map(|t| t.description.clone()).collect() }

// background tasks outlive the turn that started them: the process keeps the ones still running, which a move asks about
#[test]
fn the_process_keeps_its_background_tasks_past_the_turn_end() {
    let f = Fake::running(1);
    run(&f, &[bg_tasks(&[("a1", "Review the PR"), ("a2", "Fix the tests")]), text("m1", "started two"), done()], 0);
    assert_eq!(f.count(), 0, "the turn ended");
    assert_eq!(live(&f), ["Review the PR", "Fix the tests"], "the tasks still run");
    run(&f, &[task_done("a1", "completed")], 0);
    assert_eq!(live(&f), ["Fix the tests"]);
    // a progress line or a status that is not an end changes nothing; a new set replaces the old one
    run(&f, &[task_done("a2", "running")], 0);
    assert_eq!(live(&f), ["Fix the tests"]);
    run(&f, &[bg_tasks(&[("a3", "Watch the build")])], 0);
    assert_eq!(live(&f), ["Watch the build"]);
    run(&f, &[task_done("a3", "killed")], 0);
    assert!(live(&f).is_empty());
}

// after a restart the replayed sets count too: the last one is right
#[test]
fn replayed_task_sets_leave_the_last_one() {
    let f = Fake::default();
    run(&f, &[bg_tasks(&[("a1", "One")]), bg_tasks(&[("a1", "One"), ("a2", "Two")]), task_done("a1", "failed")], 3);
    assert_eq!(live(&f), ["Two"]);
}

fn task(id: &str, description: &str, agent: Option<&str>) -> agent_core::Task {
    agent_core::Task { id: id.into(), kind: "local_agent".into(), agent: agent.map(String::from), description: description.into(), run: None }
}

// moved with background tasks running, they were hard-killed and the conversation there waited for them forever:
// the move is refused with what runs, until the user chose to stop them
#[test]
fn a_move_with_background_tasks_running_is_refused_until_they_may_be_stopped() {
    assert_eq!(super::tasks_in_the_way(&[], false), Ok(()));
    let live = [task("a1", "Review the PR", None), task("a2", " ", Some("Explore"))];
    let err = super::tasks_in_the_way(&live, false).unwrap_err();
    let body: Value = serde_json::from_str(err.strip_prefix(super::BG_TASKS).expect("the bar's prefix")).unwrap();
    assert_eq!(body, json!({"count": 2, "tasks": ["Review the PR", "Explore"]}), "a task without a description by its kind");
    assert_eq!(super::tasks_in_the_way(&live, true), Ok(()), "stop them and move");
}

#[test]
fn the_note_after_a_move_names_the_stopped_tasks() {
    let note = super::stopped_note("macbook-server", &[task("a1", "Review the PR", None), task("a2", "Fix the tests", None)]);
    assert!(note.starts_with("Before this conversation moved to macbook-server, these background tasks were stopped and will not report back:"));
    assert!(note.contains("\n- Review the PR\n- Fix the tests\n"));
    assert!(note.ends_with("Relaunch them if still needed."));
}

#[test]
fn background_tasks_are_the_last_set_less_the_ended() {
    let mut b = super::Background::default();
    b.set(&[task("a1", "One", None), task("a2", "Two", None)]);
    b.ended("a1");
    b.ended("nope");
    assert_eq!(b.live(), [task("a2", "Two", None)]);
    b.set(&[]);
    assert!(b.live().is_empty());
}

// a conversation followed through its host: the state is what the cards, the turn and the tasks are; the lines in its events
// still show and still bring a session, a limit and a turn end, but raise and close no card
#[test]
fn a_hosted_conversation_takes_its_cards_from_the_state_not_from_its_lines() {
    use relay_remote::link::rp::Update;
    let f = Fake::running(1);
    let ask = json!({"type": "control_request", "request_id": "r2", "request": {"subtype": "can_use_tool", "tool_name": "Write", "input": {"file_path": "/v/a.md", "content": "x"}, "tool_use_id": "toolu_w"}});
    let ev = |seq: u64, payload: Value| Update::Event(seq, payload);
    let card = json!({"cards": [{"id": "a1"}], "turn": "running", "tasks": []});
    let updates = vec![
        Update::State(json!({"cards": [], "turn": "idle", "tasks": []})),
        ev(1, json!({"out": ask.to_string(), "state": card})),
        ev(2, json!({"out": text("m1", "Klaar.").strip_prefix("o ").unwrap(), "err": "a warning"})),
        // a user line that would close a card by its tool call: the state decides, not this
        ev(3, json!({"out": tool_result("toolu_w").strip_prefix("o ").unwrap(), "state": {"cards": [], "turn": "running", "tasks": []}})),
        ev(4, json!({"out": done().strip_prefix("o ").unwrap(), "state": {"cards": [], "turn": "idle", "tasks": []}})),
        ev(5, json!({"exit": 0})),
        ev(6, json!({"out": "never read"})),
    ];
    let exited = Reader::new(agents::get("claude").unwrap(), 0, (false, false), PathBuf::from("/nonexistent")).hosted().run_host(&f, updates.into_iter());
    assert!(exited);
    assert!(f.cards.lock().unwrap().is_empty(), "no card from a line");
    assert_eq!(f.types(), ["resync", "text", "tool_result", "turn_end", "stderr"]);
    let states: Vec<bool> = f.states.lock().unwrap().iter().map(|(_, whole)| *whole).collect();
    assert_eq!(states, [true, false, false, false]);
    assert_eq!(f.states.lock().unwrap()[1].0["cards"][0]["id"], "a1");
    assert_eq!(f.ends.lock().unwrap().len(), 1, "the turn end still reaches retry and the orchestrator");
}

#[test]
fn a_hosts_turn_state_sets_the_count_and_idle_forgets_the_echoes() {
    let mut t = Turns::new(0);
    assert_eq!(t.hosted(true), Some(1), "a turn the Mac did not start (its phone did) is running");
    assert_eq!(t.hosted(true), None, "the same turn again changes nothing");
    t.sent();
    assert_eq!(t.count(), 2, "a message sent to the running turn counts until the host says idle");
    t.picked();
    assert_eq!(t.hosted(false), Some(0));
    assert_eq!(t, Turns::new(0), "and the echo counted for the turn is forgotten");
}

// the app came back to a hosted conversation: the events its host held for it are the backlog (a limit, a turn end, a control
// request raised meanwhile are handled as the line path handles a replayed line), the ones after them are live
#[test]
fn a_hosts_backlog_is_replayed_and_what_comes_after_is_live() {
    use relay_remote::link::rp::Update;
    let f = Fake::running(1);
    let ctl = json!({"type": "control_request", "request_id": "q1", "request": {"subtype": "mcp_message", "server_name": "relay-mail", "message": {"jsonrpc": "2.0", "id": 1, "method": "tools/list"}}});
    let ev = |seq: u64, payload: Value| Update::Event(seq, payload);
    let updates = vec![
        Update::State(json!({"cards": [], "turn": "idle", "tasks": null, "replay_to": 3})),
        ev(1, json!({"out": ctl.to_string(), "state": {"cards": [], "turn": "idle"}})),
        ev(2, json!({"out": limit_event().strip_prefix("o ").unwrap()})),
        ev(3, json!({"out": done().strip_prefix("o ").unwrap(), "state": {"cards": [], "turn": "idle"}})),
        ev(4, json!({"out": done().strip_prefix("o ").unwrap(), "state": {"cards": [], "turn": "idle"}})),
    ];
    Reader::new(agents::get("claude").unwrap(), 0, (false, false), PathBuf::from("/nonexistent")).hosted().run_host(&f, updates.into_iter());
    assert_eq!(f.pipes.lock().unwrap().len(), 1, "the control request raised while the app was away is answered");
    assert_eq!(*f.spent.lock().unwrap(), 1, "and the limit counted");
    let ends: Vec<bool> = f.ends.lock().unwrap().iter().map(|e| e.4).collect();
    assert_eq!(ends, [true, false], "the turn end before the state was a replay, the one after is live");
    // the backlog's own states are not applied: the whole state before them is the newest; the webview resyncs after it
    let states: Vec<bool> = f.states.lock().unwrap().iter().map(|(_, whole)| *whole).collect();
    assert_eq!(states, [true, false]);
    assert_eq!(f.types().iter().filter(|t| **t == "resync").count(), 1);
    assert_eq!(f.types().first().map(String::as_str), Some("turn_end"));
}
