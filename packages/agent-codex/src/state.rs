//! Codex's thread index, `$CODEX_HOME/state_5.sqlite` (table `threads`: id, rollout_path, cwd, title, updated_at, …),
//! read with the system's sqlite3 in read-only mode. Where it is missing (another version) the rollouts stand in.

use serde_json::{json, Value};

pub use agent_core::sqlite::{query, quote, SQLITE};

/// The vault's threads, the newest first: in the folder or below it, as given or as its real path. Not the threads of
/// subagents: those belong to the conversation that started them.
pub fn threads_sql(vault: &str, real: &str) -> String {
    let like = |d: &str| quote(&format!("{}/%", d.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")));
    let mut w: Vec<String> = vec![];
    for d in [vault, real].into_iter().filter(|d| !d.is_empty()) { w.push(format!("cwd = {}", quote(d))); w.push(format!("cwd like {} escape '\\'", like(d))); }
    format!("select id, rollout_path, title, preview, first_user_message, updated_at from threads where archived = 0 and source not like '%\"subagent\"%' and ({}) order by updated_at desc limit 100", w.join(" or "))
}
pub fn rollout_sql(sid: &str) -> String { format!("select rollout_path from threads where id = {}", quote(sid)) }

/// Every subagent's thread and the thread that started it, the oldest first.
pub const SUBAGENTS_SQL: &str = "select e.parent_thread_id as parent, t.id, t.rollout_path, t.agent_nickname, t.agent_role, t.agent_path, t.model from thread_spawn_edges e join threads t on t.id = e.child_thread_id order by t.created_at, t.id";
/// The rows of [`SUBAGENTS_SQL`] that `sid` started, or one of its subagents did.
pub fn under<'a>(rows: &'a [Value], sid: &str) -> Vec<&'a Value> {
    let mut ids = std::collections::HashSet::from([sid]);
    // a subagent is made after the one that starts it
    rows.iter().filter(|r| ids.contains(r["parent"].as_str().unwrap_or("")) && r["id"].as_str().is_some_and(|id| ids.insert(id))).collect()
}

/// A thread row as a session of the contract: idle, interactive (a terminal session).
pub fn session(sid: &str, name: &str, updated_s: i64) -> Value {
    json!({"id": sid, "sessionId": sid, "name": name, "kind": "interactive", "status": "idle", "updatedAt": updated_s * 1000})
}
pub fn sessions_of(rows: &[Value]) -> Vec<Value> {
    rows.iter().filter_map(|r| {
        let sid = r["id"].as_str().filter(|s| agent_core::safe_id(s))?;
        let name = ["title", "preview", "first_user_message"].iter().filter_map(|k| r[*k].as_str()).map(|s| agent_core::envelope::strip(s.trim()).trim()).find(|s| !s.is_empty()).unwrap_or("");
        Some(session(sid, &name.lines().next().unwrap_or("").chars().take(80).collect::<String>(), r["updated_at"].as_i64().unwrap_or(0)))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;
    #[test]
    fn threads_from_a_state_database() {
        let rows: Vec<Value> = serde_json::from_str(include_str!("../tests/fixtures/threads.json")).unwrap();
        let s = sessions_of(&rows);
        assert_eq!(s.len(), 2); // not the row with an id that may not go on a command line
        assert_eq!(s[0], json!({"id": "019a0000-aaaa-7000-8000-000000000001", "sessionId": "019a0000-aaaa-7000-8000-000000000001",
            "name": "Inbox opruimen", "kind": "interactive", "status": "idle", "updatedAt": 1790755300000i64}));
        assert_eq!(s[1]["name"], "Wat staat er open?"); // no title: the first message
        let wrapped = agent_core::envelope::wrap("Relay", "", "waarom?");
        assert_eq!(sessions_of(&[json!({"id": "a-1", "title": wrapped})])[0]["name"], "waarom?", "without Relay's project line");
        assert!(threads_sql("/Users/me/it's_v", "").contains("(cwd = '/Users/me/it''s_v' or cwd like '/Users/me/it''s\\_v/%' escape '\\')"));
        assert!(threads_sql("/tmp/v", "/private/tmp/v").contains("or cwd = '/private/tmp/v' or"));

        // the real thing when sqlite3 is there: a database with the columns this version has
        let d = std::env::temp_dir().join(format!("vault-codex-state-{}.sqlite", std::process::id()));
        std::fs::remove_file(&d).ok();
        let made = Command::new(SQLITE).arg(&d).arg("create table threads (id text primary key, rollout_path text not null, created_at integer, updated_at integer, cwd text, title text, archived integer default 0, preview text default '', first_user_message text default '', source text not null default 'vscode', agent_nickname text, agent_role text, agent_path text, model text);
            create table thread_spawn_edges (parent_thread_id text not null, child_thread_id text not null primary key, status text not null);
            insert into thread_spawn_edges values ('019a0000-bbbb-7000-8000-000000000002', 'sub-1', 'open'), ('sub-1', 'sub-2', 'open'), ('other', 'sub-3', 'open');
            insert into threads (id, rollout_path, created_at, updated_at, cwd, title, source, agent_path) select child_thread_id, '/r/s.jsonl', rowid, 60, '/v', 'Sub', '{\"subagent\":{\"thread_spawn\":{}}}', '/root/run_tests' from thread_spawn_edges;
            insert into threads (id, rollout_path, created_at, updated_at, cwd, title, archived, preview, first_user_message) values ('019a0000-bbbb-7000-8000-000000000002', '/r/b.jsonl', 1, 20, '/v', 'Twee', 0, '', '');
            insert into threads (id, rollout_path, created_at, updated_at, cwd, title, archived, preview, first_user_message) values ('019a0000-cccc-7000-8000-000000000003', '/r/c.jsonl', 1, 30, '/v/sub', '', 0, 'Drie', '');
            insert into threads (id, rollout_path, created_at, updated_at, cwd, title, archived, preview, first_user_message) values ('019a0000-dddd-7000-8000-000000000004', '/r/d.jsonl', 1, 40, '/vx', 'Elders', 0, '', '');
            insert into threads (id, rollout_path, created_at, updated_at, cwd, title, archived, preview, first_user_message) values ('019a0000-eeee-7000-8000-000000000005', '/r/e.jsonl', 1, 50, '/v', 'Weg', 1, '', '');").status();
        if made.is_ok_and(|s| s.success()) {
            let s = sessions_of(&query(&d, &threads_sql("/v", "")).unwrap());
            assert_eq!(s.iter().map(|x| x["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Drie", "Twee"]);
            assert_eq!(query(&d, &rollout_sql("019a0000-bbbb-7000-8000-000000000002")).unwrap()[0]["rollout_path"], "/r/b.jsonl");
            // a subagent's thread is its conversation's, not one of the list; its own subagents come along
            let subs = query(&d, SUBAGENTS_SQL).unwrap();
            assert_eq!(under(&subs, "019a0000-bbbb-7000-8000-000000000002").iter().map(|r| r["id"].as_str().unwrap()).collect::<Vec<_>>(), ["sub-1", "sub-2"]);
            assert!(under(&subs, "019a0000-cccc-7000-8000-000000000003").is_empty());
            assert_eq!(query(&d, &rollout_sql("nope")).unwrap().len(), 0);
        }
        std::fs::remove_file(&d).ok();
        assert!(query(Path::new("/nonexistent/state_5.sqlite"), "select 1").is_none());
    }
}
