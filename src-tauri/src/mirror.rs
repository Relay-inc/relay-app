// The mirror of a work machine (relay-server mirror.rs): what this Mac keeps in sync there, so an agent on the
// machine knows what Claude Code here knows. Every paired machine has one, but one for shared vaults only. Four roots:
//   context  ~/.claude/CLAUDE.md, skills, agents, commands      this Mac -> machine, an exact copy
//   plugins  the switched-on plugins (installed_plugins.json)   this Mac -> machine, an exact copy
//   vault    the vault, minus .obsidian, .git and the excludes  both ways, a conflict copy when both changed
//   memory   the vault's auto memory                            both ways, MEMORY.md merged line by line
// The machine keeps them sealed with this Mac's key (mirror-<id>.key here, never stored there) and unpacks them on
// a RAM disk while unlocked. Hooks, transcripts, MCP servers and repos never go: a repo's Claude files belong in git.

use relay_remote::client::Client;
use relay_remote::proto::Info;
use relay_remote::sync::{self, Filter, Guard, Manifest, Mode, Report, Walker};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const ROOTS: [(&str, Mode); 4] = [("context", Mode::Replica), ("plugins", Mode::Replica), ("vault", Mode::TwoWay), ("memory", Mode::TwoWay)];

/// What the last rounds did, per machine, for Settings › Machines.
/// `held`: the deletes of the last round that wait for the user (sync::Guard), as "<root>/<path>".
#[derive(Default, Clone, serde::Serialize)]
pub struct Status { pub at: i64, pub pushed: usize, pub pulled: usize, pub conflicts: Vec<String>, pub skipped: Vec<String>, pub errors: Vec<String>, pub held: Vec<String>, pub locked: bool, pub in_ram: bool }

/// Where a running round is, per machine: root `step` of 4, `done` of `total` files (total 0: still comparing).
#[derive(Clone, serde::Serialize)]
pub struct Progress { pub root: &'static str, pub step: usize, pub done: usize, pub total: usize }

#[derive(Default)]
/// `allow`: per machine the held deletes the user let through (`<root>/<path>`), for its next round that gets through.
pub struct Mirrors { walkers: Mutex<HashMap<String, Walker>>, pub status: Mutex<HashMap<String, Status>>, pub progress: Mutex<HashMap<String, Progress>>, busy: Mutex<HashMap<String, u64>>, allow: Mutex<HashMap<String, Vec<String>>>,
    // `busy`: the machines a round runs for, each by its round's number: `forget` takes it out, so a round that is still
    // at work then keeps nothing (see `runs`)
    // `asked`: the machines whose next round does not wait for its interval; `last`: when each one's last round ended
    asked: Mutex<std::collections::HashSet<String>>, last: Mutex<HashMap<String, std::time::Instant>>,
    // `revs`: "<machine>/<root>" -> the revision of its manifest at the end of a round that settled everything: the next
    // round asks for the manifest only if that changed (and only when nothing here changed either)
    revs: Mutex<HashMap<String, String>> }

/// Where a round keeps what it deletes or mostly empties here: <data>/mirror-trash/<machine>/<round's minute>/<root>/<path>.
fn trash(data: &Path, id: &str) -> PathBuf { data.join("mirror-trash").join(id) }
/// Rounds kept that long, the older ones go at the start of a round.
const TRASH_DAYS: i64 = 30;

/// The machine's excluded vault folders (relative paths).
pub fn excludes(m: &Value) -> Vec<String> {
    m["mirror"]["exclude"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(|x| x.trim_matches('/').to_string()).filter(|x| sync::safe_rel(x)).collect()
}
/// Minutes between a machine's rounds, 0 = all the time (a round every few seconds).
pub fn every(m: &Value) -> u64 { m["mirror"]["every"].as_u64().unwrap_or(0) }
/// The longest interval: a day.
pub const EVERY_MAX: u64 = 24 * 60;
pub fn valid(m: &Value) -> bool {
    let x = &m["mirror"];
    x.is_null() || (x["every"].is_null() || x["every"].as_u64().is_some_and(|n| n <= EVERY_MAX)) && (x["exclude"].is_null() || x["exclude"].as_array().is_some_and(|a| a.len() <= 100 && a.iter().all(|e| e.as_str().is_some_and(|s| s.len() <= 300 && sync::safe_rel(s.trim_matches('/'))))))
}

fn home() -> String { std::env::var("HOME").unwrap_or_default() }
/// This Mac's key for a machine's mirror, made the first time.
pub fn key(data: &Path, id: &str) -> Result<String, String> {
    let p = data.join(format!("mirror-{id}.key"));
    match std::fs::read_to_string(&p) {
        Ok(k) if k.trim().len() == 64 => Ok(k.trim().into()),
        // a new key here would make the server's mirror unusable: the file is kept for a person to look at
        Ok(_) => Err(format!("the mirror key file {} is damaged (empty or not a key)", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let k = relay_remote::tls::random_key();
            // private from its first byte, whole before it has its name: a crash leaves no half key to mistake for a damaged one
            let tmp = p.with_extension("key.tmp");
            use crate::platform::OpenOptionsExt;
            std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)
                .and_then(|mut f| { std::io::Write::write_all(&mut f, k.as_bytes())?; f.sync_all() }).and_then(|_| std::fs::rename(&tmp, &p)).map_err(|e| e.to_string())?;
            Ok(k)
        }
        Err(e) => Err(format!("the mirror key file {} is damaged or unreadable: {e}", p.display())),
    }
}

/// The switched-on plugins and where they are installed, from ~/.claude: [(name@marketplace, install path)].
pub fn plugins() -> Vec<(String, PathBuf)> {
    let read = |p: String| crate::util::read_json::<Value>(p);
    let settings = read(format!("{}/.claude/settings.json", home()));
    let installed = read(format!("{}/.claude/plugins/installed_plugins.json", home()));
    let on: Vec<String> = match &settings["enabledPlugins"] {
        Value::Object(m) => m.iter().filter(|(_, v)| v.as_bool().unwrap_or(false)).map(|(k, _)| k.clone()).collect(),
        Value::Array(a) => a.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
        _ => vec![],
    };
    on.into_iter().filter_map(|name| {
        let at = installed["plugins"][&name].as_array()?.iter().find(|i| i["scope"] == "user").or_else(|| installed["plugins"][&name].as_array()?.first())?;
        let path = PathBuf::from(at["installPath"].as_str()?);
        path.is_dir().then_some((name, path))
    }).collect()
}
/// The permission rules here (allow, deny, ask from ~/.claude/settings.json), for the machine's sessions.
pub fn permissions() -> Value {
    rules(&crate::util::read_json::<Value>(format!("{}/.claude/settings.json", home())))
}
/// And the mode a window here starts in (defaultMode, auto when none is set, as a terminal window starts): the
/// machine's `claude -p` would otherwise start in manual and ask for every edit.
fn rules(s: &Value) -> Value {
    let p = &s["permissions"];
    let mut r = json!({"allow": p["allow"].as_array().cloned().unwrap_or_default(), "deny": p["deny"].as_array().cloned().unwrap_or_default(), "ask": p["ask"].as_array().cloned().unwrap_or_default()});
    r["defaultMode"] = json!(p["defaultMode"].as_str().unwrap_or("auto"));
    r
}

/// The local side of a root. Context and plugins are assembled as a folder of symlinks in the app data (the walker
/// follows a linked folder), so the sync sees one root.
fn source(data: &Path, id: &str, root: &str, vault: &str) -> Option<PathBuf> {
    let link = |stage: &Path, name: &str, to: &Path| {
        let at = stage.join(name);
        if std::fs::read_link(&at).ok().as_deref() != Some(to) { std::fs::remove_file(&at).ok(); crate::platform::symlink(to, &at).ok(); }
    };
    match root {
        "context" => {
            let stage = data.join("mirror-stage").join(id).join("context");
            std::fs::create_dir_all(&stage).ok()?;
            let claude = PathBuf::from(home()).join(".claude");
            for name in ["CLAUDE.md", "skills", "agents", "commands"] {
                if claude.join(name).exists() { link(&stage, name, &claude.join(name)); } else { std::fs::remove_file(stage.join(name)).ok(); }
            }
            // what Codex there reads of the user's own (agent-codex device_home)
            let codex = agent_codex::codex_home(&home());
            std::fs::create_dir_all(stage.join("codex")).ok()?;
            for name in ["AGENTS.md", "skills"] {
                if codex.join(name).exists() { link(&stage.join("codex"), name, &codex.join(name)); } else { std::fs::remove_file(stage.join("codex").join(name)).ok(); }
            }
            Some(stage)
        }
        "plugins" => {
            let stage = data.join("mirror-stage").join(id).join("plugins");
            std::fs::remove_dir_all(&stage).ok(); // the set of switched-on plugins may have changed
            std::fs::create_dir_all(&stage).ok()?;
            for (name, path) in plugins() { link(&stage, &name, &path); }
            Some(stage)
        }
        "vault" => (!vault.is_empty()).then(|| PathBuf::from(vault)),
        "memory" => (!vault.is_empty()).then(|| PathBuf::from(format!("{}/.claude/projects/{}/memory", home(), agent_claude::slug(vault)))),
        _ => None,
    }
}
fn filter(root: &str, m: &Value) -> Filter {
    match root {
        "vault" => { let mut f = Filter::for_root(root); f.prefixes = excludes(m); f }
        // a plugin can ship its node_modules or a git checkout: the plugin itself is enough
        _ => Filter::for_root(root),
    }
}

/// The sync state at `p` (`load_base`), for the shared vaults' too.
pub fn read_base(p: &Path) -> Result<Manifest, String> {
    Ok(sync::read_json_state(p).map_err(|e| format!("the sync state {}: {e}. Remove it to sync from scratch", p.display()))?.unwrap_or_default())
}

impl Mirrors {
    fn base_path(data: &Path, id: &str, root: &str) -> PathBuf { data.join("mirror-base").join(id).join(format!("{root}.json")) }
    /// Empty when there is no base yet (a first round); an error when there is one and it is damaged: a round on an
    /// empty base would treat every difference as new, so it does not run.
    fn load_base(data: &Path, id: &str, root: &str) -> Result<Manifest, String> {
        read_base(&Self::base_path(data, id, root))
    }
    fn save_base(data: &Path, id: &str, root: &str, b: &Manifest) -> Result<(), String> {
        let p = Self::base_path(data, id, root);
        sync::write_atomic(&p, &serde_json::to_vec(b).map_err(|e| e.to_string())?, None).map_err(|e| format!("saving the sync state {}: {e}", p.display()))
    }

    /// One round for a machine that answers: unlock its mirror when it is locked, then sync every root.
    pub fn round(&self, data: &Path, m: &Value, client: &Client, info: &Info, vault: &str) -> Status {
        let id = m["id"].as_str().unwrap_or("").to_string();
        static ROUND: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let round = ROUND.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        {
            let mut busy = self.busy.lock().unwrap();
            if busy.contains_key(&id) { return self.status.lock().unwrap().get(&id).cloned().unwrap_or_default(); }
            busy.insert(id.clone(), round);
        }
        let mut st = Status { at: chrono::Utc::now().timestamp(), in_ram: info.in_ram, ..Default::default() };
        // every round, not only when the poller saw it locked: a restarted server is locked before the poller knows
        let unlocked = key(data, &id).and_then(|k| client.unlock(&k)).map_err(|e| st.errors.push(format!("unlock: {e}"))).is_ok();
        st.locked = !unlocked;
        if unlocked {
            let name = m["name"].as_str().unwrap_or("machine").to_string();
            let stamp = chrono::Local::now().format("%Y-%m-%d %H%M").to_string();
            // the folders are named by the minute, so the name sorts by age
            let cutoff = (chrono::Local::now() - chrono::Duration::days(TRASH_DAYS)).format("%Y-%m-%d").to_string();
            for e in std::fs::read_dir(trash(data, &id)).into_iter().flatten().flatten() {
                if e.file_name().to_string_lossy().as_ref() < cutoff.as_str() { std::fs::remove_dir_all(e.path()).ok(); }
            }
            let allowed = self.allow.lock().unwrap().remove(&id).unwrap_or_default();
            let copy = |p: &str| sync::conflict_copy(p, &name, &stamp);
            let mergeable = |p: &str| p.rsplit('/').next() == Some("MEMORY.md");
            for (step, (root, mode)) in ROOTS.into_iter().enumerate() {
                let Some(src) = source(data, &id, root, vault) else { continue };
                if mode == Mode::TwoWay { std::fs::create_dir_all(&src).ok(); }
                let base = match Self::load_base(data, &id, root) { Ok(b) => b, Err(e) => { st.errors.push(format!("{root}: {e}")); continue } };
                // a round with nothing to send stays quiet; only a first round shows its (long) comparing
                let first = base.is_empty();
                let progress = |done, total| { if total > 0 || first { self.progress.lock().unwrap().insert(id.clone(), Progress { root, step: step + 1, done, total }); } };
                // out of the map for the round: another machine's round, and forgetting this one, do not wait for the network
                let mut w = self.walkers.lock().unwrap().remove(&format!("{id}/{root}")).unwrap_or_default();
                let to = trash(data, &id).join(&stamp).join(root);
                let keep = |p: &str, d: &[u8]| sync::write_atomic(&to.join(p), d, None);
                // exactly what the user saw: a delete that came up since waits for its own answer
                let mine: Vec<String> = allowed.iter().filter_map(|h| h.strip_prefix(root)?.strip_prefix('/').map(String::from)).collect();
                let guard = Guard { allow_deletes: false, allowed: &mine, moved: &[], keep: &keep };
                let rev_key = format!("{id}/{root}");
                let at = Self::base_path(data, &id, root);
                let remote = client.root_since(root, self.revs.lock().unwrap().get(&rev_key).cloned()).since_gen(sync::generation(&at));
                let (next, r): (Manifest, Report) = sync::run(mode, &src, &base, &mut w, &filter(root, m), &remote, &copy, &mergeable, &guard, &progress);
                // forgotten meanwhile: a base left behind would stop the first round after pairing it again
                let busy = self.busy.lock().unwrap();
                if busy.get(&id) != Some(&round) { return st; }
                self.walkers.lock().unwrap().insert(rev_key.clone(), w);
                // a round with anything left to retry (an error, a held delete, a change not sent) asks in full next time
                match remote.rev().filter(|_| r.errors.is_empty() && r.held.is_empty() && r.unsent.is_empty()) {
                    Some(v) => { self.revs.lock().unwrap().insert(rev_key, v); }
                    None => { self.revs.lock().unwrap().remove(&rev_key); }
                }
                // only a round that changed something writes: the manifests are megabytes and a round comes every few seconds
                let saved = if next != base { Self::save_base(data, &id, root, &next) } else { Ok(()) };
                if let Err(e) = saved.and_then(|_| if r.restored { sync::keep_generation(&at, &remote.gen()).map_err(|e| e.to_string()) } else { Ok(()) }) { st.errors.push(format!("{root}: {e}")); }
                // a round that failed keeps what the user let through for the next one
                if !r.errors.is_empty() && !mine.is_empty() { self.allow.lock().unwrap().entry(id.clone()).or_default().extend(mine.iter().map(|p| format!("{root}/{p}"))); }
                st.pushed += r.pushed.len() + r.deleted_remote.len();
                st.pulled += r.pulled.len() + r.deleted_local.len() + r.merged.len();
                st.conflicts.extend(r.conflicts.into_iter().map(|c| format!("{root}/{c}")));
                st.skipped.extend(r.skipped.into_iter().map(|c| format!("{root}/{c}")));
                st.errors.extend(r.errors.into_iter().map(|c| format!("{root}: {c}")));
                st.held.extend(r.held.into_iter().map(|c| format!("{root}/{c}")));
            }
        }
        {
            let mut busy = self.busy.lock().unwrap();
            if busy.get(&id) != Some(&round) { return st; }
            busy.remove(&id);
        }
        self.progress.lock().unwrap().remove(&id);
        self.last.lock().unwrap().insert(id.clone(), std::time::Instant::now());
        let mut all = self.status.lock().unwrap();
        // the counts add up over the rounds since the app started, conflicts stay listed
        let prev = all.remove(&id).unwrap_or_default();
        let mut conflicts = prev.conflicts;
        for c in st.conflicts.drain(..) { if !conflicts.contains(&c) { conflicts.push(c); } }
        let st = Status { pushed: prev.pushed + st.pushed, pulled: prev.pulled + st.pulled, conflicts, ..st };
        all.insert(id, st.clone());
        st
    }

    /// The held deletes of a machine the user saw (`seen`, `<root>/<path>`) go through in its next round.
    pub fn allow_deletes(&self, id: &str, seen: Vec<String>) { self.allow.lock().unwrap().entry(id.into()).or_default().extend(seen); self.ask(id); }
    /// A machine's next round does not wait for its interval (a choice made in Settings).
    pub fn ask(&self, id: &str) { self.asked.lock().unwrap().insert(id.into()); }
    /// Whether a machine's round is due: asked for, none yet since the app started, or its interval went by.
    pub fn due(&self, m: &Value) -> bool {
        let id = m["id"].as_str().unwrap_or("");
        let asked = self.asked.lock().unwrap().remove(id);
        asked || self.last.lock().unwrap().get(id).is_none_or(|t| t.elapsed().as_secs() >= every(m) * 60)
    }
    /// The held deletes of a machine are undone instead: out of the base, so the next round sees each file as new on
    /// the side that still has it and copies it back to the other.
    pub fn restore_held(&self, data: &Path, id: &str) {
        let Some(st) = self.status.lock().unwrap().get_mut(id).map(|s| std::mem::take(&mut s.held)) else { return };
        for (root, _) in ROOTS {
            let Ok(mut base) = Self::load_base(data, id, root) else { continue }; // damaged: the next round reports it
            let n = base.len();
            for p in st.iter().filter_map(|h| h.strip_prefix(root)?.strip_prefix('/')) { base.remove(p); }
            if base.len() != n { Self::save_base(data, id, root, &base).ok(); }
        }
        self.ask(id);
    }

    /// Forget this Mac's side of a machine's mirror: the bases (so a new mirror starts from nothing) and the stage.
    pub fn forget(&self, data: &Path, id: &str) {
        let mut busy = self.busy.lock().unwrap(); // held: a round that ends now writes nothing back in between
        busy.remove(id);
        self.progress.lock().unwrap().remove(id);
        std::fs::remove_dir_all(data.join("mirror-base").join(id)).ok();
        std::fs::remove_dir_all(data.join("mirror-stage").join(id)).ok();
        std::fs::remove_dir_all(trash(data, id)).ok();
        self.status.lock().unwrap().remove(id);
        self.walkers.lock().unwrap().retain(|k, _| !k.starts_with(&format!("{id}/")));
        self.revs.lock().unwrap().retain(|k, _| !k.starts_with(&format!("{id}/")));
    }
}

/// The flags a session on a machine with a mirror gets: the context folder (its CLAUDE.md, skills, agents, commands),
/// each plugin, the permissions here, and the vault's memory when it runs in the vault. `cwd` is the session's folder there.
pub fn session_args(info: &Info, cwd: &str) -> (Vec<String>, Vec<(String, String)>) {
    let work = PathBuf::from(&info.work);
    let mut args = vec!["--add-dir".to_string(), work.join("context").to_string_lossy().into_owned()];
    for (name, _) in plugins() { args.extend(["--plugin-dir".into(), work.join("plugins").join(name).to_string_lossy().into_owned()]); }
    let mut settings = json!({"permissions": permissions()});
    if Path::new(cwd).starts_with(work.join("vault")) { settings["autoMemoryDirectory"] = json!(work.join("memory").to_string_lossy()); }
    args.extend(["--settings".into(), settings.to_string()]);
    (args, vec![("CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD".into(), "1".into())])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_validate_and_flags() {
        assert!(valid(&json!({})) && valid(&json!({"mirror": {"exclude": ["Communication/transcripts", "/Archive/"]}})));
        // an older settings file still has the switch: ignored
        assert!(valid(&json!({"mirror": {"on": false}})) && !valid(&json!({"mirror": {"exclude": ["../x"]}})));
        assert_eq!(excludes(&json!({"mirror": {"exclude": ["/Archive/", "a/../b"]}})), vec!["Archive".to_string()]);
        assert!(valid(&json!({"mirror": {"every": 15}})) && !valid(&json!({"mirror": {"every": EVERY_MAX + 1}})) && !valid(&json!({"mirror": {"every": "5"}})));
        assert_eq!((every(&json!({})), every(&json!({"mirror": {"every": 15}}))), (0, 15));
        let info = Info { work: "/w/dev".into(), ..Default::default() };
        let (args, env) = session_args(&info, "/w/dev/vault");
        assert_eq!(&args[..2], ["--add-dir", "/w/dev/context"]);
        let s: Value = serde_json::from_str(args.last().unwrap()).unwrap();
        assert_eq!(s["autoMemoryDirectory"], "/w/dev/memory");
        assert!(s["permissions"]["allow"].is_array());
        assert_eq!(env[0].0, "CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD");
        let (args, _) = session_args(&info, "/home/relay/repos/x");
        assert!(serde_json::from_str::<Value>(args.last().unwrap()).unwrap()["autoMemoryDirectory"].is_null(), "memory only for the vault");
    }
    #[test]
    fn a_round_waits_for_its_interval_unless_asked() {
        let ms = Mirrors::default();
        let (always, slow) = (json!({"id": "m"}), json!({"id": "m", "mirror": {"every": 15}}));
        assert!(ms.due(&slow), "the first round since the app started");
        ms.last.lock().unwrap().insert("m".into(), std::time::Instant::now());
        assert!(ms.due(&always) && !ms.due(&slow));
        ms.ask("m");
        assert!(ms.due(&slow) && !ms.due(&slow), "asked once, one round");
    }
    #[test]
    fn restoring_held_deletes_takes_them_out_of_the_base() {
        let data = std::env::temp_dir().join(format!("relay-mirror-restore-{}", std::process::id()));
        let e = |p: &str| (p.to_string(), sync::Entry { path: p.into(), size: 1, mtime: 0, hash: "h".into() });
        Mirrors::save_base(&data, "m", "vault", &[e("a.md"), e("b.md")].into_iter().collect()).unwrap();
        Mirrors::save_base(&data, "m", "memory", &[e("a.md")].into_iter().collect()).unwrap();
        let ms = Mirrors::default();
        ms.status.lock().unwrap().insert("m".into(), Status { held: vec!["vault/a.md".into()], ..Default::default() });
        ms.restore_held(&data, "m");
        assert_eq!(Mirrors::load_base(&data, "m", "vault").unwrap().keys().collect::<Vec<_>>(), ["b.md"]);
        assert_eq!(Mirrors::load_base(&data, "m", "memory").unwrap().len(), 1, "the same path in another root stays");
        assert!(ms.status.lock().unwrap()["m"].held.is_empty());
        std::fs::remove_dir_all(&data).ok();
    }
    #[test]
    fn a_damaged_sync_base_or_key_is_an_error_not_a_reset() {
        let data = std::env::temp_dir().join(format!("relay-mirror-damaged-{}", std::process::id()));
        std::fs::remove_dir_all(&data).ok();
        assert!(Mirrors::load_base(&data, "m", "vault").unwrap().is_empty(), "no file: a first round");
        let p = Mirrors::base_path(&data, "m", "vault");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"{\"a.md\": tru").unwrap();
        assert!(Mirrors::load_base(&data, "m", "vault").unwrap_err().contains("damaged"));
        assert_eq!(std::fs::read(&p).unwrap(), b"{\"a.md\": tru", "left for a person to look at");
        // the key: made once, never replaced by a new one
        let k = key(&data, "m").unwrap();
        assert_eq!(key(&data, "m").unwrap(), k);
        std::fs::write(data.join("mirror-m.key"), b"short").unwrap();
        assert!(key(&data, "m").unwrap_err().contains("damaged"));
        assert_eq!(std::fs::read(data.join("mirror-m.key")).unwrap(), b"short");
        std::fs::write(data.join("mirror-m.key"), b"").unwrap();
        assert!(key(&data, "m").is_err());
        std::fs::remove_dir_all(&data).ok();
    }
    #[test]
    fn a_machine_session_starts_in_the_mode_of_a_window_here() {
        let r = rules(&json!({"permissions": {"defaultMode": "auto", "allow": ["Read"], "additionalDirectories": ["/x"]}}));
        assert_eq!(r, json!({"allow": ["Read"], "deny": [], "ask": [], "defaultMode": "auto"}));
        assert_eq!(rules(&json!({"permissions": {"allow": ["Read"]}}))["defaultMode"], "auto");
        assert_eq!(rules(&Value::Null), json!({"allow": [], "deny": [], "ask": [], "defaultMode": "auto"}));
    }
}
