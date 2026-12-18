// GitHub and repos on a work machine (relay-server's github.rs): the device flow that connects it, its repos with
// their state, Push and To Mac from Settings › Machines, the repo a conversation there gets at its first start, and the
// check before a conversation moves from there back to this Mac. The token stays on the machine; this Mac only ever
// sees the code to type on GitHub. The same check the other way, before a conversation moves from this Mac to a
// machine: its project's checkouts here and their worktrees (before_move_out).

use crate::{machines::Machines, need_vault, repo_checkouts, repo_projects, trc, trc_v, App};
use relay_remote::client::Client;
use relay_remote::proto::{DeviceCode, Github, Info, RepoStatus};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::State;

/// The start of the error move_conversation gives when a repo there has work that is not pushed, a JSON object
/// {repo, name, branch, machine} follows. The page recognises it and asks what to do (`choice`).
pub const REPO_WORK: &str = "repo-work:";

/// The repo made ready on a machine for a conversation's first start there: conversation key -> (machine id, repo).
static READY: Mutex<Option<HashMap<String, (String, RepoStatus)>>> = Mutex::new(None);

/// The branch the work of a machine goes to on GitHub: `relay/` and its name, lowercase, every run of other characters
/// one `-` ("Server 2" -> relay/server-2). A name without a letter or digit uses the machine's id.
pub fn snapshot_branch(name: &str, id: &str) -> String {
    let mut s = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() { s.push(c); } else if !s.ends_with('-') { s.push('-'); }
    }
    let s = s.trim_matches('-');
    format!("relay/{}", if s.is_empty() { id } else { s })
}

/// A request to a machine off the main thread. A relay-server from before GitHub there answers "unknown request".
async fn on<T: Send + 'static>(state: &App, id: &str, f: impl FnOnce(Value, Client) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let m = Machines::find(&state.settings.lock().unwrap(), id).ok_or_else(|| trc("err.no_machine"))?;
    let c = state.machines.client(&m);
    tauri::async_runtime::spawn_blocking(move || f(m, c)).await.map_err(|e| e.to_string())?
        .map_err(|e| if e.starts_with("unknown request") { trc("err.machine_no_github") } else { e })
}

#[tauri::command]
pub async fn machine_github(state: State<'_, App>, id: String) -> Result<Github, String> { on(&state, &id, |_, c| c.github()).await }
/// Starts connecting the machine to GitHub: the code to type there. A second start replaces the first.
#[tauri::command]
pub async fn machine_github_connect(state: State<'_, App>, id: String) -> Result<DeviceCode, String> { on(&state, &id, |_, c| c.github_login()).await }
/// Where connecting stands: `pending` until the code is typed on GitHub.
#[tauri::command]
pub async fn machine_github_poll(state: State<'_, App>, id: String) -> Result<Github, String> { on(&state, &id, |_, c| c.github_poll()).await }
#[tauri::command]
pub async fn machine_github_disconnect(state: State<'_, App>, id: String) -> Result<(), String> { on(&state, &id, |_, c| c.github_logout()).await }
#[tauri::command]
pub async fn machine_repos(state: State<'_, App>, id: String) -> Result<Vec<RepoStatus>, String> { on(&state, &id, |_, c| c.repos()).await }
/// Pushes the branch checked out in the repo folder `name` there.
#[tauri::command]
pub async fn machine_repo_push(state: State<'_, App>, id: String, name: String) -> Result<RepoStatus, String> { on(&state, &id, move |_, c| c.repo_push(&name)).await }

/// The work in a repo there to this Mac: a snapshot (commits, changes, new files) on `relay/<machine>` on GitHub, then
/// fetched into this Mac's checkout of that repo as the branch of the same name. Nothing is checked out here and the
/// working tree stays as it is. {branch, dir}.
#[tauri::command]
pub async fn machine_repo_to_mac(state: State<'_, App>, id: String, name: String) -> Result<Value, String> {
    let checkouts = repo_checkouts(&need_vault(&state)?);
    let path = state.path.clone();
    on(&state, &id, move |m, c| {
        let repo = c.repos()?.into_iter().find(|r| r.name == name).ok_or_else(|| trc_v("err.repo_unknown", &name))?;
        let (dir, _) = checkouts.get(&repo.repo.to_lowercase()).ok_or_else(|| trc_v("err.repo_no_checkout", &repo.repo))?;
        let branch = snapshot_branch(m["name"].as_str().unwrap_or(""), m["id"].as_str().unwrap_or(""));
        let git = |args: &[&str]| crate::git::output(dir, args, &path).map_err(|e| e.to_string());
        // fetching into the branch checked out here would change it under the working tree: git refuses, say why first
        let head = git(&["symbolic-ref", "--quiet", "--short", "HEAD"])?;
        if String::from_utf8_lossy(&head.stdout).trim() == branch { return Err(trc_v("err.repo_branch_out", &format!("{branch} ({dir})"))); }
        c.repo_snapshot(&name, &branch)?;
        let out = git(&["fetch", "origin", &format!("+refs/heads/{branch}:refs/heads/{branch}")])?;
        if !out.status.success() { return Err(format!("git fetch: {}", String::from_utf8_lossy(&out.stderr).trim())); }
        Ok(json!({"branch": branch, "dir": dir}))
    }).await
}

/// Before a conversation's first start on a machine: its project's repo (`owner/repo`) cloned there, or fetched when it
/// is there already, for the start to give the agent (`ready`). A clone may take minutes, so the page asks for this
/// before it sends. Nothing on a machine from before repos there (null).
#[tauri::command]
pub async fn machine_repo_ensure(state: State<'_, App>, id: String, key: String, repo: String) -> Result<Option<RepoStatus>, String> {
    let mid = id.clone();
    let r = on(&state, &id, move |_, c| if c.info()?.repos.is_empty() { Ok(None) } else { c.repo_ensure(&repo).map(Some) }).await?;
    if let Some(r) = &r { READY.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, (mid, r.clone())); }
    Ok(r)
}
/// The repo made ready for this conversation on this machine, for its start there.
pub fn ready(key: &str, machine: &str) -> Option<RepoStatus> {
    READY.lock().unwrap().as_ref()?.get(key).filter(|(m, _)| m == machine).map(|(_, r)| r.clone())
}
/// The line Claude gets about that repo, after what its system prompt already says.
pub fn repo_line(system: Option<&str>, r: &RepoStatus) -> String {
    with_line(system, format!("The GitHub repo {} is checked out at {} on this machine.", r.repo, r.path))
}

/// The repo made ready for a conversation, or the work pushed before it moved there: the line joins its system prompt.
fn with_line(system: Option<&str>, line: String) -> String {
    match system { Some(s) if !s.is_empty() => format!("{s}\n\n{line}"), _ => line }
}

/// A project's repos, `owner/repo` lowercased, sorted as the page lists them.
pub fn project_repos(vault: &str, project: &str) -> Vec<String> {
    let mut v: Vec<String> = repo_projects(vault).into_iter().filter(|(_, p)| p == project).map(|(r, _)| r).collect();
    v.sort();
    v
}

/// Before a conversation moves from machine `m` back to this Mac: does a repo there of its project hold work that is
/// not pushed? Then, unless the user chose (`choice`: "push" snapshots it to `relay/<machine>` first, "move" moves
/// anyway), the move is refused with REPO_WORK. A machine from before repos there is not asked.
pub fn before_move(c: &Client, m: &Value, info: &Info, repos: &[String], choice: Option<&str>) -> Result<(), String> {
    if info.repos.is_empty() || repos.is_empty() || choice == Some("move") { return Ok(()); }
    let work: Vec<RepoStatus> = c.repos()?.into_iter().filter(|r| repos.contains(&r.repo.to_lowercase()) && (r.dirty || r.unpushed > 0)).collect();
    let Some(first) = work.first() else { return Ok(()) };
    let branch = snapshot_branch(m["name"].as_str().unwrap_or(""), m["id"].as_str().unwrap_or(""));
    if choice == Some("push") {
        for r in &work { c.repo_snapshot(&r.name, &branch)?; }
        return Ok(());
    }
    Err(format!("{REPO_WORK}{}", json!({"repo": first.repo, "name": first.name, "branch": branch, "machine": m["name"]})))
}

// ---------- from this Mac to a machine: work in a checkout here does not go along

/// Work pushed before a conversation moved to a machine, for its next start there: conversation key -> (machine id, line).
static MOVED: Mutex<Option<HashMap<String, (String, String)>>> = Mutex::new(None);

/// A checkout on this Mac (a repo or one of its worktrees) with work that is not on its remote: `repo` its GitHub
/// `owner/repo` ("" for another origin), `common` the git dir its worktrees share, `dirty` changes or new files git
/// does not ignore, `unpushed` commits that no remote branch has.
#[derive(Debug, Clone, PartialEq)]
pub struct MacWork { pub dir: String, pub repo: String, pub common: String, pub dirty: bool, pub unpushed: u32 }

fn git_ok(dir: &str, args: &[&str], path_env: &str) -> Option<String> {
    crate::git::output(dir, args, path_env).ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim_end().to_string())
}

/// Every worktree of the repos `tops` are in (`git worktree list`, the main checkout too), each once, in order.
pub fn worktrees_of(tops: &[String], path_env: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for t in tops {
        let list = git_ok(t, &["worktree", "list", "--porcelain"], path_env).unwrap_or_default();
        let dirs: Vec<String> = list.lines().filter_map(|l| l.strip_prefix("worktree ")).map(String::from).collect();
        for d in if dirs.is_empty() { vec![t.clone()] } else { dirs } {
            if std::path::Path::new(&d).is_dir() && !out.contains(&d) { out.push(d); }
        }
    }
    out
}

/// What a checkout holds that its remote has not: None when it is clean and pushed, or git cannot read it.
pub fn work_in(dir: &str, path_env: &str) -> Option<MacWork> {
    let dirty = !git_ok(dir, &["status", "--porcelain"], path_env)?.is_empty();
    // a repo without a commit has nothing to push
    let unpushed = git_ok(dir, &["rev-list", "--count", "HEAD", "--not", "--remotes"], path_env).and_then(|n| n.parse().ok()).unwrap_or(0);
    if !dirty && unpushed == 0 { return None; }
    let repo = git_ok(dir, &["config", "--get", "remote.origin.url"], path_env).and_then(|u| crate::gh_slug(&u)).unwrap_or_default();
    let common = git_ok(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"], path_env).unwrap_or_else(|| dir.into());
    Some(MacWork { dir: dir.into(), repo, common, dirty, unpushed })
}

/// The branch each checkout's work goes to: `relay/<this Mac>` (snapshot_branch), and when a repo has work in more
/// than one of its worktrees, the folder's name after it (relay/<mac>-<folder>), so none overwrites another.
pub fn branches_for(work: &[MacWork], mac: &str) -> Vec<String> {
    let folder = |d: &str| d.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
    let mut out: Vec<String> = vec![];
    for w in work {
        let shared = work.iter().filter(|x| x.common == w.common).count() > 1;
        let mut b = if shared { snapshot_branch(&format!("{mac} {}", folder(&w.dir)), "mac") } else { snapshot_branch(mac, "mac") };
        if out.iter().zip(work).any(|(o, x)| *o == b && x.common == w.common) { b = format!("{b}-{}", out.len() + 1); }
        out.push(b);
    }
    out
}

/// The work in checkout `dir` (commits, changes, new files, not what .gitignore leaves out) as one commit on top of
/// HEAD, force-pushed to `branch` on origin: relay-server's snapshot (github.rs), here. Built in an index of its own, so
/// the working tree and the index stay as they are. The push uses this Mac's own git login and never prompts.
pub fn snapshot_here(dir: &str, branch: &str, host: &str, path_env: &str) -> Result<String, String> {
    if !branch.starts_with("relay/") { return Err(format!("not a snapshot branch: {branch:?} (relay/…)")); }
    let index = std::env::temp_dir().join(format!("relay-snapshot-{}-{}.index", std::process::id(), branch.replace('/', "-")));
    let git = |args: &[&str]| -> Result<String, String> {
        let o = std::process::Command::new("git").arg("-C").arg(dir).args(args).env("PATH", path_env).env("GIT_INDEX_FILE", &index)
            .env("GIT_TERMINAL_PROMPT", "0").stdin(std::process::Stdio::null()).output().map_err(|e| format!("git: {e}"))?;
        if o.status.success() { return Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()); }
        Err(format!("{dir}: git {}: {}", args[0], String::from_utf8_lossy(&o.stderr).trim()))
    };
    let res = (|| {
        let head = git(&["rev-parse", "--verify", "-q", "HEAD^{commit}"]).ok();
        if head.is_some() { git(&["read-tree", "HEAD"])?; }
        git(&["add", "-A"])?;
        let tree = git(&["write-tree"])?;
        let msg = format!("Relay snapshot {host} {}", chrono::Local::now().format("%Y-%m-%d %H:%M"));
        let mut args = vec!["commit-tree", tree.as_str(), "-m", msg.as_str()];
        if let Some(h) = &head { args.extend(["-p", h.as_str()]); }
        let commit = git(&args)?;
        git(&["push", "--quiet", "--force", "origin", &format!("{commit}:refs/heads/{branch}")])?;
        Ok(commit)
    })();
    std::fs::remove_file(&index).ok();
    res
}

/// Before a conversation moves from this Mac to a machine: does a checkout here of its project (the project's repos,
/// the worktrees the conversation made, and every worktree of those repos) hold work that is not pushed? Then, unless
/// the user chose ("push" snapshots each to its relay/<this Mac> branch first, "move" moves anyway), the move is
/// refused with REPO_WORK, `here` set. After a push: which branches hold the work, as (repo or folder, branch).
pub fn before_move_out(work: &[MacWork], mac: &str, choice: Option<&str>, path_env: &str) -> Result<Vec<(String, String)>, String> {
    if choice == Some("move") || work.is_empty() { return Ok(vec![]); }
    let branches = branches_for(work, mac);
    let label = |w: &MacWork| if w.repo.is_empty() { w.dir.clone() } else { w.repo.clone() };
    if choice == Some("push") {
        let mut done = vec![];
        for (w, b) in work.iter().zip(&branches) { snapshot_here(&w.dir, b, mac, path_env)?; done.push((format!("{} ({})", label(w), w.dir), b.clone())); }
        return Ok(done);
    }
    let first = &work[0];
    let name = first.dir.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    Err(format!("{REPO_WORK}{}", json!({"repo": label(first), "name": name, "branch": branches[0], "machine": "", "here": true, "more": work.len() - 1})))
}

/// The check for conversation `key` about `project` (None: no project, only the worktrees it made), with the state's
/// checkouts (lib.rs git_tops, which never takes the vault: the machine has its mirror). Run before the agent stops.
pub fn before_move_out_of(state: &App, key: &str, project: Option<&str>, choice: Option<&str>) -> Result<Vec<(String, String)>, String> {
    if choice == Some("move") { return Ok(vec![]); }
    let (vault, name, made, path) = crate::git_ctx(state, key, project.unwrap_or(""));
    let tops: Vec<String> = crate::git_tops(&vault, &name, &made, &path).into_iter().map(|t| t.0).collect();
    let work: Vec<MacWork> = worktrees_of(&tops, &path).iter().filter_map(|d| work_in(d, &path)).collect();
    before_move_out(&work, &crate::sys_name(), choice, &path)
}

/// Keeps what was pushed for the conversation's next start on machine `to` (moved_line).
pub fn moved(key: &str, to: &str, pushed: &[(String, String)]) {
    if pushed.is_empty() { return; }
    let list: Vec<String> = pushed.iter().map(|(r, b)| format!("{r} on branch {b}")).collect();
    let line = format!("Before this conversation moved here, its work on the Mac was pushed to GitHub: {}. It is not checked out on this machine yet.", list.join("; "));
    MOVED.lock().unwrap().get_or_insert_with(HashMap::new).insert(key.into(), (to.into(), line));
}
/// The system prompt with the line about work pushed before the move, once, at the next start on that machine.
pub fn moved_line(key: &str, machine: &str, system: Option<&str>) -> Option<String> {
    let mut m = MOVED.lock().unwrap();
    let map = m.as_mut()?;
    if map.get(key).is_none_or(|(to, _)| to != machine) { return None; }
    map.remove(key).map(|(_, line)| with_line(system, line))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_machines_branch_is_its_name_as_a_slug() {
        assert_eq!(snapshot_branch("Server", "a1b2"), "relay/server");
        assert_eq!(snapshot_branch("  My Server 2 ", "a1b2"), "relay/my-server-2");
        assert_eq!(snapshot_branch("NAS / Büro", "a1b2"), "relay/nas-b-ro");
        assert_eq!(snapshot_branch("--", "a1b2"), "relay/a1b2");
    }
    #[test]
    fn the_repo_line_follows_the_system_prompt() {
        let r = RepoStatus { repo: "acme/shop".into(), path: "/home/relay/repos/shop".into(), ..Default::default() };
        assert_eq!(repo_line(None, &r), "The GitHub repo acme/shop is checked out at /home/relay/repos/shop on this machine.");
        assert!(repo_line(Some("Be brief."), &r).starts_with("Be brief.\n\nThe GitHub repo acme/shop"));
        READY.lock().unwrap().get_or_insert_with(HashMap::new).insert("c:1".into(), ("m1".into(), r.clone()));
        assert_eq!(ready("c:1", "m1"), Some(r));
        assert_eq!(ready("c:1", "m2"), None, "made ready on another machine");
    }

    fn sh(dir: &std::path::Path, cmd: &str) {
        let ok = std::process::Command::new("/bin/sh").arg("-c").arg(cmd).current_dir(dir)
            .env("GIT_AUTHOR_NAME", "a").env("GIT_AUTHOR_EMAIL", "a@b").env("GIT_COMMITTER_NAME", "a").env("GIT_COMMITTER_EMAIL", "a@b")
            .status().unwrap().success();
        assert!(ok, "{cmd}");
    }
    /// A bare origin, its clone `repo` with one pushed commit, and a worktree `wt` of it on branch `feature`.
    fn repo_with_worktree(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("relay-movegit-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        sh(&root, "git init -q --bare origin.git && git clone -q origin.git repo 2>/dev/null && cd repo && printf 'x\n' > a && printf 'ignored\n' > .gitignore \
            && git add -A && git commit -q -m a && git push -q origin HEAD && git worktree add -q ../wt -b feature");
        root
    }
    fn s(p: std::path::PathBuf) -> String { p.to_string_lossy().into() }

    #[test]
    fn finds_the_work_in_a_repo_and_its_worktrees() {
        let root = repo_with_worktree("find");
        let path = std::env::var("PATH").unwrap();
        let (repo, wt) = (s(root.join("repo")), s(root.join("wt")));
        // from either checkout: both worktrees, each once
        assert_eq!(worktrees_of(&[repo.clone(), wt.clone()], &path), [repo.clone(), wt.clone()]);
        assert_eq!(worktrees_of(&[wt.clone()], &path), [repo.clone(), wt.clone()]);
        // clean and pushed; what .gitignore leaves out is no work
        sh(&root, "touch repo/ignored wt/ignored");
        assert_eq!(work_in(&repo, &path), None);
        assert_eq!(work_in(&wt, &path), None, "a new branch at a pushed commit has nothing unpushed");
        // a new file, a changed tracked file, a commit no remote has
        sh(&root, "touch wt/new");
        assert_eq!(work_in(&wt, &path), Some(MacWork { dir: wt.clone(), repo: String::new(), common: s(root.join("repo/.git")), dirty: true, unpushed: 0 }));
        sh(&root, "cd wt && git add new && git commit -q -m b && printf 'y\n' >> a");
        assert_eq!(work_in(&wt, &path).map(|w| (w.dirty, w.unpushed)), Some((true, 1)));
        sh(&root, "cd wt && git checkout -q a");
        assert_eq!(work_in(&wt, &path).map(|w| (w.dirty, w.unpushed)), Some((false, 1)));
        sh(&root, "cd wt && git push -q origin feature");
        assert_eq!(work_in(&wt, &path), None, "pushed");
        // not a repo: nothing to say
        assert_eq!(work_in(&s(root.clone()), &path), None);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn work_here_refuses_the_move_until_pushed_or_moved_anyway() {
        let root = repo_with_worktree("move");
        let path = std::env::var("PATH").unwrap();
        let (repo, wt) = (s(root.join("repo")), s(root.join("wt")));
        sh(&root, "printf 'y\n' >> repo/a && printf 'new\n' > wt/new");
        let work: Vec<MacWork> = worktrees_of(&[repo.clone()], &path).iter().filter_map(|d| work_in(d, &path)).collect();
        assert_eq!(work.len(), 2);
        // refused, naming the first and how many more
        let e = before_move_out(&work, "Kristof's Mac", None, &path).unwrap_err();
        let v: Value = serde_json::from_str(e.strip_prefix(REPO_WORK).expect("repo-work")).unwrap();
        assert_eq!(v, json!({"repo": repo, "name": "repo", "branch": "relay/kristof-s-mac-repo", "machine": "", "here": true, "more": 1}));
        // anyway: nothing pushed
        assert_eq!(before_move_out(&work, "Kristof's Mac", Some("move"), &path).unwrap(), []);
        assert!(before_move_out(&[], "Mac", None, &path).unwrap().is_empty(), "nothing there, nothing asked");
        // push: a branch per worktree on origin, with the change and the new file; the checkouts stay as they were
        let status = |d: &str| git_ok(d, &["status", "--porcelain"], &path).unwrap();
        let before = (status(&repo), status(&wt));
        let pushed = before_move_out(&work, "Kristof's Mac", Some("push"), &path).unwrap();
        assert_eq!(pushed.iter().map(|p| p.1.as_str()).collect::<Vec<_>>(), ["relay/kristof-s-mac-repo", "relay/kristof-s-mac-wt"]);
        assert_eq!((status(&repo), status(&wt)), before);
        let origin = s(root.join("origin.git"));
        assert_eq!(git_ok(&origin, &["show", "relay/kristof-s-mac-repo:a"], &path).unwrap(), "x\ny");
        assert_eq!(git_ok(&origin, &["show", "relay/kristof-s-mac-wt:new"], &path).unwrap(), "new");
        assert!(git_ok(&origin, &["cat-file", "-e", "relay/kristof-s-mac-wt:ignored"], &path).is_none());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn one_worktree_of_a_repo_takes_the_macs_branch() {
        let w = |dir: &str, repo: &str| MacWork { dir: dir.into(), repo: repo.into(), common: format!("/git/{repo}"), dirty: true, unpushed: 0 };
        assert_eq!(branches_for(&[w("/p/shop", "acme/shop"), w("/p/crm", "acme/crm")], "MacBook Pro"), ["relay/macbook-pro", "relay/macbook-pro"]);
        assert_eq!(branches_for(&[w("/p/shop", "acme/shop"), w("/w/fix", "acme/shop"), w("/x/fix", "acme/shop")], "Mac"), ["relay/mac-shop", "relay/mac-fix", "relay/mac-fix-3"]);
    }

    #[test]
    fn the_pushed_work_is_told_once_on_that_machine() {
        moved("c:moved", "m1", &[("acme/shop (/p/shop)".into(), "relay/mac".into())]);
        assert_eq!(moved_line("c:moved", "m2", None), None, "another machine");
        let line = moved_line("c:moved", "m1", Some("Be brief.")).unwrap();
        assert!(line.starts_with("Be brief.\n\n") && line.contains("acme/shop (/p/shop) on branch relay/mac"), "{line}");
        assert_eq!(moved_line("c:moved", "m1", None), None, "once");
        moved("c:none", "m1", &[]);
        assert_eq!(moved_line("c:none", "m1", None), None);
    }
}
