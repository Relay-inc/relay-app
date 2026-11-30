//! Claude Code's plugins and the marketplaces they come from (Settings › Agents › Claude Code › Plugins), managed with
//! the `claude plugin` CLI: Claude's own `/plugin` panel is terminal-only. Every op answers with the lists after it.
//! Not handled here: `plugin configure` (a plugin's own options) and `--accept-command` (a marketplace that installs
//! by running a command), both need the terminal; their refusal text is passed on as it is.

use crate::{account, on_account};
use agent_core::Env;
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Stdio};

type R<T> = Result<T, String>;

/// `op`: `{op: "list"}`, `{op: "install" | "uninstall" | "enable" | "disable" | "update", plugin, scope?}`,
/// `{op: "marketplace_add", source}`, `{op: "marketplace_remove", name}` or `{op: "marketplace_update", name?}`.
/// The answer is `{installed, available, marketplaces}`; `changed` says whether a conversation should reload.
pub fn run(env: &Env, op: &Value) -> R<Value> {
    if env.vault.is_empty() || !Path::new(env.bin).is_file() { return Err("claude is not installed".into()); }
    let word = |k: &str| op[k].as_str().map(str::trim).filter(|s| !s.is_empty());
    let need = |k: &str| word(k).ok_or_else(|| format!("{k} is missing"));
    let scope = word("scope").unwrap_or("user");
    if !["user", "project", "local"].contains(&scope) { return Err(format!("unknown scope {scope}")); }
    let kind = op["op"].as_str().unwrap_or_default();
    let args: Vec<&str> = match kind {
        "list" => vec![],
        "install" | "uninstall" | "update" => vec!["plugin", kind, need("plugin")?, "--json", "-s", scope],
        "enable" | "disable" => vec!["plugin", kind, need("plugin")?, "--json", "-s", scope],
        "marketplace_add" => vec!["plugin", "marketplace", "add", need("source")?, "--json"],
        "marketplace_remove" => vec!["plugin", "marketplace", "remove", need("name")?, "--json"],
        "marketplace_update" => { let mut a = vec!["plugin", "marketplace", "update"]; a.extend(word("name")); a }
        other => return Err(format!("unknown plugin action {other}")),
    };
    if !args.is_empty() { exec(env, &args)?; }
    let all = exec(env, &["plugin", "list", "--json", "--available"])?;
    let markets = exec(env, &["plugin", "marketplace", "list", "--json"])?;
    let parse = |s: &str| serde_json::from_str::<Value>(s).map_err(|e| format!("claude answered something else than JSON: {e}"));
    let mut v = lists(&parse(&all)?, &parse(&markets)?);
    v["changed"] = json!(!args.is_empty());
    Ok(v)
}

/// One `claude plugin …` in the vault (a project-scope install lands in its `.claude/settings.json`). Its failure is
/// the CLI's own sentence: the `message` of the `--json` line, else stderr.
fn exec(env: &Env, args: &[&str]) -> R<String> {
    let mut cmd = Command::new(env.bin);
    cmd.args(args).current_dir(env.vault).env("PATH", env.path).env_remove("ANTHROPIC_API_KEY").stdin(Stdio::null());
    on_account(&mut cmd, account(env));
    let out = cmd.output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    if out.status.success() { return Ok(stdout); }
    Err(failure(&stdout, &String::from_utf8_lossy(&out.stderr)))
}

fn failure(stdout: &str, stderr: &str) -> String {
    let said = stdout.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok()).and_then(|v| v["message"].as_str().map(String::from));
    let text = said.unwrap_or_else(|| if stderr.trim().is_empty() { stdout.to_string() } else { stderr.to_string() });
    let text = text.trim().trim_start_matches('✘').trim();
    if text.is_empty() { "claude plugin failed".into() } else { text.into() }
}

/// `plugin list --json --available` and `marketplace list --json` cut down to what the page shows: the installed ones
/// (name and marketplace from `name@marketplace`, the description when a marketplace lists it) and the available ones
/// that are not installed.
fn lists(all: &Value, markets: &Value) -> Value {
    let text = |v: &Value, k: &str| v[k].as_str().map(String::from);
    let listed: std::collections::HashMap<&str, &Value> = all["available"].as_array().into_iter().flatten().filter_map(|p| Some((p["pluginId"].as_str()?, p))).collect();
    let installed: Vec<Value> = all["installed"].as_array().into_iter().flatten().filter_map(|p| {
        let id = p["id"].as_str()?;
        let (name, market) = id.split_once('@').unwrap_or((id, ""));
        let description = listed.get(id).and_then(|a| text(a, "description"));
        Some(json!({"id": id, "name": name, "marketplace": market, "version": text(p, "version"), "scope": p["scope"].as_str().unwrap_or("user"),
            "enabled": p["enabled"] == true, "description": description}))
    }).collect();
    let have: std::collections::HashSet<&str> = installed.iter().filter_map(|p| p["id"].as_str()).collect();
    let available: Vec<Value> = all["available"].as_array().into_iter().flatten().filter_map(|p| {
        let id = p["pluginId"].as_str()?;
        if have.contains(id) { return None; }
        Some(json!({"id": id, "name": p["name"].as_str()?, "marketplace": p["marketplaceName"].as_str().unwrap_or_default(),
            "description": text(p, "description"), "installs": p["installCount"].as_u64()}))
    }).collect();
    let marketplaces: Vec<Value> = markets.as_array().into_iter().flatten().filter_map(|m| {
        let from = ["repo", "url", "path"].iter().find_map(|k| text(m, k)).or_else(|| text(m, "installLocation"));
        Some(json!({"name": m["name"].as_str()?, "from": from}))
    }).collect();
    json!({"installed": installed, "available": available, "marketplaces": marketplaces})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_keep_what_the_page_shows() {
        let all = json!({
            "installed": [{"id": "acme-tools@acme-marketplace", "version": "1.2.0", "scope": "user", "enabled": true, "installPath": "/x", "mcpServers": {}},
                          {"id": "solo@gone", "scope": "project", "enabled": false}],
            "available": [{"pluginId": "acme-tools@acme-marketplace", "name": "acme-tools", "description": "Tools", "marketplaceName": "acme-marketplace", "source": "./acme-tools"},
                          {"pluginId": "lint-kit@acme-marketplace", "name": "lint-kit", "marketplaceName": "acme-marketplace", "installCount": 7, "source": {"source": "url", "url": "https://example.com/x.git"}},
                          {"name": "no-id"}]});
        let markets = json!([{"name": "acme-marketplace", "source": "github", "repo": "acme/marketplace", "installLocation": "/m"}, {"name": "local", "source": "directory", "installLocation": "/l"}, {"source": "x"}]);
        let v = lists(&all, &markets);
        assert_eq!(v["installed"], json!([
            {"id": "acme-tools@acme-marketplace", "name": "acme-tools", "marketplace": "acme-marketplace", "version": "1.2.0", "scope": "user", "enabled": true, "description": "Tools"},
            {"id": "solo@gone", "name": "solo", "marketplace": "gone", "version": null, "scope": "project", "enabled": false, "description": null}]));
        assert_eq!(v["available"], json!([{"id": "lint-kit@acme-marketplace", "name": "lint-kit", "marketplace": "acme-marketplace", "description": null, "installs": 7}]));
        assert_eq!(v["marketplaces"], json!([{"name": "acme-marketplace", "from": "acme/marketplace"}, {"name": "local", "from": "/l"}]));
        assert_eq!(lists(&json!({}), &json!({}))["installed"], json!([]));
    }

    #[test]
    fn a_failure_is_the_clis_own_sentence() {
        let json_line = r#"{"command":"install","outcome":"failed","message":"Plugin \"x\" not found in marketplace \"y\".","failureCode":"not_found"}"#;
        assert_eq!(failure(json_line, "✘ Failed to install plugin: other"), "Plugin \"x\" not found in marketplace \"y\".");
        assert_eq!(failure("", "✘ Failed to remove marketplace: not found\n"), "Failed to remove marketplace: not found");
        assert_eq!(failure("", ""), "claude plugin failed");
    }

    #[test]
    fn bad_ops_are_refused_before_claude_runs() {
        let pending = std::path::PathBuf::new();
        let env = Env { home: "/h", vault: "/tmp", path: "/usr/bin:/bin", bin: "/bin/sh", pending: &pending, grants: &agent_core::NO_GRANTS, opts: &Value::Null };
        assert!(run(&env, &json!({"op": "install"})).unwrap_err().contains("plugin is missing"));
        assert!(run(&env, &json!({"op": "install", "plugin": "a@b", "scope": "managed"})).unwrap_err().contains("scope"));
        assert!(run(&env, &json!({"op": "nope"})).unwrap_err().contains("unknown"));
    }
}
