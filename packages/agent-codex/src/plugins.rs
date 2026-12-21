//! Codex's plugins and the marketplaces they come from (Settings › Agents › Codex › Plugins), managed with the
//! `codex plugin` CLI, the same lists as Claude Code's (agent-claude plugins.rs). The CLI installs and removes plugins
//! and adds, upgrades and removes marketplaces; it has no scopes, no switch to turn a plugin off and no plugin update,
//! so `can` in the answer leaves those out and the page hides them.

use crate::{pick, AUTH};
use agent_core::Env;
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Stdio};

type R<T> = Result<T, String>;

/// What the page may ask for here (`op` values; "scope": an install takes a scope).
const CAN: [&str; 5] = ["install", "uninstall", "marketplace_add", "marketplace_remove", "marketplace_update"];

/// `op`: `{op: "list"}`, `{op: "install" | "uninstall", plugin}` (`name@marketplace`), `{op: "marketplace_add", source}`,
/// `{op: "marketplace_remove", name}` or `{op: "marketplace_update", name?}`. The answer is `{installed, available,
/// marketplaces, can}`; `changed` says whether a conversation should reload.
pub fn run(env: &Env, op: &Value) -> R<Value> {
    if env.vault.is_empty() || !Path::new(env.bin).is_file() { return Err("codex is not installed".into()); }
    let word = |k: &str| op[k].as_str().map(str::trim).filter(|s| !s.is_empty());
    let need = |k: &str| word(k).ok_or_else(|| format!("{k} is missing"));
    let args: Vec<&str> = match op["op"].as_str().unwrap_or_default() {
        "list" => vec![],
        "install" => vec!["plugin", "add", need("plugin")?, "--json"],
        "uninstall" => vec!["plugin", "remove", need("plugin")?, "--json"],
        "marketplace_add" => vec!["plugin", "marketplace", "add", need("source")?, "--json"],
        "marketplace_remove" => vec!["plugin", "marketplace", "remove", need("name")?, "--json"],
        "marketplace_update" => { let mut a = vec!["plugin", "marketplace", "upgrade"]; a.extend(word("name")); a.push("--json"); a }
        "enable" | "disable" | "update" => return Err("Codex cannot do that from its CLI: turn a plugin off or update it in the codex terminal (/plugins)".into()),
        other => return Err(format!("unknown plugin action {other}")),
    };
    if !args.is_empty() { upgrade_errors(&exec(env, &args)?)?; }
    let parse = |s: &str| serde_json::from_str::<Value>(s).map_err(|e| format!("codex answered something else than JSON: {e}"));
    let all = parse(&exec(env, &["plugin", "list", "--json", "--available"])?)?;
    let markets = parse(&exec(env, &["plugin", "marketplace", "list", "--json"])?)?;
    let mut v = lists(&all, &markets);
    v["changed"] = json!(!args.is_empty());
    Ok(v)
}

/// `marketplace upgrade --json` exits 0 with the marketplaces it could not refresh in `errors`.
fn upgrade_errors(out: &str) -> R<()> {
    let errors: Vec<String> = serde_json::from_str::<Value>(out).ok().and_then(|v| v["errors"].as_array().cloned()).unwrap_or_default()
        .iter().map(|e| e.as_str().map(String::from).unwrap_or_else(|| e["message"].as_str().map(String::from).unwrap_or_else(|| e.to_string()))).collect();
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n")) }
}

/// One `codex plugin …` in the vault, on the login the conversations use. Its failure is the CLI's own sentence.
fn exec(env: &Env, args: &[&str]) -> R<String> {
    let mut cmd = Command::new(env.bin);
    cmd.args(args).current_dir(env.vault).env("PATH", env.path).stdin(Stdio::null());
    if pick(env, "auth", &AUTH) == "chatgpt" { cmd.env_remove("OPENAI_API_KEY").env_remove("CODEX_API_KEY"); }
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() { return Ok(String::from_utf8_lossy(&out.stdout).into()); }
    Err(failure(&String::from_utf8_lossy(&out.stderr), &String::from_utf8_lossy(&out.stdout)))
}

fn failure(stderr: &str, stdout: &str) -> String {
    let text = if stderr.trim().is_empty() { stdout } else { stderr };
    let text = text.trim().trim_start_matches("Error:").trim();
    if text.is_empty() { "codex plugin failed".into() } else { text.into() }
}

/// `plugin list --json --available` and `marketplace list --json` in the shape of Claude Code's lists. The CLI gives no
/// descriptions; the catalogue's `app-<hex>` entries (connectors with no readable name) are left out, and so is a
/// plugin it lists twice.
fn lists(all: &Value, markets: &Value) -> Value {
    let text = |v: &Value, k: &str| v[k].as_str().map(String::from);
    let installed: Vec<Value> = all["installed"].as_array().into_iter().flatten().filter_map(|p| {
        Some(json!({"id": p["pluginId"].as_str()?, "name": p["name"].as_str()?, "marketplace": p["marketplaceName"].as_str().unwrap_or_default(),
            "version": text(p, "version"), "scope": "user", "enabled": p["enabled"] == true, "description": null}))
    }).collect();
    let opaque = |n: &str| n.strip_prefix("app-").is_some_and(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()));
    let mut seen = std::collections::HashSet::new();
    let available: Vec<Value> = all["available"].as_array().into_iter().flatten().filter_map(|p| {
        let name = p["name"].as_str().filter(|n| !opaque(n))?;
        if p["installed"] == true || !seen.insert(p["pluginId"].as_str()?) { return None; }
        Some(json!({"id": p["pluginId"].as_str()?, "name": name, "marketplace": p["marketplaceName"].as_str().unwrap_or_default(),
            "description": null, "installs": null}))
    }).collect();
    let marketplaces: Vec<Value> = markets["marketplaces"].as_array().into_iter().flatten()
        .filter_map(|m| Some(json!({"name": m["name"].as_str()?, "from": text(m, "root")}))).collect();
    json!({"installed": installed, "available": available, "marketplaces": marketplaces, "can": CAN})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_in_claudes_shape() {
        let all = json!({
            "installed": [{"pluginId": "github@openai-curated-remote", "name": "github", "marketplaceName": "openai-curated-remote", "version": "0.1.13", "installed": true, "enabled": true},
                          {"pluginId": "off@local", "name": "off", "marketplaceName": "local", "installed": true, "enabled": false}, {"name": "no-id"}],
            "available": [{"pluginId": "slack@openai-curated-remote", "name": "slack", "marketplaceName": "openai-curated-remote", "installed": false},
                          {"pluginId": "slack@openai-curated-remote", "name": "slack", "marketplaceName": "openai-curated-remote", "installed": false},
                          {"pluginId": "app-6a83901dde98@openai-curated-remote", "name": "app-6a83901dde98", "marketplaceName": "openai-curated-remote", "installed": false},
                          {"pluginId": "app-store@x", "name": "app-store", "marketplaceName": "x", "installed": false},
                          {"pluginId": "github@openai-curated-remote", "name": "github", "installed": true}]});
        let markets = json!({"marketplaces": [{"name": "openai-curated", "root": "/h/.codex/.tmp/plugins"}, {"root": "/x"}]});
        let v = lists(&all, &markets);
        assert_eq!(v["installed"], json!([
            {"id": "github@openai-curated-remote", "name": "github", "marketplace": "openai-curated-remote", "version": "0.1.13", "scope": "user", "enabled": true, "description": null},
            {"id": "off@local", "name": "off", "marketplace": "local", "version": null, "scope": "user", "enabled": false, "description": null}]));
        assert_eq!(v["available"], json!([
            {"id": "slack@openai-curated-remote", "name": "slack", "marketplace": "openai-curated-remote", "description": null, "installs": null},
            {"id": "app-store@x", "name": "app-store", "marketplace": "x", "description": null, "installs": null}]));
        assert_eq!(v["marketplaces"], json!([{"name": "openai-curated", "from": "/h/.codex/.tmp/plugins"}]));
        assert_eq!(v["can"], json!(CAN));
        assert_eq!(lists(&json!({}), &json!({}))["installed"], json!([]));
    }

    #[test]
    fn a_failure_is_the_clis_own_sentence() {
        assert_eq!(failure("Error: plugin `nope` was not found in marketplace `nowhere`\n", ""), "plugin `nope` was not found in marketplace `nowhere`");
        assert_eq!(failure("", ""), "codex plugin failed");
        assert_eq!(upgrade_errors(r#"{"selectedMarketplaces": [], "upgradedRoots": [], "errors": []}"#), Ok(()));
        assert_eq!(upgrade_errors(r#"{"errors": ["git fetch failed", {"message": "no such ref"}]}"#), Err("git fetch failed\nno such ref".into()));
        assert_eq!(upgrade_errors("{}"), Ok(()));
    }

    #[test]
    fn bad_ops_are_refused_before_codex_runs() {
        let pending = std::path::PathBuf::new();
        let env = Env { home: "/h", vault: "/tmp", path: "/usr/bin:/bin", bin: "/bin/sh", pending: &pending, grants: &agent_core::NO_GRANTS, opts: &Value::Null };
        assert!(run(&env, &json!({"op": "install"})).unwrap_err().contains("plugin is missing"));
        assert!(run(&env, &json!({"op": "enable", "plugin": "a@b"})).unwrap_err().contains("Codex cannot"));
        assert!(run(&env, &json!({"op": "nope"})).unwrap_err().contains("unknown"));
    }
}
