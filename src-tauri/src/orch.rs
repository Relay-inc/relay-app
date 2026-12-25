// The orchestrator in the app: packages/relay-orch does the work, this is what it needs of the app (AppHost), and its
// functions by the app's handle for the rest of the app.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, MutexGuard};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

use super::App;
use relay_orch::{Handle, Host};
pub use relay_orch::{
    alive, checks, flags, guest, is_orch, is_worker, may_follow, source, thread_conv, thread_of, turn_ended, turn_started, Destination, Origin, OriginKind, Pipe, RepoIn, Shared, Validate, Worker, COORD,
};

struct AppHost(AppHandle);
impl AppHost {
    fn st(&self) -> State<'_, App> { self.0.state::<App>() }
}
impl Host for AppHost {
    fn data(&self) -> PathBuf { super::data_dir(&self.0) }
    fn lock(&self) -> MutexGuard<'_, ()> { self.st().inner().orch.lock().unwrap() }
    fn settings(&self) -> Value { self.st().settings.lock().unwrap().clone() }
    fn vault(&self) -> Result<String, String> { super::need_vault(&self.st()) }
    fn shared(&self, vault: &str) -> Shared { shared(&self.0, vault) }
    fn repo_projects(&self, vault: &str) -> HashMap<String, String> { super::repo_projects(vault) }
    fn path(&self) -> String { self.st().path.clone() }
    fn emit(&self, event: Value) { self.0.emit("orch", event).ok(); }

    fn provider(&self, key: &str, asked: &str) -> &'static dyn agent_core::AgentProvider { super::provider_of(&self.st(), key, Some(asked)) }
    fn processes(&self) -> Vec<(String, bool)> { self.st().procs.lock().unwrap().iter().map(|(k, p)| (k.clone(), p.turns.busy())).collect() }
    fn process_tainted(&self, key: &str) -> bool { self.st().procs.lock().unwrap().get(key).is_some_and(|p| p.tainted) }
    fn turn(&self, key: &str, name: &str, model: &str, taint: bool, text: &str) -> Result<bool, String> { super::spawn_or_get(&self.0, key, name, model, taint, text) }
    fn kill(&self, key: &str) {
        if let Some(mut p) = self.st().procs.lock().unwrap().remove(key) { p.child.kill().ok(); }
    }
    fn forget_session(&self, key: &str) {
        let st = self.st();
        let mut sids = st.sids.lock().unwrap();
        if sids.remove(key).is_some() { super::save_sids(&self.0, &sids); }
    }
    fn reply(&self, key: &str, pid: u32, rid: &Value, reply: Value) { super::pipe_reply(&self.0, key, pid, rid, Ok(reply)) }

    fn confirm(&self, key: &str, pid: u32, action: &str, args: &Value) -> Result<(), String> { crate::actions::confirm(&self.0, key, pid, action, args) }
    fn board(&self, project: &str, tool: &str, args: &Value) -> Result<String, String> { pipe_webview(&self.0, project, tool, args) }
    fn post_answer(&self, reference: &Value, md: &str) { crate::mentions::post_answer(&self.0, reference, md) }
    fn turn_over(&self, reference: &Value) { crate::slack::turn_over(&self.0, reference) }

    fn gh(&self, args: &[&str]) -> Result<String, String> { super::gh(&self.st(), args) }
    fn review(&self, provider: Option<&str>, dir: &str, system: &str, text: &str) -> Result<String, String> { super::review_blocking(&self.0, provider, dir, system, text) }
    fn write(&self, provider: Option<&str>, system: &str, text: &str) -> Result<String, String> { super::write_blocking(&self.0, provider, system, text) }
}
fn host(app: &AppHandle) -> Handle { Arc::new(AppHost(app.clone())) }

/// The vault-wide files only the coordinator writes, from the vault's own mapping (see vault.rs): the project index
/// (work-state) and the reminders file, plus the brain's core rules and generated index as folders. Absolute paths.
pub fn shared(app: &AppHandle, vault: &str) -> Shared {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    let map = super::vault_map(&s, vault);
    let files = ["workState", "reminders"].iter().filter_map(|k| map[*k].as_str()).filter(|p| !p.is_empty())
        .map(|p| super::vault::resolve(vault, p).to_string_lossy().into_owned()).collect();
    let dirs = super::brain(vault).map(|b| vec![format!("{b}/rules/core"), format!("{b}/index")]).unwrap_or_default();
    Shared { files, dirs }
}
/// Long enough for a runner pass that holds the board (the panel's actions wait for it too).
const PIPE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Have the main window's pipeline runner do a tool call (`pipe-tool`) and wait for its answer.
pub fn pipe_webview(app: &AppHandle, project: &str, tool: &str, args: &Value) -> Result<String, String> {
    crate::windows::ask(app, "main", "pipe-tool", json!({"project": project, "tool": tool, "args": args}), PIPE_TIMEOUT)
}

pub fn load(app: &AppHandle) -> Vec<Worker> { relay_orch::load(&host(app)) }
pub fn worker_of(app: &AppHandle, key: &str) -> Option<Worker> { relay_orch::worker_of(&host(app), key) }
pub fn agent_of(app: &AppHandle, key: &str) -> String { relay_orch::agent_of(&host(app), key) }
pub fn tainted(app: &AppHandle, key: &str) -> bool { relay_orch::tainted(&host(app), key) }
pub fn control(app: &AppHandle, key: &str, pid: u32, rid: Value, m: &Value) { relay_orch::control(&host(app), key, pid, rid, m) }
#[cfg(feature = "selftest")]
pub fn inject(app: &AppHandle, key: &str, name: &str, t: &str, model: &str, taint: bool) -> Result<(), String> { relay_orch::inject(&host(app), key, name, t, model, taint) }
pub fn turn_end(app: &AppHandle, key: &str, last: &str) { relay_orch::turn_end(&host(app), key, last) }
pub fn exited(app: &AppHandle, key: &str) { relay_orch::exited(&host(app), key) }
pub fn resume(app: &AppHandle, key: &str, model: &str) { relay_orch::resume(&host(app), key, model) }
pub fn flush(app: &AppHandle, key: &str) { relay_orch::flush(&host(app), key) }
pub fn flush_all(app: &AppHandle) { relay_orch::flush_all(&host(app)) }
pub fn watch(app: &AppHandle) { relay_orch::watch(&host(app)) }
pub fn forget(app: &AppHandle, key: &str) { relay_orch::forget(&host(app), key) }
pub fn stop(app: &AppHandle, worker: &str) -> bool { relay_orch::stop(&host(app), worker) }
pub fn restart(app: &AppHandle, worker: &str) -> Result<Worker, String> { relay_orch::restart(&host(app), worker) }
pub fn ask_report(app: &AppHandle, worker: &str) -> Result<(), String> { relay_orch::ask_report(&host(app), worker) }
pub fn set_answer(app: &AppHandle, key: &str, answer: String) -> Result<Option<Worker>, String> { relay_orch::set_answer(&host(app), key, answer) }
pub fn retask(app: &AppHandle, worker: &str, task: String) -> Result<(), String> { relay_orch::retask(&host(app), worker, task) }
#[allow(clippy::too_many_arguments)]
pub fn start_routed(app: &AppHandle, title: String, task: String, project: String, repo: Option<String>, agent: String, model: Option<String>, origin: Origin, destination: Destination) -> Result<Worker, String> {
    relay_orch::start_routed(&host(app), title, task, project, repo, agent, model, origin, destination)
}
pub fn start_thread(app: &AppHandle, title: String, text: String, project: Option<String>, origin: Origin) -> Result<Worker, String> { relay_orch::start_thread(&host(app), title, text, project, origin) }
pub fn thread_say(app: &AppHandle, key: &str, text: &str) -> Result<(), String> { relay_orch::thread_say(&host(app), key, text) }
pub fn set_post(app: &AppHandle, key: &str, on: bool) -> Option<Worker> { relay_orch::set_post(&host(app), key, on) }
pub fn dispatch_ticket(app: &AppHandle, title: String, task: String, project: String, model: Option<String>, pipe: Pipe) -> Result<Worker, String> { relay_orch::dispatch_ticket(&host(app), title, task, project, model, pipe) }
pub fn pipe_say(app: &AppHandle, project: &str, t: &str) -> Result<(), String> { relay_orch::pipe_say(&host(app), project, t) }
pub fn pipe_reset(app: &AppHandle, project: &str, t: &str) -> Result<(), String> { relay_orch::pipe_reset(&host(app), project, t) }
pub fn pipe_message(app: &AppHandle, worker: &str, t: &str) -> Result<(), String> { relay_orch::pipe_message(&host(app), worker, t) }
pub fn pr_status(app: &AppHandle, key: &str) -> Result<Value, String> { relay_orch::pr_status(&host(app), key) }
pub fn adopt(app: &AppHandle, key: &str) -> Result<Option<Worker>, String> { relay_orch::adopt(&host(app), key) }
pub fn republish(app: &AppHandle, key: &str) -> Result<Worker, String> { relay_orch::republish(&host(app), key) }
pub fn set_board(app: &AppHandle, key: &str, mark: String) -> Option<Worker> { relay_orch::set_board(&host(app), key, mark) }

#[cfg(test)]
mod tests {
    #[test]
    fn the_capture_prompt_has_no_placeholders() { assert!(!crate::CAPTURE_PROMPT.contains("{{") && !crate::CAPTURE_PROMPT.ends_with('\n')); }
}
