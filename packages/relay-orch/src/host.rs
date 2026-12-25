//! What the orchestrator needs of whoever runs it: the conversations' processes, the vault, GitHub and the agents.

use crate::Shared;
use agent_core::AgentProvider;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, MutexGuard};

pub type Handle = Arc<dyn Host>;

pub trait Host: Send + Sync {
    /// The folder with orch.json, orch-queue.json, orch-tainted.json and `pending/` (the permission cards).
    fn data(&self) -> PathBuf;
    /// One writer of those files at a time. Held while `turn` runs, so `turn` must not take it.
    fn lock(&self) -> MutexGuard<'_, ()>;
    /// The settings now (`orch`, `pipelines` and `agents` are read).
    fn settings(&self) -> Value;
    /// The vault's folder, or why there is none.
    fn vault(&self) -> Result<String, String>;
    /// The vault-wide files only the coordinator writes.
    fn shared(&self, vault: &str) -> Shared;
    /// GitHub repo (`owner/repo`, lowercase) -> vault project.
    fn repo_projects(&self, vault: &str) -> HashMap<String, String>;
    /// The PATH the checks run with.
    fn path(&self) -> String;
    /// Tell whoever shows the orchestrator: `{type: "worker", worker}` or `{type: "sent", key, text}`.
    fn emit(&self, event: Value);

    /// The provider conversation `key` runs on, `asked` for one that has not started yet.
    fn provider(&self, key: &str, asked: &str) -> &'static dyn AgentProvider;
    /// The conversations with a process, and whether a turn runs in each.
    fn processes(&self) -> Vec<(String, bool)>;
    /// Whether the conversation's process is marked as holding a stranger's text.
    fn process_tainted(&self, key: &str) -> bool;
    /// Write a turn into a conversation, starting its process when needed. False, and nothing written, while a turn runs.
    fn turn(&self, key: &str, name: &str, model: &str, taint: bool, text: &str) -> Result<bool, String>;
    /// Stop the conversation's process.
    fn kill(&self, key: &str);
    /// Its next process starts a new session.
    fn forget_session(&self, key: &str);
    /// Answer a control request of process `pid`, if that still runs the conversation.
    fn reply(&self, key: &str, pid: u32, rid: &Value, reply: Value);

    /// Ask the user for a yes with a card. Err: no, or nobody to ask.
    fn confirm(&self, key: &str, pid: u32, action: &str, args: &Value) -> Result<(), String>;
    /// Have the board pipeline's runner do a tool call, and wait for its answer.
    fn board(&self, project: &str, tool: &str, args: &Value) -> Result<String, String>;
    /// An end posted in the thread it came from (`reference`: a worker's origin).
    fn post_answer(&self, reference: &Value, md: &str);
    /// A Slack thread's turn ended with nothing to post.
    fn turn_over(&self, reference: &Value);

    fn gh(&self, args: &[&str]) -> Result<String, String>;
    /// A read-only review in checkout `dir`. Err("unsupported"): that provider has none, `write` takes over.
    fn review(&self, provider: Option<&str>, dir: &str, system: &str, text: &str) -> Result<String, String>;
    fn write(&self, provider: Option<&str>, system: &str, text: &str) -> Result<String, String>;
}
