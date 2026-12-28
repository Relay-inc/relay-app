// The shells of the embedded terminals (src/features/terminals): one pty per terminal tab, a login shell in the
// project's first checkout. A reader thread per pty forwards the raw bytes to the tab's channel, xterm decodes them.
use base64::Engine;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager, State};

/// `agent`: the shell runs a conversation's agent, started with that conversation's fence (lib.rs `refence` stops it).
/// `input`: what is typed or pasted, written on a thread of its own: a program that does not read its input stops the
/// write after about 1 KB, and only that terminal waits then.
struct Pty { master: Box<dyn MasterPty + Send>, input: Sender<Vec<u8>>, child: Box<dyn Child + Send + Sync>, agent: bool }
#[derive(Default)]
pub struct Ptys { map: Mutex<HashMap<u32, Pty>>, next: AtomicU32 }
impl Ptys {
    /// How many terminals run an agent: a vault is added only when none does (policy::may_add_vault), since what one is
    /// in the middle of cannot be seen from here.
    pub fn agents(&self) -> usize { self.map.lock().unwrap().values().filter(|p| p.agent).count() }
    /// Stop the terminals that run an agent: they were started with a fence that misses a vault added since.
    pub fn stop_agents(&self) -> usize {
        let mut map = self.map.lock().unwrap();
        let ids: Vec<u32> = map.iter().filter(|(_, p)| p.agent).map(|(id, _)| *id).collect();
        for id in &ids { if let Some(mut p) = map.remove(id) { p.child.kill().ok(); } }
        ids.len()
    }
}

/// Where a project's shell starts: its first checkout in the brain's index/repos.json (dir -> note), else the vault.
fn start_dir(vault: &str, project: &str) -> String {
    let named = |note: &Value| note.as_str().and_then(|n| n.rsplit('/').next()).is_some_and(|n| n.trim_end_matches(".md") == project);
    super::brain(vault)
        .and_then(|b| std::fs::read_to_string(format!("{b}/index/repos.json")).ok())
        .and_then(|s| serde_json::from_str::<serde_json::Map<String, Value>>(&s).ok())
        .and_then(|idx| idx.iter().find(|(d, n)| named(n) && std::path::Path::new(d).is_dir()).map(|(d, _)| d.clone()))
        .unwrap_or_else(|| vault.to_string())
}

/// The shell of a terminal and its arguments; `run` is an agent's command (POSIX, from `AgentProvider::terminal`) that
/// runs first, and the shell stays after the agent quits, as in the external terminal. Windows: Windows PowerShell, else
/// %ComSpec% for a bare shell only, since cmd has no safe way to take that command.
fn shell(windows: bool, env: impl Fn(&str) -> Option<String>, is_file: impl Fn(&str) -> bool, run: Option<&str>) -> Result<(String, Vec<String>), String> {
    let var = |k: &str| env(k).filter(|v| !v.is_empty());
    if !windows {
        let shell = var("SHELL").unwrap_or_else(|| "/bin/zsh".into());
        let mut args = vec!["-l".to_string()];
        if let Some(run) = run { args.extend(["-c".into(), format!("{run}; exec {shell} -l")]); }
        return Ok((shell, args));
    }
    let ps = format!(r"{}\System32\WindowsPowerShell\v1.0\powershell.exe", var("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
    if !is_file(&ps) {
        if run.is_some() { return Err(super::trc("err.terminal_win")); }
        return Ok((var("ComSpec").unwrap_or_else(|| "cmd.exe".into()), vec![]));
    }
    let mut args = vec!["-NoLogo".to_string()];
    if let Some(run) = run {
        let script = powershell(run).ok_or_else(|| super::trc("err.terminal_win"))?;
        // base64 of UTF-16: nothing between here and PowerShell reads quotes or metacharacters in it
        let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
        args.extend(["-NoExit".into(), "-EncodedCommand".into(), base64::engine::general_purpose::STANDARD.encode(utf16)]);
    }
    Ok((ps, args))
}

/// The words of a command as `AgentProvider::terminal` writes it: bare, or '…' (agent_core::quote_sh), where a quote
/// inside is '\''. Nothing else of a POSIX shell is read.
fn words(cmd: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted, mut open) = (vec![], None::<String>, false, cmd.chars());
    while let Some(c) = open.next() {
        match c {
            '\'' => { quoted = !quoted; word.get_or_insert_default(); }
            '\\' if !quoted => word.get_or_insert_default().extend(open.next()),
            ' ' if !quoted => out.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    out.extend(word);
    out
}

/// `cd <dir> && [VAR=value] <program> <args>` for Windows PowerShell 5.1. None when an argument would not arrive as
/// written: 5.1 does not escape quotes for a program, and an npm install is a .cmd, which cmd.exe reads once more.
/// That leaves out the fence of a shared vault (its --settings is JSON), so such a conversation is refused, not run open.
fn powershell(cmd: &str) -> Option<String> {
    // PowerShell also ends a '…' string at the curly single quotes
    let q = |s: &str| {
        let mut out = String::from("'");
        for c in s.chars() { if matches!(c, '\'' | '\u{2018}'..='\u{201b}') { out.push(c); } out.push(c); }
        out + "'"
    };
    let words = words(cmd);
    let mut w = words.as_slice();
    let mut out = vec![];
    if let [cd, dir, and, rest @ ..] = w {
        if cd == "cd" && and == "&&" { out.push(format!("Set-Location -LiteralPath {} -ErrorAction Stop", q(dir))); w = rest; }
    }
    while let Some((name, value)) = w.first().and_then(|x| x.split_once('=')) {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_uppercase() || c == '_') { break; }
        out.push(format!("$env:{name} = {}", q(value)));
        w = &w[1..];
    }
    let (program, args) = w.split_first()?;
    if args.iter().any(|a| a.is_empty() || a.ends_with('\\') || a.chars().any(|c| c.is_control() || "\"&|<>^%".contains(c))) { return None; }
    out.push(std::iter::once(format!("& {}", q(program))).chain(args.iter().map(|a| q(a))).collect::<Vec<_>>().join(" "));
    Some(out.join("; "))
}

/// A new conversation's name without what `powershell` refuses: it is a label only.
pub(crate) fn plain_name(name: &str) -> String {
    let kept: String = name.chars().filter(|c| !c.is_control() && !"\"&|<>^%\\".contains(*c)).collect();
    if kept.trim().is_empty() { "Relay".into() } else { kept }
}

/// Windows: run an agent's command in a console window of its own (Windows Terminal when that is the default).
pub(crate) fn in_console(run: &str, path: &str) -> Result<(), String> {
    let (program, args) = shell(true, |k| std::env::var(k).ok(), |p| std::path::Path::new(p).is_file(), Some(run))?;
    // through `start`: a console program started straight from a windowed app gets its (missing) standard handles
    if args.iter().map(String::len).sum::<usize>() > 8000 { return Err(super::trc("err.terminal_win")); } // cmd's line limit
    let mut c = std::process::Command::new("cmd.exe");
    c.args(["/d", "/c", "start", ""]).arg(program).args(args).env("PATH", path);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, agent_core::job::NO_WINDOW);
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn size(cols: u16, rows: u16) -> PtySize { PtySize { rows: rows.max(1), cols: cols.max(1), pixel_width: 0, pixel_height: 0 } }

/// Start a login shell for a project; its output arrives as raw bytes on `on_data`, the end as a JSON exit code.
/// With `chat` (a conversation's key) the shell first continues that conversation, as the external terminal does.
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn pty_spawn(app: AppHandle, state: State<super::App>, ptys: State<Ptys>, project: String, chat: Option<String>, name: Option<String>, cols: u16, rows: u16, on_data: Channel<InvokeResponseBody>) -> Result<u32, String> {
    let (vault, in_vault) = super::project_home(&state, &project)?;
    if project.trim().is_empty() { return Err("bad project".into()); }
    // an agent's terminal is fenced, started and listed under the vault lock: a vault added meanwhile stops it
    let _start = chat.as_deref().map(|key| state.starts.begin(key));
    let _gate = chat.is_some().then(|| state.vault_gate.lock().unwrap());
    let run = chat.map(|key| super::terminal_cmd(&app, &state, &key, None, name, Some(&project), None)).transpose()?;
    let agent = run.is_some();
    let pair = native_pty_system().openpty(size(cols, rows)).map_err(|e| e.to_string())?;
    let (program, args) = shell(cfg!(windows), |k| std::env::var(k).ok(), |p| std::path::Path::new(p).is_file(), run.as_deref())?;
    let mut cmd = CommandBuilder::new(&program);
    cmd.args(&args);
    cmd.cwd(start_dir(&vault, &in_vault));
    cmd.env("TERM", "xterm-256color");
    cmd.env("PATH", &state.path);
    let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let (input, typed) = channel::<Vec<u8>>();
    std::thread::spawn(move || { for b in typed { if writer.write_all(&b).and_then(|()| writer.flush()).is_err() { return; } } });
    let id = ptys.next.fetch_add(1, Ordering::Relaxed) + 1;
    ptys.map.lock().unwrap().insert(id, Pty { master: pair.master, input, child, agent });
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || on_data.send(InvokeResponseBody::Raw(buf[..n].to_vec())).is_err() { break; }
        }
        // the shell ended (or was killed): report its code and drop the pty
        // out of the map first: waiting while holding the lock would block every other pty (and kill_all on quit)
        let pty = app.state::<Ptys>().map.lock().unwrap().remove(&id);
        // the loop also ends when the webview dropped the channel while the shell still runs: end it rather than wait forever
        let code = pty.and_then(|mut p| { p.child.kill().ok(); p.child.wait().ok() }).map_or(-1, |s| s.exit_code() as i64);
        on_data.send(InvokeResponseBody::Json(code.to_string())).ok();
    });
    Ok(id)
}

#[tauri::command]
pub fn pty_write(ptys: State<Ptys>, id: u32, data: String) {
    if let Some(p) = ptys.map.lock().unwrap().get(&id) { p.input.send(data.into_bytes()).ok(); }
}

#[tauri::command]
pub fn pty_resize(ptys: State<Ptys>, id: u32, cols: u16, rows: u16) {
    if let Some(p) = ptys.map.lock().unwrap().get(&id) { p.master.resize(size(cols, rows)).ok(); }
}

/// Close one terminal; its reader thread then sees the end and reports the exit.
#[tauri::command]
pub fn pty_kill(ptys: State<Ptys>, id: u32) {
    if let Some(p) = ptys.map.lock().unwrap().get_mut(&id) { p.child.kill().ok(); }
}

/// The app is quitting: no shell outlives it.
pub fn kill_all(app: &AppHandle) {
    for (_, mut p) in app.state::<Ptys>().map.lock().unwrap().drain() { p.child.kill().ok(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decoded(b64: &str) -> String {
        let b = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
        String::from_utf16(&b.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()).unwrap()
    }
    #[test]
    fn a_mac_shell_is_a_login_shell() {
        let got = shell(false, |_| None, |_| false, Some("claude")).unwrap();
        assert_eq!(got, ("/bin/zsh".into(), vec!["-l".into(), "-c".into(), "claude; exec /bin/zsh -l".into()]));
    }
    #[test]
    fn windows_gets_powershell_else_comspec() {
        let env = |k: &str| match k { "SHELL" => Some("/usr/bin/bash".into()), "ComSpec" => Some(r"C:\Windows\System32\cmd.exe".into()), _ => None };
        let (program, args) = shell(true, env, |_| true, None).unwrap();
        assert!(program.ends_with(r"\v1.0\powershell.exe") && args == ["-NoLogo"]);
        assert_eq!(shell(true, env, |_| false, None).unwrap(), (r"C:\Windows\System32\cmd.exe".into(), vec![]));
        let (_, args) = shell(true, env, |_| true, Some("claude --resume ab-12")).unwrap();
        assert_eq!(args[..3], ["-NoLogo", "-NoExit", "-EncodedCommand"]);
        assert_eq!(decoded(&args[3]), "& 'claude' '--resume' 'ab-12'");
    }
    #[test]
    fn a_posix_command_is_rewritten_for_powershell() {
        let sh = agent_core::quote_sh;
        let cmd = format!("cd {} && CLAUDE_CONFIG_DIR={} claude -n {}", sh(r"C:\Users\Sofie Claes\vault"), sh(r"C:\Users\Sofie Claes\.claude-work"), sh("Sofie's $(plan); x"));
        assert_eq!(powershell(&cmd).unwrap(), r"Set-Location -LiteralPath 'C:\Users\Sofie Claes\vault' -ErrorAction Stop; $env:CLAUDE_CONFIG_DIR = 'C:\Users\Sofie Claes\.claude-work'; & 'claude' '-n' 'Sofie''s $(plan); x'");
        assert_eq!(powershell("cd '/a\u{2019}b' && claude").unwrap(), "Set-Location -LiteralPath '/a\u{2019}\u{2019}b' -ErrorAction Stop; & 'claude'");
        // a shared vault's fence, and what cmd.exe would read in a .cmd's arguments
        for bad in [r#"claude --settings '{"disableAllHooks":true}'"#, "claude -n 'a&calc'", "claude -n '%PATH%'", "claude -n ''"] {
            assert_eq!(powershell(bad), None, "{bad}");
        }
        assert_eq!(powershell(&format!("claude -n {}", sh(&plain_name("R&D \"x\"")))).unwrap(), "& 'claude' '-n' 'RD x'");
    }
}
