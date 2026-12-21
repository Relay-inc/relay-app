//! The MCP servers Codex has in the vault (Settings › Plugins), asked and changed through a short-lived
//! `codex app-server` (protocol 0.179): `mcpServerStatus/list` connects each server and says how it went, `config/read`
//! which ones are switched off, `config/value/write` switches one in the user's config.toml, `mcpServer/oauth/login`
//! signs one in (codex listens on localhost for the redirect). A conversation started afterwards has the change; a
//! running one keeps the servers it has.

use agent_core::{discover_within, Env, Probe};
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

type R<T> = Result<T, String>;

/// How long a sign-in waits for the person in the browser.
const SIGNIN: u64 = 180;

/// `op`: `{op: "status" | "reconnect"}`, or `{op: "signin" | "toggle", server, on?}`; the answer is the servers after it.
/// A reconnect is a status: each list starts the servers anew.
pub fn run(env: &Env, op: &Value, open: &dyn Fn(&str)) -> R<Value> {
    if env.vault.is_empty() || !Path::new(env.bin).is_file() { return Err("codex is not installed".into()); }
    // a stdio server that never answers holds the list for codex's startup timeout
    let limit = Duration::from_secs(if op["op"] == "signin" { SIGNIN + 60 } else { 60 });
    let mut answer = Err("codex did not answer".to_string());
    discover_within(env, limit, |p| { answer = session(p, env, op, open); Ok(Value::Null) });
    answer
}

fn session(p: &mut Probe, env: &Env, op: &Value, open: &dyn Fn(&str)) -> R<Value> {
    let mut cmd = Command::new(env.bin);
    cmd.arg("app-server").current_dir(env.vault);
    let c = p.start(cmd)?;
    ask(p, c, 0, "initialize", json!({"clientInfo": {"name": "relay", "version": "0.1.0"}}))?;
    p.send(c, json!({"method": "initialized"}))?;
    let server = op["server"].as_str().unwrap_or_default();
    match op["op"].as_str().unwrap_or_default() {
        "status" | "reconnect" => {}
        "toggle" => {
            // keyPath is dotted: a name with a dot would land on another key
            if server.is_empty() || server.contains('.') { return Err(format!("cannot switch {server}")); }
            ask(p, c, 1, "config/value/write", json!({"keyPath": format!("mcp_servers.{server}.enabled"), "value": op["on"] == true, "mergeStrategy": "upsert"}))?;
        }
        "signin" => {
            let r = ask(p, c, 1, "mcpServer/oauth/login", json!({"name": server, "timeoutSecs": SIGNIN}))?;
            if let Some(url) = r["authorizationUrl"].as_str() { open(url); }
            let done = p.receive(c, |v| v["method"] == "mcpServer/oauthLogin/completed" && v["params"]["name"] == server)?;
            if done["params"]["success"] != true { return Err(done["params"]["error"].as_str().unwrap_or("Sign-in failed").to_string()); }
        }
        other => return Err(format!("unknown MCP action {other}")),
    }
    let config = ask(p, c, 2, "config/read", json!({"cwd": env.vault}))?;
    let mut rows = vec![];
    let mut cursor = Value::Null;
    for id in 3.. {
        let page = ask(p, c, id, "mcpServerStatus/list", json!({"detail": "toolsAndAuthOnly", "cursor": cursor}))?;
        rows.extend(servers(&page, &config));
        cursor = page["nextCursor"].clone();
        if !cursor.is_string() { break; }
    }
    Ok(Value::Array(rows))
}

/// One request and its result, or codex's error message.
fn ask(p: &mut Probe, c: usize, id: i64, method: &str, params: Value) -> R<Value> {
    p.send(c, json!({"id": id, "method": method, "params": params}))?;
    let v = p.receive(c, |v| v["id"] == id && v.get("method").is_none())?;
    match v.get("error") {
        Some(e) => Err(e["message"].as_str().unwrap_or("failed").trim().to_string()),
        None => Ok(v["result"].clone()),
    }
}

/// A status page as the settings page shows it: off in the config, waiting for a sign-in, failed to start (codex's
/// message), else connected. A plugin's server is named `plugin:<plugin>:<server>`, as Claude Code's are.
fn servers(page: &Value, config: &Value) -> Vec<Value> {
    let cfg = &config["config"]["mcp_servers"];
    page["data"].as_array().into_iter().flatten().filter_map(|s| {
        let name = s["name"].as_str()?;
        let error = s["toolsError"].as_str().map(str::trim).filter(|e| !e.is_empty());
        let status = if cfg[name]["enabled"] == false { "disabled" } else if s["authStatus"] == "notLoggedIn" { "needs-auth" }
            else if error.is_some() { "failed" } else { "connected" };
        let name = s["pluginId"].as_str().map_or(name.to_string(), |p| format!("plugin:{p}:{name}"));
        Some(json!({"name": name, "status": status, "error": error.filter(|_| status == "failed"), "connector": false}))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::NO_GRANTS;
    use std::path::PathBuf;

    #[test]
    fn rows_keep_what_the_page_shows() {
        let page = json!({"data": [
            {"name": "docs", "authStatus": "unsupported", "toolsError": "MCP startup failed: connection closed\n", "tools": {}},
            {"name": "linear", "authStatus": "notLoggedIn", "toolsError": "Auth required", "tools": {}},
            {"name": "off", "authStatus": "unsupported", "toolsError": null, "tools": {}},
            {"name": "notion", "authStatus": "oAuth", "toolsError": null, "pluginId": "notion@openai", "tools": {}},
            {"authStatus": "unsupported"}]});
        let config = json!({"config": {"mcp_servers": {"off": {"enabled": false}, "docs": {"enabled": true}}}});
        assert_eq!(servers(&page, &config), vec![
            json!({"name": "docs", "status": "failed", "error": "MCP startup failed: connection closed", "connector": false}),
            json!({"name": "linear", "status": "needs-auth", "error": null, "connector": false}),
            json!({"name": "off", "status": "disabled", "error": null, "connector": false}),
            json!({"name": "plugin:notion@openai:notion", "status": "connected", "error": null, "connector": false})]);
        assert!(servers(&json!({}), &json!({})).is_empty());
    }

    /// A codex app-server that answers by method: the status page from `rows`, a config/read with `docs` off once a
    /// write was asked (logged to `wrote`), a sign-in that completes (or fails when `fail` exists).
    fn fake(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("relay-codex-mcp-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("codex");
        std::fs::write(&bin, r#"#!/bin/sh
d=$(dirname "$0")
while read l; do
  id=$(echo "$l" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$l" in
    *mcpServerStatus/list*) auth=notLoggedIn; [ -f "$d/in" ] && auth=oAuth
      echo "{\"id\":$id,\"result\":{\"data\":[{\"name\":\"docs\",\"authStatus\":\"$auth\",\"tools\":{}}],\"nextCursor\":null}}";;
    *config/read*) on=true; [ -f "$d/wrote" ] && on=false; echo "{\"id\":$id,\"result\":{\"config\":{\"mcp_servers\":{\"docs\":{\"enabled\":$on}}}}}";;
    *config/value/write*) echo "$l" > "$d/wrote"; echo "{\"id\":$id,\"result\":{\"status\":\"ok\"}}";;
    *mcpServer/oauth/login*) echo "{\"id\":$id,\"result\":{\"authorizationUrl\":\"https://docs.example.com/authorize\"}}"
      if [ -f "$d/fail" ]; then echo '{"method":"mcpServer/oauthLogin/completed","params":{"name":"docs","success":false,"error":"denied"}}'
      else touch "$d/in"; echo '{"method":"mcpServer/oauthLogin/completed","params":{"name":"docs","success":true}}'; fi;;
    *initialized*) ;;
    *) echo "{\"id\":$id,\"result\":{}}";;
  esac
done
"#).unwrap();
        std::fs::set_permissions(&bin, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        (dir, bin)
    }
    fn go(bin: &Path, op: Value) -> (R<Value>, Vec<String>) {
        let pending = PathBuf::new();
        let env = Env { home: "/h", vault: "/tmp", path: "/usr/bin:/bin", bin: bin.to_str().unwrap(), pending: &pending, grants: &NO_GRANTS, opts: &Value::Null };
        let opened = std::sync::Mutex::new(vec![]);
        let r = run(&env, &op, &|u| opened.lock().unwrap().push(u.to_string()));
        (r, opened.into_inner().unwrap())
    }

    #[test]
    fn status_signin_and_toggle() {
        let (dir, bin) = fake("all");
        assert_eq!(go(&bin, json!({"op": "status"})).0.unwrap()[0]["status"], "needs-auth");
        std::fs::write(dir.join("fail"), "").unwrap();
        assert_eq!(go(&bin, json!({"op": "signin", "server": "docs"})).0, Err("denied".into()));
        std::fs::remove_file(dir.join("fail")).unwrap();
        let (r, opened) = go(&bin, json!({"op": "signin", "server": "docs"}));
        assert_eq!(opened, vec!["https://docs.example.com/authorize"]);
        assert_eq!(r.unwrap()[0]["status"], "connected");
        assert_eq!(go(&bin, json!({"op": "toggle", "server": "docs", "on": false})).0.unwrap()[0]["status"], "disabled");
        let wrote: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("wrote")).unwrap()).unwrap();
        assert_eq!(wrote["params"], json!({"keyPath": "mcp_servers.docs.enabled", "value": false, "mergeStrategy": "upsert"}));
        assert!(go(&bin, json!({"op": "toggle", "server": "a.b", "on": true})).0.is_err());
        assert!(go(&bin, json!({"op": "nope"})).0.is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
