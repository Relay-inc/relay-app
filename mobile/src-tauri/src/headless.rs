//! Answering a card from its notification (PushServiceImpl.kt, AnswerReceiver.kt) without the app's UI or Tauri: the
//! receiver opens the sealed secrets with the Keystore and calls `answer` through JNI. It is `answer` in lib.rs done
//! once and by hand: the same connection (mTLS, the shared conversation's signed lines), the same answer line
//! (its agent's `respond`), but the card is read fresh from the server instead of from what the app saw, and a
//! conversation that is not running is never started (that would fork a Mac's shared conversation onto the server).

use agent_core::{pending::Request, AgentProvider, Turn};
use agent_registry::get_or_first;
use serde_json::{json, Value};
use std::io::Write;

/// Why a card was not answered: `Gone` when it is not open any more (answered elsewhere, or its conversation ended).
#[derive(Debug, PartialEq)]
pub enum Failed { Gone, Other(String) }

/// What the notification's button says about a card: "allow" or "deny" for a permission card, "reply" with the text
/// (a typed reply, or the label of an option) for a question of one question. Anything else is not an answer.
pub fn decision(card: &Request, action: &str, text: &str) -> Result<Value, String> {
    match (card.kind.as_str(), action) {
        ("tool", "allow") => Ok(json!({"behavior": "allow", "updatedInput": card.input})),
        ("tool", "deny") => Ok(json!({"behavior": "deny", "message": "Denied from the phone's notification."})),
        ("question", "reply") => {
            let qs = card.input["questions"].as_array().filter(|q| q.len() == 1).ok_or("more than one question: answer it in the app")?;
            let text = text.trim();
            if text.is_empty() { return Err("empty reply".into()); }
            let mut input = card.input.clone();
            input["answers"] = json!({ qs[0]["question"].as_str().unwrap_or(""): text });
            Ok(json!({"behavior": "allow", "updatedInput": input}))
        }
        _ => Err(format!("a {} card is not answered with {action}", card.kind)),
    }
}

/// The open card `id` of conversation `key`, among the server's: only one the app answers through the pipe.
fn find(cards: Vec<Value>, key: &str, id: &str) -> Option<Request> {
    cards.into_iter().filter_map(|v| serde_json::from_value::<Request>(v).ok()).find(|r| r.relay && r.id == id && r.project == key)
}

/// Answer card `id` of conversation `key` with a button's `action`: its line goes to the conversation's agent.
pub fn answer(server: &Value, secrets: crate::sealed::Secrets, key: &str, id: &str, action: &str, text: &str) -> Result<(), Failed> {
    let other = |e: String| Failed::Other(e);
    let c = crate::client_of(server, secrets);
    let card = find(c.pending_state().map_err(other)?.0, key, id).ok_or(Failed::Gone)?;
    let line = get_or_first(Some(&card.provider)).respond(&card, &decision(&card, action, text).map_err(other)?).ok_or_else(|| Failed::Other("no answer for this card".into()))?;
    let mut conn = c.attach(key).map_err(other)?.ok_or(Failed::Gone)?;
    writeln!(conn.stdin, "{line}").and_then(|_| conn.stdin.flush()).map_err(|e| Failed::Other(e.to_string()))
}

/// The line a reply to a finished turn writes: the user's message, as the app's `send` writes it. Empty: nothing.
pub fn message_line(agent: &dyn AgentProvider, text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() { return None; }
    agent.input(&Turn { text: text.into(), images: vec![], human: true })
}

/// A reply to a finished turn (the car's spoken answer): a new message in conversation `key`, only while it runs
/// (`Gone` when it does not: the app starts it, never a notification).
pub fn message(server: &Value, secrets: crate::sealed::Secrets, key: &str, text: &str) -> Result<(), Failed> {
    let c = crate::client_of(server, secrets);
    // with the ones shared from the Mac, which have no pid here
    let provider = c.listing().map_err(Failed::Other)?.0.into_iter().find(|m| m.key == key).map(|m| m.provider);
    let line = message_line(get_or_first(provider.as_deref()), text).ok_or_else(|| Failed::Other("empty reply".into()))?;
    let mut conn = c.attach(key).map_err(Failed::Other)?.ok_or(Failed::Gone)?;
    writeln!(conn.stdin, "{line}").and_then(|_| conn.stdin.flush()).map_err(|e| Failed::Other(e.to_string()))
}

/// The agent of conversation `key` as its own machine numbers it, None when none runs. The list has no pid for one shared
/// from the Mac: the attach names it.
pub fn agent_pid(c: &relay_remote::client::Client, key: &str) -> Result<Option<u32>, String> {
    let (metas, _, _, shared) = c.listing()?;
    if shared.iter().any(|k| k == key) { return Ok(c.attach(key)?.map(|conn| conn.agent.id())); }
    Ok(metas.into_iter().find(|m| m.key == key && m.pid > 0).map(|m| m.pid))
}

/// Stop conversation `key`'s agent, as the app's Stop does; its session stays. `Gone` when it does not run.
pub fn stop(server: &Value, secrets: crate::sealed::Secrets, key: &str) -> Result<(), Failed> {
    let c = crate::client_of(server, secrets);
    let pid = agent_pid(&c, key).map_err(Failed::Other)?.ok_or(Failed::Gone)?;
    c.kill(key, pid).map_err(Failed::Other)
}

/// The JNI side: `Answer.run(dataDir, secrets, key, card, action, text)` in Kotlin, "ok", "gone" or "error: why".
/// `action` "message" (no card) sends `text` as a new message instead of answering a card, "stop" stops the conversation.
#[cfg(target_os = "android")]
mod jni_entry {
    use super::*;
    use jni::objects::{JObject, JString};
    use jni::sys::jstring;
    use jni::JNIEnv;

    fn run(env: &mut JNIEnv, args: &[&JString]) -> Result<(), Failed> {
        let mut s = args.iter().map(|a| env.get_string(a).map(String::from).map_err(|e| Failed::Other(e.to_string())));
        let mut next = || s.next().unwrap();
        let (dir, secrets, key, card, action, text) = (next()?, next()?, next()?, next()?, next()?, next()?);
        let server = std::fs::read_to_string(std::path::Path::new(&dir).join("server.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).ok_or_else(|| Failed::Other("not paired".into()))?;
        let secrets = crate::sealed::parse(secrets.as_bytes()).map_err(Failed::Other)?;
        if action == "stop" { return stop(&server, secrets, &key); }
        if action == "message" { return message(&server, secrets, &key, &text); }
        answer(&server, secrets, &key, &card, &action, &text)
    }

    #[no_mangle]
    pub extern "system" fn Java_be_laurentmeersman_relay_mobile_Answer_run<'a>(mut env: JNIEnv<'a>, _this: JObject<'a>, dir: JString<'a>, secrets: JString<'a>,
        key: JString<'a>, card: JString<'a>, action: JString<'a>, text: JString<'a>) -> jstring {
        let out = match run(&mut env, &[&dir, &secrets, &key, &card, &action, &text]) {
            Ok(()) => "ok".to_string(),
            Err(Failed::Gone) => "gone".into(),
            Err(Failed::Other(e)) => format!("error: {e}"),
        };
        env.new_string(out).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(kind: &str, input: Value) -> Request {
        let mut r = Request::new(kind, "Bash", input);
        (r.id, r.project, r.request_id) = ("aa".into(), "c:1".into(), Some("r1".into()));
        r
    }
    fn ask(n: usize) -> Request {
        card("question", json!({"questions": (0..n).map(|i| json!({"question": format!("Q{i}?"), "options": [{"label": "Red"}]})).collect::<Vec<_>>()}))
    }

    #[test]
    fn allow_and_deny_answer_a_permission_card_like_the_app_does() {
        let c = card("tool", json!({"command": "ls"}));
        assert_eq!(decision(&c, "allow", "").unwrap(), json!({"behavior": "allow", "updatedInput": {"command": "ls"}}));
        assert_eq!(decision(&c, "deny", "").unwrap()["behavior"], "deny");
        // the line Claude gets is the app's: a control response to the CLI's request id
        let line: Value = serde_json::from_str(&get_or_first(None).respond(&c, &decision(&c, "allow", "").unwrap()).unwrap()).unwrap();
        assert_eq!((line["type"].as_str(), line["response"]["request_id"].as_str(), line["response"]["response"]["behavior"].as_str()), (Some("control_response"), Some("r1"), Some("allow")));
    }

    #[test]
    fn a_reply_answers_a_question_under_its_text() {
        let d = decision(&ask(1), "reply", "  Blue  ").unwrap();
        assert_eq!(d["behavior"], "allow");
        assert_eq!(d["updatedInput"]["answers"], json!({"Q0?": "Blue"}));
        assert_eq!(d["updatedInput"]["questions"], ask(1).input["questions"]);
    }

    #[test]
    fn a_button_only_answers_the_card_it_was_made_for() {
        // Allow on a question would approve it without an answer, a reply on a tool card has no question to answer
        assert!(decision(&ask(1), "allow", "").is_err());
        assert!(decision(&ask(1), "deny", "").is_err());
        assert!(decision(&card("tool", json!({})), "reply", "yes").is_err());
        assert!(decision(&ask(1), "reply", "   ").is_err());
        assert!(decision(&ask(2), "reply", "Blue").is_err());
        assert!(decision(&card("tool", json!({})), "always", "").is_err());
    }

    #[test]
    fn only_an_open_card_of_that_conversation_is_found() {
        let v = |c: &Request| serde_json::to_value(c).unwrap();
        let mut dead = card("tool", json!({}));
        dead.relay = false;
        let mut other = card("tool", json!({}));
        other.project = "c:2".into();
        assert!(find(vec![v(&card("tool", json!({})))], "c:1", "aa").is_some());
        assert!(find(vec![v(&card("tool", json!({})))], "c:1", "bb").is_none());
        assert!(find(vec![v(&dead)], "c:1", "aa").is_none());
        assert!(find(vec![v(&other)], "c:1", "aa").is_none());
    }

    #[test]
    fn a_reply_to_a_finished_turn_is_the_users_message() {
        let line: Value = serde_json::from_str(&message_line(get_or_first(None), "  check the totals  ").unwrap()).unwrap();
        assert_eq!(line["type"], "user");
        assert!(line.to_string().contains("check the totals"), "{line}");
        assert!(message_line(get_or_first(None), "   ").is_none());
        // in the words of the agent the conversation runs on
        let codex: Value = serde_json::from_str(&message_line(get_or_first(Some("codex")), "check the totals").unwrap()).unwrap();
        assert_eq!(codex["method"], "turn/start", "{codex}");
    }
}
