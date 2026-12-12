//! Claude Code's login on this server from Relay (`claude_login_*`), instead of `claude` and `/login` in the container.
//! `claude auth login` runs here without a terminal: it prints a sign-in URL and waits at "Paste code here if
//! prompted >". Relay shows the URL, the user signs in in their own browser, and the code that page shows comes back
//! here (`code`) for the CLI's prompt. The browser's own way back (a localhost callback) never reaches a server, so the
//! code is the way. Only the server's own login (CLAUDE_CONFIG_DIR or ~/.claude), and only where `update` goes too
//! (upgrade::can): Relay on a Mac or the Relay app on Windows logs in there itself. One sign-in at a time; it stops
//! after LOGIN_MAX, at a new `start`, or at `cancel`.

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

/// A sign-in under way: the CLI, its prompt, what it printed so far, and when it started (which also tells two apart).
struct Flow { child: Child, stdin: ChildStdin, out: Arc<Mutex<String>>, started: Instant }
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
/// The sign-in URL in what the CLI printed.
fn url_in(out: &str) -> Option<String> {
    let text = plain(out);
    let at = text.find("https://")?;
    let url: String = text[at..].chars().take_while(|c| !c.is_whitespace()).collect();
    (url.len() > "https://".len()).then_some(url)
}
/// What the CLI said after its prompt (its verdict on the code), else its last line.
fn said(out: &str) -> String {
    let text = plain(out);
    let after = text.rsplit_once("prompted >").map(|(_, a)| a).unwrap_or(&text);
    let lines: Vec<&str> = after.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines[lines.len().saturating_sub(3)..].join("\n")
}

/// Start `claude auth login` with the server's login `path`; stops a sign-in still under way. {url} to open.
pub fn start(claude: &str, path: &str) -> Result<Value, String> {
    if !crate::upgrade::can() { return Err(crate::upgrade::not_here()); }
    let mut flow = FLOW.lock().unwrap();
    stop(flow.take());
    let mut child = crate::cmd(claude).args(["auth", "login"]).env("PATH", path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("{claude}: {e}"))?;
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
    let mut f = Flow { child, stdin, out, started };
    let url = loop {
        if let Some(u) = url_in(&f.out.lock().unwrap()) { break u; }
        let exited = f.child.try_wait().ok().flatten().is_some();
        if exited || started.elapsed() > URL_WAIT {
            let said = said(&f.out.lock().unwrap());
            if !exited { stop(Some(f)); }
            return Err(if said.is_empty() { "claude auth login gave no sign-in link".into() } else { said });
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
    Ok(json!({"url": url}))
}

/// The code the sign-in page showed, to the CLI's prompt: Ok once it signed in, else what it said.
pub fn code(code: &str) -> Result<(), String> {
    let code: String = code.trim().chars().filter(|c| !c.is_control()).take(1024).collect();
    if code.is_empty() { return Err("paste the code the sign-in page shows".into()); }
    let mut flow = FLOW.lock().unwrap();
    let f = flow.as_mut().ok_or("no sign-in is under way here: start it again")?;
    writeln!(f.stdin, "{code}").and_then(|_| f.stdin.flush()).map_err(|e| e.to_string())?;
    let at = Instant::now();
    let status = loop {
        if let Some(s) = f.child.try_wait().map_err(|e| e.to_string())? { break Some(s); }
        if at.elapsed() > CODE_WAIT { break None; }
        std::thread::sleep(Duration::from_millis(100));
    };
    std::thread::sleep(Duration::from_millis(100)); // its last words, from the reader threads
    let said = said(&f.out.lock().unwrap());
    let f = flow.take();
    let Some(status) = status else { stop(f); return Err("Claude Code did not answer: start the sign-in again".into()) };
    if status.success() { Ok(()) } else { Err(if said.is_empty() { "the sign-in failed".into() } else { said }) }
}

pub fn cancel() { stop(FLOW.lock().unwrap().take()); }

/// The server's own login: whether it has one, its address, and whether a sign-in is under way.
pub fn status(home: &str) -> Value {
    let own = crate::accounts::own();
    let path = own.to_string_lossy().into_owned();
    // as claude_accounts reads it: by its folder when the server runs with CLAUDE_CONFIG_DIR (Docker), else the CLI's own
    let named = std::env::var_os("CLAUDE_CONFIG_DIR").is_some();
    let logged_in = agent_claude::usage_log::credentials(home, if named { &path } else { "" }).is_some();
    let pending = FLOW.lock().unwrap().as_mut().is_some_and(|f| f.child.try_wait().ok().flatten().is_none());
    json!({"loggedIn": logged_in, "email": agent_claude::usage_log::login_email(home, &path), "pending": pending})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_link_and_the_verdict_come_out_of_the_cli_text() {
        let out = "Opening browser to sign in\u{2026}\nIf the browser didn't open, visit:\n\x1b]8;;https://claude.ai/oauth/authorize?z-abc\x07\x1b[1mhttps://claude.ai/oauth/authorize?z-abc\x1b[0m\x1b]8;;\x07\nPaste code here if prompted > ";
        assert_eq!(url_in(out).as_deref(), Some("https://claude.ai/oauth/authorize?z-abc"));
        assert_eq!(url_in("Opening browser"), None);
        assert_eq!(said(&format!("{out}Couldn't log in: That code wasn't accepted.\n")), "Couldn't log in: That code wasn't accepted.");
    }
    // a stand-in for `claude auth login`: the link, the prompt, then "good" signs in and anything else is refused
    #[cfg(unix)]
    #[test]
    fn a_sign_in_takes_the_code_from_relay() {
        let dir = std::env::temp_dir().join(format!("relay-claude-login-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let claude = dir.join("claude");
        std::fs::write(&claude, "#!/bin/sh\necho 'If the browser did not open, visit:'\necho 'https://claude.ai/oauth/authorize?z-test'\nprintf 'Paste code here if prompted > '\nread code\n[ \"$code\" = good ] && { echo 'Login successful.'; exit 0; }\necho \"Couldn't log in: That code wasn't accepted.\"\nexit 1\n").unwrap();
        std::fs::set_permissions(&claude, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let claude = claude.to_string_lossy().into_owned();
        if !crate::upgrade::can() {
            assert!(start(&claude, "/usr/bin:/bin").unwrap_err().contains("Relay"), "Relay on a Mac signs in there itself");
        } else {
            assert_eq!(start(&claude, "/usr/bin:/bin").unwrap()["url"], "https://claude.ai/oauth/authorize?z-test");
            assert_eq!(code("bad").unwrap_err(), "Couldn't log in: That code wasn't accepted.");
            assert!(code("good").unwrap_err().contains("start it again"), "a used sign-in is gone");
            start(&claude, "/usr/bin:/bin").unwrap();
            start(&claude, "/usr/bin:/bin").unwrap(); // the first one stopped, this one runs
            assert!(code(" \n").unwrap_err().contains("paste the code"));
            code("good\n").unwrap();
            start(&claude, "/usr/bin:/bin").unwrap();
            cancel();
            assert!(code("good").is_err(), "cancelled");
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
