//! Every agent provider (packages/agent-*), registered in one place: whoever has a provider's id gets it here.

use agent_core::AgentProvider;
use serde_json::Value;

/// The provider of everything from before the providers: sessions.json strings, old pending files, `t:<sid>`.
pub const FIRST: &str = "claude";

/// In the order of the settings and the composer. A new one is one line here and one in src/agents/index.ts.
pub static PROVIDERS: &[&dyn AgentProvider] = &[&agent_claude::PROVIDER, &agent_codex::PROVIDER, &agent_opencode::PROVIDER, &agent_pi::PROVIDER, &agent_antigravity::PROVIDER];

pub fn get(id: &str) -> Option<&'static dyn AgentProvider> { PROVIDERS.iter().copied().find(|p| p.id() == id) }
/// The one with this id, or Claude Code: what everything from before the providers ran on.
pub fn get_or_first(id: Option<&str>) -> &'static dyn AgentProvider { id.and_then(get).unwrap_or(PROVIDERS[0]) }

/// The ones switched on in the app's settings (`agents.providers`).
pub fn enabled(s: &Value) -> Vec<&'static dyn AgentProvider> {
    PROVIDERS.iter().copied().filter(|p| s["agents"]["providers"][p.id()]["on"] == true).collect()
}
pub fn default_id(s: &Value) -> String { s["agents"]["default"].as_str().unwrap_or(FIRST).to_string() }
