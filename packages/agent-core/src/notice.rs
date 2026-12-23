//! What a conversation's notification says: a card that waits, or a turn that ended. relay-server pushes it to the
//! phones (its push.rs) and a phone that follows the conversation makes the same one itself while it is in the
//! background, so both read, and are answered, alike.

use crate::pending::Request;
use serde_json::{json, Value};

/// What a phone's push endpoint receives. `key` is the conversation's key without the device's namespace. A card the phone can
/// answer from the notification adds `kind` ("tool": Allow/Deny, "question": Reply or its options) and `card` (its id),
/// see [`answerable`]. A permission card's text is its [`summary`] (tool and a short command); a question's text never
/// has the question: this goes through the distributor (ntfy), on a private topic. `text` opens with the agent's name, which
/// a card's text no longer has: `agent` says it when it is not Claude's (a phone from before reads it as Claude's).
pub fn body(text: &str, key: &str, card: Option<&Request>) -> String {
    let mut v = json!({"text": text, "key": key});
    if let Some(who) = text.split(' ').next().filter(|w| *w != "Claude") { v["agent"] = json!(who); }
    if let Some(c) = card.filter(|c| c.kind == "tool") { v["text"] = json!(summary(c)); }
    if let Some((c, kind, options)) = card.and_then(|c| answerable(c).map(|(k, o)| (c, k, o))) {
        v["kind"] = json!(kind);
        v["card"] = json!(c.id);
        if !options.is_empty() { v["options"] = json!(options); }
    }
    v.to_string()
}

/// The longest text of what was said that a sealed push carries, in characters (one push is one 4 KB record).
const SAID_MAX: usize = 1200;

/// The start of `s`, at most `max` characters and an ellipsis.
pub fn cut(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max).collect::<String>().trim_end()) }
}

/// The sealed push: [`body`] and what was said, for a phone whose keys seal it. `title`: the conversation's; `said`: the
/// answer that ended the turn; a question's text comes from its card (the first question).
pub fn private_body(text: &str, key: &str, card: Option<&Request>, title: Option<&str>, said: Option<&str>) -> String {
    let mut v: Value = serde_json::from_str(&body(text, key, card)).expect("json");
    if let Some(t) = title.filter(|t| !t.trim().is_empty()) { v["title"] = json!(cut(t, 80)); }
    if let Some(s) = said.filter(|s| !s.trim().is_empty()) { v["said"] = json!(cut(s, SAID_MAX)); }
    if let Some(q) = card.filter(|c| c.kind == "question").and_then(|c| c.input["questions"][0]["question"].as_str()) {
        v["question"] = json!(cut(q, SAID_MAX));
    }
    v.to_string()
}

/// The longest command or path a push shows, in characters.
const TARGET_MAX: usize = 60;

/// What a permission card asks, for its notification: the tool and a short command or target, "Bash: git push origin
/// main" or "Edit: src/a.php", cut with an ellipsis; the tool alone when its input has none.
pub fn summary(card: &Request) -> String { step(&card.tool_name, &card.input) }

/// A tool call in one short line: the tool and its command or target, as [`summary`] has it.
pub fn step(tool: &str, input: &Value) -> String {
    let target = ["command", "file_path", "path", "url", "pattern"].iter().filter_map(|k| input[k].as_str())
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).find(|t| !t.is_empty());
    match target {
        None => tool.to_string(),
        Some(t) if t.chars().count() > TARGET_MAX => format!("{tool}: {}…", t.chars().take(TARGET_MAX).collect::<String>().trim_end()),
        Some(t) => format!("{tool}: {t}"),
    }
}

/// The longest option label that goes into a push: a button's worth.
const OPTION_MAX: usize = 24;

/// How a card is answered from a notification: its kind and, for a question, the 2-3 short options that become the
/// buttons (else a free reply). A card with several questions is left to the app.
fn answerable(card: &Request) -> Option<(&'static str, Vec<String>)> {
    match card.kind.as_str() {
        "tool" => Some(("tool", vec![])),
        "question" => {
            let qs = card.input["questions"].as_array().filter(|q| q.len() == 1)?;
            let opts: Vec<String> = qs[0]["options"].as_array().into_iter().flatten().filter_map(|o| o["label"].as_str()).map(String::from).collect();
            let fit = qs[0]["multiSelect"] != true && (2..=3).contains(&opts.len()) && opts.iter().all(|o| !o.is_empty() && o.chars().count() <= OPTION_MAX);
            Some(("question", if fit { opts } else { vec![] }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_has_text_and_key_only() {
        let v: Value = serde_json::from_str(&body("Claude finished on box", "c:1", None)).unwrap();
        assert_eq!(v, json!({"text": "Claude finished on box", "key": "c:1"}));
        let v: Value = serde_json::from_str(&body("Codex is waiting for your answer on box", "c:1", Some(&card("tool", json!({"command": "ls"}))))).unwrap();
        assert_eq!((v["text"].as_str(), v["agent"].as_str()), (Some("Bash: ls"), Some("Codex")));
    }

    fn card(kind: &str, input: Value) -> Request {
        let mut r = Request::new(kind, if kind == "tool" { "Bash" } else { "AskUserQuestion" }, input);
        r.id = "abc123abc123".into();
        r
    }
    fn pushed(c: &Request) -> Value { serde_json::from_str(&body("Claude waits", "c:1", Some(c))).unwrap() }
    fn ask(options: Value, multi: bool) -> Value { json!({"questions": [{"question": "Which?", "multiSelect": multi, "options": options}]}) }

    #[test]
    fn a_permission_card_shows_its_tool_and_command() {
        let v = pushed(&card("tool", json!({"command": "git push origin fix/portal-redirect"})));
        assert_eq!(v, json!({"text": "Bash: git push origin fix/portal-redirect", "key": "c:1", "kind": "tool", "card": "abc123abc123"}));
    }

    #[test]
    fn a_long_command_is_cut_and_a_tool_without_one_shows_its_name() {
        let long = format!("echo {}\nnext", "x".repeat(100));
        let t = summary(&card("tool", json!({"command": long})));
        assert_eq!(t.chars().count(), "Bash: ".len() + TARGET_MAX + 1);
        assert!(t.starts_with("Bash: echo xxx") && t.ends_with('…') && !t.contains('\n'), "{t}");
        assert_eq!(summary(&card("tool", json!({"file_path": "src/CartTotals.php"}))), "Bash: src/CartTotals.php");
        assert_eq!(summary(&card("tool", json!({"x": 1}))), "Bash");
        assert_eq!(summary(&card("tool", json!({"command": "  "}))), "Bash");
    }

    #[test]
    fn a_question_adds_short_options_only_when_they_fit_buttons() {
        let opt = |l: &str| json!({"label": l, "description": "long text that stays home"});
        let v = pushed(&card("question", ask(json!([opt("Red"), opt("Blue")]), false)));
        assert_eq!(v, json!({"text": "Claude waits", "key": "c:1", "kind": "question", "card": "abc123abc123", "options": ["Red", "Blue"]}));
        // one, four, a long label or a multi-select: a reply instead of buttons
        for o in [ask(json!([opt("Red")]), false), ask(json!([opt("a"), opt("b"), opt("c"), opt("d")]), false),
                  ask(json!([opt("Red"), opt("a label far too long for a button")]), false), ask(json!([opt("Red"), opt("Blue")]), true)] {
            let v = pushed(&card("question", o));
            assert_eq!((v["kind"].as_str(), v.get("options")), (Some("question"), None), "{v}");
        }
    }

    #[test]
    fn a_card_with_several_questions_is_left_to_the_app() {
        let two = json!({"questions": [{"question": "A?", "options": []}, {"question": "B?", "options": []}]});
        assert_eq!(pushed(&card("question", two)), json!({"text": "Claude waits", "key": "c:1"}));
    }

    #[test]
    fn what_was_said_goes_only_into_the_sealed_body() {
        let q = card("question", ask(json!([]), false));
        let v: Value = serde_json::from_str(&private_body("t", "c:1", Some(&q), Some("Invoice export"), None)).unwrap();
        assert_eq!((v["title"].as_str(), v["question"].as_str(), v.get("said")), (Some("Invoice export"), Some("Which?"), None));
        let long = "word ".repeat(400);
        let v: Value = serde_json::from_str(&private_body("Claude finished", "c:1", None, None, Some(&long))).unwrap();
        assert!(v["said"].as_str().unwrap().chars().count() <= SAID_MAX + 1);
        assert!(!body("t", "c:1", Some(&q)).contains("Which?"), "the plain body never has the question");
    }
}
