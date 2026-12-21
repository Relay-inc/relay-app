// The agent providers (packages/agent-*), registered in one place, and what the app keeps about them:
// settings.agents (switched on, default, binary override) and sessions.json (conversation -> provider + session).

use agent_core::AgentProvider;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

pub use agent_core::account::{no_login, pick_account, room, used_up};

/// Every agent provider, in the order of the settings and the composer. A new one is one line here and one in
/// src/agents/index.ts.
pub static PROVIDERS: &[&dyn AgentProvider] = &[&agent_claude::PROVIDER, &agent_codex::PROVIDER, &agent_opencode::PROVIDER, &agent_pi::PROVIDER, &agent_antigravity::PROVIDER];
/// The provider of everything from before the providers: sessions.json strings, old pending files, `t:<sid>`.
pub const FIRST: &str = "claude";

pub fn get(id: &str) -> Result<&'static dyn AgentProvider, String> {
    PROVIDERS.iter().copied().find(|p| p.id() == id).ok_or_else(|| super::trc_v("err.no_agent", id))
}
pub fn get_or_first(id: Option<&str>) -> &'static dyn AgentProvider {
    id.and_then(|i| get(i).ok()).unwrap_or(PROVIDERS[0])
}

/// `settings.agents = {default, providers: {<id>: {on, bin}}}`, filled in: Claude Code on, the default a
/// switched-on provider.
pub fn migrate(v: &mut Value) {
    if !v["agents"].is_object() { v["agents"] = json!({}); }
    let a = &mut v["agents"];
    if !a["providers"].is_object() { a["providers"] = json!({}); }
    for p in PROVIDERS {
        let c = &mut a["providers"][p.id()];
        if !c.is_object() { *c = json!({}); }
        if !c["on"].is_boolean() { c["on"] = json!(p.id() == FIRST); }
        if !c["bin"].is_string() { c["bin"] = json!(""); }
        if p.caps().accounts {
            // accounts: the extra logins as {name, dir}; active: the one new conversations start on ("" the CLI's own,
            // MOST_ROOM whichever has the most room then);
            // auto: move to the next account when one's limits are used up
            // a blank name (older builds saved one) becomes the folder's, so check() still passes
            let list: Vec<Value> = c["accounts"].as_array().into_iter().flatten()
                .filter(|a| a["dir"].as_str().is_some_and(|d| !d.is_empty()) && a["name"].is_string()).cloned()
                .map(|mut a| { if a["name"].as_str().unwrap_or("").trim().is_empty() {
                    a["name"] = json!(a["dir"].as_str().unwrap_or("").trim_end_matches('/').rsplit('/').next().unwrap_or("").trim_start_matches('.'));
                } a }).collect();
            let active = c["active"].as_str().filter(|d| (*d == MOST_ROOM && !list.is_empty()) || list.iter().any(|a| a["dir"] == *d)).unwrap_or("").to_string();
            (c["accounts"], c["active"]) = (json!(list), json!(active));
            if !c["auto"].is_boolean() { c["auto"] = json!(false); }
        }
    }
    let on = |id: &str| a["providers"][id]["on"] == true;
    let cur = a["default"].as_str().unwrap_or("").to_string();
    if !PROVIDERS.iter().any(|p| p.id() == cur && on(&cur)) {
        a["default"] = json!(PROVIDERS.iter().find(|p| on(p.id())).map_or(FIRST, |p| p.id()));
    }
}

/// At least one provider on, and every binary override an absolute path.
pub fn check(v: &Value) -> Result<(), String> {
    if !PROVIDERS.iter().any(|p| v["agents"]["providers"][p.id()]["on"] == true) { return Err(super::trc("err.agent_none")); }
    for p in PROVIDERS {
        let b = v["agents"]["providers"][p.id()]["bin"].as_str().unwrap_or("");
        if !b.is_empty() && (!b.starts_with('/') || b.len() > 500 || b.contains(['\n', '\0'])) { return Err(super::trc_v("err.agent_bin", p.name())); }
        // each account its own folder, never ~/.claude (the CLI's own, always there as "")
        let mut dirs = vec![format!("{}/.claude", super::home())];
        for a in v["agents"]["providers"][p.id()]["accounts"].as_array().into_iter().flatten() {
            let (d, n) = (a["dir"].as_str().unwrap_or(""), a["name"].as_str().unwrap_or("").trim());
            if !d.starts_with('/') || d.len() > 500 || d.contains(['\n', '\0']) || n.is_empty() || n.chars().count() > 40 { return Err(super::trc_v("err.agent_account", p.name())); }
            let d = d.trim_end_matches('/').to_string();
            if dirs.contains(&d) { return Err(super::trc_v("err.agent_account_dir", p.name())); }
            dirs.push(d);
        }
    }
    Ok(())
}

pub fn enabled(s: &Value) -> Vec<&'static dyn AgentProvider> {
    PROVIDERS.iter().copied().filter(|p| s["agents"]["providers"][p.id()]["on"] == true).collect()
}
pub fn default_id(s: &Value) -> String { s["agents"]["default"].as_str().unwrap_or(FIRST).to_string() }
/// The binary: the settings' override, else where the provider installs itself, else the same name on the login
/// PATH (an npm or Homebrew install).
pub fn bin(s: &Value, p: &dyn AgentProvider, home: &str, path: &str) -> String {
    Some(s["agents"]["providers"][p.id()]["bin"].as_str().unwrap_or("")).filter(|b| !b.is_empty()).map(String::from).unwrap_or_else(|| {
        let def = p.default_bin(home);
        if std::path::Path::new(&def).is_file() { return def; }
        def.rsplit('/').next().and_then(|n| agent_core::which(n, path)).unwrap_or(def)
    })
}

/// A provider's accounts as config folders, the CLI's own ("") first. Just "" for a provider without accounts.
pub fn accounts(s: &Value, p: &dyn AgentProvider) -> Vec<String> {
    let c = &s["agents"]["providers"][p.id()];
    let extra = c["accounts"].as_array().into_iter().flatten().filter_map(|a| a["dir"].as_str()).map(String::from);
    std::iter::once(String::new()).chain(extra.filter(|_| p.caps().accounts)).collect()
}
/// `active` when a new conversation starts on the account with the most room then, not on one fixed account. Never a
/// folder: those are absolute paths (`check`).
pub const MOST_ROOM: &str = "most-room";
/// The account with the most room: of the `ready` (signed-in) accounts the one with the highest `room` ([`room`]:
/// what is left of its limits against the time left to use it), the first listed on a tie. One whose limits were
/// not read yet (None) comes after every read one with room and before a full one. The first listed when none is ready.
pub fn most_room(list: &[String], room: impl Fn(&str) -> Option<f64>, ready: impl Fn(&str) -> bool) -> String {
    let rank = |a: &str| match room(a) { Some(r) if r > 0.0 => -r, Some(_) => 1.0, None => 0.0 };
    list.iter().filter(|a| ready(a)).min_by(|x, y| rank(x).total_cmp(&rank(y))).or(list.first()).cloned().unwrap_or_default()
}
/// A conversation's pin as pins.json keeps it: `account`, one of `list`, it runs on instead of the active one; `auto`
/// replaces Settings' auto-switch for it. None for anything else; {} is no pin.
pub fn clean_pin(pin: &Value, list: &[String]) -> Option<Value> {
    let mut o = Map::new();
    match &pin["account"] { Value::Null => {}, Value::String(a) if list.contains(a) => { o.insert("account".into(), json!(a)); } _ => return None }
    match &pin["auto"] { Value::Null => {}, Value::Bool(b) => { o.insert("auto".into(), json!(b)); } _ => return None }
    Some(Value::Object(o))
}

/// The account `pin` holds when it is one of `list`: a work machine's list never has this Mac's folders, so a pin made
/// on this Mac does not move a conversation there.
pub fn pinned(pin: &Value, list: &[String]) -> Option<String> {
    pin["account"].as_str().filter(|a| list.iter().any(|l| l == a)).map(String::from)
}

/// A conversation's session: which provider, its session id there, the account (config folder, "" the CLI's own) and
/// the extra vault it runs in ("" the main one): a provider finds a session to resume by the folder it started in.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sess { pub provider: String, pub sid: String, pub account: String, pub vault: String }

/// sessions.json: `{key: "<sid>"}` is Claude's on its own account (every file from before the providers),
/// `{key: {provider, sid, account?, vault?}}` the rest. Those stay strings, so an older build still reads the file.
pub fn load_sessions(raw: &str) -> HashMap<String, Sess> {
    let m: Map<String, Value> = serde_json::from_str(raw).unwrap_or_default();
    m.into_iter().filter_map(|(k, v)| match v {
        Value::String(sid) => Some((k, Sess { provider: FIRST.into(), sid, ..Default::default() })),
        Value::Object(o) => Some((k, Sess { provider: o.get("provider")?.as_str()?.into(), sid: o.get("sid")?.as_str()?.into(),
            account: o.get("account").and_then(Value::as_str).unwrap_or("").into(), vault: o.get("vault").and_then(Value::as_str).unwrap_or("").into() })),
        _ => None,
    }).collect()
}
pub fn save_sessions(m: &HashMap<String, Sess>) -> String {
    let o: Map<String, Value> = m.iter().map(|(k, s)| (k.clone(), if s.provider == FIRST && s.account.is_empty() && s.vault.is_empty() { json!(s.sid) } else {
        let mut o = json!({"provider": s.provider, "sid": s.sid});
        if !s.account.is_empty() { o["account"] = json!(s.account); }
        if !s.vault.is_empty() { o["vault"] = json!(s.vault); }
        o
    })).collect();
    serde_json::to_string_pretty(&Value::Object(o)).unwrap()
}

/// A terminal key: `t:<sid>` is Claude's, `t:<provider>:<sid>` another provider's.
pub fn term_key(key: &str) -> Option<(&'static dyn AgentProvider, String)> {
    let rest = key.strip_prefix("t:")?;
    match rest.split_once(':') {
        Some((p, sid)) => Some((get(p).ok()?, sid.to_string())),
        None => Some((get(FIRST).ok()?, rest.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sessions_json_stays_readable_both_ways() {
        let m = load_sessions(r#"{"c:1": "36099ce4-d17c", "p": {"provider": "codex", "sid": "abc"}, "w": {"provider": "claude", "sid": "d1", "account": "/h/.claude-work"}, "v": {"provider": "claude", "sid": "d2", "vault": "/h/shared"}, "bad": 3}"#);
        assert_eq!(m["c:1"], Sess { provider: "claude".into(), sid: "36099ce4-d17c".into(), ..Default::default() });
        assert_eq!(m["p"].provider, "codex");
        assert_eq!(m["w"].account, "/h/.claude-work");
        assert_eq!(m["v"].vault, "/h/shared");
        assert_eq!(m.len(), 4);
        let back: Value = serde_json::from_str(&save_sessions(&m)).unwrap();
        assert_eq!(back["c:1"], "36099ce4-d17c");
        assert_eq!(back["p"], json!({"provider": "codex", "sid": "abc"}));
        assert_eq!(back["w"], json!({"provider": "claude", "sid": "d1", "account": "/h/.claude-work"}));
        assert_eq!(back["v"], json!({"provider": "claude", "sid": "d2", "vault": "/h/shared"}));
        assert!(load_sessions("").is_empty());
    }
    #[test]
    fn settings_fill_in_claude() {
        let mut v = json!({});
        migrate(&mut v);
        assert_eq!(v["agents"], json!({"default": "claude", "providers": {"claude": {"on": true, "bin": "", "accounts": [], "active": "", "auto": false}, "codex": {"on": false, "bin": ""}, "opencode": {"on": false, "bin": ""}, "pi": {"on": false, "bin": ""}, "antigravity": {"on": false, "bin": ""}}}));
        assert!(check(&v).is_ok());
        for bad in [json!([{"name": "Work", "dir": "relative"}]), json!([{"name": "  ", "dir": "/h/.claude-work"}]),
                    json!([{"name": "A", "dir": "/h/w"}, {"name": "B", "dir": "/h/w/"}]), json!([{"name": "Own", "dir": format!("{}/.claude/", crate::home())}])] {
            v["agents"]["providers"]["claude"]["accounts"] = bad;
            assert!(check(&v).is_err());
        }
        v["agents"]["providers"]["claude"]["accounts"] = json!([{"name": " ", "dir": "/h/.claude-work"}, {"dir": ""}]);
        v["agents"]["providers"]["claude"]["active"] = json!("/gone");
        migrate(&mut v);
        assert!(check(&v).is_ok());
        assert_eq!(v["agents"]["providers"]["claude"]["active"], "");
        assert_eq!(v["agents"]["providers"]["claude"]["accounts"][0]["name"], "claude-work");
        assert_eq!(accounts(&v, PROVIDERS[0]), ["", "/h/.claude-work"]);
        v["agents"]["providers"]["claude"]["bin"] = json!("relative/claude");
        assert!(check(&v).is_err());
        v["agents"]["providers"]["claude"] = json!({"on": false, "bin": ""});
        assert!(check(&v).is_err());
        assert_eq!(bin(&json!({}), PROVIDERS[0], "/h", ""), "/h/.local/bin/claude");
        assert!(term_key("t:abc").is_some_and(|(p, s)| p.id() == "claude" && s == "abc"));
        assert!(term_key("t:nope:abc").is_none() && term_key("c:1").is_none());
    }
    #[test]
    fn a_new_conversation_takes_the_account_with_the_most_room() {
        let l: Vec<String> = ["", "/a", "/b"].map(String::from).to_vec();
        let ok = |_: &str| true;
        let room = |m: &'static [(&'static str, Option<f64>)]| move |a: &str| m.iter().find(|(k, _)| *k == a).and_then(|(_, v)| *v);
        assert_eq!(most_room(&l, room(&[("", Some(0.2)), ("/a", Some(4.0)), ("/b", Some(1.0))]), ok), "/a");
        // a tie keeps the list's order
        assert_eq!(most_room(&l, room(&[("", Some(1.0)), ("/a", Some(1.0)), ("/b", Some(1.0))]), ok), "");
        // not read yet: after one with room, before a full one
        assert_eq!(most_room(&l, room(&[("", Some(0.01)), ("/b", Some(0.0))]), ok), "");
        assert_eq!(most_room(&l, room(&[("", Some(0.0)), ("/b", Some(0.0))]), ok), "/a");
        // never one that is not signed in; none ready: the first listed
        assert_eq!(most_room(&l, room(&[("", Some(0.2)), ("/a", Some(1.0)), ("/b", Some(0.1))]), |a| a != "/a"), "");
        assert_eq!(most_room(&l, room(&[]), |_| false), "");
        // the setting survives a migrate with accounts, and falls back to the CLI's own without any
        let mut v = json!({"agents": {"providers": {"claude": {"accounts": [{"name": "Work", "dir": "/h/w"}], "active": MOST_ROOM}}}});
        migrate(&mut v);
        assert!(check(&v).is_ok());
        assert_eq!(v["agents"]["providers"]["claude"]["active"], MOST_ROOM);
        v["agents"]["providers"]["claude"]["accounts"] = json!([]);
        migrate(&mut v);
        assert_eq!(v["agents"]["providers"]["claude"]["active"], "");
    }
    #[test]
    fn a_pin_keeps_only_a_listed_account_and_a_boolean_rule() {
        let l = ["".to_string(), "/a".to_string()];
        assert_eq!(clean_pin(&json!({"account": "/a", "auto": false}), &l), Some(json!({"account": "/a", "auto": false})));
        assert_eq!(clean_pin(&json!({"account": ""}), &l), Some(json!({"account": ""})));
        assert_eq!(clean_pin(&json!({}), &l), Some(json!({})));
        assert_eq!(clean_pin(&json!({"account": "/elsewhere"}), &l), None);
        assert_eq!(clean_pin(&json!({"auto": "yes"}), &l), None);
        // a conversation on a work machine pins one of that machine's logins, never one of this Mac's folders
        let there = vec!["@m:".to_string(), "@m:/home/relay/.claude/accounts/work".to_string()];
        assert_eq!(clean_pin(&json!({"account": "@m:/home/relay/.claude/accounts/work"}), &there), Some(json!({"account": "@m:/home/relay/.claude/accounts/work"})));
        assert_eq!(clean_pin(&json!({"account": "/a"}), &there), None);
        assert_eq!(pinned(&json!({"account": "@m:"}), &there).as_deref(), Some("@m:"));
        assert_eq!(pinned(&json!({"account": "/a"}), &there), None);
        assert_eq!(pinned(&json!({"auto": true}), &there), None);
    }

}
