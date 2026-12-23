// Which account a conversation's process runs on, and whether it has room: what the limits last said.
use crate::{agents, App};
use agent_core::AgentProvider;

/// The key of a provider's account in `limits` and `spent`.
pub(crate) fn limit_key(p: &dyn AgentProvider, account: &str) -> String { format!("{}:{account}", p.id()) }
/// An account with no room for `model`: a turn was refused on it, or a window it last read that applies is at 100%.
pub(crate) fn is_spent(st: &App, p: &dyn AgentProvider, account: &str, model: &str) -> bool {
    let k = limit_key(p, account);
    st.spent.lock().unwrap().contains(&k) || st.limits.lock().unwrap().get(&k).is_some_and(|(_, v)| agents::used_up(v, model))
}
/// An account auto-switch may move to: its limits did not come back without a login (not read yet counts as fine).
pub(crate) fn is_ready(st: &App, p: &dyn AgentProvider, account: &str) -> bool {
    !st.limits.lock().unwrap().get(&limit_key(p, account)).is_some_and(|(_, v)| agents::no_login(v))
}
/// How much room an account has for `model` now ([`agents::room`]): none once a turn was refused on it, else by what
/// its limits last said (None: not read, or they did not read).
fn room(st: &App, p: &dyn AgentProvider, account: &str, model: &str) -> Option<f64> {
    let k = limit_key(p, account);
    if st.spent.lock().unwrap().contains(&k) { return Some(0.0); }
    st.limits.lock().unwrap().get(&k).and_then(|(_, v)| agents::room(v, model, agent_core::usage::now_ms()))
}
/// The account a conversation runs on: its session's, else the active one (with "most room": the signed-in account
/// with the most left of its limits for `model` against the time to their reset, so a conversation keeps the account
/// it started on); with auto-switch on
/// and that one used up for `model`, the next signed-in one that is not. Reads what the limits last said, never asks
/// (no network in a send). A conversation on a work machine picks from that machine's logins ([`account_there`]).
/// ponytail: the limits are at most 5 minutes old (the webview's poll); a refused turn marks an account at once
pub(crate) fn account_of(st: &App, p: &dyn AgentProvider, key: &str, model: &str) -> String {
    if !p.caps().accounts { return String::new(); }
    match st.machines.bind_of(key).filter(|_| !key.is_empty()) {
        Some(b) => account_there(st, p, key, model, &b.machine),
        None => account_here(st, p, key, model),
    }
}
/// [`account_of`] for a conversation on this Mac.
pub(crate) fn account_here(st: &App, p: &dyn AgentProvider, key: &str, model: &str) -> String {
    if !p.caps().accounts { return String::new(); }
    let own = st.sids.lock().unwrap().get(key).filter(|x| x.provider == p.id()).map(|x| x.account.clone()).filter(|a| machine_of(a).is_none());
    // one whose conversations stay with their login: no pin and no auto-switch either
    let switches = p.caps().switches;
    if let Some(own) = own.clone().filter(|_| !switches) { return own; }
    let (list, active, auto) = {
        let s = st.settings.lock().unwrap();
        let c = &s["agents"]["providers"][p.id()];
        (agents::accounts(&s, p), c["active"].as_str().unwrap_or("").to_string(), c["auto"] == true)
    };
    // the conversation's pin (composer "…"): its account over its own and the active one, its rule over Settings'
    let pin = st.pins.lock().unwrap().get(key).filter(|_| switches).cloned().unwrap_or_default();
    let auto = switches && pin["auto"].as_bool().unwrap_or(auto);
    let cur = pin["account"].as_str().map(String::from).or(own).unwrap_or_else(|| if active == agents::MOST_ROOM { agents::most_room(&list, |a| room(st, p, a, model), |a| is_ready(st, p, a)) } else { active });
    agents::pick_account(&list, &cur, auto, |a| is_spent(st, p, a, model), |a| is_ready(st, p, a))
}

/// A conversation's account on work machine `id`: `@<id>:<folder there>` ("" its own login). Its own key in `limits`
/// and `spent`, apart from this Mac's accounts and another machine's.
pub(crate) fn on_machine(id: &str, dir: &str) -> String { format!("@{id}:{dir}") }
/// The machine and its folder of an account [`on_machine`] made; None for one of this Mac.
pub(crate) fn machine_of(account: &str) -> Option<(&str, &str)> { account.strip_prefix('@')?.split_once(':') }
/// The account as this Mac's config folder: "" (the CLI's own) for one on a work machine.
pub(crate) fn here(account: &str) -> &str { if machine_of(account).is_some() { "" } else { account } }

/// [`account_of`] for a conversation on work machine `id`, from that machine's logins as last read ([`read_there`]):
/// the same rules, Settings › Agents' active account matched to the machine's login of the same address (its own login
/// when it has none), auto-switch and "most room" over the machine's logins. A machine not read yet, or from before
/// accounts, has its own login only.
pub(crate) fn account_there(st: &App, p: &dyn AgentProvider, key: &str, model: &str, id: &str) -> String {
    let mine = on_machine(id, "");
    // one whose conversations stay with their login: the machine has that one (relay-server agents.rs)
    if !p.caps().switches { return mine; }
    let own = st.sids.lock().unwrap().get(key).filter(|x| x.provider == p.id()).map(|x| x.account.clone()).filter(|a| a.starts_with(&mine));
    let logins = st.machines.accounts_of(id);
    let list = list_there(st, id);
    let (active, auto) = {
        let s = st.settings.lock().unwrap();
        let c = &s["agents"]["providers"][p.id()];
        (c["active"].as_str().unwrap_or("").to_string(), c["auto"] == true)
    };
    // the conversation's pin: one of the machine's logins (a folder of this Mac never counts there), and its rule
    let pin = st.pins.lock().unwrap().get(key).cloned().unwrap_or_default();
    let auto = pin["auto"].as_bool().unwrap_or(auto);
    let cur = agents::pinned(&pin, &list).or(own).unwrap_or_else(|| {
        if active == agents::MOST_ROOM { return agents::most_room(&list, |a| room(st, p, a, model), |a| is_ready(st, p, a)); }
        let dir = if active.is_empty() { format!("{}/.claude", crate::home()) } else { active };
        let email = p.login_email(&crate::home(), &dir);
        same_login(&logins, email.as_deref()).map_or(mine, |d| on_machine(id, &d))
    });
    agents::pick_account(&list, &cur, auto, |a| is_spent(st, p, a, model), |a| is_ready(st, p, a))
}
/// What a work machine's server is told about limit handling (relay_remote::proto::Switch): Settings › Agents'
/// auto-switch and Settings' auto-retry, auto-switch as the conversation's pin has it when `pin` is its own.
pub(crate) fn switch_of(settings: &serde_json::Value, p: &dyn AgentProvider, pin: &serde_json::Value) -> relay_remote::proto::Switch {
    let auto = settings["agents"]["providers"][p.id()]["auto"] == true;
    relay_remote::proto::Switch { auto: pin["auto"].as_bool().unwrap_or(auto), retry: settings["autoRetry"] == true }
}
/// Whether the server `key` runs on moves it to another login at a usage limit and waits for the reset itself (its
/// `account_switch`): then this Mac neither moves the conversation nor retries it, it only shows what happened. An
/// older server does neither, and this Mac keeps doing both.
pub(crate) fn server_switches(st: &App, key: &str) -> bool {
    st.machines.bind_of(key).is_some_and(|b| st.machines.seen.lock().unwrap().get(&b.machine).and_then(|s| s.info.as_ref()).is_some_and(|i| i.account_switch))
}
/// Machine `id`'s accounts as [`on_machine`] makes them: its own login first, then the others as last read.
pub(crate) fn list_there(st: &App, id: &str) -> Vec<String> {
    std::iter::once(on_machine(id, ""))
        .chain(st.machines.accounts_of(id).iter().filter_map(|a| a["dir"].as_str()).filter(|d| !d.is_empty()).map(|d| on_machine(id, d)))
        .collect()
}
/// The folder of the machine's login with address `email`.
fn same_login(logins: &[serde_json::Value], email: Option<&str>) -> Option<String> {
    let email = email?;
    logins.iter().find(|a| a["email"].as_str().is_some_and(|e| e.eq_ignore_ascii_case(email))).and_then(|a| a["dir"].as_str()).map(String::from)
}
/// Machine `id`'s logins read now (a network call, relay-server accounts.rs), kept for [`account_there`] and their
/// limits put where auto-switch reads them. Err: it does not answer, or runs a relay-server from before accounts.
pub(crate) fn read_there(st: &App, p: &dyn AgentProvider, id: &str) -> Result<Vec<serde_json::Value>, String> {
    let m = crate::machines::Machines::find(&st.settings.lock().unwrap(), id).ok_or("no such machine")?;
    let logins = st.machines.client(&m).claude_accounts();
    st.machines.set_accounts(id, logins.as_ref().map(Vec::clone).unwrap_or_default());
    let logins = logins?;
    let now = agent_core::usage::now_ms();
    for a in &logins {
        let k = limit_key(p, &on_machine(id, a["dir"].as_str().unwrap_or("")));
        st.limits.lock().unwrap().insert(k.clone(), (now, a["limits"].clone()));
        // limits that read again: a refused turn no longer counts, unless a window is still full (as usage_limits)
        if a["limits"]["ok"] == true { st.spent.lock().unwrap().remove(&k); }
    }
    Ok(logins)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_spent_key_is_provider_and_account() {
        let p = crate::agents::get("claude").unwrap();
        assert_eq!(super::limit_key(p, "/a"), "claude:/a");
        assert_ne!(super::limit_key(p, "/a"), super::limit_key(p, "/b"));
    }
    #[test]
    fn a_server_is_told_the_conversations_rule_or_settings() {
        let p = crate::agents::get("claude").unwrap();
        let settings = serde_json::json!({"autoRetry": true, "agents": {"providers": {"claude": {"auto": true}}}});
        let sw = |pin: serde_json::Value| { let s = super::switch_of(&settings, p, &pin); (s.auto, s.retry) };
        assert_eq!(sw(serde_json::json!({})), (true, true));
        assert_eq!(sw(serde_json::json!({"auto": false})), (false, true));
        assert_eq!(super::switch_of(&serde_json::json!({}), p, &serde_json::json!({"auto": true})).auto, true);
        assert_eq!(super::switch_of(&serde_json::json!({}), p, &serde_json::Value::Null), relay_remote::proto::Switch::default());
    }
    #[test]
    fn an_account_on_a_machine_is_its_own() {
        use super::{here, machine_of, on_machine, same_login};
        let p = crate::agents::get("claude").unwrap();
        assert_eq!(machine_of(&on_machine("abc", "/home/relay/.claude/accounts/work")), Some(("abc", "/home/relay/.claude/accounts/work")));
        assert_eq!(machine_of(&on_machine("abc", "")), Some(("abc", "")));
        assert_eq!(machine_of("/Users/me/.claude-work"), None);
        assert_eq!(machine_of(""), None);
        // the machine's own login is not this Mac's, nor another machine's
        assert_ne!(super::limit_key(p, &on_machine("abc", "")), super::limit_key(p, ""));
        assert_ne!(on_machine("abc", ""), on_machine("def", ""));
        assert_eq!((here(&on_machine("abc", "/x")), here("/Users/me/.claude-work")), ("", "/Users/me/.claude-work"));
        let logins = vec![serde_json::json!({"dir": "", "email": "me@a.be"}), serde_json::json!({"dir": "/w", "email": "work@b.be"})];
        assert_eq!(same_login(&logins, Some("Work@B.be")).as_deref(), Some("/w"));
        assert_eq!(same_login(&logins, Some("x@c.be")), None);
        assert_eq!(same_login(&logins, None), None);
    }
}
