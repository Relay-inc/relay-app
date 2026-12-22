// Which notes of the workspaces Relay's conversations read and wrote, from the tool calls in their sessions
// (`AgentProvider::session_touches`): Recent in the Pages tab, and the glow in the Pages graph.

use agent_core::usage::{self, Act};
use serde_json::{json, Value};

/// A note a session touched: (root, path relative to it, when in ms, "read" or "write").
pub type Touch = (String, String, i64, &'static str);

/// The notes among what a session's tool calls touched. `roots` are canonical; a file outside every root and a searched
/// folder are left out.
pub fn in_roots(touched: Vec<usage::Touch>, roots: &[String]) -> Vec<Touch> {
    touched.into_iter().filter(|t| t.act != Act::Search && t.path.ends_with(".md")).filter_map(|t| {
        let real = std::fs::canonicalize(&t.path).map(|p| p.to_string_lossy().into_owned()).unwrap_or(t.path);
        // the deepest root that holds it: a workspace inside the vault's folder is that workspace's
        let (root, rel) = roots.iter().filter_map(|r| Some((r, real.strip_prefix(r.as_str())?.strip_prefix('/')?))).max_by_key(|(r, _)| r.len())?;
        Some((root.clone(), rel.to_string(), t.at, if t.act == Act::Read { "read" } else { "write" }))
    }).collect()
}

pub fn touch_json(key: &str, t: &Touch) -> Value { json!({"key": key, "root": t.0, "path": t.1, "at": t.2, "kind": t.3}) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_and_writes_inside_the_roots_count() {
        let d = std::env::temp_dir().join(format!("relay-touch-{}", std::process::id()));
        std::fs::create_dir_all(d.join("v/team/memory")).unwrap();
        std::fs::write(d.join("v/team/memory/m.md"), "x").unwrap();
        let v = crate::vault::canon(d.join("v").to_str().unwrap());
        let w = format!("{v}/team");
        let touch = |act, path: String| usage::Touch { at: 1, act, path };
        let touched = vec![touch(Act::Read, format!("{v}/Notes/A.md")), touch(Act::Edit, format!("{w}/memory/m.md")), touch(Act::Read, "/etc/hosts.md".into()),
            touch(Act::Search, format!("{v}/folder.md")), touch(Act::Read, format!("{v}/a.png"))];
        let got: Vec<(String, String, &str)> = in_roots(touched, &[v.clone(), w.clone()]).into_iter().map(|t| (t.0, t.1, t.3)).collect();
        assert_eq!(got, vec![(v, "Notes/A.md".into(), "read"), (w, "memory/m.md".into(), "write")]);
    }
}
