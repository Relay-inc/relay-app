// A conversation's state as the broker's host keeps it, from the agent's stdout lines: the turn, the open permission
// and question cards, the background tasks. The rules are the ones relay-server's `track_state`, the Mac and the phone each
// apply on their own today; this is the one copy a client of the numbered protocol (relay-protocol) will read instead.

use agent_core::pending::Request;
use agent_claude::permission::{card, closes};
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn { Idle, Running, Exited(i32) }

pub struct Reducer { project: String, turn: Turn, cards: Vec<Request>, tasks: Value, sid: Option<String>, title: Option<String> }

/// A state with no turn running, no open card and no background task: nothing is lost when its agent stops.
pub fn state_idle(st: &Value) -> bool { st["turn"] == "idle" && st["cards"].as_array().is_none_or(|c| c.is_empty()) && st["tasks"].is_null() }

// true when the slot changed
fn set<T: PartialEq>(slot: &mut T, v: T) -> bool { let d = *slot != v; *slot = v; d }

impl Reducer {
    /// `project` is the card ids' namespace (agent-claude's `card_id`).
    pub fn new(project: &str) -> Reducer { Reducer { project: project.into(), turn: Turn::Idle, cards: vec![], tasks: Value::Null, sid: None, title: None } }
    /// `{turn, cards, tasks, sid, title}`; tasks, sid and title are null while there is none.
    /// `proto`: the protocol version the host was built with, so a server that outlives it can tell (a state without it is version 1).
    pub fn state(&self) -> Value { json!({"turn": self.turn, "cards": self.cards, "tasks": self.tasks, "sid": self.sid, "title": self.title, "proto": relay_protocol::VERSION}) }

    /// One line of the agent's stdout; whether the state changed.
    pub fn line(&mut self, ev: &Value) -> bool {
        let mut changed = false;
        if let Some(sid) = ev["session_id"].as_str().filter(|s| agent_core::safe_id(s)) {
            if self.sid.as_deref() != Some(sid) { self.sid = Some(sid.into()); changed = true; }
        }
        // the first thing said names the conversation
        if self.title.is_none() { if let Some(t) = title_of(ev) { self.title = Some(t); changed = true; } }
        match ev["type"].as_str() {
            Some("assistant" | "stream_event") => changed |= set(&mut self.turn, Turn::Running),
            Some("result") => changed |= set(&mut self.turn, Turn::Idle),
            // the set after each change; an ambient one (a socket Claude keeps open) never ends
            Some("system") if ev["subtype"] == "background_tasks_changed" => {
                let running = ev["tasks"].as_array().is_some_and(|t| t.iter().any(|t| t["ambient"] != true));
                changed |= set(&mut self.tasks, if running { ev["tasks"].clone() } else { Value::Null });
            }
            _ => {}
        }
        if let Some(c) = card(&self.project, ev) {
            if !self.cards.iter().any(|o| o.id == c.id) { self.cards.push(c); changed = true; }
        } else if matches!(ev["type"].as_str(), Some("control_cancel_request" | "user" | "result")) {
            // an answer an old client gave the agent directly closes the card too, by the tool's result
            let n = self.cards.len();
            self.cards.retain(|c| !closes(c, ev, false));
            changed |= self.cards.len() != n;
        }
        changed
    }

    /// The first answer to an open card takes it, for the caller to write the control response; a second gets None.
    pub fn answer(&mut self, card_id: &str) -> Option<Request> {
        Some(self.cards.remove(self.cards.iter().position(|c| c.id == card_id)?))
    }

    /// The agent ended: nothing waits for an answer any more.
    pub fn exited(&mut self, code: i32) { self.cards.clear(); self.turn = Turn::Exited(code); }
}

/// A conversation's title from one of its lines: the text of a user message, on one line, at most 80 characters. A
/// tool result (also a user message) has no text block and names nothing.
pub fn title_of(ev: &Value) -> Option<String> {
    if ev["type"] != "user" { return None; }
    let c = &ev["message"]["content"];
    let text = c.as_str().map(String::from).or_else(|| c.as_array()?.iter().find(|b| b["type"] == "text").and_then(|b| b["text"].as_str()).map(String::from))?;
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!one.is_empty()).then(|| one.chars().take(80).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    // the line shapes the CLI (2.1) sends, with made-up ids
    fn ask(rid: &str, tool: &str, call: &str) -> Value {
        json!({"type": "control_request", "request_id": rid, "request": {"subtype": "can_use_tool", "tool_name": tool, "display_name": tool,
            "input": {"command": "touch /tmp/demo/a.txt"}, "tool_use_id": call}})
    }
    fn question(rid: &str, call: &str) -> Value {
        json!({"type": "control_request", "request_id": rid, "request": {"subtype": "can_use_tool", "tool_name": "AskUserQuestion", "tool_use_id": call,
            "input": {"questions": [{"question": "Which color?", "header": "Color", "options": [{"label": "Red", "description": ""}], "multiSelect": false}]}}})
    }
    fn tool_result(call: &str) -> Value {
        json!({"type": "user", "message": {"role": "user", "content": [{"tool_use_id": call, "type": "tool_result", "content": "ok", "is_error": false}]}, "parent_tool_use_id": null})
    }
    fn cancel(rid: &str) -> Value { json!({"type": "control_cancel_request", "request_id": rid}) }
    fn result() -> Value { json!({"type": "result", "subtype": "success", "stop_reason": "tool_use", "session_id": "s1"}) }
    fn tasks(t: Value) -> Value { json!({"type": "system", "subtype": "background_tasks_changed", "tasks": t}) }
    fn open(r: &Reducer) -> Vec<String> { r.cards.iter().filter_map(|c| c.request_id.clone()).collect() }

    #[test]
    fn a_question_stays_open_while_a_background_subagent_returns_its_result() {
        let mut r = Reducer::new("c:1");
        assert!(r.line(&question("q1", "toolu_q")));
        assert!(!r.line(&question("q1", "toolu_q")), "the same request again opens nothing");
        assert!(!r.line(&tool_result("toolu_sub")), "a result of another call closes nothing");
        assert_eq!(open(&r), ["q1"]);
        assert!(r.line(&tool_result("toolu_q")));
        assert!(open(&r).is_empty());
    }

    #[test]
    fn two_requests_close_each_with_its_own_calls_result() {
        let mut r = Reducer::new("c:1");
        r.line(&ask("r1", "Bash", "toolu_1"));
        r.line(&ask("r2", "Bash", "toolu_2"));
        assert_eq!(open(&r), ["r1", "r2"]);
        r.line(&tool_result("toolu_2"));
        assert_eq!(open(&r), ["r1"]);
        r.line(&tool_result("toolu_1"));
        assert!(open(&r).is_empty());
    }

    #[test]
    fn an_interrupt_closes_the_card_and_ends_the_turn() {
        let mut r = Reducer::new("c:1");
        r.line(&json!({"type": "assistant", "message": {"role": "assistant", "content": []}}));
        r.line(&ask("r1", "Bash", "toolu_1"));
        r.line(&ask("r2", "Bash", "toolu_2"));
        assert_eq!(r.state()["turn"], "running");
        assert!(r.line(&cancel("r1")));
        assert_eq!(open(&r), ["r2"]);
        assert!(r.line(&result()));
        assert!(open(&r).is_empty());
        assert_eq!(r.state()["turn"], "idle");
    }

    #[test]
    fn a_turn_can_end_with_background_tasks_listed() {
        let mut r = Reducer::new("c:1");
        let set = json!([{"task_id": "a1", "task_type": "local_agent", "description": "Check the redirects"}]);
        assert!(r.line(&tasks(set.clone())));
        assert!(r.line(&json!({"type": "stream_event", "event": {"type": "message_start"}})));
        assert!(r.line(&result()));
        assert_eq!((r.state()["turn"].clone(), r.state()["tasks"].clone()), (json!("idle"), set));
        // an ambient task alone is none, and the empty set ends them
        assert!(r.line(&tasks(json!([{"task_id": "w1", "task_type": "monitor_ws", "ambient": true}]))));
        assert_eq!(r.state()["tasks"], Value::Null);
        assert!(!r.line(&tasks(json!([]))));
    }

    #[test]
    fn the_first_answer_wins() {
        let mut r = Reducer::new("c:1");
        r.line(&ask("r1", "Bash", "toolu_1"));
        let id = r.cards[0].id.clone();
        assert_eq!(r.answer(&id).unwrap().request_id.as_deref(), Some("r1"));
        assert!(r.answer(&id).is_none());
        assert!(r.cards.is_empty());
    }

    #[test]
    fn an_exit_closes_every_card() {
        let mut r = Reducer::new("c:1");
        r.line(&ask("r1", "Bash", "toolu_1"));
        r.exited(137);
        assert_eq!(r.state(), json!({"turn": {"exited": 137}, "cards": [], "tasks": null, "sid": null, "title": null, "proto": 1}));
    }

    #[test]
    fn the_session_and_the_title_are_in_the_state() {
        let mut r = Reducer::new("c:1");
        assert!(r.line(&json!({"type": "user", "session_id": "ab-12", "message": {"content": "  Fix the\nlogin  "}})));
        assert_eq!((r.state()["sid"].clone(), r.state()["title"].clone()), (json!("ab-12"), json!("Fix the login")));
        // the same session again, a later message and a tool result change nothing; an unsafe id is not taken
        assert!(!r.line(&json!({"type": "user", "session_id": "ab-12", "message": {"content": "more"}})));
        assert!(!r.line(&json!({"type": "system", "session_id": "../x"})));
        assert!(r.line(&json!({"type": "system", "session_id": "cd-34"})));
        assert_eq!((r.state()["sid"].clone(), r.state()["title"].clone()), (json!("cd-34"), json!("Fix the login")));
    }
}
