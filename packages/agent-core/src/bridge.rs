//! What the bridge programs share (`relay --<id>-bridge <bin> '<config json>'`, one per conversation): the config, the
//! agent's process and its pipes, one line at a time. What a line means stays in each agent's own bridge.rs.

use serde_json::Value;
use std::io::{self, BufRead, BufReader, Stdout, StdinLock, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command};
use std::sync::{Arc, Mutex};

/// A bridge on this process's stdin and stdout: its exit code, 1 for a config that is not JSON. `run` gets the config,
/// both ends and what to call with the exit code when the agent ends by itself.
pub fn main(cfg: &str, run: impl FnOnce(&Value, StdinLock<'static>, Stdout, fn(i32)) -> i32) -> i32 {
    let Ok(cfg) = serde_json::from_str::<Value>(cfg) else { return 1 };
    run(&cfg, io::stdin().lock(), io::stdout(), |c| std::process::exit(c))
}

/// `v[k]` when it is a string with something in it.
pub fn text(v: &Value, k: &str) -> Option<String> { v[k].as_str().filter(|s| !s.is_empty()).map(String::from) }

/// Keeps the agent and what it runs together on Windows: a Job Object, ended when this is dropped. Nothing elsewhere.
pub struct Kept(#[cfg(windows)] #[allow(dead_code)] crate::job::Job);
/// `cmd` started, None when it does not start. Hold on to the [`Kept`] for as long as the agent may run.
pub fn spawn(cmd: &mut Command) -> Option<(Kept, Child)> {
    #[cfg(unix)]
    { cmd.spawn().ok().map(|c| (Kept(), c)) }
    #[cfg(windows)]
    { crate::job::Job::new().ok().and_then(|j| j.spawn(cmd).ok().map(|c| (Kept(j), c))) }
}
/// Waits for the agent's end: its exit code, 1 when it has none (a signal).
pub fn exit_code(c: &mut Child) -> i32 { c.wait().ok().and_then(|s| s.code()).unwrap_or(1) }

/// The agent's stdin, shared by the threads that write to it.
#[derive(Clone)]
pub struct In(Arc<Mutex<ChildStdin>>);
impl In {
    pub fn new(i: ChildStdin) -> Self { In(Arc::new(Mutex::new(i))) }
    pub fn send(&self, m: &Value) -> io::Result<()> {
        let mut w = self.0.lock().unwrap();
        writeln!(w, "{m}")?;
        w.flush()
    }
}

/// The app's end, shared likewise. A write that fails is dropped: the app is gone, which its closed stdin tells too.
pub struct Out<W>(Arc<Mutex<W>>);
impl<W> Clone for Out<W> { fn clone(&self) -> Self { Out(self.0.clone()) } }
impl<W: Write> Out<W> {
    pub fn new(w: W) -> Self { Out(Arc::new(Mutex::new(w))) }
    /// `line` with one newline, whether it had one or not.
    pub fn line(&self, line: &str) {
        let mut w = self.0.lock().unwrap();
        let _ = w.write_all(line.trim_end_matches('\n').as_bytes());
        let _ = w.write_all(b"\n");
        let _ = w.flush();
    }
    pub fn json(&self, m: &Value) { self.line(&m.to_string()); }
}

/// The next line into `line` (emptied first), bytes that are not UTF-8 replaced. False at the end.
pub fn read_line(r: &mut impl BufRead, line: &mut String) -> bool {
    let mut buf = vec![];
    let n = r.read_until(b'\n', &mut buf).unwrap_or(0);
    line.clear();
    line.push_str(&String::from_utf8_lossy(&buf));
    n > 0
}
/// The answer to the JSON-RPC request `id`; the lines before it are passed on to the app. None when the agent ended.
pub fn answer(from: &mut BufReader<ChildStdout>, id: i64, out: &Out<impl Write>) -> Option<Value> {
    let mut line = String::new();
    while read_line(from, &mut line) {
        let m: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        if m["id"] == id && m.get("method").is_none() { return Some(m); }
        out.line(&line);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(unix)]
    #[test]
    fn an_answer_is_found_and_the_lines_before_it_pass_on() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", r#"read l; echo '{"method":"note"}'; echo '{"id":7,"method":"ask"}'; echo "$l"; exit 3"#])
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped());
        let (_kept, mut c) = spawn(&mut cmd).unwrap();
        In::new(c.stdin.take().unwrap()).send(&json!({"id": 7, "result": "ok"})).unwrap();
        let mut from = BufReader::new(c.stdout.take().unwrap());
        let out = Out::new(vec![]);
        assert_eq!(answer(&mut from, 7, &out).unwrap()["result"], "ok");
        assert_eq!(answer(&mut from, 8, &out), None);
        assert_eq!(String::from_utf8(out.0.lock().unwrap().clone()).unwrap(), "{\"method\":\"note\"}\n{\"id\":7,\"method\":\"ask\"}\n");
        assert_eq!(exit_code(&mut c), 3);
        assert!(spawn(&mut Command::new("/no/such/agent")).is_none());
    }
}
