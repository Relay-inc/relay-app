//! Remote updates: Relay sends the relay-server binary of its own version (`update`), the server checks it, keeps it as
//! `<data>/bin/relay-server` and goes on in it. Every later start prefers that binary while it is newer than the one
//! that started, so a container that is recreated from the same image keeps the update, and a newer image wins again.
//! Not where the server is the Relay app itself (a Mac, or a Windows PC as a work machine): it updates with Relay. On a
//! Mac the server asks the app to do that (`update_app`), so another device can start it.
//!
//! On Linux the server re-executes itself, which keeps the process (PID 1 in Docker), the brokers and the RAM working
//! copy. Windows has no exec: the server starts the new binary and exits, and the new one waits for the old one's lock
//! on the data folder (`lock`), so two never serve at once. Either way only the mirror's keys are gone with the old
//! process: the mirror is locked until Relay's next sync round unlocks it, a few seconds later.

use base64::Engine;
use relay_remote::sync;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Set for the binary that takes over from an updated one (Windows), so it waits for the old one's lock.
const TAKEOVER: &str = "RELAY_SERVER_TAKEOVER";

/// Whether `exe` is relay-server's own binary, not the Relay app running as the server (`relay --relay-server`).
pub fn is_server(exe: &Path) -> bool { exe.file_stem().is_some_and(|n| n == "relay-server") }
/// Whether this server can take an update from Relay: not on a Mac, and on Windows only as relay-server.exe.
pub fn can() -> bool {
    !cfg!(target_os = "macos") && (!cfg!(windows) || std::env::current_exe().is_ok_and(|e| is_server(&e)))
}

/// The Relay app this server runs from: `/Applications/Relay.app` for `…/Relay.app/Contents/MacOS/relay`.
fn bundle(exe: &Path) -> Option<&Path> { exe.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app")) }
/// Whether this server is Relay on a Mac, which updates itself when a device asks (`update_app`).
pub fn app_can() -> bool { cfg!(target_os = "macos") && std::env::current_exe().is_ok_and(|e| bundle(&e).is_some()) }
/// Relay on this Mac updated by the app itself, as from its Settings › Updates: the version it goes to. The app has
/// installed it when this returns and restarts, then restarts this server on its new binary (src-tauri host.rs `refresh`).
pub fn update_app() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let app = bundle(&exe).ok_or_else(not_here)?;
    // the app's own folder (src-tauri actions.rs `sock`), not RELAY_AGENTS_DIR: this server has set that to its own
    ask_app(&std::env::temp_dir().join("relay-agents").join("relay.sock"), || { Command::new("/usr/bin/open").arg("-g").arg(app).stdin(Stdio::null()).status().ok(); })
}
/// How long the app may take to start, and then to download and install.
const APP_START: Duration = Duration::from_secs(30);
const APP_UPDATE: Duration = Duration::from_secs(270);
fn ask_app(sock: &Path, open: impl FnOnce()) -> Result<String, String> {
    use relay_remote::sock::UnixStream;
    let mut c = UnixStream::connect(sock).or_else(|_| {
        open();
        let until = Instant::now() + APP_START;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            match UnixStream::connect(sock) { Err(_) if Instant::now() < until => {} r => return r }
        }
    }).map_err(|_| "Relay did not open on that Mac: is someone logged in there?".to_string())?;
    c.set_read_timeout(Some(APP_UPDATE)).map_err(|e| e.to_string())?;
    c.write_all(b"{\"cmd\":\"update\"}\n").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&c).read_line(&mut line).map_err(|_| "Relay on that Mac did not finish the update: it may be waiting for a password there".to_string())?;
    let v: serde_json::Value = serde_json::from_str(&line).map_err(|_| "no answer from Relay on that Mac".to_string())?;
    if v["ok"] != true { return Err(v["error"].as_str().unwrap_or("the update failed").to_string()); }
    v["result"]["version"].as_str().map(String::from).ok_or_else(|| "no answer from Relay on that Mac".into())
}

/// Where the binary from the last update is kept.
pub fn path(data: &Path) -> PathBuf { data.join("bin").join(format!("relay-server{}", std::env::consts::EXE_SUFFIX)) }

/// What `<bin> version` prints, when it runs here at all.
fn version_of(bin: &Path) -> Option<String> {
    let out = crate::cmd(bin).arg("version").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|v| !v.is_empty())
}
/// `a` is a later version than `b` ("0.0.10" after "0.0.9").
pub fn newer(a: &str, b: &str) -> bool {
    let parse = |v: &str| v.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parse(a) > parse(b)
}

/// Run this process's arguments on `bin`. Only returns when that fails.
#[cfg(unix)]
fn exec(bin: &Path) -> std::io::Error { std::os::unix::process::CommandExt::exec(Command::new(bin).args(std::env::args().skip(1))) }
/// Windows: start `bin` with this process's arguments and exit, the new process waits for this one's lock. Out of
/// Task Scheduler's job when the job allows it, so the task ending does not take the new server along.
#[cfg(windows)]
fn exec(bin: &Path) -> std::io::Error {
    use std::os::windows::process::CommandExt;
    const BREAKAWAY: u32 = 0x0100_0000; // CREATE_BREAKAWAY_FROM_JOB
    let start = |flags| Command::new(bin).args(std::env::args().skip(1)).env(TAKEOVER, "1").creation_flags(flags).stdin(Stdio::null()).spawn();
    match start(agent_core::job::NO_WINDOW | BREAKAWAY).or_else(|_| start(agent_core::job::NO_WINDOW)) {
        Ok(_) => std::process::exit(0),
        Err(e) => e,
    }
}

/// How long a binary that takes over waits for the old one to let go.
const TAKEOVER_WAIT: std::time::Duration = std::time::Duration::from_secs(15);
/// The data folder's lock, held by the serving process until it exits: a second `serve` on the same folder stops at
/// once, a binary taking over from an update (`TAKEOVER`) waits for the old one to exit. Used on Windows, where an
/// update is a new process (exec keeps the process elsewhere).
pub fn lock(data: &Path) -> Result<fs::File, String> {
    let takeover = std::env::var_os(TAKEOVER).is_some();
    std::env::remove_var(TAKEOVER); // not for the brokers this server starts
    lock_at(&data.join("serve.lock"), if takeover { TAKEOVER_WAIT } else { std::time::Duration::ZERO })
}
fn lock_at(file: &Path, wait: std::time::Duration) -> Result<fs::File, String> {
    fs::create_dir_all(file.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
    let f = fs::OpenOptions::new().create(true).truncate(false).write(true).open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let until = std::time::Instant::now() + wait;
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(fs::TryLockError::WouldBlock) => return Err(format!("another relay-server serves from {} already", file.parent().unwrap_or(Path::new("")).display())),
            Err(fs::TryLockError::Error(e)) => return Err(format!("{}: {e}", file.display())),
        }
    }
}

/// Whether command `cmd` (the first argument, None for the usage) goes on in the kept binary. Not `version` (this
/// binary's own, and what `adopt` asks the kept one), `health` (a container's healthcheck, every few seconds, about the
/// running server, which `serve` already moved) and `git-credential` (git calls it per fetch, the running server set it
/// up). On Windows only `serve`: there `exec` starts a new process and exits, which a command's output and exit code
/// would not survive.
pub fn follows(cmd: Option<&str>) -> bool {
    match cmd {
        Some("serve") => true,
        _ if cfg!(windows) => false,
        Some("version" | "health" | "git-credential" | "--broker") => false,
        _ => true,
    }
}
/// At the start of `serve`, and of every other command except the ones `follows` leaves out: go on in the kept binary
/// instead, when it is newer than this one. `docker exec … relay-server team …` runs the image's binary, which an
/// update from Relay leaves as it is: without this, a command the update brought (or a fix to one) is missing there.
pub fn adopt(data: &Path) {
    if !can() { return; }
    let bin = path(data);
    // the binary an update on Windows moved aside, free now that the process that ran it is gone
    if cfg!(windows) { fs::remove_file(old(&bin)).ok(); }
    let me = std::env::current_exe().and_then(|p| p.canonicalize()).ok();
    if me.is_some() && me == bin.canonicalize().ok() { return; }
    let Some(v) = version_of(&bin) else { return };
    if !newer(&v, VERSION) { return; }
    // only `serve` says so: a command's output is read by people and scripts, and serve's lands in the log
    if std::env::args().nth(1).as_deref() == Some("serve") { eprintln!("relay-server: {VERSION} goes on in {v} from the last update ({})", bin.display()); }
    eprintln!("relay-server: running {} failed: {}", bin.display(), exec(&bin));
}
/// Where an update on Windows moves the running binary: Windows renames a running executable but does not replace it.
fn old(bin: &Path) -> PathBuf { bin.with_file_name(format!("relay-server.old{}", std::env::consts::EXE_SUFFIX)) }

/// Relay's release key, the one its updater checks: `plugins.updater.pubkey`, base64 of a minisign public key.
const TAURI_CONF: &str = include_str!("../../../src-tauri/tauri.conf.json");
fn release_key() -> String { serde_json::from_str::<serde_json::Value>(TAURI_CONF).ok().and_then(|c| c["plugins"]["updater"]["pubkey"].as_str().map(String::from)).unwrap_or_default() }

/// Whether `sig` (a release's `<asset>.sig`: base64 of a minisign signature, made by `tauri signer sign`) signs `body`
/// with `key` (base64 of a minisign public key).
fn signed_by(key: &str, sig: &str, body: &[u8]) -> bool {
    let text = |b64: &str| base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok().and_then(|b| String::from_utf8(b).ok());
    let (Some(k), Some(s)) = (text(key), text(sig)) else { return false };
    match (minisign_verify::PublicKey::decode(&k), minisign_verify::Signature::decode(&s)) { (Ok(k), Ok(s)) => k.verify(body, &s, false).is_ok(), _ => false }
}
/// A device that only keeps the server (a vault admin, lib.rs KEEPER_OPS) may install only an official release: signed
/// with `key`. A paired device may send an unsigned binary (a server built from source), never a badly signed one.
fn check(key: &str, sig: Option<&str>, signed_only: bool, body: &[u8]) -> Result<(), String> {
    match sig {
        Some(s) if !signed_by(key, s, body) => Err("the binary is not an official Relay release: its signature does not check out".into()),
        None if signed_only => Err("a vault admin may only install an official Relay release: this binary is not signed".into()),
        _ => Ok(()),
    }
}

/// The `update` request: the bytes must carry the release signature and be newer when `signed_only` (and any signature sent must
/// check out), hash to `sha256`, run here and be relay-server `version`. Then they replace the kept binary. The caller
/// replies, then calls `restart`.
pub fn install(data: &Path, version: &str, sha256: &str, sig: Option<&str>, signed_only: bool, body: &[u8]) -> Result<(), String> {
    check(&release_key(), sig, signed_only, body)?;
    // an old official release is signed too, and has the holes later ones closed
    if signed_only && !newer(version, VERSION) { return Err(format!("relay-server is at {VERSION} already")); }
    if !can() { return Err(not_here()); }
    if sync::sha256_hex(body) != sha256 { return Err("the binary arrived damaged (checksum)".into()); }
    let bin = path(data);
    fs::create_dir_all(bin.parent().unwrap()).map_err(|e| e.to_string())?;
    let tmp = bin.with_file_name(format!("relay-server.new{}", std::env::consts::EXE_SUFFIX));
    fs::write(&tmp, body).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|e| e.to_string())?;
    if version_of(&tmp).as_deref() != Some(version) {
        fs::remove_file(&tmp).ok();
        return Err(format!("the binary does not run here, or is not relay-server {version}"));
    }
    // Windows: the kept binary may be the one running, moved aside first (adopt removes it at the next start)
    if cfg!(windows) && bin.exists() {
        fs::remove_file(old(&bin)).ok();
        fs::rename(&bin, old(&bin)).map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, &bin).map_err(|e| e.to_string())
}

/// The `update_release` request (a phone, which has no binary to send): the server fetches official release `version`
/// from GitHub itself and installs it as `update` does a signed one. Only Linux, where releases ship relay-server, and
/// only forward. The caller replies, then calls `restart`.
pub fn install_release(data: &Path, version: &str) -> Result<(), String> {
    if !can() { return Err(not_here()); }
    if !cfg!(target_os = "linux") { return Err("only a Linux server takes a release from GitHub".into()); }
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_digit() || c == '.') { return Err(format!("not a version: {version:?}")); }
    if !newer(version, VERSION) { return Err(format!("relay-server is at {VERSION} already")); }
    let url = format!("https://github.com/Relay-inc/relay-app/releases/download/v{version}/relay-server-linux-{}", std::env::consts::ARCH);
    let body = download(&url)?;
    let sig = String::from_utf8(download(&format!("{url}.sig"))?).map_err(|_| "the release signature is not text".to_string())?;
    install(data, version, &sync::sha256_hex(&body), Some(&sig), true, &body)
}
/// A file over HTTPS with curl (as relay-slack calls Slack), redirects followed: GitHub serves releases from a CDN.
fn download(url: &str) -> Result<Vec<u8>, String> {
    let out = Command::new("/usr/bin/curl").args(["-fsSL", "--proto", "=https", "--max-time", "300", url])
        .stdin(Stdio::null()).output().map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() { return Err(format!("{url}: {}", String::from_utf8_lossy(&out.stderr).trim())); }
    Ok(out.stdout)
}

/// Why an update from Relay does not go here (`can` is false): the Relay app is the server, it updates there.
pub(crate) fn not_here() -> String {
    if cfg!(target_os = "macos") { "this machine is Relay on a Mac: it updates with Relay there" } else { "this machine is the Relay app: it updates with Relay there" }.into()
}

// ---------- the agents there: their versions in `info`, and `claude_update` from Relay wherever `update` goes (`can`)

/// How long `info` reuses what an agent said (its version, its sandbox): `info` comes with every sync round.
const SAID_TTL: Duration = Duration::from_secs(600);
/// How long an agent's own update may take: it downloads its new build.
const AGENT_UPDATE_MAX: Duration = Duration::from_secs(240);
/// Per command line when it was asked last, and what it printed (None: it failed). First: how many times it was emptied.
type Said = (u64, BTreeMap<String, (Instant, Option<String>)>);
static SAID: Mutex<Said> = Mutex::new((0, BTreeMap::new()));

/// The version in a CLI's version line: "2.1.289 (Claude Code)" gives 2.1.289 (as the app's updater reads it).
fn semver_in(line: &str) -> Option<String> {
    line.split(|c: char| !c.is_ascii_digit() && c != '.').map(|w| w.trim_matches('.')).find(|w| w.matches('.').count() >= 2).map(String::from)
}
/// `bin args` with the server's login `path`: whether it succeeded and what it printed (stdout, then stderr). An
/// error when it does not start, or when it runs longer than `max` (then it is stopped).
fn run(bin: &str, args: &[&str], path: &str, max: Duration) -> Result<(bool, String), String> {
    let child = crate::cmd(bin).args(args).env("PATH", path).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("{bin}: {e}"))?;
    let pid = child.id();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || { tx.send(child.wait_with_output()).ok(); });
    match rx.recv_timeout(max) {
        Ok(Ok(o)) => Ok((o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => { agent_core::terminate(pid); Err(format!("{} {} took longer than {} s and was stopped", Path::new(bin).file_name().unwrap_or_default().to_string_lossy(), args.join(" "), max.as_secs())) }
    }
}
/// What `bin args` prints there, None when it fails: asked again after SAID_TTL so `info` stays quick.
pub fn says(bin: &str, args: &[&str], path: &str) -> Option<String> {
    let line = format!("{bin} {}", args.join(" "));
    let round = {
        let kept = SAID.lock().unwrap();
        if let Some((_, said)) = kept.1.get(&line).filter(|(at, _)| at.elapsed() < SAID_TTL) { return said.clone(); }
        kept.0
    };
    let said = run(bin, args, path, Duration::from_secs(5)).ok().filter(|(ok, _)| *ok).map(|(_, out)| out);
    let mut kept = SAID.lock().unwrap();
    // asked before an update that ended meanwhile: the old version is not kept
    if kept.0 == round { kept.1.insert(line, (Instant::now(), said.clone())); }
    said
}
/// An agent's version there ("" when `bin` does not run).
pub fn version(bin: &str, path: &str) -> String { says(bin, &["--version"], path).and_then(|out| semver_in(&out)).unwrap_or_default() }
/// The `claude_update` request: `agent`'s own `update` there (`claude update`, `codex update`), or its installer when it
/// has no program yet, with the server's PATH and home. Its version `before` ("" none) and `after`, and the last lines it
/// printed; when it fails, those lines as the error. Not where the Relay app is the server (`can`): that machine updates
/// its agents itself.
pub fn agent_update(agent: &dyn agent_core::AgentProvider, bin: impl Fn() -> String, path: &str) -> Result<serde_json::Value, String> {
    if !can() { return Err(not_here()); }
    let old = bin();
    let before = if old.is_empty() { String::new() } else { version(&old, path) };
    let done = match agent.installer().filter(|_| old.is_empty()) {
        Some(line) if cfg!(unix) => run("/bin/sh", &["-c", line], path, AGENT_UPDATE_MAX),
        _ if old.is_empty() => return Err(format!("{} is not installed here", agent.name())),
        _ => run(&old, &["update"], path, AGENT_UPDATE_MAX),
    };
    { let mut kept = SAID.lock().unwrap(); kept.0 += 1; kept.1.clear(); }
    let (ok, out) = done?;
    let lines: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(6)..].join("\n");
    if !ok { return Err(if tail.is_empty() { format!("the update of {} failed", agent.name()) } else { tail }); }
    Ok(serde_json::json!({"before": before, "after": version(&bin(), path), "output": tail}))
}

/// Go on in the binary `install` kept. Logs and keeps running the old one when that fails.
pub fn restart(data: &Path) {
    let bin = path(data);
    eprintln!("relay-server: updated, restarting on {}", bin.display());
    eprintln!("relay-server: running {} failed: {}", bin.display(), exec(&bin));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn a_slow_program_does_not_hold_up_what_another_said() {
        let slow = std::thread::spawn(|| says("/bin/sh", &["-c", "sleep 3; echo slow"], "/usr/bin:/bin"));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(says("/bin/sh", &["-c", "echo quick"], "/usr/bin:/bin").as_deref(), Some("quick\n"));
        assert!(!slow.is_finished());
        assert_eq!(slow.join().unwrap().as_deref(), Some("slow\n"));
    }
    #[test]
    fn commands_follow_the_kept_binary_but_the_frequent_ones() {
        assert!(follows(Some("serve")));
        for c in ["version", "health", "git-credential"] { assert!(!follows(Some(c)), "{c}"); }
        // a command the image's binary does not know yet, and the usage, show the kept binary's
        for c in [Some("team"), Some("slack"), Some("pair"), None] { assert_eq!(follows(c), !cfg!(windows), "{c:?}"); }
    }
    #[test]
    fn versions_compare_by_number() {
        assert!(newer("0.0.10", "0.0.9"));
        assert!(newer("0.1.0", "0.0.9"));
        assert!(!newer("0.0.4", "0.0.4"));
        assert!(!newer("0.0.3", "0.0.4"));
    }
    #[test]
    fn the_server_binary_is_told_from_the_app() {
        assert!(is_server(Path::new("/usr/local/bin/relay-server")));
        assert!(is_server(Path::new("C:/Users/x/AppData/Local/Relay/server/bin/relay-server.exe")));
        assert!(!is_server(Path::new("C:/Users/x/AppData/Local/Relay/relay.exe")));
        assert!(!is_server(Path::new("/Applications/Relay.app/Contents/MacOS/relay")));
        assert!(path(Path::new("d")).ends_with(format!("relay-server{}", std::env::consts::EXE_SUFFIX)));
        assert_eq!(old(&path(Path::new("d"))).file_name().unwrap().to_string_lossy(), format!("relay-server.old{}", std::env::consts::EXE_SUFFIX));
    }
    #[test]
    fn the_app_a_server_runs_from() {
        assert_eq!(bundle(Path::new("/Applications/Relay.app/Contents/MacOS/relay")), Some(Path::new("/Applications/Relay.app")));
        assert_eq!(bundle(Path::new("/usr/local/bin/relay-server")), None);
        assert_eq!(bundle(Path::new("/x/target/debug/relay")), None);
    }
    // the lock a Windows update hands over: a second server stops at once, the one taking over waits for the first
    #[test]
    fn only_one_server_holds_the_data_folder() {
        let dir = std::env::temp_dir().join(format!("relay-lock-{}", std::process::id()));
        let file = dir.join("serve.lock");
        let first = lock_at(&file, std::time::Duration::ZERO).unwrap();
        assert!(lock_at(&file, std::time::Duration::ZERO).unwrap_err().contains("serves from"));
        let at = std::time::Instant::now();
        let gone = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(300)); drop(first); });
        lock_at(&file, std::time::Duration::from_secs(5)).expect("taken over once the first let go");
        assert!(at.elapsed() >= std::time::Duration::from_millis(250));
        gone.join().unwrap();
        fs::remove_dir_all(&dir).ok();
    }
    #[cfg(unix)]
    #[test]
    fn a_damaged_or_foreign_binary_is_refused() {
        let data = std::env::temp_dir().join(format!("relay-upgrade-{}", std::process::id()));
        if !can() { return; }
        let script = b"#!/bin/sh\necho 9.9.9\n";
        assert!(install(&data, "9.9.9", "00", None, false, script).unwrap_err().contains("damaged"));
        assert!(install(&data, "1.2.3", &sync::sha256_hex(script), None, false, script).unwrap_err().contains("not relay-server 1.2.3"));
        assert!(install(&data, "9.9.9", &sync::sha256_hex(script), None, true, script).unwrap_err().contains("not signed"));
        assert!(!newer("0.0.9", VERSION) && !newer(VERSION, VERSION), "what a vault admin may not install");
        assert!(!path(&data).exists());
        install(&data, "9.9.9", &sync::sha256_hex(script), None, false, script).unwrap();
        assert_eq!(version_of(&path(&data)).as_deref(), Some("9.9.9"));
        fs::remove_dir_all(&data).ok();
    }
    // a stand-in claude whose `update` moves it from 2.0.0 to 2.0.1, then says it is up to date; one whose update fails
    #[cfg(unix)]
    #[test]
    fn claude_updates_where_the_server_updates() {
        assert_eq!(semver_in("2.1.289 (Claude Code)").as_deref(), Some("2.1.289"));
        let dir = std::env::temp_dir().join(format!("relay-claude-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (claude, broken) = (dir.join("claude"), dir.join("broken"));
        let v = dir.join("v");
        fs::write(&v, "2.0.0").unwrap();
        fs::write(&claude, format!("#!/bin/sh\nv={}\ncase \"$1\" in\n--version) echo \"$(cat $v) (Claude Code)\" ;;\nupdate) if [ \"$(cat $v)\" = 2.0.0 ]; then echo 2.0.1 > $v; echo 'Successfully updated'; else echo 'Claude Code is up to date'; fi ;;\nesac\n", v.display())).unwrap();
        fs::write(&broken, "#!/bin/sh\n[ \"$1\" = update ] && { echo 'Error: no permission to write' >&2; exit 1; }\necho '1.0.0 (Claude Code)'\n").unwrap();
        for f in [&claude, &broken] { fs::set_permissions(f, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap(); }
        let (claude, broken) = (claude.to_string_lossy().into_owned(), broken.to_string_lossy().into_owned());
        assert_eq!(version(&claude, "/usr/bin:/bin"), "2.0.0");
        assert_eq!(version("/no/such/claude", "/usr/bin:/bin"), "", "no claude there: no version");
        if !can() {
            // Relay on a Mac is the server: it updates Claude Code itself, the request is refused
            assert!(agent_update(&agent_claude::PROVIDER, || claude.clone(), "/usr/bin:/bin").unwrap_err().contains("Relay"));
        } else {
            let r = agent_update(&agent_claude::PROVIDER, || claude.clone(), "/usr/bin:/bin").unwrap();
            assert_eq!((r["before"].as_str(), r["after"].as_str()), (Some("2.0.0"), Some("2.0.1")), "{r}");
            assert_eq!(version(&claude, "/usr/bin:/bin"), "2.0.1", "the version is asked again after an update");
            assert_eq!(agent_update(&agent_claude::PROVIDER, || claude.clone(), "/usr/bin:/bin").unwrap()["output"], "Claude Code is up to date");
            assert_eq!(agent_update(&agent_claude::PROVIDER, || broken.clone(), "/usr/bin:/bin").unwrap_err(), "Error: no permission to write");
        }
        fs::remove_dir_all(&dir).ok();
    }
    // TEST material only, never Relay's key: a throwaway key pair made with `tauri signer generate`, its private half
    // thrown away, and `tauri signer sign` of TEST_FIXTURE with it.
    const TEST_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDJDQTlDRDZEMzYyQkRENkIKUldScjNTczJiYzJwTEQrRitpY3MxeWpwRkxCRkxuODJNTnZIUkRKZWVmR0Z0WUo2VlowZzk1V2MK";
    const TEST_FIXTURE: &[u8] = b"relay-server signature test fixture\n";
    const TEST_SIG: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVScjNTczJiYzJwTEExOGRHWmIzQkloQjFsZzhvdCtHZjBNakpLcTVWSWxFWUFUbXNMeXdGZkMxMlhseGluLzZtMFVSTWxrVFJTbGNmYkpiWVNsWUNvWXNEV2FsamZpeHdnPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzkzMTA4NzIyCWZpbGU6Zml4dHVyZQpOcm1OSVUzN0hOVkpFdGQ5NGxnUUVDTUYwN0g2Tmo2VW1XNys3Wjg0SUNXVEZNcWFkKzZWM3dKR25iSGJiWFBLQkU1R0MwM1o2dlRGMExIOU9iRy9CZz09Cg==";
    #[test]
    fn a_keeper_installs_only_a_signed_release() {
        // a vault admin: the release signature, nothing else
        assert!(check(TEST_KEY, Some(TEST_SIG), true, TEST_FIXTURE).is_ok());
        assert!(check(TEST_KEY, None, true, TEST_FIXTURE).unwrap_err().contains("not signed"));
        assert!(check(TEST_KEY, Some(TEST_SIG), true, b"another binary").unwrap_err().contains("does not check out"));
        assert!(check(TEST_KEY, Some("not a signature"), true, TEST_FIXTURE).unwrap_err().contains("does not check out"));
        assert!(check(&release_key(), Some(TEST_SIG), true, TEST_FIXTURE).is_err(), "signed with another key");
        // a paired device: unsigned goes (built from source), a signature it sends is checked all the same
        assert!(check(TEST_KEY, None, false, TEST_FIXTURE).is_ok());
        assert!(check(TEST_KEY, Some(TEST_SIG), false, b"another binary").is_err());
        assert!(release_key().len() > 100, "the release key is built in");
    }
}
