//! An agent's login on this server from Relay (`claude_login_*`, `agent` says whose, Claude Code's without), instead of
//! `claude` and `/login` in the container. The CLI's own sign-in (`AgentProvider::sign_in`) runs here without a terminal
//! and prints a URL, which Relay shows: the user signs in in their own browser. Claude Code's page then shows a code,
//! which comes back here (`code`) for the CLI's prompt. Codex prints the code to enter on its page instead, and is done
//! once that happened (`status`). The browser's own way back (a localhost callback) never reaches a server, so a code is
//! the way. Only the server's own login (CLAUDE_CONFIG_DIR or ~/.claude, ~/.codex), and only where `update` goes too
//! (upgrade::can): Relay on a Mac or the Relay app on Windows logs in there itself. One sign-in at a time; it stops
//! after LOGIN_MAX, at a new `start`, or at `cancel`.

use agent_core::AgentProvider;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a sign-in may wait for its code.
const LOGIN_MAX: Duration = Duration::from_secs(600);
/// How long `start` waits for the URL, and `code` for the CLI to say how it went.
const URL_WAIT: Duration = Duration::from_secs(15);
const CODE_WAIT: Duration = Duration::from_secs(30);

/// A sign-in under way: the CLI, its prompt, what it printed so far, when it started (which also tells two apart), and
/// whether `code` waits for its verdict.
struct Flow { agent: &'static str, child: Child, stdin: ChildStdin, out: Arc<Mutex<String>>, started: Instant, checking: bool }
static FLOW: Mutex<Option<Flow>> = Mutex::new(None);

fn stop(flow: Option<Flow>) { if let Some(mut f) = flow { agent_core::stop(&mut f.child, Duration::from_millis(500)); } }

/// `s` without terminal escapes (colours, links).
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\x1b' { out.push(c); continue; }
        match it.next() {
            Some('[') => { for d in it.by_ref() { if d.is_ascii_alphabetic() || d == '~' { break; } } }
            Some(']') => { while let Some(d) = it.next() { if d == '\x07' || (d == '\x1b' && it.next_if_eq(&'\\').is_some()) { break; } } }
            _ => {}
        }
    }
    out
}
/// What the CLI said after its prompt (its verdict on the code), else its last line.
fn said(out: &str) -> String {
    let text = plain(out);
    let after = text.rsplit_once("prompted >").map(|(_, a)| a).unwrap_or(&text);
    let lines: Vec<&str> = after.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines[lines.len().saturating_sub(3)..].join("\n")
}

/// Start `agent`'s sign-in with its program `bin` and the server's login `path`; stops one still under way. {url} to
/// open, and the `code` to enter there when it is the CLI that gives one.
pub fn start(agent: &'static dyn AgentProvider, bin: &str, path: &str) -> Result<Value, String> {
    if !crate::upgrade::can() { return Err(crate::upgrade::not_here()); }
    if agent.sign_in().is_empty() || bin.is_empty() { return Err(format!("{} is not installed here", agent.name())); }
    let mut flow = FLOW.lock().unwrap();
    stop(flow.take());
    let mut child = crate::cmd(bin).args(agent.sign_in()).env("PATH", path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("{bin}: {e}"))?;
    let out = Arc::new(Mutex::new(String::new()));
    // the prompt ends without a newline: read what comes, as it comes
    let pipes: [Box<dyn Read + Send>; 2] = [Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
    for mut p in pipes {
        let out = out.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = p.read(&mut buf) { if n == 0 { break; } out.lock().unwrap().push_str(&String::from_utf8_lossy(&buf[..n])); }
        });
    }
    let stdin = child.stdin.take().unwrap();
    let started = Instant::now();
    let mut f = Flow { agent: agent.id(), child, stdin, out, started, checking: false };
    let asks = loop {
        if let Some(a) = agent.sign_in_asks(&plain(&f.out.lock().unwrap())) { break a; }
        let exited = f.child.try_wait().ok().flatten().is_some();
        if exited || started.elapsed() > URL_WAIT {
            let said = said(&f.out.lock().unwrap());
            if !exited { stop(Some(f)); }
            return Err(if said.is_empty() { format!("{} gave no sign-in link", agent.name()) } else { said });
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    *flow = Some(f);
    // a sign-in nobody finishes is stopped after LOGIN_MAX
    std::thread::spawn(move || {
        std::thread::sleep(LOGIN_MAX);
        let mut flow = FLOW.lock().unwrap();
        if flow.as_ref().is_some_and(|f| f.started == started) { stop(flow.take()); }
    });
    Ok(json!({"url": asks.url, "code": asks.code}))
}

/// The code the sign-in page showed, to the CLI's prompt: Ok once it signed in, else what it said.
pub fn code(code: &str) -> Result<(), String> {
    let code: String = code.trim().chars().filter(|c| !c.is_control()).take(1024).collect();
    if code.is_empty() { return Err("paste the code the sign-in page shows".into()); }
    const NONE: &str = "no sign-in is under way here: start it again";
    let (started, out) = {
        let mut flow = FLOW.lock().unwrap();
        let f = flow.as_mut().ok_or(NONE)?;
        if f.checking { return Err("the code is being checked".into()); }
        writeln!(f.stdin, "{code}").and_then(|_| f.stdin.flush()).map_err(|e| e.to_string())?;
        f.checking = true;
        (f.started, f.out.clone())
    };
    let at = Instant::now();
    let status = loop {
        {
            // taken for a look only: `status` and `cancel` do not wait for the CLI
            let mut flow = FLOW.lock().unwrap();
            let f = flow.as_mut().filter(|f| f.started == started).ok_or(NONE)?;
            match f.child.try_wait() {
                Ok(None) if at.elapsed() <= CODE_WAIT => {}
                Ok(None) => { stop(flow.take()); return Err("it did not answer: start the sign-in again".into()); }
                done => { *flow = None; break done.map_err(|e| e.to_string())?.expect("it ended"); }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    std::thread::sleep(Duration::from_millis(100)); // its last words, from the reader threads
    let said = said(&out.lock().unwrap());
    if status.success() { Ok(()) } else { Err(if said.is_empty() { "the sign-in failed".into() } else { said }) }
}

pub fn cancel() { stop(FLOW.lock().unwrap().take()); }

/// `agent`'s own login on the server: whether it has one, its address (Claude Code's), whether a sign-in is under way,
/// and once what one that ended by itself said when it failed (`error`).
pub fn status(agent: &dyn AgentProvider, home: &str) -> Value {
    let (pending, error) = under_way(agent.id());
    if agent.id() != agent_claude::PROVIDER.id() { return json!({"loggedIn": crate::agents::signed_in(agent, home), "email": null, "pending": pending, "error": error}); }
    let own = crate::accounts::own();
    let path = own.to_string_lossy().into_owned();
    // as claude_accounts reads it: by its folder when the server runs with CLAUDE_CONFIG_DIR (Docker), else the CLI's own
    let named = std::env::var_os("CLAUDE_CONFIG_DIR").is_some();
    let logged_in = agent_claude::usage_log::credentials(home, if named { &path } else { "" }).is_some();
    json!({"loggedIn": logged_in, "email": agent_claude::usage_log::login_email(home, &path), "pending": pending, "error": error})
}
/// Whether `agent`'s sign-in still waits, and what it said when it ended without one.
fn under_way(agent: &str) -> (bool, Option<String>) {
    let mut flow = FLOW.lock().unwrap();
    let Some(f) = flow.as_mut().filter(|f| f.agent == agent) else { return (false, None) };
    if f.checking { return (true, None); } // its end is `code`'s to say
    let Some(status) = f.child.try_wait().ok().flatten() else { return (true, None) };
    std::thread::sleep(Duration::from_millis(100)); // its last words, from the reader threads
    let said = said(&f.out.lock().unwrap());
    *flow = None;
    (false, (!status.success()).then(|| if said.is_empty() { "the sign-in failed".into() } else { said }))
}

#[cfg(test)]
mod tests {
    use super::*;
    static ONE: Mutex<()> = Mutex::new(()); // one sign-in at a time here too
    #[test]
    fn the_link_and_the_verdict_come_out_of_the_cli_text() {
        let out = "Opening browser to sign in\u{2026}\nIf the browser didn't open, visit:\n\x1b]8;;https://claude.ai/oauth/authorize?z-abc\x07\x1b[1mhttps://claude.ai/oauth/authorize?z-abc\x1b[0m\x1b]8;;\x07\nPaste code here if prompted > ";
        assert_eq!(agent_claude::PROVIDER.sign_in_asks(&plain(out)).map(|a| a.url).as_deref(), Some("https://claude.ai/oauth/authorize?z-abc"));
        assert_eq!(agent_claude::PROVIDER.sign_in_asks("Opening browser"), None);
        assert_eq!(said(&format!("{out}Couldn't log in: That code wasn't accepted.\n")), "Couldn't log in: That code wasn't accepted.");
    }
    // a stand-in for `claude auth login`: the link, the prompt, then "good" signs in and anything else is refused
    #[cfg(unix)]
    #[test]
    fn a_sign_in_takes_the_code_from_relay() {
        let dir = std::env::temp_dir().join(format!("relay-claude-login-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let claude = dir.join("claude");
        std::fs::write(&claude, "#!/bin/sh\necho 'If the browser did not open, visit:'\necho 'https://claude.ai/oauth/authorize?z-test'\nprintf 'Paste code here if prompted > '\nread code\n[ \"$code\" = slow ] && { sleep 2; code=good; }\n[ \"$code\" = good ] && { echo 'Login successful.'; exit 0; }\necho \"Couldn't log in: That code wasn't accepted.\"\nexit 1\n").unwrap();
        std::fs::set_permissions(&claude, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let claude = claude.to_string_lossy().into_owned();
        if !crate::upgrade::can() {
            assert!(start(&agent_claude::PROVIDER, &claude, "/usr/bin:/bin").unwrap_err().contains("Relay"), "Relay on a Mac signs in there itself");
        } else {
            let _one = ONE.lock().unwrap();
            assert_eq!(start(&agent_claude::PROVIDER, &claude, "/usr/bin:/bin").unwrap()["url"], "https://claude.ai/oauth/authorize?z-test");
            assert_eq!(code("bad").unwrap_err(), "Couldn't log in: That code wasn't accepted.");
            assert!(code("good").unwrap_err().contains("start it again"), "a used sign-in is gone");
            start(&agent_claude::PROVIDER, &claude, "/usr/bin:/bin").unwrap();
            start(&agent_claude::PROVIDER, &claude, "/usr/bin:/bin").unwrap(); // the first one stopped, this one runs
            assert!(code(" \n").unwrap_err().contains("paste the code"));
            code("good\n").unwrap();
            start(&agent_claude::PROVIDER, &claude, "/usr/bin:/bin").unwrap();
            cancel();
            assert!(code("good").is_err(), "cancelled");
            // while a code is checked, the status answers at once and leaves the verdict to it; a cancel ends the wait
            for (cancelled, done) in [(false, Ok(())), (true, Err("no sign-in is under way here: start it again".to_string()))] {
                start(&agent_claude::PROVIDER, &claude, "/usr/bin:/bin").unwrap();
                let wait = std::thread::spawn(|| code("slow"));
                std::thread::sleep(Duration::from_millis(500));
                assert_eq!(under_way("claude"), (true, None));
                assert!(code("good").unwrap_err().contains("being checked"));
                assert!(!wait.is_finished());
                if cancelled { cancel(); }
                assert_eq!(wait.join().unwrap(), done);
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }
    // Codex's: it gives the code itself and ends once the page took it, which only `status` sees
    #[cfg(unix)]
    #[test]
    fn a_sign_in_that_gives_the_code_ends_by_itself() {
        if !crate::upgrade::can() { return; }
        let dir = std::env::temp_dir().join(format!("relay-codex-login-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let codex = dir.join("codex");
        std::fs::write(&codex, format!("#!/bin/sh\necho 'https://auth.openai.com/codex/device'\necho '  AB12-CD345'\nwhile [ ! -e {0}/done ]; do sleep 0.1; done\n[ \"$(cat {0}/done)\" = ok ] || {{ echo 'The code expired.'; exit 1; }}\n", dir.display())).unwrap();
        std::fs::set_permissions(&codex, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let agent: &'static dyn AgentProvider = &agent_codex::PROVIDER;
        let until_done = |answer: &str| {
            std::fs::remove_file(dir.join("done")).ok();
            assert_eq!(start(agent, &codex.to_string_lossy(), "/usr/bin:/bin").unwrap(), json!({"url": "https://auth.openai.com/codex/device", "code": "AB12-CD345"}));
            assert_eq!(under_way("codex"), (true, None));
            assert_eq!(under_way("claude"), (false, None), "another agent's sign-in is not its own");
            std::fs::write(dir.join("done"), answer).unwrap();
            loop { match under_way("codex") { (true, _) => std::thread::sleep(Duration::from_millis(50)), (_, error) => break error } }
        };
        let _one = ONE.lock().unwrap();
        assert_eq!(until_done("ok"), None);
        assert!(until_done("expired").unwrap().ends_with("The code expired."));
        std::fs::remove_dir_all(&dir).ok();
    }
}
