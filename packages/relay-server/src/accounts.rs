//! The claude.ai logins on this server: its own config folder (CLAUDE_CONFIG_DIR or ~/.claude), plus every other
//! folder with a login, so a conversation started here can run on whichever has room, as on the laptop. Relay picks
//! the account (src-tauri session/account.rs); this server says which it has, how full each is, and runs a
//! conversation on the one it is given (`launch` with `meta.account`). At a usage limit it moves a conversation to
//! another login itself (switch.rs).
//!
//! The other folders, in this order: those `RELAY_CLAUDE_ACCOUNTS` lists (separated as PATH is), the folders in the
//! home folder and next to the own one whose name starts with `.claude` or `claude`, and the folders in
//! `<own>/accounts/` (in Docker the one place on the `claude` volume besides the own login). Log one in with
//! `CLAUDE_CONFIG_DIR=<folder> claude`, then `/login`. A folder without a login is left out.

use crate::home;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// A login here. `dir`: the folder as Relay names it, "" for the server's own (no CLAUDE_CONFIG_DIR set on launch);
/// `path`: the folder itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Account { pub dir: String, pub path: PathBuf }

/// The server's own config folder.
pub fn own() -> PathBuf { crate::mirror::claude_projects().parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(home()).join(".claude")) }

/// Every login here, the own folder first (also without a login: Relay reads its limits and sees "no-login").
pub fn list() -> Vec<Account> {
    let home = home();
    let extra = std::env::var_os("RELAY_CLAUDE_ACCOUNTS").map(|v| std::env::split_paths(&v).collect()).unwrap_or_default();
    find(&own(), &home, extra, |d| agent_claude::usage_log::credentials(&home, &d.to_string_lossy()).is_some())
}

/// [`list`] for an own folder, home folder and named folders, `login` saying whether a folder holds one.
fn find(own: &Path, home: &str, named: Vec<PathBuf>, login: impl Fn(&Path) -> bool) -> Vec<Account> {
    let canon = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let claude_like = |p: &Path| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(".claude") || n.starts_with("claude"));
    let children = |d: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v
    };
    let mut cands = named;
    for d in [Some(PathBuf::from(home)), own.parent().map(Path::to_path_buf)].into_iter().flatten() {
        cands.extend(children(&d).into_iter().filter(|p| claude_like(p)));
    }
    cands.extend(children(&own.join("accounts")));
    let mut seen: HashSet<PathBuf> = HashSet::from([canon(own)]);
    let mut out = vec![Account { dir: String::new(), path: own.to_path_buf() }];
    for p in cands {
        if !p.is_absolute() || !p.is_dir() || !seen.insert(canon(&p)) || !login(&p) { continue; }
        out.push(Account { dir: p.to_string_lossy().into_owned(), path: p });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_own_folder_first_then_folders_with_a_login() {
        let t = std::env::temp_dir().join(format!("relay-accounts-{}", std::process::id()));
        let own = t.join(".claude");
        for d in [own.join("accounts/work"), own.join("accounts/empty"), t.join(".claude-cti"), t.join("claude-other"), t.join("notes"), t.join("named")] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(t.join(".claude.json"), "{}").unwrap(); // a file, not a folder
        let empty = own.join("accounts/empty");
        let got = find(&own, &t.to_string_lossy(), vec![t.join("named"), PathBuf::from("relative")], |d| d != empty);
        let names: Vec<String> = got.iter().map(|a| a.path.strip_prefix(&t).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(names, [".claude", "named", ".claude-cti", "claude-other", ".claude/accounts/work"]);
        assert_eq!(got[0].dir, "", "the own folder is named \"\": no CLAUDE_CONFIG_DIR on launch");
        // the home folder is the own folder's parent here: listed once
        assert_eq!(got.iter().filter(|a| a.path == t.join(".claude-cti")).count(), 1);
        fs::remove_dir_all(&t).ok();
    }
}
