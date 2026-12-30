// A conversation's state as the broker's host keeps it, from the agent's stdout lines: the turn, the open permission
// and question cards, the background tasks. What a line means is the agent's to say (`AgentProvider::standing`), this
// adds the lines up.

use agent_core::{pending::Request, AgentProvider};
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn { Idle, Running, Exited(i32) }

pub struct Reducer { agent: &'static dyn AgentProvider, project: String, turn: Turn, cards: Vec<Request>, tasks: Value, sid: Option<String>, title: Option<String>, auto: String, remote: bool }

/// A state with no turn running, no open card and no background task: nothing is lost when its agent stops.
pub fn state_idle(st: &Value) -> bool { st["turn"] == "idle" && st["cards"].as_array().is_none_or(|c| c.is_empty()) && st["tasks"].is_null() }

// true when the slot changed
fn set<T: PartialEq>(slot: &mut T, v: T) -> bool { let d = *slot != v; *slot = v; d }

impl Reducer {
    /// `project` is the card ids' namespace.
    pub fn new(agent: &'static dyn AgentProvider, project: &str) -> Reducer { Reducer { agent, project: project.into(), turn: Turn::Idle, cards: vec![], tasks: Value::Null, sid: None, title: None, auto: String::new(), remote: false } }
    /// `{turn, cards, tasks, sid, title}`; tasks, sid and title are null while there is none.
    /// `proto`: the protocol version the host was built with, so a server that outlives it can tell (a state without it is version 1).
    /// `auto` (how the conversation answers its own questions, pending.rs AUTO_MODES) is only there while it is on.
    pub fn state(&self) -> Value {
        let mut st = json!({"turn": self.turn, "cards": self.cards, "tasks": self.tasks, "sid": self.sid, "title": self.title, "proto": relay_protocol::VERSION});
        if !self.auto.is_empty() { st["auto"] = json!(self.auto); }
        st
    }
    /// Nothing to do, and no message can come past Relay: the agent may go until the next one.
    pub fn idle(&self) -> bool { !self.remote && state_idle(&self.state()) }
    /// How the conversation answers its own questions from now on ("" asks the user); whether that changed.
    pub fn set_auto(&mut self, mode: &str) -> bool { set(&mut self.auto, mode.into()) }
    /// The open questions this conversation answers itself, taken like `answer` does, each with its decision.
    pub fn auto_answers(&mut self) -> Vec<(Request, Value)> {
        let mut out = vec![];
        self.cards.retain(|c| match agent_core::pending::auto_answer(&self.auto, c) { Some(d) => { out.push((c.clone(), d)); false } None => true });
        out
    }

    /// One line of the agent's stdout; whether the state changed.
    pub fn line(&mut self, ev: &Value) -> bool {
        let s = self.agent.standing(&self.project, ev);
        let mut changed = false;
        if s.session.is_some() { changed |= set(&mut self.sid, s.session); }
        // the first thing said names the conversation
        if self.title.is_none() { changed |= set(&mut self.title, s.title); }
        if let Some(running) = s.running { changed |= set(&mut self.turn, if running { Turn::Running } else { Turn::Idle }); }
        if let Some(on) = s.remote { changed |= set(&mut self.remote, on); }
        if let Some(tasks) = s.tasks { changed |= set(&mut self.tasks, tasks); }
        if let Some(c) = s.card {
            if !self.cards.iter().any(|o| o.id == c.id) { self.cards.push(c); changed = true; }
        } else if s.closing {
            // an answer an old client gave the agent directly closes the card too, by the tool's result
            let n = self.cards.len();
            self.cards.retain(|c| !self.agent.closes(c, ev, false));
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
    fn a_conversation_answers_its_own_questions_but_never_a_tool_card() {
        let mut r = Reducer::new(&agent_claude::PROVIDER, "c:1");
        assert!(r.line(&question("q1", "toolu_q")) && r.line(&ask("p1", "Bash", "toolu_b")));
        assert!(r.auto_answers().is_empty() && r.state()["auto"].is_null(), "off: every card waits for the user");
        assert!(r.set_auto("first") && !r.set_auto("first"));
        let took = r.auto_answers();
        assert_eq!((took.len(), took[0].0.request_id.as_deref(), &took[0].1["updatedInput"]["answers"]["Which color?"]), (1, Some("q1"), &json!("Red")));
        assert_eq!((open(&r), &r.state()["auto"]), (vec!["p1".to_string()], &json!("first")));
        assert!(r.auto_answers().is_empty(), "taken once");
    }

    #[test]
    fn a_question_stays_open_while_a_background_subagent_returns_its_result() {
        let mut r = Reducer::new(&agent_claude::PROVIDER, "c:1");
        assert!(r.line(&question("q1", "toolu_q")));
        assert!(!r.line(&question("q1", "toolu_q")), "the same request again opens nothing");
        assert!(!r.line(&tool_result("toolu_sub")), "a result of another call closes nothing");
        assert_eq!(open(&r), ["q1"]);
        assert!(r.line(&tool_result("toolu_q")));
        assert!(open(&r).is_empty());
    }

    #[test]
    fn two_requests_close_each_with_its_own_calls_result() {
        let mut r = Reducer::new(&agent_claude::PROVIDER, "c:1");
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
        let mut r = Reducer::new(&agent_claude::PROVIDER, "c:1");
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
        let mut r = Reducer::new(&agent_claude::PROVIDER, "c:1");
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
    fn remote_control_keeps_an_idle_agent() {
        let mut r = Reducer::new(&agent_claude::PROVIDER, "c:1");
        let answer = |response: Value| json!({"type": "control_response", "response": {"subtype": "success", "request_id": "remote", "response": response}});
        assert!(r.idle());
        assert!(r.line(&answer(json!({"session_url": "https://claude.ai/code/session_x"}))) && !r.idle());
        assert!(!r.line(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": "init", "response": {}}})) && !r.idle());
        assert!(r.line(&answer(Value::Null)) && r.idle());
        r.line(&ask("r1", "Bash", "toolu_1"));
        assert!(!r.idle(), "a card waits");
    }

    #[test]
    fn a_codex_conversation_stands_where_its_lines_say() {
        let mut r = Reducer::new(&agent_codex::PROVIDER, "c:1");
        let turn = |m: &str| json!({"method": m, "params": {"threadId": "t", "turn": {"id": "u", "status": "completed"}}});
        assert!(r.line(&json!({"id": 2, "result": {"thread": {"id": "019a0000-aaaa-7000-8000-000000000001"}}})));
        assert!(r.line(&turn("turn/started")));
        for id in [0, 1] { assert!(r.line(&json!({"id": id, "method": "item/commandExecution/requestApproval", "params": {"threadId": "t", "turnId": "u", "itemId": format!("i{id}"), "command": "ls"}}))); }
        assert!(r.line(&json!({"method": "relay/tasks", "params": {"tasks": [{"id": "s1", "kind": "local_agent", "description": "look"}]}})));
        assert_eq!((r.state()["turn"].clone(), r.cards.len(), r.state()["tasks"][0]["id"].clone()), (json!("running"), 2, json!("s1")));
        assert!(r.line(&json!({"method": "serverRequest/resolved", "params": {"threadId": "t", "requestId": 0}})));
        assert_eq!(r.cards.iter().map(|c| c.tool_use_id.clone().unwrap()).collect::<Vec<_>>(), ["v2:1"]);
        assert!(r.line(&turn("turn/completed")) && r.line(&json!({"method": "relay/tasks", "params": {"tasks": []}})));
        assert_eq!((r.state()["turn"].clone(), r.state()["tasks"].clone()), (json!("idle"), Value::Null));
    }

    #[test]
    fn the_first_answer_wins() {
        let mut r = Reducer::new(&agent_claude::PROVIDER, "c:1");
        r.line(&ask("r1", "Bash", "toolu_1"));
        let id = r.cards[0].id.clone();
        assert_eq!(r.answer(&id).unwrap().request_id.as_deref(), Some("r1"));
        assert!(r.answer(&id).is_none());
        assert!(r.cards.is_empty());
    }

    #[test]
    fn an_exit_closes_every_card() {
        let mut r = Reducer::new(&agent_claude::PROVIDER, "c:1");
        r.line(&ask("r1", "Bash", "toolu_1"));
        r.exited(137);
        assert_eq!(r.state(), json!({"turn": {"exited": 137}, "cards": [], "tasks": null, "sid": null, "title": null, "proto": 1}));
    }

    #[test]
    fn the_session_and_the_title_are_in_the_state() {
        let mut r = Reducer::new(&agent_claude::PROVIDER, "c:1");
        assert!(r.line(&json!({"type": "user", "session_id": "ab-12", "message": {"content": "  Fix the\nlogin  "}})));
        assert_eq!((r.state()["sid"].clone(), r.state()["title"].clone()), (json!("ab-12"), json!("Fix the login")));
        // the same session again, a later message and a tool result change nothing; an unsafe id is not taken
        assert!(!r.line(&json!({"type": "user", "session_id": "ab-12", "message": {"content": "more"}})));
        assert!(!r.line(&json!({"type": "system", "session_id": "../x"})));
        assert!(r.line(&json!({"type": "system", "session_id": "cd-34"})));
        assert_eq!((r.state()["sid"].clone(), r.state()["title"].clone()), (json!("cd-34"), json!("Fix the login")));
    }
}
