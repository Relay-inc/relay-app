// GitHub and Linear mentions, polled every 2 minutes: no webhooks, no public URL. GitHub through the gh CLI and its
// own login (like the PR lists), Linear through integration-linear and its key in the keychain. A mention (or a review
// request, or a Linear issue assigned to the user) by the user or a trusted person starts a thread conversation
// (orch.rs start_thread) for its issue, or continues the one that answers it; the answer goes back as a comment, as the
// user, ending with "_via Relay_". Anyone else is ignored without a word (public repos). Only a repo or team mapped to a
// vault project runs: GitHub repo -> project as Settings › Projects maps it (repo_projects), Linear team -> project
// from the board mapping (`boards`). settings.json keeps `githubMentions` and `linearMentions` ({on, trusted}), what
// Settings › Mentions edits. Each event runs once, also across restarts: mentions.json in the app data keeps per
// source the time it was switched on (nothing older runs) and the events handled. Logged to mentions.log as kind only,
// never text or tokens.

use crate::orch::{self, Origin, OriginKind};
use crate::{data_dir, trc, App};
use serde_json::{json, Value};
use std::path::Path;
use tauri::{AppHandle, Manager};

const EVERY: std::time::Duration = std::time::Duration::from_secs(120);
const VIA: &str = "_via Relay_";
/// GitHub takes 65,536 characters in a comment; the rest stays in Relay.
const MAX_COMMENT: usize = 60_000;

/// The poller, from the start: each source that is switched on, every 2 minutes.
pub fn boot(app: &AppHandle) {
    let h = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(EVERY);
        poll(&h);
    });
}

fn poll(app: &AppHandle) {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    let path = data_dir(app).join("mentions.json");
    let mut seen = load_seen(&path);
    let before = seen.clone();
    // Mentions (beta) off in Labs counts as every source off: forgotten, so switching it on starts from then
    let beta = crate::mentions_on(&s);
    for src in ["github", "linear"] {
        if !beta || s[format!("{src}Mentions")]["on"] != true { forget(&mut seen, src); continue; }
        let since = since(&mut seen, src);
        let r = if src == "github" { github(app, &s, &mut seen, &path, since) } else { linear(app, &s, &mut seen, &path, since) };
        if let Err(e) = r { log(app, &format!("{src}: poll failed: {}", e.chars().take(200).collect::<String>())); }
    }
    if seen != before { save_seen(&path, &seen); }
}

// ---------- the seen-set: {source: {since, ids}}

fn load_seen(path: &Path) -> Value { std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).filter(Value::is_object).unwrap_or_else(|| json!({})) }
fn save_seen(path: &Path, v: &Value) { if let Err(e) = crate::util::write_file(path, v.to_string()) { eprintln!("mentions: {e}"); } }
/// Since when a source is on: set to now the first time, so its backlog never runs.
fn since(seen: &mut Value, src: &str) -> chrono::DateTime<chrono::Utc> {
    if let Some(t) = seen[src]["since"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()) { return t.into(); }
    let now = chrono::Utc::now();
    seen[src] = json!({"since": now.to_rfc3339(), "ids": []});
    now
}
/// Switched off: forgotten, so switching on again starts from then.
fn forget(seen: &mut Value, src: &str) { if let Some(o) = seen.as_object_mut() { o.remove(src); } }
/// Whether `id` is new for `src`, and it is seen from now on. The last 500 per source are kept.
fn first(seen: &mut Value, src: &str, id: &str) -> bool {
    if !seen[src]["ids"].is_array() { seen[src]["ids"] = json!([]); }
    let ids = seen[src]["ids"].as_array_mut().unwrap();
    if ids.iter().any(|x| x == id) { return false; }
    ids.push(json!(id));
    let n = ids.len();
    if n > 500 { ids.drain(..n - 500); }
    true
}
fn after(t: &str, since: chrono::DateTime<chrono::Utc>) -> bool { chrono::DateTime::parse_from_rfc3339(t).is_ok_and(|t| t >= since) }

/// Who may ask: Some(true) for the user, Some(false) for a trusted person (case does not count), None for anyone else.
fn asker(me: &str, trusted: &Value, who: &str) -> Option<bool> {
    if who.is_empty() { return None; }
    if who.eq_ignore_ascii_case(me) { return Some(true); }
    trusted.as_array()?.iter().any(|t| t.as_str().is_some_and(|t| t.eq_ignore_ascii_case(who))).then_some(false)
}
/// An answer as a comment: cut when long, and the via-line.
fn comment_body(md: &str) -> String { format!("{}\n\n{VIA}", crate::slack::cut(md.trim(), MAX_COMMENT, &trc("slack.cut"))) }
/// Relay's own comment, never a request (a loop guard: GitHub does not notify you of your own, Linear might).
fn ours(body: &str) -> bool { body.trim_end().ends_with(VIA) }

/// A thread's answer where its source is: the Slack thread, or a comment on the GitHub or Linear issue. Not when the
/// conversation's "Post answer to thread" is off, nor while Mentions (beta) is off in Labs.
pub fn post_answer(app: &AppHandle, r: &Value, md: &str) {
    let res = match orch::source(r) {
        "slack" => return crate::slack::post_answer(app, r, md),
        _ if r["post"] == false || md.trim().is_empty() => return,
        _ if !crate::mentions_on(&app.state::<App>().settings.lock().unwrap()) => return,
        "github" => gh_comment(app, r, md),
        _ => linear_comment(app, r, md),
    };
    if let Err(e) = res { log(app, &format!("{}: post failed: {}", orch::source(r), e.chars().take(200).collect::<String>())); }
}

/// A new conversation for an issue, or the next turn of the one that answers it.
struct Ask { source: &'static str, channel: String, thread: String, who: String, me: bool, title: String, text: String, link: String, assigned: bool }
fn ask(app: &AppHandle, a: Ask, project: String) -> Result<(), String> {
    let all = orch::load(app);
    if let Some(key) = orch::thread_of(&all, a.source, &a.channel, &a.thread) {
        if !orch::may_follow(all.iter().find(|w| w.key == key).map(|w| w.origin()).unwrap_or_default(), a.me) {
            log(app, &format!("{}: refused {}'s follow-up on {}: the conversation runs with the owner's permissions", a.source, a.who, a.link));
            return Ok(()); // handled: marked read, not retried
        }
        return orch::thread_say(app, &key, &a.text, false);
    }
    let reference = json!({"source": a.source, "channel": a.channel, "channelName": a.title, "dm": false, "thread": a.thread,
        "user": a.who, "name": a.who, "me": a.me, "link": a.link, "post": true, "assigned": a.assigned});
    let title: String = a.title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
    orch::start_thread(app, title, a.text, Some(project), Origin { kind: OriginKind::Thread, reference }).map(|_| ())
}

// ---------- GitHub

/// A notification worth a look: its seen-key (id and time, so a new mention on the same thread is new), the repo
/// (lowercased), the issue or PR number, its title, and the API path of the comment that asked (the PR or issue
/// itself when it was its description or a review request).
#[derive(Debug, PartialEq)]
struct GhNote { key: String, at: String, reason: String, repo: String, number: String, title: String, request: String }
fn gh_note(n: &Value) -> Option<GhNote> {
    let reason = n["reason"].as_str().filter(|r| ["mention", "review_requested"].contains(r))?;
    let sub = &n["subject"];
    if !["Issue", "PullRequest"].contains(&sub["type"].as_str()?) { return None; }
    let path = |u: &Value| u.as_str().and_then(|u| u.strip_prefix("https://api.github.com/")).filter(|p| p.starts_with("repos/") && !p.contains("..")).map(String::from);
    let subject = path(&sub["url"])?;
    let number = subject.rsplit('/').next().filter(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit()))?.to_string();
    let repo = n["repository"]["full_name"].as_str().filter(|r| r.matches('/').count() == 1)?.to_lowercase();
    let at = n["updated_at"].as_str()?.to_string();
    Some(GhNote { key: format!("{}@{at}", n["id"].as_str()?), at, reason: reason.into(), repo, number, title: sub["title"].as_str().unwrap_or("").into(),
        request: path(&sub["latest_comment_url"]).unwrap_or(subject) })
}
/// The request a note's comment (or issue, or PR) makes, as the conversation's text: where, then what was written.
fn gh_text(n: &GhNote, body: &str) -> String {
    let what = if n.reason == "review_requested" { "Review requested on" } else { "Mention on" };
    format!("{what} {}#{} \"{}\"\n\n{}", n.repo, n.number, n.title, body.trim())
}

fn gh(app: &AppHandle, args: &[&str]) -> Result<String, String> { crate::gh(&app.state::<App>(), args) }
fn gh_json(app: &AppHandle, args: &[&str]) -> Result<Value, String> { serde_json::from_str(&gh(app, args)?).map_err(|e| e.to_string()) }

fn github(app: &AppHandle, s: &Value, seen: &mut Value, path: &Path, since: chrono::DateTime<chrono::Utc>) -> Result<(), String> {
    let notes = gh_json(app, &["api", "notifications?participating=true&per_page=50"])?;
    let notes: Vec<GhNote> = notes.as_array().into_iter().flatten().filter_map(gh_note).filter(|n| after(&n.at, since)).collect();
    if notes.is_empty() { return Ok(()); }
    let me = gh_json(app, &["api", "user"])?["login"].as_str().unwrap_or("").to_string();
    let vault = crate::need_vault(&app.state::<App>())?;
    let repos = crate::repo_projects(&vault);
    for n in notes {
        if !first(seen, "github", &n.key) { continue; }
        save_seen(path, seen); // before it runs: a quit in the middle never runs it twice
        let Some(project) = repos.get(&n.repo).cloned() else { log(app, &format!("github: {} on an unmapped repo, ignored", n.reason)); continue };
        let item = match gh_json(app, &["api", &n.request]) { Ok(i) => i, Err(e) => { log(app, &format!("github: read failed: {}", e.chars().take(200).collect::<String>())); continue } };
        let body = item["body"].as_str().unwrap_or("");
        let who = item["user"]["login"].as_str().unwrap_or("");
        let Some(mine) = asker(&me, &s["githubMentions"]["trusted"], who) else { log(app, &format!("github: {} by someone not listed, ignored", n.reason)); continue };
        // the latest comment of a mentioned thread may be another one than the mention: only a mention asks
        let mentions = body.to_lowercase().contains(&format!("@{}", me.to_lowercase()));
        if ours(body) || (n.reason == "mention" && !mentions) { continue; }
        log(app, &format!("github: {}", n.reason));
        let link = format!("https://github.com/{}/issues/{}", n.repo, n.number);
        let a = Ask { source: "github", channel: n.repo.clone(), thread: n.number.clone(), who: who.into(), me: mine, title: format!("{}#{} {}", n.repo, n.number, n.title), text: gh_text(&n, body), link, assigned: false };
        match ask(app, a, project) {
            Ok(()) => if let Some(id) = n.key.split('@').next() { gh(app, &["api", "-X", "PATCH", &format!("notifications/threads/{id}")]).ok(); },
            Err(e) => log(app, &format!("github: start failed: {}", e.chars().take(200).collect::<String>())),
        }
    }
    Ok(())
}

fn gh_comment(app: &AppHandle, r: &Value, md: &str) -> Result<(), String> {
    let (repo, number) = (r["channel"].as_str().unwrap_or(""), r["thread"].as_str().unwrap_or(""));
    if repo.matches('/').count() != 1 || number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) { return Err("no issue".into()); }
    gh(app, &["api", "-X", "POST", &format!("repos/{repo}/issues/{number}/comments"), "-f", &format!("body={}", comment_body(md))]).map(|_| ())
}

// ---------- Linear

const LINEAR_NOTES: &str = "query Mentions { viewer { id } notifications(first: 50) { nodes { id type createdAt actor { id displayName } ... on IssueNotification { issue { id identifier title url description team { id } } comment { id body } } } } }";
/// Exactly integration-linear's comment mutation, the one write it lets through for comments.
const LINEAR_COMMENT: &str = "mutation Comment($id: String!, $body: String!) { commentCreate(input: { issueId: $id, body: $body }) { success } }";

/// A Linear notification worth a look: a mention in an issue or a comment, or an issue assigned to the user. With
/// who did it (their id and username), the issue, its team, and the text that asks.
#[derive(Debug, PartialEq)]
struct LinNote { id: String, at: String, kind: String, actor: String, actor_name: String, issue: String, team: String, number: String, title: String, url: String, text: String }
fn linear_note(n: &Value) -> Option<LinNote> {
    let kind = n["type"].as_str().filter(|t| ["issueMention", "issueCommentMention", "issueAssignedToYou"].contains(t))?;
    let i = &n["issue"];
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let text = if kind == "issueCommentMention" { s(&n["comment"]["body"]) } else { s(&i["description"]) };
    Some(LinNote { id: s(&n["id"]), at: s(&n["createdAt"]), kind: kind.into(), actor: s(&n["actor"]["id"]), actor_name: s(&n["actor"]["displayName"]),
        issue: i["id"].as_str().filter(|x| !x.is_empty())?.into(), team: i["team"]["id"].as_str().filter(|x| !x.is_empty())?.into(),
        number: s(&i["identifier"]), title: s(&i["title"]), url: s(&i["url"]), text })
}
/// The vault project a Linear team's board is mapped to (`boards`: project -> {provider, project: the team id, board}).
fn linear_project(boards: &Value, team: &str) -> Option<String> {
    boards.as_object()?.iter().find(|(_, b)| b["provider"] == "linear" && b["project"] == team).map(|(p, _)| p.clone())
}

fn linear(app: &AppHandle, s: &Value, seen: &mut Value, path: &Path, since: chrono::DateTime<chrono::Utc>) -> Result<(), String> {
    let p = &integration_linear::PROVIDER;
    let cfg = &s["integrations"]["linear"];
    let r = crate::providers::call(p, cfg, "POST", "/graphql", Some(json!({"query": LINEAR_NOTES, "variables": {}})))?;
    let me = r["data"]["viewer"]["id"].as_str().unwrap_or("").to_string();
    for n in r["data"]["notifications"]["nodes"].as_array().into_iter().flatten().filter_map(linear_note) {
        if !after(&n.at, since) || n.id.is_empty() || !first(seen, "linear", &n.id) { continue; }
        save_seen(path, seen);
        let Some(project) = linear_project(&s["boards"], &n.team) else { log(app, &format!("linear: {} on an unmapped team, ignored", n.kind)); continue };
        let mine = if !me.is_empty() && n.actor == me { Some(true) } else { asker("", &s["linearMentions"]["trusted"], &n.actor_name) };
        let Some(mine) = mine else { log(app, &format!("linear: {} by someone not listed, ignored", n.kind)); continue };
        if ours(&n.text) { continue; }
        log(app, &format!("linear: {}", n.kind));
        let what = match n.kind.as_str() { "issueAssignedToYou" => "Assigned to the user:", "issueCommentMention" => "Mention in a comment on", _ => "Mention on" };
        let a = Ask { source: "linear", channel: n.team.clone(), thread: n.issue.clone(), who: n.actor_name.clone(), me: mine, title: format!("{} {}", n.number, n.title),
            text: format!("{what} {} \"{}\"\n\n{}", n.number, n.title, n.text.trim()), link: n.url.clone(), assigned: n.kind == "issueAssignedToYou" };
        if let Err(e) = ask(app, a, project) { log(app, &format!("linear: start failed: {}", e.chars().take(200).collect::<String>())); }
    }
    Ok(())
}

fn linear_comment(app: &AppHandle, r: &Value, md: &str) -> Result<(), String> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    let body = json!({"query": LINEAR_COMMENT, "variables": {"id": r["thread"], "body": comment_body(md)}});
    crate::providers::call(&integration_linear::PROVIDER, &s["integrations"]["linear"], "POST", "/graphql", Some(body)).map(|_| ())
}

fn log(app: &AppHandle, text: &str) {
    eprintln!("mentions: {text}");
    crate::uilog::append(&data_dir(app).join("mentions.log"), "mentions", text, 1_000_000);
}

/// settings.json's `githubMentions` and `linearMentions` in shape: `on` a bool, `trusted` usernames (GitHub logins,
/// Linear usernames). Called from `norm`.
pub fn norm(v: &mut Value) {
    for k in ["githubMentions", "linearMentions"] {
        if !v[k].is_object() { v[k] = json!({}); }
        if !v[k]["on"].is_boolean() { v[k]["on"] = json!(false); }
        if !v[k]["trusted"].is_array() { v[k]["trusted"] = json!([]); }
        v[k]["trusted"].as_array_mut().unwrap().retain(|t| t.as_str().is_some_and(|t| (1..=60).contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(reason: &str, latest: Value) -> Value {
        json!({"id": "77", "reason": reason, "updated_at": "2026-12-11T10:00:00Z", "repository": {"full_name": "Acme/Shop"},
            "subject": {"type": "Issue", "title": "Import fails", "url": "https://api.github.com/repos/Acme/Shop/issues/12", "latest_comment_url": latest}})
    }

    #[test]
    fn a_github_notification_becomes_a_request() {
        let n = gh_note(&note("mention", json!("https://api.github.com/repos/Acme/Shop/issues/comments/900"))).unwrap();
        assert_eq!(n, GhNote { key: "77@2026-12-11T10:00:00Z".into(), at: "2026-12-11T10:00:00Z".into(), reason: "mention".into(), repo: "acme/shop".into(),
            number: "12".into(), title: "Import fails".into(), request: "repos/Acme/Shop/issues/comments/900".into() });
        assert_eq!(gh_note(&note("review_requested", Value::Null)).unwrap().request, "repos/Acme/Shop/issues/12", "no comment: the PR or issue itself");
        assert!(gh_note(&note("subscribed", Value::Null)).is_none() && gh_note(&note("team_mention", Value::Null)).is_none(), "mentions and review requests only");
        assert_eq!(gh_note(&note("mention", json!("https://evil.example/repos/x"))).unwrap().request, "repos/Acme/Shop/issues/12", "only api.github.com");
        let mut other = note("mention", Value::Null);
        other["subject"]["type"] = json!("Release");
        assert!(gh_note(&other).is_none());
        assert_eq!(gh_text(&n, " @kris how far? "), "Mention on acme/shop#12 \"Import fails\"\n\n@kris how far?");
    }

    #[test]
    fn a_linear_notification_becomes_a_request() {
        let n = json!({"id": "n1", "type": "issueCommentMention", "createdAt": "2026-12-11T10:00:00.000Z", "actor": {"id": "u2", "displayName": "sam"},
            "issue": {"id": "i1", "identifier": "ENG-4", "title": "Login", "url": "https://linear.app/a/issue/ENG-4", "description": "desc", "team": {"id": "t1"}},
            "comment": {"id": "c1", "body": "@kris look"}});
        let l = linear_note(&n).unwrap();
        assert_eq!((l.text.as_str(), l.team.as_str(), l.issue.as_str(), l.actor_name.as_str()), ("@kris look", "t1", "i1", "sam"));
        let mut assigned = n.clone();
        assigned["type"] = json!("issueAssignedToYou");
        assert_eq!(linear_note(&assigned).unwrap().text, "desc", "assigned: the issue's description");
        assigned["type"] = json!("issueStatusChanged");
        assert!(linear_note(&assigned).is_none());
        assert!(after("2026-12-11T10:00:00.500Z", chrono::DateTime::parse_from_rfc3339("2026-12-11T10:00:00Z").unwrap().into()));
        assert!(!after("2026-12-11T09:59:59Z", chrono::DateTime::parse_from_rfc3339("2026-12-11T10:00:00.000Z").unwrap().into()));
    }

    #[test]
    fn a_repo_or_team_maps_to_its_project() {
        let boards = json!({"Shop": {"provider": "linear", "project": "t1", "board": "t1"}, "Site": {"provider": "trello", "project": "t2", "board": "b"}});
        assert_eq!(linear_project(&boards, "t1").as_deref(), Some("Shop"));
        assert_eq!(linear_project(&boards, "t2"), None, "another provider's board");
        assert_eq!(linear_project(&json!({}), "t1"), None, "unmapped: ignored");
        // GitHub: repo_projects is keyed lowercased, and so is a note's repo
        assert_eq!(gh_note(&note("mention", Value::Null)).unwrap().repo, "acme/shop");
    }

    #[test]
    fn each_event_runs_once_also_after_a_restart() {
        let path = std::env::temp_dir().join(format!("relay-mentions-{}.json", std::process::id()));
        let mut seen = load_seen(&path);
        let t = since(&mut seen, "github");
        assert!(first(&mut seen, "github", "77@1") && !first(&mut seen, "github", "77@1"));
        assert!(first(&mut seen, "linear", "77@1"), "per source");
        save_seen(&path, &seen);
        let mut again = load_seen(&path);
        assert!(!first(&mut again, "github", "77@1"), "kept across a restart");
        assert_eq!(since(&mut again, "github"), t, "and so is since when it is on");
        forget(&mut again, "github");
        assert!(first(&mut again, "github", "77@1"), "switched off and on: from then");
        for i in 0..600 { first(&mut again, "linear", &i.to_string()); }
        assert_eq!(again["linear"]["ids"].as_array().unwrap().len(), 500);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn only_the_user_and_trusted_people_ask() {
        let trusted = json!(["Sam-1"]);
        assert_eq!(asker("kris", &trusted, "Kris"), Some(true));
        assert_eq!(asker("kris", &trusted, "sam-1"), Some(false));
        assert_eq!(asker("kris", &trusted, "mallory"), None);
        assert_eq!(asker("", &trusted, ""), None, "nobody");
        assert_eq!(asker("", &json!(null), "sam-1"), None);
    }

    #[test]
    fn an_answer_ends_with_the_via_line() {
        let b = comment_body("Done: see #3\n");
        assert_eq!(b, "Done: see #3\n\n_via Relay_");
        assert!(ours(&b) && !ours("@kris can you look?"));
        assert!(comment_body(&"x".repeat(70_000)).chars().count() < 65_536);
    }

    #[test]
    fn slack_threads_still_answer_in_slack() {
        assert_eq!(orch::source(&json!({"channel": "C1", "thread": "1.0"})), "slack", "a ref from before sources");
        assert_eq!(orch::source(&json!({"source": "github"})), "github");
        assert_eq!(orch::source(&json!({"source": "linear"})), "linear");
        assert_eq!(orch::source(&json!({"source": "elsewhere"})), "slack");
    }

    #[test]
    fn norm_keeps_well_formed_settings() {
        let mut v = json!({"githubMentions": {"on": true, "trusted": ["sam", "bad login!", 3]}, "linearMentions": "x"});
        norm(&mut v);
        assert_eq!(v["githubMentions"], json!({"on": true, "trusted": ["sam"]}));
        assert_eq!(v["linearMentions"], json!({"on": false, "trusted": []}));
    }
}
