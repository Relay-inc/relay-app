// The git worktrees a conversation made, so closing it cleans them up. The agent makes them however it likes (any
// `git worktree add` in Bash), so they are not read from the command: a tool call that mentions worktrees takes a
// snapshot of the worktrees the repos under ~/projects have, its result another, and the new ones it names are the
// conversation's: another conversation may add one while the call runs.
// Kept in worktrees.json: {conversation key: [worktree path, ...]}.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Whether a tool call could make a worktree: worth a snapshot around it.
pub fn may_add(input: &serde_json::Value) -> bool { input.to_string().contains("worktree") }

/// Every linked worktree of the repos in `root`, from git's own bookkeeping (`.git/worktrees/*/gitdir`).
pub fn snapshot(root: &Path) -> HashSet<PathBuf> {
    let Ok(repos) = std::fs::read_dir(root) else { return HashSet::new() };
    repos.flatten()
        .filter_map(|r| std::fs::read_dir(r.path().join(".git/worktrees")).ok())
        .flat_map(|d| d.flatten())
        .filter_map(|w| std::fs::read_to_string(w.path().join("gitdir")).ok())
        .filter_map(|g| Path::new(g.trim()).parent().map(Path::to_path_buf))
        .collect()
}

/// The worktrees of `now` that were not there `before` and whose folder `input`, the tool call, names.
pub fn made(input: &str, before: &HashSet<PathBuf>, now: &HashSet<PathBuf>) -> Vec<String> {
    now.difference(before).filter(|p| p.file_name().is_some_and(|n| input.contains(&*n.to_string_lossy()))).map(|p| p.to_string_lossy().into()).collect()
}
/// The worktrees of conversation `key` that no other one lists: only those go when it closes.
pub fn own(all: &HashMap<String, Vec<String>>, key: &str) -> Vec<String> {
    all.get(key).into_iter().flatten().filter(|p| !all.iter().any(|(k, l)| k != key && l.contains(p))).cloned().collect()
}

/// Conversation `to` goes on from `from`: the worktrees of that one still on disk are listed under both, so [`own`]
/// keeps them until the last of the two closes. Their paths.
pub fn share(all: &mut HashMap<String, Vec<String>>, from: &str, to: &str) -> Vec<String> {
    let shared: Vec<String> = all.get(from).into_iter().flatten().filter(|p| Path::new(p).exists()).cloned().collect();
    if !shared.is_empty() {
        let mine = all.entry(to.to_string()).or_default();
        for p in &shared { if !mine.contains(p) { mine.push(p.clone()); } }
    }
    shared
}

/// Remove what is safe to remove. Kept: changes git would lose (it refuses itself without --force), and a detached
/// HEAD with commits no branch or tag has. The branch of a removed worktree stays. Returns (removed, kept).
pub fn remove(paths: &[String], path_env: &str) -> (usize, Vec<String>) {
    let git = |dir: &str, args: &[&str]| crate::git::output(dir, args, path_env).ok();
    let (mut removed, mut kept) = (0, vec![]);
    for p in paths {
        if !Path::new(p).exists() { continue; } // already gone, the agent removed it
        let detached = git(p, &["rev-parse", "--abbrev-ref", "HEAD"]).is_some_and(|o| o.stdout.starts_with(b"HEAD\n"));
        let orphaned = detached && git(p, &["for-each-ref", "--contains", "HEAD", "--count=1"]).is_some_and(|o| o.stdout.is_empty());
        if !orphaned && git(p, &["worktree", "remove", p]).is_some_and(|o| o.status.success()) { removed += 1; } else { kept.push(p.clone()); }
    }
    (removed, kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(dir: &Path, cmd: &str) { assert!(std::process::Command::new("/bin/sh").arg("-c").arg(cmd).current_dir(dir).status().unwrap().success(), "{cmd}"); }

    #[test]
    fn another_conversations_worktree_is_not_this_ones() {
        let set = |l: &[&str]| l.iter().map(PathBuf::from).collect::<HashSet<_>>();
        assert_eq!(made(r#"{"command":"cd ../one && git worktree list && git worktree add ../two"}"#, &set(&["/p/one"]), &set(&["/p/one", "/p/two", "/p/three"])), ["/p/two"]);
        let all = HashMap::from([("a".to_string(), vec!["/p/one".to_string(), "/p/two".into()]), ("b".to_string(), vec!["/p/two".into()])]);
        assert_eq!(own(&all, "a"), ["/p/one"]);
        assert!(own(&all, "b").is_empty() && own(&all, "c").is_empty());
    }
    #[test]
    fn a_shared_worktree_stays_until_both_close() {
        let here = std::env::temp_dir().to_string_lossy().to_string();
        let mut all = HashMap::from([("a".to_string(), vec![here.clone(), "/gone/one".into()])]);
        for _ in 0..2 { assert_eq!(share(&mut all, "a", "b"), [here.clone()]); }
        assert_eq!(all["b"], [here.clone()]);
        assert!(own(&all, "b").is_empty() && !own(&all, "a").contains(&here));
        assert!(share(&mut all, "none", "c").is_empty() && !all.contains_key("c"));
    }
    #[test]
    fn finds_new_worktrees_and_removes_only_the_safe_ones() {
        let root = std::env::temp_dir().join(format!("relay-wt-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("repo")).unwrap();
        let root = root.canonicalize().unwrap();
        sh(&root.join("repo"), "git init -q && git -c user.email=a@b -c user.name=a commit -q --allow-empty -m a");
        let before = snapshot(&root);
        sh(&root.join("repo"), "git worktree add -q ../clean -b clean && git worktree add -q ../dirty -b dirty && touch ../dirty/x \
            && git worktree add -q --detach ../lost && git -C ../lost -c user.email=a@b -c user.name=a commit -q --allow-empty -m b");
        let new: Vec<String> = snapshot(&root).difference(&before).map(|p| p.to_string_lossy().into()).collect();
        assert_eq!(new.len(), 3);
        let (removed, mut kept) = remove(&new, &std::env::var("PATH").unwrap());
        kept.sort();
        assert_eq!(removed, 1);
        assert_eq!(kept, [root.join("dirty"), root.join("lost")].map(|p| p.to_string_lossy().to_string()));
        assert!(!root.join("clean").exists());
        std::fs::remove_dir_all(&root).ok();
    }
}
