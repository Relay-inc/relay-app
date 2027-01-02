//! Permission requests and questions over the pipe (`--permission-prompt-tool stdio`). The CLI sends a
//! `can_use_tool` control request on stdout and waits for a control response on stdin, for every tool call that needs
//! the user and for AskUserQuestion. The app turns the request into a card (agent-core's pending.rs, relay true) and
//! [`respond`] makes the answer a control response.

use agent_core::pending::{card_id, Request};
use serde_json::{json, Value};

/// A question's text as (what to read first, the question): the last `---` line outside a code block parts them
/// (prompts/conversation/ask-question.md). Newer Claude models return what they write before a tool call as a short
/// summary, a tool's input whole: so the steps travel in the question, and show as a message ([`crate::stream`]).
pub fn split_question(text: &str) -> Option<(&str, &str)> {
    let (mut at, mut fenced, mut cut) = (0, false, None);
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") { fenced = !fenced; }
        if !fenced && line.trim() == "---" { cut = Some((at, at + line.len())); }
        at += line.len();
    }
    let (from, to) = cut?;
    let (lead, question) = (text[..from].trim(), text[to..].trim());
    (!lead.is_empty() && !question.is_empty()).then_some((lead, question))
}

/// The card for a `can_use_tool` control request line, None for any other line.
pub fn card(project: &str, ev: &Value) -> Option<Request> {
    let (rid, req) = (ev["request_id"].as_str()?, &ev["request"]);
    if ev["type"] != "control_request" || req["subtype"] != "can_use_tool" { return None; }
    let name = req["tool_name"].as_str()?;
    let (asks, mut input) = (name == "AskUserQuestion", req["input"].clone());
    // the card has the question alone; its answer goes back under that text, with these questions as `updatedInput`
    for q in input.get_mut("questions").and_then(Value::as_array_mut).filter(|_| asks).into_iter().flatten() {
        if let Some(question) = q["question"].as_str().and_then(split_question).map(|(_, question)| question.to_string()) { q["question"] = question.into(); }
    }
    let mut r = Request::new(if asks { "question" } else { "tool" }, name, input);
    (r.id, r.project, r.provider) = (card_id(project, rid), project.into(), "claude".into());
    r.tool_use_id = req["tool_use_id"].as_str().map(Into::into);
    r.request_id = Some(rid.into());
    r.suggestions = req["permission_suggestions"].as_array().cloned().unwrap_or_default();
    Some(r)
}

/// Whether a line of the conversation closes a card, as the app, the phone and relay-server all read it: a cancel closes that
/// request's card; a tool result closes the card of that tool call (a card without a call id: any `user` line); a
/// `result` (the turn's end) closes them all. The blanket rules skip the frames replayed from while the app was closed,
/// they may be older than a card still waiting.
pub fn closes(card: &Request, ev: &Value, replay: bool) -> bool {
    match ev["type"].as_str() {
        Some("control_cancel_request") => card.request_id.is_some() && card.request_id.as_deref() == ev["request_id"].as_str(),
        Some("user") => match &card.tool_use_id {
            Some(id) => ev["message"]["content"].as_array().into_iter().flatten().any(|c| c["type"] == "tool_result" && c["tool_use_id"] == id.as_str()),
            None => !replay,
        },
        Some("result") => !replay,
        _ => false,
    }
}

/// The control response line for the user's decision on a card: allow (with the input, a question's answers in it,
/// and `updatedPermissions` for "always allow") or deny.
pub fn respond(req: &Request, decision: &Value) -> Option<String> {
    let rid = req.request_id.as_deref()?;
    let answer = if decision["behavior"] == "allow" {
        let input = if decision["updatedInput"].is_object() { &decision["updatedInput"] } else { &req.input };
        let mut a = json!({"behavior": "allow", "updatedInput": input});
        if decision["updatedPermissions"].as_array().is_some_and(|p| !p.is_empty()) { a["updatedPermissions"] = decision["updatedPermissions"].clone(); }
        a
    } else {
        json!({"behavior": "deny", "message": decision["message"].as_str().filter(|m| !m.is_empty()).unwrap_or("Denied by the user.")})
    };
    Some(json!({"type": "control_response", "response": {"subtype": "success", "request_id": rid, "response": answer}}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    // the lines the real CLI sent (2.x, `--permission-prompt-tool stdio`)
    fn bash() -> Value {
        json!({"type": "control_request", "request_id": "1af60ce8", "request": {"subtype": "can_use_tool", "tool_name": "Bash", "display_name": "Bash",
            "input": {"command": "touch /tmp/pp/x.txt"}, "permission_suggestions": [{"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "touch /tmp/pp/x.txt"}],
            "behavior": "allow", "destination": "localSettings"}, {"type": "setMode", "mode": "acceptEdits", "destination": "session"}], "tool_use_id": "toolu_1"}})
    }
    fn ask() -> Value {
        json!({"type": "control_request", "request_id": "e1687ec1", "request": {"subtype": "can_use_tool", "tool_name": "AskUserQuestion",
            "input": {"questions": [{"question": "Which color?", "header": "Color", "options": [{"label": "Red", "description": ""}], "multiSelect": true}]},
            "tool_use_id": "toolu_2", "requires_user_interaction": true}})
    }
    #[test]
    fn a_request_becomes_a_card() {
        let r = card("c:1", &bash()).unwrap();
        assert_eq!((r.kind.as_str(), r.tool_name.as_str(), r.project.as_str(), r.provider.as_str(), r.relay), ("tool", "Bash", "c:1", "claude", true));
        assert_eq!((r.tool_use_id.as_deref(), r.request_id.as_deref(), r.input["command"].as_str(), r.suggestions.len()), (Some("toolu_1"), Some("1af60ce8"), Some("touch /tmp/pp/x.txt"), 2));
        // the same request again (a replay after a restart) is the same card; another conversation's is not
        assert_eq!(card("c:1", &bash()).unwrap().id, r.id);
        assert_ne!(card("c:2", &bash()).unwrap().id, r.id);
        assert!(agent_core::pending::valid_id(&r.id));
        let q = card("c:1", &ask()).unwrap();
        assert_eq!((q.kind.as_str(), q.suggestions.len()), ("question", 0));
        assert!(card("c:1", &json!({"type": "control_request", "request_id": "x", "request": {"subtype": "mcp_message"}})).is_none());
        assert!(card("c:1", &json!({"type": "assistant"})).is_none());
    }
    #[test]
    fn a_card_has_the_question_without_its_steps() {
        assert_eq!(split_question("1. Open X\n\n---\n\nDone?"), Some(("1. Open X", "Done?")));
        assert_eq!(split_question("a\n---\nb\n---\nDone?"), Some(("a\n---\nb", "Done?")), "the last line parts them");
        // a rule in a code block is the block's; nothing on one side is no split
        for whole in ["Done?", "---\nDone?", "Done?\n---\n", "Use this?\n```yaml\n---\na: 1\n---\n```", "a --- b"] { assert_eq!(split_question(whole), None, "{whole}"); }
        let mut ev = ask();
        ev["request"]["input"]["questions"][0]["question"] = json!("1. Open X\n\n---\n\nDone?");
        assert_eq!(card("c:1", &ev).unwrap().input["questions"][0]["question"], "Done?");
    }
    #[test]
    fn answers_are_control_responses() {
        let r = card("c:1", &bash()).unwrap();
        let v = |d: Value| serde_json::from_str::<Value>(&respond(&r, &d).unwrap()).unwrap();
        // allow: the input goes back, and without updatedInput the request's own
        let allow = v(json!({"behavior": "allow", "updatedInput": r.input}));
        assert_eq!(allow, json!({"type": "control_response", "response": {"subtype": "success", "request_id": "1af60ce8",
            "response": {"behavior": "allow", "updatedInput": {"command": "touch /tmp/pp/x.txt"}}}}));
        assert_eq!(v(json!({"behavior": "allow"}))["response"]["response"], allow["response"]["response"]);
        // always allow: the suggestions go along
        let always = v(json!({"behavior": "allow", "updatedInput": r.input, "updatedPermissions": r.suggestions}));
        assert_eq!(always["response"]["response"]["updatedPermissions"], json!(r.suggestions));
        assert!(allow["response"]["response"].get("updatedPermissions").is_none());
        // deny, with and without the user's words
        assert_eq!(v(json!({"behavior": "deny", "message": "no thanks"}))["response"]["response"], json!({"behavior": "deny", "message": "no thanks"}));
        assert_eq!(v(json!({"behavior": "deny"}))["response"]["response"]["message"], "Denied by the user.");
        // a question: the answers ride in updatedInput
        let q = card("c:1", &ask()).unwrap();
        let mut input = q.input.clone();
        input["answers"] = json!({"Which color?": "Red, mauve"});
        let a: Value = serde_json::from_str(&respond(&q, &json!({"behavior": "allow", "updatedInput": input})).unwrap()).unwrap();
        assert_eq!(a["response"]["response"]["updatedInput"]["answers"]["Which color?"], "Red, mauve");
        assert_eq!(a["response"]["request_id"], "e1687ec1");
        // a card from before (a file without the CLI's request id) cannot be answered here
        assert!(respond(&Request::new("tool", "Bash", json!({})), &json!({"behavior": "allow"})).is_none());
    }
    #[test]
    fn a_card_survives_the_restart_once() {
        use agent_core::pending;
        let d = std::env::temp_dir().join(format!("claude-cards-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        // the request came while the app ran: its card is on disk. After a restart the broker replays what came while
        // the app was away, and a request seen before is the same card
        pending::write(&d, &card("c:1", &bash()).unwrap()).unwrap();
        pending::write(&d, &card("c:1", &bash()).unwrap()).unwrap();
        pending::write(&d, &card("c:1", &ask()).unwrap()).unwrap();
        let open = pending::list(&d);
        assert_eq!(open.len(), 2);
        // answered after the restart, from the card as the webview reads it: the line for the CLI has the CLI's id
        let r = pending::read(&d, open.iter().find(|c| c["tool_name"] == "Bash").unwrap()["id"].as_str().unwrap()).unwrap();
        assert_eq!(r.request_id.as_deref(), Some("1af60ce8"));
        assert!(respond(&r, &json!({"behavior": "allow", "updatedInput": r.input, "updatedPermissions": r.suggestions})).unwrap().contains("\"request_id\":\"1af60ce8\""));
        pending::answer(&d, &r.id, &json!({"behavior": "allow"})).unwrap();
        pending::take(&d, &r.id);
        assert_eq!(pending::list(&d).len(), 1);
        std::fs::remove_dir_all(d).ok();
    }
    fn waiting(tool: Option<&str>, request: Option<&str>) -> Request {
        let mut r = Request::new("tool", "Bash", json!({}));
        (r.tool_use_id, r.request_id) = (tool.map(Into::into), request.map(Into::into));
        r
    }
    #[test]
    fn a_line_closes_the_card_it_answers() {
        let result = json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1"}]}});
        assert!(closes(&waiting(Some("t1"), None), &result, false));
        assert!(closes(&waiting(Some("t1"), None), &result, true));
        assert!(!closes(&waiting(Some("t2"), None), &result, false));
        // no call id: any user line, but not a replayed one
        assert!(closes(&waiting(None, None), &result, false));
        assert!(!closes(&waiting(None, None), &result, true));
        // a subagent's tool result is a `user` line too: another call's card stays open
        assert!(!closes(&waiting(Some("t1"), None), &json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t2"}]}}), false));
        let cancel = json!({"type": "control_cancel_request", "request_id": "r1"});
        assert!(closes(&waiting(None, Some("r1")), &cancel, true));
        assert!(!closes(&waiting(None, Some("r2")), &cancel, false));
        assert!(!closes(&waiting(None, None), &cancel, false));
        let end = json!({"type": "result"});
        assert!(closes(&waiting(Some("t1"), None), &end, false));
        assert!(!closes(&waiting(Some("t1"), None), &end, true));
        assert!(!closes(&waiting(None, None), &json!({"type": "assistant"}), false));
    }
}
