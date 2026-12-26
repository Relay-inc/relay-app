// Work machines: another computer in the LAN running relay-server (packages/relay-server), where a project's
// conversations run so they keep going while this Mac is closed. settings.machines holds each paired machine (its
// address and the fingerprint its certificate must have); this
// Mac's own certificate is remote-identity.*.der in the app data folder.
//
// A conversation is bound to a machine at its first spawn and stays bound (its transcript lives there): remote.json,
// conversation key -> {machine, cwd}. Where it runs is picked in the composer before the first message ("" for this
// Mac, or a machine id); without a pick, where Settings › Machines says new conversations run. Between two turns it can
// move (move_conversation in lib.rs): its transcript goes along, with `rewrite` for the vault's paths. There it runs
// in the vault's mirror.
// A machine paired for shared vaults only (`sharedOnly`) gets no mirror and runs no conversation: it only keeps the
// shared vaults made on it (shared_vaults.rs), so this Mac's vault never goes there.
// Claude Code runs there, and Codex when that is installed and signed in there; never a conversation about a mail: the
// mail tools are answered by this app.

use relay_remote::client::Client;
use relay_remote::link::Link;
use relay_remote::proto::Info;
use relay_remote::tls::Identity;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Bind { pub machine: String, pub cwd: String }

/// What the poller last heard from a machine.
#[derive(Default, Clone)]
pub struct Seen { pub info: Option<Info>, pub pending: Vec<Value>, pub error: Option<String>, pub info_at: Option<Instant>, pub fails: u8 }
/// Agent `p`'s program on a machine, or why it does not run there: only Claude Code may be missing without the server
/// saying so.
pub fn bin_on(info: &Info, p: &dyn agent_core::AgentProvider, machine: &str) -> Result<String, String> {
    if p.id() == crate::agents::FIRST { return Ok(info.claude.clone()); }
    let why = match info.agents.get(p.id()) {
        None => "err.machine_agent_old",
        Some(a) if a.version.is_empty() => "err.machine_agent_missing",
        Some(a) if !a.signed_in => "err.machine_agent_login",
        Some(a) => return Ok(a.bin.clone()),
    };
    Err(crate::trc_v(why, machine).replace("{agent}", p.name()))
}
impl Seen {
    /// The agents that run there: Claude Code, and the others installed and signed in.
    fn runs(&self) -> Vec<&str> {
        let others = self.info.iter().flat_map(|i| &i.agents).filter(|(_, a)| a.signed_in && !a.version.is_empty()).map(|(id, _)| id.as_str());
        std::iter::once(crate::agents::FIRST).chain(others).collect()
    }
    /// One poll's cards: a failed poll keeps the last list, a machine that fails 3 times in a row has none.
    fn heard_cards(&mut self, r: Result<Vec<Value>, String>) {
        match r {
            Ok(p) => { self.pending = p; self.error = None; self.fails = 0; }
            Err(e) => { self.fails = self.fails.saturating_add(1); if self.fails >= 3 { self.pending.clear(); } self.error = Some(e); }
        }
    }
}

pub struct Machines {
    pub id: Identity,
    file: PathBuf,
    pub binds: Mutex<HashMap<String, Bind>>,
    pub seen: Mutex<HashMap<String, Seen>>,
    /// The machines a poll waits for.
    asking: Mutex<std::collections::HashSet<String>>,
    /// Per machine its claude.ai logins as last read (session/account.rs read_there) and when: [{dir, email, limits}].
    logins: Mutex<HashMap<String, (Instant, Vec<Value>)>>,
    /// Requests the Mac answered on its own card, as (conversation, request id): the server's twin of that card stays
    /// hidden until a poll no longer brings it, else it shows from the answer until the server catches up.
    answered: Mutex<Vec<(Value, Value)>>,
    /// The conversations followed through their broker's host (session/host.rs), by key: for those the host's state is the
    /// truth about cards, and the poll's list is only as old as its last round.
    links: Mutex<HashMap<String, Arc<Link>>>,
    /// How each of those answers its own questions, as its host's state last said (pending.rs AUTO_MODES, "" asks the
    /// user). The host keeps it, so the phone and this Mac show the same.
    pub autos: Mutex<HashMap<String, String>>,
}
/// How old a machine's logins may get before the next read: as this Mac's own limits (the webview's poll).
const LOGINS_EVERY: Duration = Duration::from_secs(300);

/// A machine's addresses in the order they are tried: `hosts`, or for settings written before there were several only
/// `host`. Empty when it has none.
pub fn hosts(m: &Value) -> Vec<String> {
    match m["hosts"].as_array().filter(|a| !a.is_empty()) {
        Some(a) => a.iter().map(|h| h.as_str().unwrap_or("").to_string()).collect(),
        None => m["host"].as_str().filter(|h| !h.is_empty()).map(String::from).into_iter().collect(),
    }
}
/// Writes `hosts` (read from `host` when it is not there) and keeps `host` the first of them, which older builds read.
pub fn normalize(m: &mut Value) {
    let h = hosts(m);
    if let Some(first) = h.first() { m["host"] = json!(first); m["hosts"] = json!(h); }
}
/// The address of a machine that last answered, one of its `hosts` (the row's "via"); None before any did.
pub fn via(m: &Value) -> Option<String> {
    let (fp, port) = (m["fp"].as_str()?, m["port"].as_u64()? as u16);
    let used = relay_remote::client::last_good(fp)?;
    hosts(m).into_iter().find(|h| relay_remote::proto::addr(h, port) == used)
}

/// A machine from settings.machines that is complete: id, addresses, 64-hex fingerprint.
pub fn valid(m: &Value) -> bool {
    let s = |k: &str| m[k].as_str().unwrap_or("");
    let hex = |v: &str, n: usize| v.len() == n && v.chars().all(|c| c.is_ascii_hexdigit());
    let host = |h: &String| !h.is_empty() && h.len() <= 253 && h.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c));
    let hosts = hosts(m);
    hex(s("id"), 12) && hex(s("fp"), 64) && !hosts.is_empty() && hosts.iter().all(host) && m["port"].as_u64().is_some_and(|p| (1..=65535).contains(&p))
        && s("name").chars().count() <= 60
        && crate::mirror::valid(m)
}

/// A machine paired for shared vaults only: no mirror, no conversations.
pub fn shared_only(m: &Value) -> bool { m["sharedOnly"] == true }
/// The machines that get this Mac's mirror and may run its conversations: every one but those for shared vaults only.
pub fn runners(settings: &Value) -> impl Iterator<Item = &Value> {
    settings["machines"].as_array().into_iter().flatten().filter(|m| !shared_only(m))
}

/// Where a conversation runs on a machine: its bind's folder (one bound before the mirror kept its own), else the
/// vault's mirror there.
pub fn cwd_or_vault(cwd: String, info: &Info) -> String {
    if cwd.is_empty() { format!("{}/vault", info.work) } else { cwd }
}
/// The vault's folder and its memory's on a machine: its mirror.
pub fn roots_on(info: &Info) -> [String; 2] {
    [format!("{}/vault", info.work), format!("{}/memory", info.work)]
}
/// A transcript moving to another place: each `from` folder becomes its `to`, so the paths in the history point at
/// files that exist where the conversation goes on. Whole folders only: not where a name goes on (`Vault2`, `Vault.bak`),
/// anywhere else, also inside a tool's output quoted twice (`\"/Users/me/Vault\"`).
pub fn rewrite(t: &str, from: &[String; 2], to: &[String; 2]) -> String {
    let mut s = t.to_string();
    for (a, b) in from.iter().zip(to) {
        if a.is_empty() || a == b { continue; }
        let (mut out, mut rest) = (String::with_capacity(s.len()), s.as_str());
        while let Some(i) = rest.find(a.as_str()) {
            let after = &rest[i + a.len()..];
            let whole = !after.chars().next().is_some_and(|c| c.is_alphanumeric() || "-_.".contains(c));
            out.push_str(&rest[..i]);
            out.push_str(if whole { b } else { a });
            rest = after;
        }
        out.push_str(rest);
        s = out;
    }
    s
}

/// Which conversation runs on which machine, in Relay's data folder.
pub const BINDS: &str = "remote.json";
impl Machines {
    /// `binds`: what remote.json holds (`BINDS`).
    pub fn new(data: &Path, binds: HashMap<String, Bind>) -> std::io::Result<Machines> {
        let id = Identity::load_or_create(data, "remote-identity")?;
        let file = data.join(BINDS);
        Ok(Machines { id, file, binds: Mutex::new(binds), seen: Default::default(), asking: Default::default(), logins: Default::default(), answered: Default::default(), links: Default::default(), autos: Default::default() })
    }
    fn save(&self, b: &HashMap<String, Bind>) { if let Err(e) = crate::util::write_file(&self.file, serde_json::to_string(b).unwrap_or_default()) { eprintln!("{BINDS}: {e}"); } }

    pub fn client(&self, m: &Value) -> Client {
        Client::with_hosts(&hosts(m), m["port"].as_u64().unwrap_or(0) as u16, m["fp"].as_str().unwrap_or(""), self.id.clone())
    }
    /// The machine with this id in the settings.
    pub fn find(settings: &Value, id: &str) -> Option<Value> {
        settings["machines"].as_array()?.iter().find(|m| m["id"] == id).cloned()
    }

    pub fn bind_of(&self, key: &str) -> Option<Bind> { self.binds.lock().unwrap().get(key).cloned() }
    /// The machine a conversation runs on without a pick: the one chosen in Settings › Machines as where new
    /// conversations run (`machines_default`, "" this Mac).
    pub fn default_for(settings: &Value) -> Option<Value> {
        runners(settings).find(|m| m["id"] == settings["machines_default"] && m["id"] != "").cloned()
    }
    /// Machine `id` goes: nothing starts there without a pick any more, conversations nor the orchestrator's workers,
    /// and its automations run on this Mac.
    pub fn unset(settings: &mut Value, id: &str) {
        if settings["machines_default"] == id { settings["machines_default"] = json!(""); }
        if settings["orch"]["machine"] == id { settings["orch"]["machine"] = json!(""); }
        automations_home(settings, |m| m != id);
    }
    /// The conversation's machine: its bind, or a new one for a conversation without a session on this Mac yet, on the
    /// machine picked (`choice`: Some("") this Mac, Some(id) a machine) or else the default. cwd "" means the vault's
    /// mirror there, which the caller knows from its Info. The default only when `agent` runs there, as last heard.
    pub fn bind_for(&self, settings: &Value, agent: &str, key: &str, local_session: bool, choice: Option<&str>) -> Option<(Value, Bind)> {
        if let Some(b) = self.bind_of(key) { return Some((Self::find(settings, &b.machine)?, b)); }
        if local_session { return None; }
        let m = match choice { Some("") => return None, Some(id) => runners(settings).find(|m| m["id"] == id)?.clone(), None => Self::default_for(settings).filter(|m| self.seen.lock().unwrap().get(m["id"].as_str().unwrap_or("")).map_or(agent == crate::agents::FIRST, |s| s.runs().contains(&agent)))? };
        Some((m.clone(), Bind { machine: m["id"].as_str()?.into(), cwd: String::new() }))
    }
    /// Every machine that runs conversations with what the poller last heard: {id, name, online, default: whether a
    /// conversation runs there without a pick, runs: the agents ready there}, for the composer's pick. No network.
    pub fn status_list(&self, settings: &Value) -> Value {
        let seen = self.seen.lock().unwrap();
        let def = Self::default_for(settings).and_then(|m| m["id"].as_str().map(String::from));
        json!(runners(settings).map(|m| {
            let id = m["id"].as_str().unwrap_or("");
            let s = seen.get(id);
            json!({"id": id, "name": m["name"], "online": s.is_some_and(|s| s.info.is_some() && s.error.is_none()),
                "default": def.as_deref() == Some(id), "runs": s.cloned().unwrap_or_default().runs()})
        }).collect::<Vec<_>>())
    }
    pub fn set_bind(&self, key: &str, b: Bind) { let mut m = self.binds.lock().unwrap(); m.insert(key.into(), b); self.save(&m); }
    pub fn unbind(&self, key: &str) { let mut m = self.binds.lock().unwrap(); if m.remove(key).is_some() { self.save(&m); } }

    /// The machine's Info: the poller's, else asked now.
    pub fn info(&self, m: &Value) -> Result<Info, String> {
        let id = m["id"].as_str().unwrap_or("").to_string();
        if let Some(s) = self.seen.lock().unwrap().get(&id) {
            // the poller asked a moment ago and got nothing: say so now, rather than after a connect timeout
            if let Some(e) = &s.error { return Err(e.clone()); }
            if let Some(i) = &s.info { return Ok(i.clone()); }
        }
        let i = self.client(m).info()?;
        self.seen.lock().unwrap().entry(id).or_default().info = Some(i.clone());
        Ok(i)
    }
    /// The machine's claude.ai logins as last read, its own first; none when never read or from before accounts.
    pub fn accounts_of(&self, id: &str) -> Vec<Value> { self.logins.lock().unwrap().get(id).map(|(_, v)| v.clone()).unwrap_or_default() }
    pub fn set_accounts(&self, id: &str, v: Vec<Value>) { self.logins.lock().unwrap().insert(id.into(), (Instant::now(), v)); }
    /// The machines that run conversations, answer, and whose logins are due a read.
    pub fn logins_due(&self, settings: &Value) -> Vec<String> {
        let (seen, logins) = (self.seen.lock().unwrap(), self.logins.lock().unwrap());
        runners(settings).filter_map(|m| m["id"].as_str()).filter(|id| seen.get(*id).is_some_and(|s| s.info.is_some() && s.error.is_none()))
            .filter(|id| logins.get(*id).is_none_or(|(t, _)| t.elapsed() > LOGINS_EVERY)).map(String::from).collect()
    }
    pub fn link(&self, key: &str) -> Option<Arc<Link>> { self.links.lock().unwrap().get(key).cloned() }
    pub fn host(&self, key: &str, link: Arc<Link>) { self.links.lock().unwrap().insert(key.into(), link); }
    pub fn unhost(&self, key: &str) { self.links.lock().unwrap().remove(key); }
    /// Every machine's open cards, as the poller last saw them: not those of a conversation followed through its host.
    pub fn pending(&self) -> Vec<Value> {
        let answered = self.answered.lock().unwrap();
        let links = self.links.lock().unwrap();
        self.seen.lock().unwrap().values().flat_map(|s| s.pending.clone()).filter(|c| !is_answered(&answered, c) && !c["project"].as_str().is_some_and(|k| links.contains_key(k))).collect()
    }
    /// The Mac answered `card` (its own, not the server's): hide the server's twin from now on.
    pub fn answered_here(&self, card: &Value) {
        if card["request_id"].is_string() { self.answered.lock().unwrap().push((card["project"].clone(), card["request_id"].clone())); }
    }
    /// The machine that holds a card.
    pub fn pending_owner(&self, id: &str) -> Option<String> {
        self.seen.lock().unwrap().iter().find(|(_, s)| s.pending.iter().any(|p| p["id"] == id)).map(|(m, _)| m.clone())
    }
    /// The conversations bound to a machine.
    pub fn keys_on(&self, id: &str) -> Vec<String> { self.binds.lock().unwrap().iter().filter(|(_, b)| b.machine == id).map(|(k, _)| k.clone()).collect() }
    pub fn forget(&self, id: &str) {
        self.seen.lock().unwrap().remove(id);
        self.logins.lock().unwrap().remove(id);
        let mut b = self.binds.lock().unwrap();
        b.retain(|_, x| x.machine != id);
        self.save(&b);
    }
    /// Conversation key -> machine name, id and folder, for the composer's pick.
    pub fn chat_machines(&self, settings: &Value) -> Value {
        let b = self.binds.lock().unwrap();
        json!(b.iter().filter_map(|(k, x)| Some((k.clone(), json!({"machine": Self::find(settings, &x.machine)?["name"], "id": x.machine, "cwd": x.cwd})))).collect::<serde_json::Map<_, _>>())
    }

    /// The machines to `poll` now, each on a thread of its own: not one whose last poll still waits for its answer.
    pub fn to_poll(&self, settings: &Value) -> Vec<Value> {
        let list = settings["machines"].as_array().cloned().unwrap_or_default();
        self.seen.lock().unwrap().retain(|k, _| list.iter().any(|m| m["id"] == k.as_str()));
        let mut asking = self.asking.lock().unwrap();
        list.into_iter().filter(|m| asking.insert(m["id"].as_str().unwrap_or("").into())).collect()
    }
    /// One machine asked: its cards every time, its Info when there is none or it is a minute old. One for shared vaults
    /// only runs no conversation, so has no cards: its Info alone says whether it answers (a vault admin may not ask a
    /// server for cards). A machine that just did not answer is not asked twice.
    pub fn poll(&self, m: &Value) {
        let (id, c) = (m["id"].as_str().unwrap_or("").to_string(), self.client(m));
        let stale = self.seen.lock().unwrap().get(&id).is_none_or(|s| s.info_at.is_none_or(|t| t.elapsed() > Duration::from_secs(60)));
        let info = if stale { Some(c.info()) } else { None };
        let pending = match &info { _ if shared_only(m) => None, Some(Err(e)) => Some(Err(e.clone())), _ => Some(c.pending()) };
        {
            let mut seen = self.seen.lock().unwrap();
            let s = seen.entry(id.clone()).or_default();
            match info { Some(Ok(i)) => { s.info = Some(i); s.info_at = Some(Instant::now()); s.error = None; } Some(Err(e)) => { s.error = Some(e); s.info_at = None; } None => {} }
            if let Some(r) = pending { s.heard_cards(r); }
        }
        self.asking.lock().unwrap().remove(&id);
        // a twin the server has closed is gone for good: forget its answer
        let all: Vec<Value> = self.seen.lock().unwrap().values().flat_map(|s| s.pending.clone()).collect();
        self.answered.lock().unwrap().retain(|a| all.iter().any(|c| is_answered(std::slice::from_ref(a), c)));
    }
}

/// The automations on a machine that is not `known` run on this Mac again.
pub fn automations_home(settings: &mut Value, known: impl Fn(&str) -> bool) {
    for a in settings["automations"].as_object_mut().into_iter().flatten().flat_map(|(_, l)| l.as_array_mut().into_iter().flatten()) {
        if a["machine"].as_str().is_some_and(|m| !m.is_empty() && !known(m)) { a["machine"] = json!(""); }
    }
}
fn is_answered(answered: &[(Value, Value)], card: &Value) -> bool {
    card["request_id"].is_string() && answered.iter().any(|(p, r)| *p == card["project"] && *r == card["request_id"])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_machine_that_does_not_answer_holds_up_no_other() {
        let d = std::env::temp_dir().join(format!("relay-to-poll-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let ms = Machines::new(&d, Default::default()).unwrap();
        let s = json!({"machines": [{"id": "asleep"}, {"id": "on"}]});
        assert_eq!(ms.to_poll(&s).len(), 2);
        ms.asking.lock().unwrap().remove("on"); // it answered
        assert_eq!(ms.to_poll(&s), [json!({"id": "on"})], "the other one is still being asked");
        std::fs::remove_dir_all(&d).ok();
    }
    #[test]
    fn one_failed_poll_keeps_the_cards_three_clear_them() {
        let mut s = Seen::default();
        s.heard_cards(Ok(vec![json!({"id": "a"})]));
        s.heard_cards(Err("x".into()));
        s.heard_cards(Err("x".into()));
        assert_eq!(s.pending.len(), 1, "kept through two failures");
        s.heard_cards(Ok(vec![json!({"id": "a"})]));
        s.heard_cards(Err("x".into()));
        s.heard_cards(Err("x".into()));
        assert_eq!(s.pending.len(), 1, "a good poll resets the count");
        s.heard_cards(Err("x".into()));
        assert!(s.pending.is_empty() && s.error.is_some());
    }
    #[test]
    fn the_polls_cards_of_a_conversation_followed_through_its_host_are_not_shown() {
        let dir = std::env::temp_dir().join(format!("relay-machines-links-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let m = Machines::new(&dir, Default::default()).unwrap();
        m.seen.lock().unwrap().insert("m1".into(), Seen { pending: vec![json!({"id": "a", "project": "c:1"}), json!({"id": "b", "project": "c:2"})], ..Default::default() });
        assert_eq!(m.pending().len(), 2);
        m.host("c:1", Arc::new(Link::new("mac")));
        assert_eq!(m.pending().iter().map(|c| c["id"].as_str().unwrap()).collect::<Vec<_>>(), ["b"]);
        m.unhost("c:1");
        assert_eq!(m.pending().len(), 2, "the poll is the truth again once the host is not followed");
        std::fs::remove_dir_all(&dir).ok();
    }
    #[test]
    fn an_answered_request_hides_only_its_twin() {
        let a = [(json!("c:1"), json!("r1"))];
        assert!(is_answered(&a, &json!({"id": "bbb", "project": "c:1", "request_id": "r1"})));
        assert!(!is_answered(&a, &json!({"id": "ccc", "project": "c:1", "request_id": "r2"})));
        assert!(!is_answered(&a, &json!({"id": "ddd", "project": "c:2", "request_id": "r1"})));
        assert!(!is_answered(&[(json!("c:1"), Value::Null)], &json!({"id": "eee", "project": "c:1"})));
    }
    #[test]
    fn rewrite_moves_whole_paths_only() {
        let mac = ["/Users/me/Vault".to_string(), "/Users/me/.claude/projects/-Users-me-Vault/memory".to_string()];
        let srv = ["/w/ab/vault".to_string(), "/w/ab/memory".to_string()];
        let t = r#"{"cwd":"/Users/me/Vault","input":{"file_path":"/Users/me/Vault/Notes/a.md"},"x":"/Users/me/Vault2/b /Users/me/Vault.bak","out":"{\"cwd\": \"/Users/me/Vault\"} in /Users/me/Vault","m":"/Users/me/.claude/projects/-Users-me-Vault/memory/MEMORY.md"}"#;
        let out = rewrite(t, &mac, &srv);
        assert!(out.contains(r#""cwd":"/w/ab/vault""#) && out.contains("/w/ab/vault/Notes/a.md") && out.contains("/w/ab/memory/MEMORY.md"));
        assert!(out.contains(r#"\"/w/ab/vault\""#) && out.ends_with(r#"in /w/ab/vault","m":"/w/ab/memory/MEMORY.md"}"#), "quoted twice, and at a string's end");
        assert!(out.contains("/Users/me/Vault2/b /Users/me/Vault.bak"), "a longer name that only starts the same stays");
        assert_eq!(rewrite(&out, &srv, &mac), t, "and back again");
    }
    #[test]
    fn addresses_read_from_host_or_hosts_and_host_stays_the_first() {
        let old = json!({"id": "0123456789ab", "name": "LServer", "host": "192.168.1.20", "port": 47800, "fp": "a".repeat(64)});
        assert_eq!(hosts(&old), ["192.168.1.20"]);
        let mut m = old.clone();
        normalize(&mut m);
        assert_eq!(m["hosts"], json!(["192.168.1.20"]));
        // two addresses: valid, `host` is the first one, whatever it said before
        m["hosts"] = json!(["100.84.12.7", "192.168.1.20"]);
        normalize(&mut m);
        assert!(valid(&m) && m["host"] == "100.84.12.7" && hosts(&m).len() == 2);
        // no address at all, or an empty list without a host, is not a machine
        for none in [json!({"hosts": [], "host": ""}), json!({"hosts": []})] {
            let mut b = old.clone();
            b["host"] = json!("");
            for (k, v) in none.as_object().unwrap() { b[k] = v.clone(); }
            assert!(!valid(&b), "{none}");
        }
        // an empty list falls back to `host`
        let mut e = old.clone();
        e["hosts"] = json!([]);
        assert!(valid(&e) && hosts(&e) == ["192.168.1.20"]);
        // the client of a machine tries every address
        assert_eq!(Client::with_hosts(&hosts(&m), 47800, &"a".repeat(64), Identity::generate().unwrap()).addr, "100.84.12.7:47800");
        assert_eq!(via(&m), None);
    }
    #[test]
    fn machines_validate_and_bind() {
        // an older settings file still has project folders: ignored
        let m = json!({"id": "0123456789ab", "name": "LServer", "host": "192.168.1.2", "port": 47800, "fp": "a".repeat(64), "folders": {"Orchard": "/home/l/orchard"}});
        assert!(valid(&m));
        for bad in [json!({"host": "a b"}), json!({"port": 0}), json!({"fp": "xyz"}), json!({"hosts": ["192.168.1.2", "a b"]}), json!({"hosts": ["192.168.1.2", ""]}), json!({"hosts": ["192.168.1.2", 7]})] {
            let mut b = m.clone();
            for (k, v) in bad.as_object().unwrap() { b[k] = v.clone(); }
            assert!(!valid(&b), "{bad}");
        }
        let d = std::env::temp_dir().join(format!("relay-machines-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let ms = Machines::new(&d, Default::default()).unwrap();
        let s = json!({"machines": [m]});
        // without a pick or a default: this Mac, also for a project that had a folder there
        assert!(ms.bind_for(&s, "claude", "c:1", false, None).is_none());
        // picked in the composer: that machine, in its vault mirror (cwd "" until its Info is known); this Mac wins too
        assert_eq!(ms.bind_for(&s, "claude", "c:5", false, Some("0123456789ab")).unwrap().1, Bind { machine: "0123456789ab".into(), cwd: String::new() });
        assert!(ms.bind_for(&s, "claude", "c:4", false, Some("")).is_none());
        assert!(ms.bind_for(&s, "claude", "c:8", false, Some("ffffffffffff")).is_none(), "an unknown machine runs nowhere");
        assert_eq!(ms.status_list(&s)[0]["online"], false);
        // where new conversations run by default: a conversation goes there, unless it has a session here or picks this Mac
        let mut g = s.clone();
        g["machines_default"] = json!("0123456789ab");
        assert_eq!(ms.bind_for(&g, "claude", "c:9", false, None).unwrap().1.machine, "0123456789ab");
        assert!(ms.bind_for(&g, "claude", "c:2", true, None).is_none());
        // Codex goes there only once it is installed and signed in there
        let codex = |version: &str, signed_in| Seen { info: Some(Info { agents: [("codex".to_string(), relay_remote::proto::AgentInfo { bin: "/b/codex".into(), version: version.into(), signed_in, sandbox: true, ..Default::default() })].into(), ..Default::default() }), ..Default::default() };
        let there = |s: Seen| { let i = s.info.clone().unwrap(); ms.seen.lock().unwrap().insert("0123456789ab".into(), s); (ms.bind_for(&g, "codex", "c:12", false, None).is_some(), bin_on(&i, crate::agents::get("codex").unwrap(), "LServer")) };
        assert!(ms.bind_for(&g, "codex", "c:12", false, None).is_none(), "not heard yet");
        assert!(matches!(there(Seen { info: Some(Info::default()), ..Default::default() }), (false, Err(e)) if e.contains("LServer") && e.contains("Codex")));
        assert!(matches!(there(codex("", false)), (false, Err(_))) && matches!(there(codex("0.179.0", false)), (false, Err(_))));
        assert_eq!(there(codex("0.179.0", true)), (true, Ok("/b/codex".into())));
        assert_eq!(ms.status_list(&g)[0]["runs"], json!(["claude", "codex"]));
        ms.seen.lock().unwrap().clear();
        assert!(ms.bind_for(&g, "claude", "c:10", false, Some("")).is_none());
        assert_eq!(ms.status_list(&g)[0]["default"], true);
        assert_eq!(ms.status_list(&s)[0]["default"], false);
        // one for shared vaults only: no mirror round, not offered, never the default, a pick of it runs nowhere there
        let mut o = g.clone();
        o["machines"][0]["sharedOnly"] = json!(true);
        assert!(valid(&o["machines"][0]) && shared_only(&o["machines"][0]) && !shared_only(&g["machines"][0]));
        assert_eq!(runners(&o).count(), 0);
        assert_eq!(runners(&g).count(), 1);
        assert!(ms.bind_for(&o, "claude", "c:11", false, None).is_none() && ms.bind_for(&o, "claude", "c:11", false, Some("0123456789ab")).is_none());
        assert_eq!(ms.status_list(&o), json!([]));
        ms.set_bind("c:1", Bind { machine: "0123456789ab".into(), cwd: "/x".into() });
        // once bound, the folder in the bind wins, also after a reload
        assert_eq!(Machines::new(&d, relay_remote::sync::load_state(&d.join(BINDS)).0).unwrap().bind_for(&s, "claude", "c:1", true, None).unwrap().1.cwd, "/x");
        assert_eq!(ms.chat_machines(&s)["c:1"]["machine"], "LServer");
        ms.forget("0123456789ab");
        assert!(ms.bind_of("c:1").is_none());
        std::fs::remove_dir_all(d).ok();
    }
}
