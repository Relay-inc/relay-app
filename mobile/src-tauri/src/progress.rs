//! What runs, as a notification while Relay is not on the screen: which conversation works, on what and since when, with
//! Stop. The conversations this phone follows say it themselves (`read` and `read_host` in lib.rs pass their events
//! here); ProgressPlugin.kt (gen/android) shows it from a foreground service, which also keeps the connection open. The
//! server pushes nothing to a phone that follows, so a card or a turn's end in the background is told from here too, as
//! the push would tell it (agent_core::notice). Elsewhere (a desktop run of this crate; iOS) nothing shows.

use agent_core::{notice, pending::Request, AgentProvider, Event};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Manager, Runtime};

#[cfg(target_os = "android")]
struct Handle<R: Runtime>(tauri::plugin::PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("progress")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _app.manage(Handle(_api.register_android_plugin("be.laurentmeersman.relay.mobile", "ProgressPlugin")?));
            Ok(())
        })
        .build()
}

/// The longest step and title the notification shows, in characters.
const STEP_MAX: usize = 120;
const TITLE_MAX: usize = 80;

/// One conversation at work. `since`: when it began (epoch ms), none when it already ran when this phone came to it.
/// `said`: the last thing the agent said, which a turn that ends is told by. `at`: the order they began in.
struct Turn { since: Option<u64>, step: String, said: String, at: u64 }

#[derive(Default)]
pub struct Turns {
    running: HashMap<String, Turn>,
    /// the conversations with background tasks: their turn may end, they are not done
    tasks: HashSet<String>,
    titles: HashMap<String, String>,
    /// the agents' names, by conversation ("Codex")
    agents: HashMap<String, &'static str>,
    count: u64,
    /// what was last handed to Android: only a change goes there
    shown: Value,
}

impl Turns {
    fn begin(&mut self, key: &str, since: Option<u64>) -> &mut Turn {
        self.count += 1;
        let at = self.count;
        self.running.entry(key.into()).or_insert(Turn { since, step: String::new(), said: String::new(), at })
    }

    fn agent(&self, key: &str) -> &'static str { self.agents.get(key).copied().unwrap_or("Claude") }

    /// A line of the conversation. What to tell the user, when it ended a turn.
    fn event(&mut self, key: &str, ev: &Event, now: u64) -> Option<String> {
        match ev {
            Event::Working => { self.begin(key, Some(now)); }
            Event::Text { text, delta } => {
                let t = self.begin(key, Some(now));
                if *delta { t.said.push_str(text) } else { t.said = text.clone() }
            }
            Event::ToolCall { name, input, .. } => {
                let t = self.begin(key, Some(now));
                t.step = notice::step(name, input);
                t.said.clear();
            }
            Event::TaskSummary { detail: Some(d) } => if let Some(t) = self.running.get_mut(key) { t.step = d.clone() },
            Event::Tasks { tasks } => {
                if tasks.is_empty() { self.tasks.remove(key); } else { self.tasks.insert(key.into()); }
            }
            Event::TurnEnd { ok, error, .. } => {
                // not done yet: its tasks wake it again when they end
                if self.tasks.contains(key) { return None; }
                let said = self.running.remove(key)?.said;
                // stopped by the user, here or on another device
                if error.as_deref() == Some(agent_core::INTERRUPTED) { return None; }
                let (what, said) = if *ok { ("finished", said) } else { ("stopped with an error", error.clone().unwrap_or_default()) };
                return Some(notice::private_body(&format!("{} {what}", self.agent(key)), key, None, self.titles.get(key).map(String::as_str), Some(&said)));
            }
            _ => {}
        }
        None
    }

    /// A card that came in now: what to tell the user.
    fn card(&mut self, key: &str, card: &Request) -> String {
        self.begin(key, None).step = "Waiting for your answer".into();
        notice::private_body(&format!("{} is waiting for your answer", self.agent(key)), key, Some(card), self.titles.get(key).map(String::as_str), None)
    }

    /// Whether the conversation works, as its host or the server says it: after a connection that went, or on opening it.
    fn state(&mut self, key: &str, busy: bool) {
        if busy { self.begin(key, None); } else { self.gone(key); }
    }

    fn gone(&mut self, key: &str) {
        self.running.remove(key);
        self.tasks.remove(key);
    }

    /// What the notification shows, null for none: the conversation that began last, and how many more work.
    fn show(&self) -> Value {
        let Some((key, t)) = self.running.iter().max_by_key(|(_, t)| t.at) else { return Value::Null };
        json!({"key": key, "agent": self.agent(key), "title": self.titles.get(key).map(|t| notice::cut(t, TITLE_MAX)).unwrap_or_default(),
            "step": notice::cut(t.step.lines().next().unwrap_or(""), STEP_MAX), "since": t.since.unwrap_or(0), "more": self.running.len() - 1})
    }

    /// The same, only when it changed since the last time.
    fn changed(&mut self) -> Option<Value> {
        let now = self.show();
        (now != self.shown).then(|| { self.shown = now.clone(); now })
    }
}

fn update(app: &AppHandle, f: impl FnOnce(&mut Turns) -> Option<String>) {
    let st = app.state::<Mutex<Turns>>();
    let (told, shown) = { let mut t = st.lock().unwrap(); (f(&mut t), t.changed()) };
    if let Some(v) = shown { run(app, "show", json!({"turn": if v.is_null() { String::new() } else { v.to_string() }})); }
    if let Some(n) = told { run(app, "tell", json!({"notice": n})); }
}

#[cfg(target_os = "android")]
fn run(app: &AppHandle, cmd: &str, args: Value) {
    if let Err(e) = app.state::<Handle<tauri::Wry>>().0.run_mobile_plugin::<()>(cmd, args) { eprintln!("progress {cmd}: {e}"); }
}
#[cfg(not(target_os = "android"))]
fn run(_app: &AppHandle, _cmd: &str, _args: Value) {}

pub fn event(app: &AppHandle, key: &str, ev: &Event) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    update(app, |t| t.event(key, ev, now));
}
pub fn card(app: &AppHandle, key: &str, card: &Request) { update(app, |t| Some(t.card(key, card))) }
pub fn state(app: &AppHandle, key: &str, busy: bool) { update(app, |t| { t.state(key, busy); None }) }
pub fn gone(app: &AppHandle, key: &str) { update(app, |t| { t.gone(key); None }) }
/// The agent a conversation runs on.
pub fn agent(app: &AppHandle, key: &str, agent: &'static dyn AgentProvider) { update(app, |t| { t.agents.insert(key.into(), agent.short_name()); None }) }
/// The conversations' names, as the list has them; `new`: a first message names one the list does not have yet.
pub fn titles(app: &AppHandle, titles: impl IntoIterator<Item = (String, String)>) {
    update(app, |t| { t.titles.extend(titles); None });
}
pub fn title_if_new(app: &AppHandle, key: &str, said: &str) {
    update(app, |t| { t.titles.entry(key.into()).or_insert_with(|| said.split_whitespace().collect::<Vec<_>>().join(" ")); None });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(cmd: &str) -> Event { Event::ToolCall { id: "t".into(), name: "Bash".into(), input: json!({"command": cmd}) } }
    fn text(s: &str, delta: bool) -> Event { Event::Text { text: s.into(), delta } }
    fn end(ok: bool) -> Event { Event::TurnEnd { ok, error: (!ok).then(|| "no credit".into()), usage: None, duration_ms: None } }
    fn told(s: Option<String>) -> Value { serde_json::from_str(&s.expect("told")).unwrap() }

    #[test]
    fn a_turn_shows_what_it_does_until_it_ends_and_then_tells_what_was_said() {
        let mut t = Turns::default();
        t.titles.insert("c:1".into(), "Invoice export".into());
        assert_eq!(t.show(), Value::Null);
        assert!(t.event("c:1", &Event::Working, 5000).is_none());
        t.event("c:1", &tool("npm test\nsecond line"), 6000);
        assert_eq!(t.changed().unwrap(), json!({"key": "c:1", "agent": "Claude", "title": "Invoice export", "step": "Bash: npm test second line", "since": 5000, "more": 0}));
        assert!(t.changed().is_none(), "only a change goes to Android");
        t.event("c:1", &text("All ", true), 7000);
        t.event("c:1", &text("green.", true), 7000);
        assert_eq!(told(t.event("c:1", &end(true), 8000)), json!({"text": "Claude finished", "key": "c:1", "title": "Invoice export", "said": "All green."}));
        assert_eq!(t.changed().unwrap(), Value::Null);
        // an end of a turn this phone never saw tells nothing
        assert!(t.event("c:1", &end(true), 9000).is_none());
    }

    #[test]
    fn a_turn_with_background_tasks_is_not_done() {
        let mut t = Turns::default();
        let task = agent_core::Task { id: "a".into(), ..Default::default() };
        t.event("c:1", &Event::Working, 1);
        t.event("c:1", &Event::Tasks { tasks: vec![task] }, 2);
        assert!(t.event("c:1", &end(true), 3).is_none());
        assert_eq!(t.show()["key"], "c:1");
        t.event("c:1", &Event::Tasks { tasks: vec![] }, 4);
        assert!(t.event("c:1", &end(true), 5).is_some());
    }

    #[test]
    fn a_failed_turn_and_a_card_say_so() {
        let mut t = Turns::default();
        t.event("c:1", &Event::Working, 1);
        let mut c = Request::new("tool", "Bash", json!({"command": "git push"}));
        c.id = "aa".into();
        let v: Value = serde_json::from_str(&t.card("c:1", &c)).unwrap();
        assert_eq!((v["text"].as_str(), v["card"].as_str(), v["kind"].as_str()), (Some("Bash: git push"), Some("aa"), Some("tool")));
        assert_eq!((t.show()["step"].as_str(), t.show()["since"].as_u64()), (Some("Waiting for your answer"), Some(1)));
        let v = told(t.event("c:1", &end(false), 2));
        assert_eq!((v["text"].as_str(), v["said"].as_str()), (Some("Claude stopped with an error"), Some("no credit")));
        // a turn the user stopped is no news
        t.event("c:1", &Event::Working, 2);
        assert!(t.event("c:1", &Event::TurnEnd { ok: false, error: Some(agent_core::INTERRUPTED.into()), usage: None, duration_ms: None }, 3).is_none());
        t.agents.insert("c:2".into(), "Codex");
        t.event("c:2", &Event::Working, 3);
        assert_eq!(told(t.event("c:2", &end(true), 4)), json!({"text": "Codex finished", "agent": "Codex", "key": "c:2"}));
    }

    #[test]
    fn the_newest_shows_with_how_many_more_and_a_lost_one_goes() {
        let mut t = Turns::default();
        t.state("c:1", true);
        t.event("c:2", &tool("ls"), 9);
        assert_eq!((t.show()["key"].as_str(), t.show()["more"].as_u64()), (Some("c:2"), Some(1)));
        t.event("c:1", &tool("pwd"), 10);
        assert_eq!(t.show()["key"], "c:2", "an older one that goes on does not take its place");
        t.gone("c:2");
        assert_eq!((t.show()["key"].as_str(), t.show()["since"].as_u64()), (Some("c:1"), Some(0)), "when it began is not known");
        t.state("c:1", false);
        assert_eq!(t.show(), Value::Null);
    }
}
