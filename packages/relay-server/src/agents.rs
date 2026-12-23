//! The agents besides Claude Code that run here (Codex). They keep every session in one folder, so a device gets one of
//! its own in its working copy (RAM where there is a RAM disk): its sessions are in the sealed `sessions` with Claude's,
//! its login and settings are links to the server's own. What the agent makes there besides (its index of threads) is
//! only in the working copy, and is made again from the sessions.

use crate::{upgrade, Server};
use agent_core::{AgentProvider, Env};
use relay_remote::broker;
use relay_remote::proto::AgentInfo;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One that is not Claude Code: no logins to choose from, a folder per device.
pub(crate) fn kept_apart(agent: &dyn AgentProvider) -> bool { agent.caps().remote && !agent.caps().switches }

/// `RELAY_<ID>`, else where its installer puts it, else on the PATH ("" nowhere).
fn bin(agent: &dyn AgentProvider, home: &str, path: &str) -> String {
    let named = std::env::var(format!("RELAY_{}", agent.id().to_uppercase())).ok().filter(|b| !b.is_empty());
    named.or_else(|| Some(agent.default_bin(home)).filter(|b| Path::new(b).is_file())).or_else(|| agent_core::which(agent.id(), path)).unwrap_or_default()
}
/// The agent a request about its login or its update names (`agent`): Claude Code without one, as an app from before asks.
pub fn named(req: &Value) -> Result<&'static dyn AgentProvider, String> {
    match req["agent"].as_str() { None => Ok(agent_registry::get_or_first(None)), Some(id) => agent_registry::get(id).ok_or_else(|| format!("no agent {id} here")) }
}
/// Whether `agent`'s own login is here: without a program to ask, what its file says.
pub fn signed_in(agent: &dyn AgentProvider, home: &str) -> bool {
    let env = Env { home, vault: "", path: "", bin: "", pending: Path::new(""), grants: &agent_core::NO_GRANTS, opts: &Value::Null };
    agent.detect(&env).logged_in == Some(true)
}
/// Whether `agent`'s sandbox works here. Only Linux can refuse one: a container's default seccomp profile does.
pub fn sandboxed(agent: &dyn AgentProvider, bin: &str, path: &str) -> bool {
    !cfg!(target_os = "linux") || agent.sandbox_check().is_empty() || upgrade::says(bin, agent.sandbox_check(), path).is_some()
}
/// `agent`'s program here: Claude Code's is the server's own setting.
pub fn program(agent: &dyn AgentProvider, info: &relay_remote::proto::Info) -> String { if kept_apart(agent) { bin(agent, &info.home, &info.path) } else { info.claude.clone() } }
/// Each of them here now: one installed or signed in since the server started counts.
fn here(home: &str, path: &str) -> BTreeMap<String, AgentInfo> {
    agent_registry::PROVIDERS.iter().filter(|a| kept_apart(**a)).map(|a| {
        let bin = bin(*a, home, path);
        let version = if bin.is_empty() { String::new() } else { upgrade::version(&bin, path) };
        (a.id().to_string(), AgentInfo { signed_in: signed_in(*a, home), sandbox: !bin.is_empty() && sandboxed(*a, &bin, path), version, bin, ..Default::default() })
    }).collect()
}

impl Server {
    /// `here`, with what the profile of device `ns`'s laptop says a phone can start.
    pub(crate) fn agents_here(&self, ns: &str) -> BTreeMap<String, AgentInfo> {
        let profile = self.profile(ns).unwrap_or_default();
        let mut agents = here(&self.info.home, &self.info.path);
        for (id, a) in &mut agents {
            let p = &profile["agents"][id];
            let list = |k: &str| serde_json::from_value(p[k].clone()).unwrap_or_default();
            (a.starts, a.models, a.efforts) = (p.is_object() && a.signed_in && !a.version.is_empty(), list("models"), list("efforts"));
        }
        agents
    }
    /// The agent of conversation `key`, running or stopped.
    pub(crate) fn agent_for(&self, key: &str) -> &'static dyn AgentProvider { agent_registry::get_or_first(self.known_agent(key).as_deref()) }
    /// The same by id, None for a conversation that never ran here.
    pub(crate) fn known_agent(&self, key: &str) -> Option<String> {
        broker::load_meta(&broker::meta_path(key)).map(|m| m.provider)
            .or_else(|| { let st = self.sw.lock().unwrap_or_else(|e| e.into_inner()); st.launched.get(key).map(|l| &l.meta.provider).or(st.arrived.get(key)).cloned() })
    }
    /// The agent whose session a request of device `ns` names: by `provider`, else its conversation (`key`, or the one with `sid`).
    pub(crate) fn agent_asked(&self, ns: &str, req: &Value) -> &'static dyn AgentProvider {
        if let Some(p) = req["provider"].as_str() { return agent_registry::get_or_first(Some(p)); }
        let pre = format!("{ns}:");
        let key = match req["key"].as_str() {
            Some(k) => Some(format!("{pre}{k}")),
            None => self.sids.lock().unwrap().iter().find(|(k, s)| k.starts_with(&pre) && req["sid"].as_str() == Some(s.as_str())).map(|(k, _)| k.clone()),
        };
        self.agent_for(key.as_deref().unwrap_or(""))
    }
    fn home_of(&self, ns: &str, agent: &dyn AgentProvider) -> PathBuf { self.mirror.work_of(ns).join(agent.id()) }
    /// Device `ns`'s folder for `agent`, made ready for a start: None for Claude Code, which has the server's logins.
    pub(crate) fn agent_home(&self, ns: &str, agent: &dyn AgentProvider) -> Result<Option<PathBuf>, String> {
        if !kept_apart(agent) { return Ok(None); }
        if !self.mirror.is_open(ns) { return Err(self.locked()); }
        let dir = self.home_of(ns, agent);
        let at = |root: &str| self.mirror.work_of(ns).join(root).join(agent.id());
        agent.device_home(&self.info.home, &dir, &at("sessions"), &at("context")).map_err(|e| format!("{e} on {}", self.info.host))?;
        Ok(Some(dir))
    }
    pub(crate) fn locked(&self) -> String { format!("the vault on {} is locked: it opens when Relay on your laptop connects", self.info.host) }
    /// `f` with what `agent` needs to read device `ns`'s sessions here, those of folder `cwd`.
    pub(crate) fn reading<T>(&self, ns: &str, agent: &dyn AgentProvider, cwd: &str, f: impl FnOnce(&Env) -> T) -> T {
        // a session is filed under the folder as the agent resolves it (/tmp is /private/tmp on a Mac)
        let cwd = std::fs::canonicalize(cwd).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| cwd.to_string());
        let opts = if kept_apart(agent) {
            let dir = self.home_of(ns, agent);
            json!({"account": dir, "accounts": [{"dir": dir}]})
        } else {
            // on whichever login it ran on last (accounts.rs)
            json!({"accounts": self.mirror.projects().iter().filter_map(|p| p.parent()).map(|d| json!({"dir": d})).collect::<Vec<_>>()})
        };
        let bin = program(agent, &self.info);
        let pending = self.data.join("pending");
        f(&Env { home: &self.info.home, vault: &cwd, path: &self.info.path, bin: &bin, pending: &pending, grants: &agent_core::NO_GRANTS, opts: &opts })
    }
}
