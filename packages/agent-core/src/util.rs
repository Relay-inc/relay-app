//! Small helpers every provider needs: the home folder, a memo with a time to live, how a command is named in the
//! terminal, stopping a child, finding a session's file.

use crate::Env;
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// $HOME, "" when unset. On Windows, which has no HOME, the profile folder (%USERPROFILE%).
pub fn home() -> String {
    if cfg!(windows) { std::env::home_dir().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default() } else { std::env::var("HOME").unwrap_or_default() }
}

/// The folder with the agents' sockets and the app's `relay.sock` (relay-remote's broker.rs): short, because a socket
/// path has a 104-byte limit on macOS. A relay-server keeps its own (RELAY_AGENTS_DIR), so an app on the same Mac never
/// takes over the server's conversations.
pub fn agents_dir() -> PathBuf { std::env::var_os("RELAY_AGENTS_DIR").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("relay-agents")) }

/// A value kept for `ttl` per key (the program it was made by): `opencode models` takes a second or two.
pub struct Memo<T>(Mutex<Option<(String, Instant, T)>>);
impl<T: Clone> Memo<T> {
    pub const fn new() -> Self { Memo(Mutex::new(None)) }
    pub fn get(&self, key: &str, ttl: Duration, make: impl FnOnce() -> T) -> T {
        let mut m = self.0.lock().unwrap();
        if let Some((k, at, v)) = m.as_ref() { if k == key && at.elapsed() < ttl { return v.clone(); } }
        let v = make();
        *m = Some((key.into(), Instant::now(), v.clone()));
        v
    }
}
impl<T: Clone> Default for Memo<T> { fn default() -> Self { Self::new() } }

/// The program the last `detect` saw (the settings' override), for calls that have no env, like the model list.
pub struct LastBin(Mutex<String>);
impl LastBin {
    pub const fn new() -> Self { LastBin(Mutex::new(String::new())) }
    pub fn set(&self, bin: &str) { *self.0.lock().unwrap() = bin.into(); }
    /// What `detect` saw, else `default`.
    pub fn get_or(&self, default: impl FnOnce() -> String) -> String {
        let b = self.0.lock().unwrap().clone();
        if b.is_empty() { default() } else { b }
    }
}
impl Default for LastBin { fn default() -> Self { Self::new() } }

/// What a CLI's own model list says, asked of the program the last `detect` saw and kept for a few minutes.
pub struct Models<T> { bin: LastBin, kept: Memo<T>, args: &'static [&'static str], within: Duration, parse: fn(&str) -> T }
impl<T: Clone + Default> Models<T> {
    /// `<bin> <args>`, given up on after `within`, its output read by `parse`.
    pub const fn new(args: &'static [&'static str], within: Duration, parse: fn(&str) -> T) -> Self {
        Models { bin: LastBin::new(), kept: Memo::new(), args, within, parse }
    }
    /// The list of `bin`, which is the program from now on. Empty when it is not there or does not answer.
    pub fn detected(&self, bin: &str) -> T { self.bin.set(bin); self.of(bin) }
    /// The list of the program `detect` saw, else of `default`.
    pub fn get(&self, default: impl FnOnce() -> String) -> T { self.of(&self.bin.get_or(default)) }
    fn of(&self, bin: &str) -> T {
        if !Path::new(bin).is_file() { return T::default(); }
        self.kept.get(bin, Duration::from_secs(300), || {
            crate::run_within(bin, &std::env::var("PATH").unwrap_or_default(), self.args, self.within).map(|s| (self.parse)(&s)).unwrap_or_default()
        })
    }
}

/// The first of `paths` that is there, else the first: where a CLI is when the settings do not say.
pub fn first_file(paths: &[String]) -> String { paths.iter().find(|p| Path::new(p).is_file()).unwrap_or(&paths[0]).clone() }

/// The whole lines a file has from byte offset `from` on, and where to continue: a transcript only grows at its end, and
/// a line still being written is read next time. Offset 0 when there is no file.
pub fn lines_from(path: &Path, from: u64) -> (String, u64) {
    let Ok(mut f) = std::fs::File::open(path) else { return (String::new(), 0) };
    if f.seek(SeekFrom::Start(from)).is_err() { return (String::new(), from); }
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok();
    let end = buf.iter().rposition(|&b| b == b'\n').map(|i| i + 1).unwrap_or(0);
    (String::from_utf8_lossy(&buf[..end]).into_owned(), from + end as u64)
}

/// The same lines one at a time, so a long transcript never sits in memory whole; returns where to continue.
pub fn each_line_from(path: &Path, from: u64, mut line: impl FnMut(&str)) -> u64 {
    let Ok(mut f) = std::fs::File::open(path) else { return 0 };
    if f.seek(SeekFrom::Start(from)).is_err() { return from; }
    let (mut r, mut buf, mut end) = (std::io::BufReader::new(f), Vec::new(), from);
    while r.read_until(b'\n', &mut buf).is_ok() && buf.last() == Some(&b'\n') {
        end += buf.len() as u64;
        line(String::from_utf8_lossy(&buf).trim_end_matches(['\n', '\r']));
        buf.clear();
    }
    end
}

/// A conversation's title from what a model answered: its first line without quotes or full stop, at most 60 characters.
pub fn title_of(answer: &str) -> Option<String> {
    let t: String = answer.lines().next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'' || c == '.').chars().take(60).collect();
    Some(t).filter(|t| !t.is_empty())
}

/// A user message as its conversation's title: what the user typed (no project line or note of Relay's) on one line, at
/// most 80 characters, None for one without text.
pub fn headline(text: &str) -> Option<String> {
    let one = crate::envelope::strip(text).split_whitespace().collect::<Vec<_>>().join(" ");
    (!one.is_empty()).then(|| one.chars().take(80).collect())
}

/// The fields `keys` of a tool call's input for a subagent's row, each cut to 120 characters: never a file's content.
pub fn brief_input(input: &serde_json::Value, keys: &[&str]) -> serde_json::Value {
    let brief = |k: &&str| Some((k.to_string(), input[*k].as_str()?.chars().take(120).collect::<String>().into()));
    keys.iter().filter_map(brief).collect::<serde_json::Map<_, _>>().into()
}

/// `s` as one word of a POSIX shell command line.
pub fn quote_sh(s: &str) -> String { format!("'{}'", s.replace('\'', "'\\''")) }

/// How the terminal runs the CLI: by `name` (the user's own on their PATH) when the app uses the default program,
/// else the settings' path, quoted.
pub fn command_for(env: &Env, default_bin: &str, name: &str) -> String {
    if env.bin == default_bin { name.to_string() } else { quote_sh(env.bin) }
}

/// SIGTERM to `pid`.
#[cfg(unix)]
pub fn terminate(pid: u32) { unsafe { libc::kill(pid as i32, libc::SIGTERM); } }
/// Windows: the process ends at once, see [`crate::job::kill_pid`]. What it started ends with its Job Object.
#[cfg(windows)]
pub fn terminate(pid: u32) { crate::job::kill_pid(pid).ok(); }
/// SIGTERM to `child`, SIGKILL when it is still there after `grace`; reaped either way.
pub fn stop(child: &mut Child, grace: Duration) {
    terminate(child.id());
    let end = Instant::now() + grace;
    while Instant::now() < end {
        if child.try_wait().ok().flatten().is_some() { return; }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// A session's file under `dir` (any depth), named `<anything><sep><sid>.jsonl`.
pub fn find_session_file(dir: &Path, sid: &str, sep: char) -> Option<PathBuf> {
    let want = format!("{sep}{sid}.jsonl");
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() { if let Some(f) = find_session_file(&p, sid, sep) { return Some(f); } }
        else if p.to_string_lossy().ends_with(&want) { return Some(p); }
    }
    None
}

/// The system's sqlite3 in read-only mode, for the rows of a provider's own database.
pub mod sqlite {
    use serde_json::Value;
    use std::path::Path;
    use std::process::{Command, Stdio};

    pub const SQLITE: &str = "/usr/bin/sqlite3";

    /// `select …` as JSON rows, read-only; None when there is no database or no sqlite3.
    pub fn query(db: &Path, sql: &str) -> Option<Vec<Value>> {
        if !db.is_file() { return None; }
        let out = Command::new(SQLITE).arg("-readonly").arg("-json").arg(db).arg(sql).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        if !out.status.success() { return None; }
        let s = String::from_utf8_lossy(&out.stdout);
        // no rows is no output at all
        if s.trim().is_empty() { Some(vec![]) } else { serde_json::from_str(&s).ok() }
    }
    /// `s` as an SQL string literal.
    pub fn quote(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn util_helpers() {
        assert_eq!(quote_sh("it's"), "'it'\\''s'");
        assert_eq!(headline(&crate::envelope::wrap("Relay", "", &crate::envelope::note("n", "why\n does it fail?"))).as_deref(), Some("why does it fail?"));
        assert_eq!(headline(&crate::envelope::wrap("Relay", "", "")), None);
        let input = serde_json::json!({"command": "é".repeat(200), "content": "x", "url": 1});
        assert_eq!(brief_input(&input, &["command", "url", "query"]), serde_json::json!({"command": "é".repeat(120)}));
        let m = Memo::new();
        assert_eq!(m.get("a", Duration::from_secs(60), || 1), 1);
        assert_eq!(m.get("a", Duration::from_secs(60), || 2), 1, "kept");
        assert_eq!(m.get("b", Duration::from_secs(60), || 3), 3, "another key");
        assert_eq!(m.get("b", Duration::ZERO, || 4), 4, "expired");
    }
}
