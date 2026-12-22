//! Command discovery without an inference turn: start the provider, ask for its commands, kill it. One deadline
//! covers startup and every request, and every child (with its process group) is killed and reaped.

use crate::Env;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

type R<T> = Result<T, String>;

struct Session { child: Child, stdin: ChildStdin, stdout: Option<BufReader<ChildStdout>> }

/// The children of one discovery, addressed by the index [`Probe::start`] returns.
/// On Windows every child of one discovery runs in one Job Object, ended as a whole.
pub struct Probe<'a> { env: &'a Env<'a>, sessions: Vec<Session>, pids: Arc<Mutex<Vec<i32>>>, #[cfg(windows)] job: Arc<crate::job::Job> }

#[cfg(unix)]
fn kill_group(pid: i32) { unsafe { libc::killpg(pid, libc::SIGKILL); } }

impl Probe<'_> {
    /// Spawns `cmd` in its own process group, with the login PATH and without stdin/stdout of ours.
    pub fn start(&mut self, mut cmd: Command) -> R<usize> {
        cmd.env("PATH", self.env.path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(unix)]
        let mut child = cmd.process_group(0).spawn().map_err(|e| e.to_string())?;
        #[cfg(windows)]
        let mut child = self.job.spawn(&mut cmd).map_err(|e| e.to_string())?;
        self.pids.lock().unwrap().push(child.id() as i32);
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        self.sessions.push(Session { child, stdin, stdout: Some(stdout) });
        Ok(self.sessions.len() - 1)
    }
    pub fn send(&mut self, p: usize, value: Value) -> R<()> {
        let stdin = &mut self.sessions[p].stdin;
        writeln!(stdin, "{value}").and_then(|_| stdin.flush()).map_err(|e| e.to_string())
    }
    /// The first line of JSON on stdout that `matches`; other lines are skipped.
    pub fn receive(&mut self, p: usize, matches: impl Fn(&Value) -> bool) -> R<Value> {
        let out = self.sessions[p].stdout.as_mut().ok_or("Provider output is taken")?;
        let mut line = String::new();
        loop {
            line.clear();
            if out.read_line(&mut line).map_err(|e| e.to_string())? == 0 { return Err("Provider exited before answering".into()); }
            if let Ok(v) = serde_json::from_str::<Value>(&line) { if matches(&v) { return Ok(v); } }
        }
    }
    /// A JSON-RPC style request: the answer with the same id and no method.
    pub fn rpc(&mut self, p: usize, id: i64, method: &str, params: Value) -> R<Value> {
        self.send(p, json!({"id": id, "method": method, "params": params}))?;
        let v = self.receive(p, |v| v["id"] == id && v.get("method").is_none())?;
        if v.get("error").is_some() { return Err("Provider rejected metadata request".into()); }
        Ok(v["result"].clone())
    }
    /// The next line on stdout as it is, for a program that does not speak JSON there.
    pub fn line(&mut self, p: usize) -> R<String> {
        let mut line = String::new();
        let n = self.sessions[p].stdout.as_mut().ok_or("Provider output is taken")?.read_line(&mut line).map_err(|e| e.to_string())?;
        if n == 0 { Err("Provider exited before answering".into()) } else { Ok(line) }
    }
    /// Reads the rest of stdout away, so the program never waits on a full pipe. Nothing can be read from it after.
    pub fn drain(&mut self, p: usize) {
        if let Some(mut out) = self.sessions[p].stdout.take() { std::thread::spawn(move || { let _ = std::io::copy(&mut out, &mut std::io::sink()); }); }
    }
}

/// An action from the settings (`{op, …}`, see [`crate::AgentProvider::mcp`] and [`crate::AgentProvider::plugins`]).
pub struct Op<'a>(pub &'a Value);
impl<'a> Op<'a> {
    pub fn word(&self, k: &str) -> Option<&'a str> { self.0[k].as_str().map(str::trim).filter(|s| !s.is_empty()) }
    pub fn need(&self, k: &str) -> R<&'a str> { self.word(k).ok_or_else(|| format!("{k} is missing")) }
}

/// [`discover_within`] for an action whose failure the settings show: the probe's own error, "<name> did not answer"
/// when it never got to one, "<name> is not installed" without the CLI.
pub fn asked(env: &Env, name: &str, limit: Duration, probe: impl FnOnce(&mut Probe) -> R<Value>) -> R<Value> {
    env.installed(name)?;
    let mut answer = Err(format!("{name} did not answer"));
    discover_within(env, limit, |p| { answer = probe(p); Ok(Value::Null) });
    answer
}

/// Runs `probe` under a 15 second deadline. Null when there is nothing to run; `{}` when the probe fails or
/// times out (no configuration, auth details or CLI output goes to the webview).
pub fn discover_commands(env: &Env, probe: impl FnOnce(&mut Probe) -> R<Value>) -> Value {
    if env.vault.is_empty() || !Path::new(env.bin).is_file() { return Value::Null; }
    discover_within(env, Duration::from_secs(15), probe)
}

/// [`discover_commands`] with its own deadline: a sign-in waits for a person.
pub fn discover_within(env: &Env, limit: Duration, probe: impl FnOnce(&mut Probe) -> R<Value>) -> Value {
    let pids = Arc::new(Mutex::new(Vec::new()));
    #[cfg(windows)]
    let Ok(job) = crate::job::Job::new().map(Arc::new) else { return json!({}) };
    let (done, wait) = mpsc::channel::<()>();
    let watchdog = { let pids = pids.clone(); #[cfg(windows)] let job = job.clone(); std::thread::spawn(move || {
        // killing the children makes the probe's blocked reads see EOF
        if wait.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
            #[cfg(unix)]
            pids.lock().unwrap().iter().for_each(|&p| kill_group(p));
            #[cfg(windows)]
            { let _ = pids; job.kill(); }
        }
    }) };
    let mut p = Probe { env, sessions: Vec::new(), pids, #[cfg(windows)] job };
    let result = probe(&mut p);
    drop(done);
    let _ = watchdog.join();
    #[cfg(windows)]
    p.job.kill();
    for s in &mut p.sessions {
        #[cfg(unix)]
        kill_group(s.child.id() as i32);
        let _ = s.child.wait();
    }
    result.unwrap_or_else(|_| json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Instant;

    fn env<'a>(pending: &'a Path) -> Env<'a> { Env { home: "", vault: "/tmp", path: "/usr/bin:/bin", bin: "/bin/sh", pending, grants: &crate::NO_GRANTS, opts: &Value::Null } }

    #[test]
    fn times_out_and_reaps_a_provider_that_never_answers() {
        let pending = PathBuf::new();
        let pid = Arc::new(Mutex::new(0));
        let seen = pid.clone();
        let t = Instant::now();
        let out = discover_within(&env(&pending), Duration::from_millis(300), |p| {
            let mut cmd = Command::new("/bin/sleep");
            cmd.arg("60");
            let i = p.start(cmd)?;
            *seen.lock().unwrap() = p.sessions[i].child.id() as i32;
            p.receive(i, |_| true)
        });
        assert_eq!(out, json!({}));
        assert!(t.elapsed() < Duration::from_secs(5));
        let pid = *pid.lock().unwrap();
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "child is gone");
    }

    #[test]
    fn rpc_skips_noise_and_requests() {
        let pending = PathBuf::new();
        let out = discover_within(&env(&pending), Duration::from_secs(5), |p| {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", r#"read l; echo junk; echo '{"id":9,"result":1}'; echo '{"id":3,"method":"x"}'; echo '{"id":3,"result":{"ok":true}}'"#]);
            let i = p.start(cmd)?;
            p.rpc(i, 3, "m", json!({}))
        });
        assert_eq!(out, json!({"ok": true}));
    }

    #[test]
    fn a_settings_action_answers_with_its_own_error() {
        let pending = PathBuf::new();
        let mut e = env(&pending);
        assert_eq!(asked(&e, "x", Duration::from_secs(5), |_| Err("refused".into())), Err("refused".into()));
        e.bin = "/no/such/cli";
        assert_eq!(asked(&e, "x", Duration::from_secs(5), |_| Ok(json!(1))), Err("x is not installed".into()));
        let v = json!({"plugin": " a@b ", "source": " "});
        assert_eq!(Op(&v).need("plugin"), Ok("a@b"));
        assert_eq!(Op(&v).need("source"), Err("source is missing".into()));
    }
}
