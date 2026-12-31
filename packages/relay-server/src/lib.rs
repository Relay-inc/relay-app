//! relay-server: runs Relay's agent conversations on a machine in the LAN, so they keep going while the laptop is
//! closed. The app reaches it over mutual TLS with pinned certificates (relay_remote::tls): a device whose
//! certificate is not in clients.json fails in the handshake, before a byte of a request is read. A device pairs once
//! with the code `relay-server pair` prints (10 minutes, one use, 5 tries).
//!
//! The server stays dumb: the app builds each agent's command with this machine's paths (Info) and sends it; the
//! server starts a broker for it, the same one the app uses locally, and passes the broker's frames through. The
//! agents' permission requests travel over their own pipe to the app (agent-claude's permission.rs); the cards in this
//! machine's pending folder, from before that, are listed and answered on request.
//!
//! Shared vaults (vaults.rs) live here too, as ciphertext only: a device that joined one through an invite link is a
//! vault-only client, it may only work with its vaults.
//!
//! Files in the data folder: identity.{crt,key}.der, clients.json, pairing.json (while a code is open), serve.json (the
//! port the running server listens on), pending/, per device its sealed mirror and GitHub token (mirror/<device>/), and
//! per shared vault its members, invites and records (vaults/<id>/).

pub mod accounts;
mod agents;
pub mod channel;
pub mod diag;
pub mod docs;
pub mod cli;
pub mod github;
pub mod mirror;
mod orch;
mod push;
mod sign_in;
mod webpush;
mod supervisor;
pub mod switch;
#[cfg(target_os = "macos")]
pub mod ramdisk;
pub mod oidc;
pub mod slack;
pub mod team;
pub mod upgrade;
pub mod vaults;

use agent_core::AgentProvider;
use relay_remote::broker::{self, Meta, Spec};
use relay_remote::mux;
use relay_protocol as rp;
use relay_remote::proto::{self, Info, MAX_LINE, MAX_SESSION, PROTO};
use relay_remote::tls::{self, Acceptor, Identity};
use serde_json::{json, Value};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
// a Unix socket, a named pipe on Windows (relay_remote::sock)
use relay_remote::sock::UnixStream;
use std::path::{Path, PathBuf};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{fs, thread};

/// How long a pairing code stays open, and how many wrong proofs it takes.
const PAIR_SECS: u64 = 600;
const PAIR_TRIES: u32 = 5;
const HANDSHAKE: Duration = Duration::from_secs(10);
/// The key of voice mode's Desk on the phone (a fresh one per voice session): started bare, see `start`.
const DESK_PREFIX: &str = "c:desk-";
/// How long the agents here go on without their server (restarted, updated, or gone for good). An idle conversation's
/// agent goes sooner, see relay-remote's broker. (The app's own brokers: 15 minutes without the app.)
pub const GRACE_SECS: u64 = 24 * 3600;

pub fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }

/// The user's home folder: HOME on macOS and Linux, the profile folder on Windows (no HOME there).
pub fn home() -> String {
    if cfg!(windows) { std::env::home_dir().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default() } else { std::env::var("HOME").unwrap_or_default() }
}

/// A command that opens no console window on Windows: relay-server runs there inside the Relay app, which has none,
/// and every console program it starts (git, curl) would flash one up.
pub fn cmd(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut c = std::process::Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, agent_core::job::NO_WINDOW);
    c
}

/// The data folder: RELAY_SERVER_DATA, else the platform's application data folder (`%LOCALAPPDATA%\Relay\server` on
/// Windows, never the roaming profile: a working copy and keys have no business on a domain's file server).
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("RELAY_SERVER_DATA") { return d.into(); }
    let home = home();
    if cfg!(target_os = "macos") { return PathBuf::from(home).join("Library/Application Support/relay-server"); }
    if cfg!(windows) {
        return std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(&home).join("AppData").join("Local")).join("Relay").join("server");
    }
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(&home).join(".local/share")).join("relay-server")
}

/// The brokers' folder and grace, set for this process before any thread starts, so the brokers it spawns inherit
/// them and an app on the same machine never sees them.
pub fn set_broker_env() {
    if std::env::var_os("RELAY_AGENTS_DIR").is_none() { std::env::set_var("RELAY_AGENTS_DIR", std::env::temp_dir().join("relay-server-agents")); }
    if std::env::var_os("RELAY_BROKER_GRACE_SECS").is_none() { std::env::set_var("RELAY_BROKER_GRACE_SECS", GRACE_SECS.to_string()); }
}

pub fn identity(data: &Path) -> io::Result<Identity> { Identity::load_or_create(data, "identity") }

// ---------- clients and pairing

/// A paired device. `parent`: a linked device (a phone), paired through the device it belongs to; it shares that
/// device's conversations, cards and mirror, may only work with conversations (LINKED_OPS), and goes when that one does.
/// `vaults_only`: a device that came in through a shared vault's invite, not a pairing code (VAULT_OPS).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Client { pub name: String, pub fp: String, pub added: u64, #[serde(default, skip_serializing_if = "Option::is_none")] pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub vaults_only: bool }

/// What a linked device may ask: its conversations and their cards, and opening the mirror with the key it was given.
/// Not `launch`, whose request names the program to run (`start` builds the command here), nor the mirror's files,
/// moving sessions or pairing further devices; the server updated only to an official release
/// (`update_release`), which the phone of the server's owner may ask.
const LINKED_OPS: &[&str] = &["info", "unlock", "list", "kill", "forget", "close", "pending", "answer", "history", "agent_history", "exists", "attach", "start", "session", "push_put", "attach_put", "file_get", "work_get", "work_cmd", "today_get", "today_cmd", "update_release", "claude_accounts"];
/// What a vault-only device may ask: its shared vaults, nothing else. It never runs agents, reads a mirror or pairs
/// further devices, and makes no vaults of its own. `pair` with a code from the owner makes it a full device.
const VAULT_OPS: &[&str] = &["pair", "vault_info", "vault_invite", "vault_invite_revoke", "vault_join", "vault_remove", "vault_manifest",
    "vault_get", "vault_put", "vault_put_many", "vault_delete", "vault_stream", "vault_pk", "vault_rotate", "vault_log", "vault_append",
    "doc_push", "doc_pull", "doc_snapshot_put", "doc_list", "doc_bind", "doc_unbind"];
/// What a vault-only device may ask besides, while it is admin of a vault here: it keeps the server, so it sees what
/// the server is and updates it (`update` or `update_release`, to an official release only: signed with Relay's release key, upgrade.rs),
/// and Claude Code there (`claude_update`). Not its login: that is the owner's own account, which a colleague who
/// administers a shared vault must not swap or sign out (CLAUDE_LOGIN_OPS).
/// Never a conversation, the mirror, a phone, GitHub or a vault of its own. `team_convert`: made an organisation, by an
/// admin of every vault here (team.rs `convert` checks that).
const KEEPER_OPS: &[&str] = &["info", "update", "update_release", "claude_update", "team_convert"];
/// An agent's login on the server (sign_in.rs): the owner's full devices always; a vault-only device only on a
/// team server, as an organisation admin, since there the organisation owns the server and its login.
const CLAUDE_LOGIN_OPS: &[&str] = &["claude_login_start", "claude_login_code", "claude_login_status", "claude_login_cancel"];
/// Whether a vault-only device may ask `op`: from its memberships now, so a promotion or a demotion counts at once.
/// On a team server (team.rs) its accounts' ops too, and the server is kept by its organisation admins.
pub(crate) fn vaults_only_may(data: &Path, fp: &str, op: &str) -> bool {
    if team::is_team(data) { return VAULT_OPS.contains(&op) || team::OPS.contains(&op) || ((KEEPER_OPS.contains(&op) || CLAUDE_LOGIN_OPS.contains(&op)) && team::keeps(data, fp)); }
    VAULT_OPS.contains(&op) || (KEEPER_OPS.contains(&op) && vaults::keeps(data, fp))
}
/// The biggest file a phone may share (the vault's own sync limit).
const ATTACH_MAX: u64 = 20 << 20;
/// The laptop's pipeline snapshot (`work_put`): one JSON text, the Mac keeps its diffs short.
const WORK_MAX: u64 = 2 << 20;
/// A shared file's name as a file name: its last part, letters, digits and `._-` only, at most 80 characters.
pub(crate) fn attach_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let name: String = base.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).take(80).collect();
    let name = name.trim_start_matches('.');
    if name.is_empty() { "file".into() } else { name.into() }
}
/// Held around every read-modify-write of clients.json in this process (pair, a vault's join and leave).
static CLIENTS: Mutex<()> = Mutex::new(());

pub fn clients(data: &Path) -> Vec<Client> {
    fs::read_to_string(data.join("clients.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}
/// Like `clients`, but an error for a file that is missing, unreadable or does not parse: only a list that was read counts as
/// the truth where absence would mean "revoked" (the sweeps in `run`).
fn clients_checked(data: &Path) -> Result<Vec<Client>, String> {
    relay_remote::sync::read_json_state(&data.join("clients.json"))?.ok_or_else(|| "clients.json is missing".into())
}
/// The list for whoever saves it again: empty when there is none yet, an error for one that cannot be read, so a damaged
/// file is never written over with a list that starts from nothing.
pub(crate) fn clients_to_change(data: &Path) -> Result<Vec<Client>, String> {
    Ok(relay_remote::sync::read_json_state(&data.join("clients.json"))?.unwrap_or_default())
}
/// Whether a conversation key belongs to a device that is no longer paired. Every conversation an agent runs here for starts
/// from a connection of a paired device (`conn`: its fingerprint's first 16 characters, or its parent's, are the key's namespace),
/// so that shape, 16 lowercase hex characters, with no such device, is a revoked one. Nothing else is: a Slack route
/// (`<channel>:<ts>`), voice mode's Desk (its key is `c:desk-…` after the device's namespace) and the Mac's shared conversations
/// (they run on the Mac) never have such a namespace in front.
fn unpaired_key(key: &str, known: &[String]) -> bool {
    key.split_once(':').is_some_and(|(ns, _)| ns.len() == 16 && ns.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) && !known.iter().any(|x| x == ns))
}
/// The name a new device gets from the one it gave: one line of at most 60 characters, `device-<fp>` when empty, and a
/// number on a name `list` already has, so revoke by name stays unambiguous. For `pair` and a vault's join alike.
pub(crate) fn device_name(list: &[Client], raw: &str, fp: &str) -> String {
    let name: String = raw.trim().chars().filter(|c| !c.is_control()).take(60).collect();
    let name = if name.is_empty() { format!("device-{}", &fp[..8]) } else { name };
    let (mut n, mut k) = (name.clone(), 2);
    while list.iter().any(|c| c.name == n) { n = format!("{name} {k}"); k += 1; }
    n
}
fn save_clients(data: &Path, c: &[Client]) -> io::Result<()> { write_private(&data.join("clients.json"), &serde_json::to_string_pretty(c).unwrap()) }
/// Remove the clients whose name is `who`, or whose fingerprint starts with it (at least 8 characters), and the devices
/// linked to them, with their memberships of shared vaults. Returns them.
pub fn revoke(data: &Path, who: &str) -> io::Result<Vec<Client>> {
    let who = who.trim();
    let all = clients_to_change(data).map_err(io::Error::other)?;
    let hit: Vec<String> = all.iter().filter(|c| c.name == who || (who.len() >= 8 && c.fp.starts_with(&who.to_lowercase()))).map(|c| c.fp.clone()).collect();
    let (gone, keep): (Vec<Client>, Vec<Client>) = all.into_iter().partition(|c| hit.contains(&c.fp) || c.parent.as_ref().is_some_and(|p| hit.contains(p)));
    if !gone.is_empty() { save_clients(data, &keep)?; }
    for name in vaults::forget(data, &gone.iter().map(|c| c.fp.clone()).collect::<Vec<_>>()) {
        eprintln!("{name}: this workspace has a member list. The device cannot connect any more, but it stays a member until an admin removes it in Relay (Settings › Machines › Members), which changes the key.");
    }
    // a revoked device's mirror goes too (a linked one has none of its own); a running server also drops its key and
    // working copy (see Server::run)
    for c in gone.iter().filter(|c| c.parent.is_none()) { fs::remove_dir_all(data.join("mirror").join(&c.fp[..16])).ok(); }
    for c in &gone { push::forget(data, &c.parent.as_deref().unwrap_or(&c.fp)[..16], &c.fp, c.parent.is_some()); }
    Ok(gone)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Pairing { secret: String, expires: u64, #[serde(default)] fails: u32, #[serde(default)] parent: Option<String> }
fn pairing(data: &Path) -> Option<Pairing> {
    let p: Pairing = serde_json::from_str(&fs::read_to_string(data.join("pairing.json")).ok()?).ok()?;
    (p.expires > now() && p.fails < PAIR_TRIES).then_some(p)
}
/// Open a pairing: a fresh code, PAIR_SECS long, replacing any earlier one. Returns the code.
pub fn open_pairing(data: &Path) -> io::Result<String> { open_pairing_for(data, None) }
/// The same, for a device linked to `parent` (pair_device): the device that pairs with it gets that parent.
fn open_pairing_for(data: &Path, parent: Option<&str>) -> io::Result<String> {
    let secret = tls::random_secret();
    write_private(&data.join("pairing.json"), &json!({"secret": secret, "expires": now() + PAIR_SECS, "parent": parent}).to_string())?;
    Ok(secret)
}

/// A file only this user reads: mode 0600, on Windows the data folder's DACL (private_dir) covers it. Through a temp file
/// of its own, on the disk before it takes the name: two writers never mix, a power cut leaves the old file or the new one.
pub(crate) fn write_private(path: &Path, text: &str) -> io::Result<()> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if let Some(d) = path.parent() { fs::create_dir_all(d)?; }
    let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let mut o = fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let r = o.open(&tmp).and_then(|mut f| { f.write_all(text.as_bytes())?; f.sync_all() }).and_then(|()| fs::rename(&tmp, path));
    if r.is_err() { fs::remove_file(&tmp).ok(); }
    r
}

/// Windows: `dir` (made when missing) for this user only, a protected DACL with one entry: full control for the user,
/// inherited by every file and folder in it. Neither another user nor the profile's other entries (SYSTEM,
/// Administrators) keep access. On macOS and Linux the files' own modes do this (write_private, 0700 folders).
#[cfg(windows)]
pub fn private_dir(dir: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
    fs::create_dir_all(dir)?;
    let sddl: Vec<u16> = dacl_sddl(&relay_remote::sock::user_sid()?).encode_utf16().chain(Some(0)).collect();
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: plain Win32 calls, `sd` is freed below, `acl` points into it and is used before that
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) == 0 { return Err(io::Error::last_os_error()); }
        let (mut present, mut acl, mut defaulted) = (0, std::ptr::null_mut::<ACL>(), 0);
        let r = if GetSecurityDescriptorDacl(sd, &mut present, &mut acl, &mut defaulted) == 0 { Err(io::Error::last_os_error()) } else {
            match SetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(), acl, std::ptr::null()) {
                0 => Ok(()),
                e => Err(io::Error::from_raw_os_error(e as i32)),
            }
        };
        LocalFree(sd.cast());
        r
    }
}
/// The DACL private_dir sets: full access for `sid`, inherited by files (OI) and folders (CI), protected (P) from what
/// the parent folder grants.
#[cfg(any(windows, test))]
fn dacl_sddl(sid: &str) -> String { format!("D:P(A;OICI;FA;;;{sid})") }

// ---------- this machine, as the app needs it to build commands

#[cfg(unix)]
pub fn login_path() -> String {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let out = std::process::Command::new(&shell).args(["-lc", "printf %s \"$PATH\""]).stdin(std::process::Stdio::null()).output().ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|p| !p.is_empty());
    let path = out.or_else(|| std::env::var("PATH").ok()).unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into());
    // `claude` installs itself in ~/.local/bin, which a non-interactive login shell does not always have
    let local = format!("{}/.local/bin", std::env::var("HOME").unwrap_or_default());
    if path.split(':').any(|d| d == local) { path } else { format!("{local}:{path}") }
}
/// Windows: the stored PATH of this machine and user, as the app reads it, with `claude`'s own folder first.
#[cfg(windows)]
pub fn login_path() -> String {
    let path = agent_core::stored_path().unwrap_or_else(|| std::env::var("PATH").unwrap_or_default());
    let local = Path::new(&home()).join(".local").join("bin").to_string_lossy().into_owned();
    if path.split(';').any(|d| d.eq_ignore_ascii_case(&local)) { path } else { format!("{local};{path}") }
}
fn hostname() -> String {
    if cfg!(windows) { return std::env::var("COMPUTERNAME").ok().filter(|h| !h.is_empty()).unwrap_or_else(|| "relay-server".into()); }
    // /etc/hostname on Linux (a slim install has no `hostname`), the command on a Mac
    fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_string()).filter(|h| !h.is_empty())
        .or_else(|| std::process::Command::new("hostname").arg("-s").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|h| !h.is_empty()))
        .unwrap_or_else(|| "relay-server".into())
}
pub fn info(data: &Path, path: &str) -> Info {
    let home = home();
    let claude = std::env::var("RELAY_CLAUDE").ok().filter(|c| !c.is_empty()).unwrap_or_else(|| {
        let def = if cfg!(windows) { Path::new(&home).join(".local").join("bin").join("claude.exe").to_string_lossy().into_owned() } else { format!("{home}/.local/bin/claude") };
        if Path::new(&def).is_file() { def } else { agent_core::which("claude", path).unwrap_or(def) }
    });
    Info { host: hostname(), os: std::env::consts::OS.into(), version: env!("CARGO_PKG_VERSION").into(), proto: PROTO, home, path: path.into(), claude,
        pending: data.join("pending").to_string_lossy().into(),
        arch: std::env::consts::ARCH.into(), update: upgrade::can(), app_update: upgrade::app_can(), repos: github::repos_dir().to_string_lossy().into(), account_switch: true, ..Default::default() }
}

// ---------- serving

/// `attached`: per conversation, the devices (fingerprints) that follow it now, once per connection: no push to those; `watching`: the conversations
/// the server follows itself; `sids`: the Claude session of each, for a device that joins after it started (a phone).
/// `shares`: per laptop (ns), the conversations it shares with its phone from its own Mac and the connection it waits
/// on; `opens`: a phone's request waiting for that laptop's connection, by token (see share_forward).
pub struct Server { data: PathBuf, acceptor: Acceptor, fp: String, info: Info, mirror: Arc<mirror::Mirror>, github: Arc<github::Hub>, vaults: vaults::Vaults, slack: Arc<slack::Hub>,
    attached: Mutex<HashMap<String, Vec<String>>>, watching: Mutex<HashSet<String>>, sids: Mutex<HashMap<String, String>>,
    /// by conversation; "" for a session whose transcript has none, so it is not read again
    titles: Mutex<HashMap<String, String>>, shares: Mutex<HashMap<String, Share>>, opens: Mutex<HashMap<String, Open>>,
    cards: Mutex<HashMap<String, Vec<agent_core::pending::Request>>>, busy: Mutex<HashSet<String>>,
    /// per conversation, the ids of the open cards already pushed (pushed.json): a card the server never saw as a line
    /// (it came while the server was down, or its cursor left the host's ring) is pushed from the host's state, once
    pushed: Mutex<HashMap<String, Vec<String>>>,
    /// the conversations with background tasks still running (a shell, a subagent, a monitor), with Claude's last set of
    /// them: their turn ends are no finish, and a phone that opens one later gets the set (`pending`)
    tasks: Mutex<HashMap<String, Value>>,
    today: Mutex<HashMap<String, Today>>,
    /// start, stop, replace and forget of one conversation, one at a time (supervisor.rs)
    sup: Arc<supervisor::Supervisor>,
    /// what limit handling keeps per conversation, and the retries that wait (switch.rs)
    sw: Mutex<switch::State>,
    /// per laptop, the lock its orchestrator's files are written under (orch.rs)
    orch_gates: Mutex<HashMap<String, Arc<Mutex<()>>>> }

/// What the laptop's Today holds for its phone (today_put/today_get/today_cmd): the snapshot the Mac last published
/// (opaque here: the server never reads it), when, the phone's commands the Mac has not fetched yet, and what the Mac
/// reported for the ones it ran. In memory only: after a restart the phone waits for the Mac's next publish.
#[derive(Default)]
struct Today { snapshot: Value, at: u64, queue: Vec<Value>, results: std::collections::VecDeque<Value> }
/// A command's JSON at most this long, the commands waiting at most QUEUE, the results kept at most RESULTS.
const TODAY_CMD_MAX: usize = 16 << 10;
const TODAY_SNAPSHOT_MAX: usize = 256 << 10;
const TODAY_QUEUE: usize = 20;
const TODAY_RESULTS: usize = 50;

/// A laptop's shared conversations (`share`): [{key, title, provider}], and the connection to ask it for a stream on.
/// `gen` tells two registrations apart, so the end of an older one never removes a newer one.
struct Share { convs: Vec<Value>, w: tls::Writer, gen: u64 }
/// A phone's request for a shared conversation, waiting for its laptop's `share_open`: the laptop's ns, and where the
/// laptop's connection goes.
type Open = (String, std::sync::mpsc::Sender<(BufReader<tls::Reader>, tls::Writer)>);
/// How a connection to a broker's host ended: `Old` for a broker without the protocol, `Dropped(whether a frame had come)`
/// for one to connect to again, `Exited(code)` for the agent's end.
enum HostEnd { Old, Dropped(bool), Exited(i64) }
/// How long a phone's request waits for its laptop to connect back.
const OPEN_WAIT: Duration = Duration::from_secs(10);

impl Server {
    /// A restore (backup.sh) puts older files under Macs that saw newer ones: it writes a new value here, and a Relay
    /// that made its base with another one compares everything afresh, deleting nothing. A server that never was
    /// restored has none. One that cannot be read refuses, for without it the older files would win.
    fn with_generation(&self, mut v: Value) -> Result<Value, String> {
        if let Some(g) = relay_remote::sync::read_state(&self.data.join("generation"))? { v["gen"] = json!(String::from_utf8_lossy(&g).trim()); }
        Ok(v)
    }
    pub fn new(data: &Path) -> io::Result<Server> {
        fs::create_dir_all(data.join("pending"))?;
        fs::remove_file(data.join("perm_server.py")).ok(); // the Python tool of before
        // nothing writes over these while they are damaged: whoever runs the server repairs them or puts a backup back
        for e in clients_to_change(data).err().into_iter().chain(team::load_to_change(data).err()).chain(vaults::damaged(data)) { eprintln!("relay-server: {e}"); }
        let id = identity(data)?;
        let (info, mirror) = (info(data, &login_path()), mirror::Mirror::new(data));
        #[cfg(target_os = "macos")]
        {
            let m = mirror.clone();
            ramdisk::before_eject(move || { m.close_all(); diag::note("stop"); });
        }
        let github = github::Hub::new(mirror.clone(), &info.host);
        // every login's transcript folder links to the devices' sealed sessions from the first unlock on
        mirror.set_projects(accounts::list().iter().map(|a| a.path.join("projects")).collect());
        let pushed = match fs::read_to_string(data.join("pushed.json")) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| { eprintln!("relay-server: pushed.json is unreadable ({e}): open cards may be pushed again"); HashMap::new() }),
            Err(e) => { if e.kind() != io::ErrorKind::NotFound { eprintln!("relay-server: pushed.json: {e}"); } HashMap::new() }
        };
        Ok(Server { data: data.into(), acceptor: Acceptor::new(&id), fp: id.fingerprint(), info, mirror, github, vaults: vaults::Vaults::new(data, &id.fingerprint()), slack: slack::Hub::new(data),
            attached: Mutex::default(), watching: Mutex::default(),
            sids: Mutex::new(relay_remote::sync::load_state(&data.join("sids.json")).0),
            titles: Mutex::default(), shares: Mutex::default(), opens: Mutex::default(), cards: Mutex::default(), busy: Mutex::default(), pushed: Mutex::new(pushed), tasks: Mutex::default(), today: Mutex::default(), sup: Arc::default(), sw: Mutex::new(Server::load_switch(data)), orch_gates: Mutex::default() })
    }
    pub fn fingerprint(&self) -> &str { &self.fp }

    /// Accept forever, a thread per connection. Writes serve.json with the port, for `relay-server pair`.
    pub fn run(self, listener: TcpListener) -> io::Result<()> {
        let port = listener.local_addr()?.port();
        sweep_brokers();
        fs::write(self.data.join("serve.json"), json!({"port": port}).to_string())?;
        let self_data = self.data.clone();
        let me = Arc::new(self);
        let m2 = me.clone();
        thread::spawn(move || {
            let mut said = None;
            loop {
                // the shared Slack bot follows slack.json: `relay-server slack set` and `unset` take effect within seconds
                m2.slack.sync();
                thread::sleep(Duration::from_secs(5));
                m2.sweep_unpaired(&mut said);
            }
        });
        let m3 = me.clone();
        thread::spawn(move || loop { m3.watch_all(); thread::sleep(Duration::from_secs(2)); });
        // the turns that wait for a limit to reset (switch.rs)
        let m4 = me.clone();
        thread::spawn(move || loop { m4.retries_due(agent_core::usage::now_ms()); thread::sleep(Duration::from_secs(15)); });
        // the workers that look stuck (orch.rs)
        let m5 = me.clone();
        thread::spawn(move || loop { thread::sleep(Duration::from_secs(60)); m5.orch_stalls(); });
        // the transcripts nobody used for a week leave the RAM disk (mirror.rs)
        let m7 = me.clone();
        thread::spawn(move || loop { thread::sleep(ARCHIVE_EVERY); m7.archive_idle(); });
        let m8 = me.clone();
        diag::start(&self_data, move || m8.holding());
        let m6 = me.clone();
        thread::spawn(move || loop { thread::sleep(Duration::from_secs(10)); m6.orch_tick(); });
        for tcp in listener.incoming() {
            // out of file descriptors: asking again at once would only spin until some connection ends
            let Ok(tcp) = tcp else { thread::sleep(Duration::from_millis(200)); continue };
            let me = me.clone();
            thread::spawn(move || { if let Err(e) = me.conn(tcp) { eprintln!("relay-server: {e}"); } });
        }
        Ok(())
    }

    fn conn(self: &Arc<Self>, tcp: TcpStream) -> io::Result<()> {
        let peer = tcp.peer_addr().map(|a| a.to_string()).unwrap_or_default();
        // inside the handshake: a known device, or any device while a pairing code or a vault's invite is open (it may
        // then only pair or join)
        // and the server's own certificate, for `relay-server health` (it may only ask that)
        let (data, own) = (self.data.clone(), self.fp.clone());
        let allow: Arc<dyn Fn(&str) -> bool + Send + Sync> = Arc::new(move |fp: &str| fp == own || clients(&data).iter().any(|c| c.fp == fp) || pairing(&data).is_some() || vaults::invite_open(&data) || team::open(&data));
        let (duplex, fp) = self.acceptor.accept(tcp, HANDSHAKE, allow).map_err(|e| io::Error::other(format!("{peer}: {e}")))?;
        let (r, mut w) = duplex.split();
        // a device sends its request right after the handshake; only past it may the connection idle for days
        r.set_read_timeout(HANDSHAKE)?;
        let mut r = BufReader::new(r);
        let req = proto::read_json(&mut r, MAX_LINE)?;
        r.get_ref().wait_forever()?;
        let me = clients(&self.data).into_iter().find(|c| c.fp == fp);
        let op = req["op"].as_str().unwrap_or("");
        if fp == self.fp { return reply(&mut w, if op == "health" { Ok(json!({"version": upgrade::VERSION})) } else { Err("only health with the server's own certificate".into()) }); }
        // a team server (team.rs): its accounts' ops, never a shared vault's end-to-end ones or a pairing; a personal
        // server none of the team's
        let team = team::is_team(&self.data);
        if team && team::NOT_HERE.contains(&op) { return reply(&mut w, Err(format!("{op:?} is not for a team server"))); }
        if !team && (team::OPS.contains(&op) || team::OPEN_OPS.contains(&op)) { return reply(&mut w, Err("this is not a team server".into())); }
        if team && team::OPEN_OPS.contains(&op) { return reply(&mut w, team::op(&self.vaults, &self.fp, &fp, op, &req)); }
        if me.is_none() && op != "pair" && op != "vault_join" { return reply(&mut w, Err("not paired".into())); }
        if let Some(e) = self.vaults_wall(me.as_ref(), &fp, op) { return reply(&mut w, Err(e)); }
        let my_name = me.as_ref().map(|c| c.name.clone()).unwrap_or_default();
        // past the wall above, a vault-only device asks `update` only as a vault admin: it installs official releases only
        let keeper = me.as_ref().is_some_and(|c| c.vaults_only);
        let parent = me.and_then(|c| c.parent);
        if parent.is_some() && !LINKED_OPS.contains(&op) { return reply(&mut w, Err(format!("{op:?} is not allowed from a linked device"))); }
        // each device its own conversations and cards: two laptops may both have a conversation "Orchard"; a linked
        // device works in the one it belongs to
        let ns = &parent.as_deref().unwrap_or(&fp)[..16];
        let key = |k: &Value| format!("{ns}:{}", k.as_str().unwrap_or(""));
        let pending = self.data.join("pending").join(ns);
        // a phone's request for a conversation its laptop shares from its own Mac: the laptop answers it, and checks
        // the phone's signature itself (relay_remote::share); this server only passes the bytes
        if parent.is_some() && ["attach", "kill", "close", "history", "file_get"].contains(&op) && self.is_shared(ns, req["key"].as_str().unwrap_or("")) {
            self.revoked_closes(&fp, &w);
            return self.share_forward(ns, &req, r, w);
        }
        // a phone's command for the pipeline on its laptop's Mac: the Mac checks the phone's signature itself, as for a
        // shared conversation (share_forward); no Mac connected, no command
        if parent.is_some() && op == "work_cmd" { return self.share_forward(ns, &req, r, w); }
        let s = |k: &str| req[k].as_str().unwrap_or("");
        // what a request does to the memory; not the ones that last as long as the device does
        let _work = (!["launch", "start", "attach", "session", "share", "share_open", "slack_listen", "vault_stream"].contains(&op)).then(|| diag::begin(op, &format!("{ns}:{}", if s("key").is_empty() { s("sid") } else { s("key") })));
        match op {
            "pair_device" => reply(&mut w, open_pairing_for(&self.data, Some(&fp)).map(|code| json!({"code": code, "fp": self.fp})).map_err(|e| e.to_string())),
            "pair" => { let res = self.pair(&fp, &req); if res.is_ok() { eprintln!("relay-server: paired {} ({peer})", req["name"]); } reply(&mut w, res) }
            "info" => reply(&mut w, Ok(json!({"info": Info { pending: pending.to_string_lossy().into(), work: self.mirror.work_of(ns).to_string_lossy().into(),
                mirror_open: self.mirror.is_open(ns), in_ram: self.mirror.in_ram, claude_version: upgrade::version(&self.info.claude, &self.info.path), agents: self.agents_here(ns), ..self.info.clone() }}))),
            // the GitHub token's RAM copy comes back with the rest of the working copy
            "unlock" => reply(&mut w, self.mirror.unlock(ns, req["key"].as_str().unwrap_or("")).map(|_| { self.github.materialise(ns); self.orch_opened(ns); json!({"in_ram": self.mirror.in_ram}) })),
            // `rev`: the revision the app holds; an app from before sends none and gets the manifest as always
            "sync_manifest" => reply(&mut w, self.mirror.manifest_rev(ns, req["root"].as_str().unwrap_or(""), req["rev"].as_str()).and_then(|l| {
                let mut v = match l.manifest { Some(m) => json!({"manifest": m, "rev": l.rev}), None => json!({"unchanged": true, "rev": l.rev}) };
                if !l.skipped.is_empty() { v["skipped"] = json!(l.skipped); }
                if l.unreadable > 0 { v["unreadable"] = json!(l.unreadable); }
                self.with_generation(v)
            })),
            "sync_get" => match self.mirror.get(ns, req["root"].as_str().unwrap_or(""), req["path"].as_str().unwrap_or("")) {
                Ok(b) => { proto::write_json(&mut w, &json!({"ok": true, "len": b.len()}))?; w.write_all(&b)?; w.shutdown(); Ok(()) }
                Err(e) => reply(&mut w, Err(e)),
            },
            "sync_put" => {
                let body = proto::read_body(&mut r, req["len"].as_u64().unwrap_or(0), mirror::MAX_FILE)?;
                reply(&mut w, self.mirror.put(ns, req["root"].as_str().unwrap_or(""), req["path"].as_str().unwrap_or(""), &body, req["mtime"].as_i64().unwrap_or(0), req["expect"].as_str()).map(|_| json!({})))
            }
            "sync_put_many" => {
                let root = req["root"].as_str().unwrap_or("");
                let mut errors = serde_json::Map::new();
                for f in req["files"].as_array().into_iter().flatten() {
                    let body = proto::read_body(&mut r, f["len"].as_u64().unwrap_or(0), mirror::MAX_FILE)?;
                    let path = f["path"].as_str().unwrap_or("");
                    if let Err(e) = self.mirror.put(ns, root, path, &body, f["mtime"].as_i64().unwrap_or(0), f["expect"].as_str()) { errors.insert(path.into(), json!(e)); }
                }
                reply(&mut w, Ok(json!({"errors": errors})))
            }
            "sync_delete" => reply(&mut w, self.mirror.delete(ns, req["root"].as_str().unwrap_or(""), req["path"].as_str().unwrap_or(""), req["hash"].as_str().unwrap_or("")).map(|_| json!({}))),
            "wipe" => { self.mirror.wipe(ns); reply(&mut w, Ok(json!({}))) }
            "session_owner" => reply(&mut w, self.session_owner(ns, &req).map(|o| json!({"owner": o}))),
            "session_get" => match self.session_get(ns, &req) {
                Ok(b) => { proto::write_json(&mut w, &json!({"ok": true, "len": b.len()}))?; w.write_all(&b)?; w.shutdown(); Ok(()) }
                Err(e) => reply(&mut w, Err(e)),
            },
            // a file the conversation names (agent_core::files), for a device that does not run its agent; only one of
            // this device's conversations, as `history`
            "file_get" => match self.file(ns, &req, parent.is_some()) {
                Ok(b) => { proto::write_json(&mut w, &json!({"ok": true, "len": b.len()}))?; w.write_all(&b)?; w.shutdown(); Ok(()) }
                Err(e) => reply(&mut w, Err(e)),
            },
            // a file the phone shared to Relay, for the conversation's agent to read
            "attach_put" => {
                let body = proto::read_body(&mut r, req["len"].as_u64().unwrap_or(0), ATTACH_MAX)?;
                reply(&mut w, self.attach_put(ns, s("name"), &body))
            }
            "session_put" => {
                let body = proto::read_body(&mut r, req["len"].as_u64().unwrap_or(0), MAX_SESSION)?;
                reply(&mut w, self.session_put(ns, &req, &body))
            }
            "update" => {
                let body = proto::read_body(&mut r, req["len"].as_u64().unwrap_or(0), proto::MAX_BINARY)?;
                let done = upgrade::install(&self.data, req["version"].as_str().unwrap_or(""), req["sha256"].as_str().unwrap_or(""), req["signature"].as_str(), keeper, &body);
                let ok = done.is_ok();
                reply(&mut w, done.map(|_| json!({})))?;
                // after the reply is out: the app waits for it, then sees the new version once the server is back
                if ok { let data = self.data.clone(); thread::spawn(move || { thread::sleep(Duration::from_millis(300)); upgrade::restart(&data) }); }
                Ok(())
            }
            // Relay on a Mac: the app updates itself. Its restart stops this server and the RAM disk the conversations
            // work on, so not while one of any device works, unless the user said so (`force`)
            "update_release" if upgrade::app_can() => match self.working() {
                n if n > 0 && req["force"] != true => reply(&mut w, Ok(json!({"busy": n}))),
                _ => reply(&mut w, upgrade::update_app().map(|v| json!({"version": v}))),
            },
            // a phone: the server fetches the official release itself (upgrade.rs install_release), then as `update`
            "update_release" => {
                let done = upgrade::install_release(&self.data, req["version"].as_str().unwrap_or(""));
                let ok = done.is_ok();
                reply(&mut w, done.map(|_| json!({})))?;
                if ok { let data = self.data.clone(); thread::spawn(move || { thread::sleep(Duration::from_millis(300)); upgrade::restart(&data) }); }
                Ok(())
            }
            // Claude Code there updated by its own `claude update` (where `update` goes too, upgrade.rs)
            // named for Claude Code, which was the only one: `agent` is another
            "claude_update" => reply(&mut w, agents::named(&req).and_then(|a| upgrade::agent_update(a, || agents::program(a, &self.info), &self.info.path))),
            // an agent's own login on the server, signed in from Relay (sign_in.rs): the link, then the code it shows
            "claude_login_start" | "claude_login_code" | "claude_login_status" | "claude_login_cancel" => reply(&mut w, agents::named(&req).and_then(|a| match op {
                "claude_login_start" => sign_in::start(a, &agents::program(a, &self.info), &self.info.path),
                "claude_login_code" => sign_in::code(s("code")).map(|_| sign_in::status(a, &self.info.home)),
                _ => { if op == "claude_login_cancel" { sign_in::cancel(); } Ok(sign_in::status(a, &self.info.home)) }
            })),
            // GitHub there (github.rs), not from a linked device: the token, and the repos cloned with it
            "github_status" => reply(&mut w, Ok(json!({"github": self.github.status(ns)}))),
            "github_login_start" => reply(&mut w, self.github.login_start(ns).map(|d| json!({"device": d}))),
            "github_login_poll" => reply(&mut w, Ok(json!({"github": self.github.login_poll(ns)}))),
            "github_logout" => { self.github.logout(ns); reply(&mut w, Ok(json!({}))) }
            "repos" => reply(&mut w, Ok(json!({"repos": self.github.repos()}))),
            "repo_ensure" => reply(&mut w, self.github.ensure(ns, req["repo"].as_str().unwrap_or("")).map(|r| json!({"repo": r}))),
            "repo_push" => reply(&mut w, self.github.push(ns, req["name"].as_str().unwrap_or("")).map(|r| json!({"repo": r}))),
            "repo_snapshot" => reply(&mut w, self.github.snapshot(ns, req["name"].as_str().unwrap_or(""), req["branch"].as_str().unwrap_or("")).map(|s| json!({"snapshot": s}))),
            "list" => {
                self.read_titles(ns);
                let mut metas = metas(ns);
                // every conversation's session, running or not: a stopped one is resumed from it
                let of = self.sids_of(ns);
                // a stopped conversation stays in the list, with pid 0 (nothing runs)
                for k in of.keys() {
                    if !metas.iter().any(|m| m.key == *k) {
                        metas.push(Meta { key: k.clone(), provider: self.agent_for(&format!("{ns}:{k}")).id().into(), model: String::new(), effort: String::new(), tainted: false, pid: 0, account: String::new(), turns: 0, hosted: false });
                    }
                }
                let titles = self.titles.lock().unwrap();
                let named: serde_json::Map<String, Value> = metas.iter().filter_map(|m| titles.get(&format!("{ns}:{}", m.key)).filter(|t| !t.is_empty()).map(|s| (m.key.clone(), json!(s)))).collect();
                drop(titles);
                let mut v = json!({"metas": metas, "sids": of, "titles": named});
                if parent.is_some() { self.list_shared(ns, &mut v); }
                reply(&mut w, Ok(v))
            }
            // a conversation the user got rid of: its agent stops (when one runs) and its session leaves the list
            "forget" => reply(&mut w, Ok(self.forget(&key(&req["key"])))),
            "kill" => {
                let k = key(&req["key"]);
                self.drop_retry(&k);
                let pid = req["pid"].as_u64().unwrap_or(0) as u32;
                let op = self.sup.op(&k);
                self.interrupt(&k, pid);
                let done = self.sup.kill_in(&op, &k, pid);
                drop(op);
                self.drop_retry(&k); // again: its turn may have been refused just before it stopped
                reply(&mut w, done)
            }
            "pending" => {
                let mut cards = agent_core::pending::list(&pending);
                cards.extend(self.open_cards(ns));
                reply(&mut w, Ok(json!({"pending": cards, "busy": self.busy_keys(ns), "tasks": self.running_tasks(ns)})))
            }
            "answer" => reply(&mut w, self.answer(ns, &pending, req["id"].as_str().unwrap_or(""), &req["decision"])),
            "history" | "agent_history" => reply(&mut w, self.history(ns, &req, parent.is_some())),
            "usage" => reply(&mut w, Ok(self.usage(ns, agent_registry::get_or_first(req["provider"].as_str()), req["since"].as_i64().unwrap_or(0)))),
            "claude_accounts" => reply(&mut w, Ok(self.claude_accounts())),
            "exists" => reply(&mut w, Ok(json!({"dir": req["path"].as_str().is_some_and(|p| p.starts_with('/') && Path::new(p).is_dir())}))),
            // a conversation's stream on its own connection (older apps; `session` carries the same requests on one connection)
            "launch" | "start" | "attach" => { self.revoked_closes(&fp, &w); self.conversation(ns, &fp, &req, r, w) }
            "session" => self.session(ns, &fp, parent.is_some(), r, w),
            // this phone's UnifiedPush endpoint (empty: none), its own file per device
            // the phone's Web Push keys too, when its distributor gave them (else it gets the plain push)
            "push_put" => {
                let keys = Some((s("p256dh"), s("auth"))).filter(|(p, a)| !p.is_empty() && !a.is_empty());
                reply(&mut w, push::put(&self.data, ns, &fp, s("url"), keys).map(|_| json!({})))
            }
            // the board pipelines as the laptop's Mac sees them, for its phone to read (work_get); the Mac keeps it small
            "work_put" => {
                let body = proto::read_body(&mut r, req["len"].as_u64().unwrap_or(0), WORK_MAX)?;
                reply(&mut w, self.work_put(ns, &body))
            }
            "work_get" => reply(&mut w, Ok(self.work_get(ns, req["rev"].as_u64().unwrap_or(0)))),
            "profile_put" => reply(&mut w, write_private(&self.profile_path(ns), &req["profile"].to_string()).map(|_| json!({})).map_err(|e| e.to_string())),
            // the orchestrator's workers of this laptop here (orch.rs)
            "orch" => reply(&mut w, self.orch_op(ns, &req)),
            "share" => self.share(ns, &req, r, w),
            // the Mac's Today for its phone: the Mac publishes (and takes the phone's queued commands in the same call), the
            // phone reads it and queues commands; the server stores and passes, it never interprets either
            "today_put" => reply(&mut w, self.today_put(ns, &req)),
            "today_get" => reply(&mut w, Ok(self.today_get(ns))),
            "today_cmd" => reply(&mut w, self.today_cmd(ns, &req)),
            // shared vaults (vaults.rs): only ciphertext passes here, by member
            "vault_create" => reply(&mut w, self.vaults.create(&fp, &my_name, s("name"))),
            "vault_info" => reply(&mut w, self.vaults.info(&fp, s("vault")).map(|mut v| { if team { team::annotate(&self.data, &mut v["vault"]); } v })),
            // the team's shared Slack bot (slack.rs), for the account this device is signed in to
            "slack_listen" | "slack_claim" | "slack_post" | "slack_update" | "slack_channels" | "slack_thread" | "slack_status" | "slack_title" | "slack_prompts" => match team::account_of(&self.data, &fp) {
                Ok(email) if op == "slack_listen" => { self.revoked_closes(&fp, &w); self.slack.listen(&email, &fp, r, w) }
                res => reply(&mut w, res.and_then(|email| self.slack.op(&email, &fp, op, &req))),
            },
            // a server with shared vaults made an organisation in place, from Relay (team.rs `convert`)
            "team_convert" => reply(&mut w, team::convert(&self.vaults, &fp, &req)),
            // the shared bot's setup from Relay (Organisations and servers): its state for anyone, the rest for an organisation admin
            "slack_bot" | "slack_bot_manifest" | "slack_bot_set" | "slack_bot_unset" => reply(&mut w, slack::bot_op(&self.data, &fp, op, &req)),
            op if team::OPS.contains(&op) => reply(&mut w, team::op(&self.vaults, &self.fp, &fp, op, &req)),
            "vault_invite" => reply(&mut w, self.vaults.invite(&fp, s("vault"), s("role"), s("wrapped"), req["epoch"].as_u64().unwrap_or(0))),
            "vault_invite_revoke" => reply(&mut w, self.vaults.invite_revoke(&fp, s("vault"), s("invite")).map(|_| json!({}))),
            "vault_join" => {
                let res = self.vaults.join(&fp, s("vault"), s("invite"), s("name"), s("proof"));
                if res.is_ok() { eprintln!("relay-server: {} joined a shared vault ({peer})", req["name"]); }
                reply(&mut w, res)
            }
            "vault_remove" => reply(&mut w, self.vaults.remove(&fp, s("vault"), s("fp")).map(|_| json!({}))),
            "vault_manifest" => reply(&mut w, self.vaults.manifest_rev(&fp, s("vault"), req["rev"].as_str()).and_then(|v| self.with_generation(v))),
            "vault_log" => reply(&mut w, self.vaults.log(&fp, s("vault"), req["from"].as_u64().unwrap_or(0))),
            "vault_append" => {
                let keys = req["keys"].as_object().cloned().unwrap_or_default();
                reply(&mut w, self.vaults.append(&fp, s("vault"), &req["entry"], &keys).map(|_| json!({})))
            }
            "vault_pk" => reply(&mut w, self.vaults.set_pk(&fp, s("vault"), &req).map(|_| json!({}))),
            "vault_rotate" => {
                let keys = req["keys"].as_object().cloned().unwrap_or_default();
                let res = self.vaults.rotate(&fp, s("vault"), req["epoch"].as_u64().unwrap_or(0), &keys, req.get("entry"));
                // the old key's frames stop here: who reconnects opens with the new one (channel.rs)
                if res.is_ok() { eprintln!("relay-server: a shared vault's key changed ({peer})"); }
                reply(&mut w, res)
            }
            "vault_get" => match self.vaults.get(&fp, s("vault"), s("name")) {
                Ok((b, etag)) => { proto::write_json(&mut w, &json!({"ok": true, "len": b.len(), "etag": etag}))?; w.write_all(&b)?; w.shutdown(); Ok(()) }
                Err(e) => reply(&mut w, Err(e)),
            },
            "vault_put" => {
                let body = proto::read_body(&mut r, req["len"].as_u64().unwrap_or(0), relay_remote::vault::MAX_RECORD)?;
                let r = self.vaults.put(&fp, s("vault"), s("name"), &body, req["expect"].as_str());
                if r.is_ok() { self.vaults.rooms.files(s("vault"), &fp); }
                reply(&mut w, r.map(|etag| json!({"etag": etag})))
            }
            "vault_put_many" => {
                let (mut etags, mut errors) = (serde_json::Map::new(), serde_json::Map::new());
                for f in req["files"].as_array().into_iter().flatten() {
                    let body = proto::read_body(&mut r, f["len"].as_u64().unwrap_or(0), relay_remote::vault::MAX_RECORD)?;
                    let name = f["name"].as_str().unwrap_or("");
                    match self.vaults.put(&fp, s("vault"), name, &body, f["expect"].as_str()) { Ok(e) => { etags.insert(name.into(), json!(e)); } Err(e) => { errors.insert(name.into(), json!(e)); } }
                }
                if !etags.is_empty() { self.vaults.rooms.files(s("vault"), &fp); }
                reply(&mut w, Ok(json!({"etags": etags, "errors": errors})))
            }
            // a vault's documents (docs.rs): append-only logs of sealed updates, snapshots, never read here
            "doc_push" => {
                let lens: Vec<u64> = req["updates"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
                if lens.is_empty() || lens.iter().sum::<u64>() > docs::MAX_PUSH { return reply(&mut w, Err("push too big".into())); }
                let mut parts = vec![];
                for l in lens { parts.push(proto::read_body(&mut r, l, relay_remote::docs::MAX_UPDATE)?); }
                reply(&mut w, self.vaults.doc_push(&fp, s("vault"), s("doc"), parts).map(|seqs| json!({"seq": seqs.last(), "seqs": seqs})))
            }
            "doc_pull" => match self.vaults.doc_pull(&fp, s("vault"), s("doc"), req["since"].as_u64().unwrap_or(0), req["limit"].as_u64().unwrap_or(0)) {
                Ok((mut v, b)) => { v["ok"] = json!(true); proto::write_json(&mut w, &v)?; w.write_all(&b)?; w.shutdown(); Ok(()) }
                Err(e) => reply(&mut w, Err(e)),
            },
            "doc_snapshot_put" => {
                let body = proto::read_body(&mut r, req["len"].as_u64().unwrap_or(0), relay_remote::vault::MAX_RECORD)?;
                reply(&mut w, self.vaults.doc_snapshot(&fp, s("vault"), s("doc"), req["upto"].as_u64().unwrap_or(0), &body).map(|_| json!({})))
            }
            "doc_list" => reply(&mut w, self.vaults.doc_list(&fp, s("vault")).and_then(|v| self.with_generation(v))),
            "doc_bind" => {
                let names: Vec<String> = req["names"].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(String::from)).collect();
                reply(&mut w, self.vaults.doc_bind(&fp, s("vault"), &names).map(|_| json!({})))
            }
            "doc_unbind" => {
                let names: Vec<String> = req["names"].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(String::from)).collect();
                reply(&mut w, self.vaults.doc_unbind(&fp, s("vault"), &names).map(|_| json!({})))
            }
            "vault_delete" => {
                let r = self.vaults.delete(&fp, s("vault"), s("name"), req["expect"].as_str());
                if r.is_ok() { self.vaults.rooms.files(s("vault"), &fp); }
                reply(&mut w, r.map(|_| json!({})))
            }
            // stays open: the vault's live frames both ways (channel.rs), sealed by the members, never stored here
            "vault_stream" => channel::stream(&self.vaults, &fp, s("vault"), &req, r, w),
            "share_open" => {
                let token = req["token"].as_str().unwrap_or("");
                let open = self.opens.lock().unwrap().remove(token);
                match open {
                    Some((owner, tx)) if owner == ns => { tx.send((r, w)).ok(); Ok(()) }
                    _ => reply(&mut w, Err("no such request".into())),
                }
            }
            _ => reply(&mut w, Err(format!("unknown request {op:?}"))),
        }
    }

    /// Why a device that only shares vaults may not ask `op`, if it may not.
    fn vaults_wall(&self, me: Option<&Client>, fp: &str, op: &str) -> Option<String> {
        me.filter(|c| c.vaults_only).filter(|_| !vaults_only_may(&self.data, fp, op)).map(|_| format!("{op:?} is not allowed from a device that only shares vaults"))
    }
    /// A conversation's stream for device `fp` (namespace `ns`): `attach`, `launch` or `start`, on a connection of its own
    /// or a stream of its session. The device reads the broker's greeting first, as from a local broker.
    fn conversation<R: Read, W: Peer>(self: &Arc<Self>, ns: &str, fp: &str, req: &Value, r: R, mut w: W) -> io::Result<()> {
        let key = |k: &Value| format!("{ns}:{}", k.as_str().unwrap_or(""));
        match req["op"].as_str().unwrap_or("") {
            "launch" => { let _a = self.attach_guard(&key(&req["meta"]["key"]), fp); self.launch(ns, fp, req, None, r, w) }
            // a conversation of the laptop's Mac never forks onto this machine from the phone
            "start" if self.is_shared(ns, req["key"].as_str().unwrap_or("")) => bang(&mut w, "this conversation runs on the Mac: open Relay there"),
            "start" => { let _a = self.attach_guard(&key(&req["key"]), fp); self.start(ns, fp, req, r, w) }
            // a conversation being moved to another login (switch.rs): its new agent, not "gone"
            "attach" => { self.wait_moving(&key(&req["key"])); let _a = self.attach_guard(&key(&req["key"]), fp); attach(&key(&req["key"]), r, w) }
            _ => bang(&mut w, "a session carries conversations only"),
        }
    }
    /// A device's session (mux.rs): its conversations' streams on this one connection, each opened with the request a
    /// connection of its own would have started with and checked as it is; the device is the one from the handshake. The
    /// session ends with its connection (silence for two heartbeats included), when the device is revoked, or when
    /// the device closes it, and every stream with it.
    fn session(self: &Arc<Self>, ns: &str, fp: &str, linked: bool, r: BufReader<tls::Reader>, mut w: tls::Writer) -> io::Result<()> {
        let beat = Duration::from_millis(rp::HEARTBEAT_MS);
        proto::write_json(&mut w, &json!({"ok": true, "session": 1}))?;
        r.get_ref().set_read_timeout(2 * beat).and_then(|_| w.set_write_timeout(Duration::from_secs(30))).ok();
        let (me, ns, fp) = (self.clone(), ns.to_string(), fp.to_string());
        let (s2, fp2) = (self.clone(), fp.clone());
        let on_open: mux::OnOpen = Box::new(move |req, sr, sw| {
            let (me, ns, fp) = (me.clone(), ns.clone(), fp.clone());
            thread::spawn(move || if let Err(e) = me.stream(&ns, &fp, linked, &req, sr, sw) { eprintln!("relay-server: a stream: {e}"); });
        });
        let kill = w.clone();
        let m = mux::Mux::start(r, w, beat, move || kill.shutdown(), Some(on_open));
        // a revoked device's session ends within seconds, not at its next connection
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(2));
            if !m.alive() { return; }
            // only a list that was read counts: an unreadable one is no revoke of every device
            if clients_checked(&s2.data).is_ok_and(|l| !l.iter().any(|c| c.fp == fp2)) { eprintln!("relay-server: closing a revoked device's session"); m.close(); return; }
        });
        Ok(())
    }
    /// One stream opened on a session, checked as the same request on a connection of its own is.
    fn stream(self: &Arc<Self>, ns: &str, fp: &str, linked: bool, req: &[u8], r: mux::StreamReader, mut w: mux::StreamWriter) -> io::Result<()> {
        let Ok(req) = serde_json::from_slice::<Value>(req) else { return bang(&mut w, "bad request") };
        let op = req["op"].as_str().unwrap_or("");
        let Some(me) = clients(&self.data).into_iter().find(|c| c.fp == fp) else { return bang(&mut w, "not paired") };
        if let Some(e) = self.vaults_wall(Some(&me), fp, op) { return bang(&mut w, &e); }
        if linked && !LINKED_OPS.contains(&op) { return bang(&mut w, &format!("{op:?} is not allowed from a linked device")); }
        // a phone's conversation that its laptop shares is reached through the laptop, every line signed: on a connection of
        // its own (share_forward); `shared` sends the app there
        if linked && op == "attach" && self.is_shared(ns, req["key"].as_str().unwrap_or("")) { return bang(&mut w, "shared"); }
        self.conversation(ns, fp, &req, r, w)
    }
    fn is_shared(&self, ns: &str, key: &str) -> bool {
        !key.is_empty() && self.shares.lock().unwrap().get(ns).is_some_and(|s| s.convs.iter().any(|c| c["key"] == key))
    }
    /// A laptop offers its shared conversations: kept until this connection ends or the laptop offers again. The laptop
    /// reads `{"open": token}` lines on it, one per request of its phone.
    /// The Mac's publish: the snapshot replaces the last one, `results` (what it did with commands) are kept for the phone,
    /// and the answer is the commands waiting, which are then the Mac's.
    fn today_put(&self, ns: &str, req: &Value) -> Result<Value, String> {
        if req["snapshot"].to_string().len() > TODAY_SNAPSHOT_MAX { return Err("snapshot too big".into()); }
        let mut all = self.today.lock().unwrap();
        let t = all.entry(ns.into()).or_default();
        t.snapshot = req["snapshot"].clone();
        t.at = now();
        for r in req["results"].as_array().into_iter().flatten().filter(|r| r["id"].is_string()) {
            t.results.push_back(r.clone());
            while t.results.len() > TODAY_RESULTS { t.results.pop_front(); }
        }
        Ok(json!({"cmds": std::mem::take(&mut t.queue)}))
    }
    /// The phone's read: the snapshot, how many seconds old it is (null before the Mac ever published), the results.
    fn today_get(&self, ns: &str) -> Value {
        let all = self.today.lock().unwrap();
        let Some(t) = all.get(ns) else { return json!({"snapshot": null, "age": null, "results": [], "queued": []}) };
        json!({"snapshot": t.snapshot, "age": now().saturating_sub(t.at), "results": t.results,
            "queued": t.queue.iter().filter_map(|c| c["id"].as_str()).collect::<Vec<_>>()})
    }
    /// The phone's command for the Mac's next publish: a signed envelope (relay_remote::share::sign_command) with the
    /// command's `id` beside it. This server only queues it: it cannot read what the Mac will accept, so it checks
    /// nothing but the shape and size.
    fn today_cmd(&self, ns: &str, req: &Value) -> Result<Value, String> {
        let cmd = &req["cmd"];
        if !cmd["id"].is_string() { return Err("a command has an id".into()); }
        if cmd.to_string().len() > TODAY_CMD_MAX { return Err("command too big".into()); }
        let mut all = self.today.lock().unwrap();
        let t = all.entry(ns.into()).or_default();
        if t.queue.len() >= TODAY_QUEUE { return Err("too many commands wait for the Mac".into()); }
        t.queue.push(cmd.clone());
        Ok(json!({}))
    }
    fn share(&self, ns: &str, req: &Value, mut r: BufReader<tls::Reader>, mut w: tls::Writer) -> io::Result<()> {
        // what a phone's list shows of them: a key, a title and the agent, nothing that runs anything here
        let convs: Vec<Value> = req["convs"].as_array().into_iter().flatten().filter_map(|c| {
            let k = c["key"].as_str().filter(|k| !k.is_empty() && k.len() <= 200)?;
            let s = |f: &str| c[f].as_str().unwrap_or("").chars().take(200).collect::<String>();
            Some(json!({"key": k, "title": s("title"), "provider": s("provider")}))
        }).take(500).collect();
        proto::write_json(&mut w, &json!({"ok": true}))?;
        let gen = { let mut sh = self.shares.lock().unwrap(); let gen = sh.get(ns).map_or(0, |s| s.gen + 1);
            if let Some(old) = sh.insert(ns.into(), Share { convs, w: w.clone(), gen }) { old.w.shutdown(); } gen };
        // the laptop sends nothing more: its end (or a newer offer, which shuts this one) ends the offer
        io::copy(&mut r, &mut io::sink()).ok();
        let mut sh = self.shares.lock().unwrap();
        if sh.get(ns).is_some_and(|s| s.gen == gen) { sh.remove(ns); }
        w.shutdown();
        Ok(())
    }
    /// A phone's request for a shared conversation: its laptop is asked for a connection of its own (`open` on the
    /// share connection), which gets the phone's request line, then the two pass through each other until either goes.
    fn share_forward(&self, ns: &str, req: &Value, r: BufReader<tls::Reader>, mut w: tls::Writer) -> io::Result<()> {
        let refuse = |w: &mut tls::Writer, why: &str| if req["op"] == "attach" { bang(w, why) } else { reply(w, Err(why.into())) };
        let token = tls::random_secret();
        let (tx, rx) = std::sync::mpsc::channel();
        self.opens.lock().unwrap().insert(token.clone(), (ns.into(), tx));
        // one write per line: several phones' requests may go to the same connection at once
        let asked = self.shares.lock().unwrap().get(ns).map(|s| s.w.clone()).is_some_and(|mut sw| sw.write_all(format!("{}\n", json!({"open": token})).as_bytes()).is_ok());
        let got = if asked { rx.recv_timeout(OPEN_WAIT).ok() } else { None };
        self.opens.lock().unwrap().remove(&token);
        let Some((mr, mut mw)) = got else { return refuse(&mut w, "the Mac does not answer: is Relay open on it?") };
        proto::write_json(&mut mw, req)?;
        splice(r, w, mr, mw);
        Ok(())
    }
    /// A phone's list: its laptop's shared conversations too (no pid, they do not run here), and which ones they are.
    fn list_shared(&self, ns: &str, v: &mut Value) {
        let convs = self.shares.lock().unwrap().get(ns).map(|s| s.convs.clone()).unwrap_or_default();
        for c in &convs {
            let k = c["key"].as_str().unwrap_or("");
            if v["metas"].as_array().is_some_and(|m| m.iter().any(|m| m["key"] == k)) { continue; }
            let meta = Meta { key: k.into(), provider: c["provider"].as_str().unwrap_or("claude").into(), model: String::new(), effort: String::new(), tainted: false, pid: 0, account: String::new(), turns: 0, hosted: false };
            if let (Some(m), Ok(meta)) = (v["metas"].as_array_mut(), serde_json::to_value(meta)) { m.push(meta); }
            if c["title"].as_str().is_some_and(|t| !t.is_empty()) { v["titles"][k] = c["title"].clone(); }
        }
        v["shared"] = json!(convs.iter().map(|c| c["key"].clone()).collect::<Vec<_>>());
    }
    /// Look at the paired devices and sweep what belongs to the ones that are gone. Only a list that was read and parsed counts:
    /// a missing, unreadable or half-written clients.json is no revoke of every device. `said`: what was logged last.
    fn sweep_unpaired(&self, said: &mut Option<String>) {
        match clients_checked(&self.data) {
            Ok(list) => {
                *said = None;
                let known: Vec<String> = list.iter().map(|c| c.fp[..16].to_string()).collect();
                self.mirror.drop_unknown(&known);
                self.drop_unknown(&known);
            }
            Err(e) => if said.as_ref() != Some(&e) { eprintln!("relay-server: no sweep of unpaired devices: {e}"); *said = Some(e); },
        }
    }
    /// A device that is no longer paired (`revoke` runs in another process): its conversations' agents stop, and what the server
    /// keeps of them goes: their session ids, titles and open cards. What `revoke` already removed stays its business (the sealed
    /// store, the vault memberships, the push endpoint), and the working copy is the mirror's (`drop_unknown`). The device's
    /// pipeline snapshot (`work/`) is not touched: it is no agent's, and no conversation reads it.
    fn drop_unknown(&self, known: &[String]) {
        let gone = |k: &str| unpaired_key(k, known);
        let mut keys: HashSet<String> = fs::read_dir(broker::dir()).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json")).filter_map(|p| broker::load_meta(&p)).map(|m| m.key).filter(|k| gone(k)).collect();
        keys.extend(self.sids.lock().unwrap().keys().filter(|k| gone(k)).cloned());
        for key in keys {
            eprintln!("relay-server: {} stopping {key}: its device is no longer paired", stamp());
            self.forget(&key);
            self.forget_state(&key);
            if let Some((ns, _)) = key.split_once(':') { fs::remove_dir_all(self.data.join("pending").join(ns)).ok(); }
        }
    }
    /// A conversation's stream lasts as long as the conversation: once its device is revoked, it ends within seconds,
    /// not at the next connection.
    fn revoked_closes(&self, fp: &str, w: &tls::Writer) {
        let (data, fp, w) = (self.data.clone(), fp.to_string(), w.clone());
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(2));
            if w.is_closed() { return; }
            if clients_checked(&data).is_ok_and(|l| !l.iter().any(|c| c.fp == fp)) { eprintln!("relay-server: closing a revoked device's stream"); w.shutdown(); return; }
        });
    }

    fn pair(&self, fp: &str, req: &Value) -> Result<Value, String> {
        let _c = CLIENTS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut p) = pairing(&self.data) else { return Err("no pairing code open, run `relay-server pair` on the server".into()) };
        if !tls::verify_proof(&p.secret, fp, &self.fp, req["proof"].as_str().unwrap_or("")) {
            p.fails += 1;
            write_private(&self.data.join("pairing.json"), &serde_json::to_string(&p).unwrap()).ok();
            return Err("wrong pairing code".into());
        }
        fs::remove_file(self.data.join("pairing.json")).ok();
        let mut list = clients_to_change(&self.data)?;
        // the device that opened the pairing was revoked meanwhile: nothing to link to
        if p.parent.as_ref().is_some_and(|pf| !list.iter().any(|c| &c.fp == pf)) { return Err("the device this pairing was for is no longer paired".into()); }
        list.retain(|c| c.fp != fp);
        let n = device_name(&list, req["name"].as_str().unwrap_or(""), fp);
        // a vault-only device that pairs becomes a full one
        list.push(Client { name: n.clone(), fp: fp.into(), added: now(), parent: p.parent, vaults_only: false });
        save_clients(&self.data, &list).map_err(|e| e.to_string())?;
        Ok(json!({"name": n}))
    }

    /// A transcript: a session's, or one of its subagents' (`agent`). `linked`: a phone asks, see linked_session.
    fn history(&self, ns: &str, req: &Value, linked: bool) -> Result<Value, String> {
        let p = self.agent_asked(ns, req);
        let (sid, cwd) = self.session_asked(ns, req, linked)?;
        // `agent`: one of its subagents' transcripts instead (the phone's agent page)
        Ok(self.reading(ns, p, &cwd, |env| match req["agent"].as_str() {
            Some(id) => { let (items, next) = p.agent_history_to_send(env, &sid, id, req["from"].as_u64().unwrap_or(0)); json!({"items": items, "next": next}) }
            None => agent_core::history_reply(p, env, &sid, req),
        }))
    }
    /// One of the files a session names, see agent_core::files.
    fn file(&self, ns: &str, req: &Value, linked: bool) -> Result<Vec<u8>, String> {
        let p = self.agent_asked(ns, req);
        let (sid, cwd) = self.session_asked(ns, req, linked)?;
        self.reading(ns, p, &cwd, |env| agent_core::files::read_of(p, env, &sid, req["path"].as_str().unwrap_or("")))
    }
    /// The session a request names and its folder, back in the working copy when it was archived.
    fn session_asked(&self, ns: &str, req: &Value, linked: bool) -> Result<(String, String), String> {
        let (sid, cwd) = match linked {
            true => self.linked_session(ns, req)?,
            false => (req["sid"].as_str().unwrap_or("").to_string(), req["cwd"].as_str().unwrap_or("").to_string()),
        };
        self.bring_back(ns, &sid);
        Ok((sid, cwd))
    }
    /// The session a linked device may read and where: one of its own laptop's conversations, by `key` (or a `sid` one
    /// of them has, an older phone), in that laptop's working copy. Never a session or a folder only the request names:
    /// another laptop's conversations, or the server owner's own sessions elsewhere.
    fn linked_session(&self, ns: &str, req: &Value) -> Result<(String, String), String> {
        let sids = self.sids.lock().unwrap();
        let pre = format!("{ns}:");
        let sid = match req["key"].as_str() {
            Some(k) => sids.get(&format!("{pre}{k}")),
            None => sids.iter().find(|(k, s)| k.starts_with(&pre) && req["sid"].as_str() == Some(s.as_str())).map(|(_, s)| s),
        };
        let sid = sid.ok_or("no such conversation")?.clone();
        Ok((sid, self.mirror.work_of(ns).join("vault").to_string_lossy().into_owned()))
    }

    /// The title of a session here, as its first line gives it: "" when it has none, None when its transcript is not here
    /// (the vault is still locked).
    fn title_there(&self, ns: &str, p: &dyn AgentProvider, sid: &str) -> Option<String> {
        if p.id() == agent_claude::PROVIDER.id() { return self.session_find(sid).map(|f| transcript_title(&f).unwrap_or_default()).or_else(|| self.mirror.archived_title(ns, sid)); }
        let items = self.reading(ns, p, "", |env| p.history(env, sid, 0).0);
        if items.is_empty() { return None; }
        Some(items.into_iter().find_map(|e| match e { agent_core::Event::User { text, .. } => agent_core::headline(&text), _ => None }).unwrap_or_default())
    }
    /// The sessions of a device's conversations, by the app's names: a copy, so nothing waits for what is done with it.
    fn sids_of(&self, ns: &str) -> HashMap<String, String> {
        let pre = format!("{ns}:");
        self.sids.lock().unwrap().iter().filter_map(|(k, s)| k.strip_prefix(&pre).map(|k| (k.to_string(), s.clone()))).collect()
    }
    /// A title is kept in memory only: after a restart it comes from the session's transcript, once. That can take seconds, so
    /// it is read without a lock.
    fn read_titles(&self, ns: &str) {
        for (k, sid) in self.sids_of(ns) {
            let key = format!("{ns}:{k}");
            if self.titles.lock().unwrap().contains_key(&key) { continue; }
            let Some(t) = self.title_there(ns, self.agent_for(&key), &sid) else { continue };
            // one that runs has perhaps said nothing yet: only a stopped one is known to have none
            if t.is_empty() && self.watching.lock().unwrap().contains(&key) { continue; }
            self.keep_title(&key, &sid, t);
        }
    }
    /// A title read from session `sid`: not over one the conversation said meanwhile, nor when it was forgotten or has another
    /// session since.
    fn keep_title(&self, key: &str, sid: &str, title: String) {
        let sids = self.sids.lock().unwrap();
        if sids.get(key).is_some_and(|s| s == sid) { self.titles.lock().unwrap().entry(key.into()).or_insert(title); }
    }
    /// The title a conversation itself says: the first one stays, "" (its transcript had none) is none yet.
    fn say_title(&self, key: &str, title: String) {
        let mut titles = self.titles.lock().unwrap();
        let t = titles.entry(key.into()).or_default();
        if t.is_empty() { *t = title; }
    }

    /// An agent's token usage here since `since`, of this device's conversations only: those in its working copy.
    fn usage(&self, ns: &str, agent: &dyn AgentProvider, since: i64) -> Value {
        let work = self.mirror.work_of(ns);
        if agent.id() != agent_claude::PROVIDER.id() {
            let recs = self.reading(ns, agent, &work.join("vault").to_string_lossy(), |env| agent.usage(env, since));
            return json!({"records": recs.into_iter().filter(|r| r.vault).collect::<Vec<_>>()});
        }
        // Claude files a session under the folder as it resolves it (/tmp is /private/tmp on a Mac)
        let work = fs::canonicalize(&work).unwrap_or(work).to_string_lossy().into_owned();
        let recs = agent_claude::usage_log::records_under(&[self.projects()], &agent_claude::slug(&work), &agent_claude::slug(&format!("{work}/vault")), since);
        json!({"records": recs})
    }

    /// Claude Code's transcripts here, one folder per working directory: of the server's own login.
    fn projects(&self) -> PathBuf { mirror::claude_projects() }
    /// The transcripts no conversation used for a week go out of RAM, of every device whose mirror is open.
    fn archive_idle(&self) {
        for ns in self.mirror.opened() {
            let _work = diag::begin("archive", &ns);
            let live: HashSet<String> = { let on = self.watching.lock().unwrap(); self.sids.lock().unwrap().iter().filter(|(k, _)| on.contains(*k)).map(|(_, s)| s.clone()).collect() };
            let (n, bytes) = self.mirror.archive_idle(&ns, now(), &live);
            if n > 0 { eprintln!("relay-server: {} archived {n} idle transcripts ({} MB) off the RAM disk", stamp(), bytes >> 20); diag::note(&format!("archived {n} idle transcripts, {} MB", bytes >> 20)); }
        }
    }
    /// A session's transcript is about to be read: back in the working copy when it was archived.
    fn bring_back(&self, ns: &str, sid: &str) {
        match self.mirror.bring_back(ns, sid) {
            Ok(true) => eprintln!("relay-server: {} brought the archived transcript {sid} back", stamp()),
            Ok(false) => {}
            Err(e) => eprintln!("relay-server: {} the archived transcript {sid} does not come back: {e}", stamp()),
        }
    }
    /// What the server holds, for a line of the diagnostics.
    fn holding(&self) -> String {
        let n = |m: usize, what: &str| format!("{m} {what}");
        let (watched, busy, devices) = (self.watching.lock().unwrap().len(), self.busy.lock().unwrap().len(), self.attached.lock().unwrap().values().map(Vec::len).sum());
        let disk = self.mirror.free().map_or(String::new(), |(free, all)| format!(", working copy {} of {} MB free", free >> 20, all >> 20));
        format!("{}, {}, {}{disk}", n(watched, "conversations"), n(busy, "busy"), n(devices, "streams to devices"))
    }
    /// A session's transcript here, the newest when Claude Code left copies in several folders (of one login or of
    /// several, accounts.rs). None for a bad id.
    fn session_find(&self, sid: &str) -> Option<PathBuf> {
        if !sid_ok(sid) { return None; }
        self.mirror.projects().iter().flat_map(|r| fs::read_dir(r).into_iter().flatten().flatten()).map(|d| d.path().join(format!("{sid}.jsonl")))
            .filter_map(|p| Some((fs::metadata(&p).ok()?.modified().ok()?, p))).max().map(|(_, p)| p)
    }
    /// The logins here (accounts.rs), read again: the mirror links the transcripts of one that came since.
    fn logins(&self) -> Vec<accounts::Account> {
        let all = accounts::list();
        self.mirror.set_projects(all.iter().map(|a| a.path.join("projects")).collect());
        all
    }
    /// The logins here for Relay's account pick: each folder ("" the own), the address it is logged in with (how
    /// Relay matches it to an account of the laptop) and its limits, read at the same time.
    fn claude_accounts(&self) -> Value {
        let home = self.info.home.clone();
        let reads: Vec<_> = self.logins().into_iter().map(|a| {
            let home = home.clone();
            thread::spawn(move || {
                let path = a.path.to_string_lossy().into_owned();
                // a login is kept per folder as CLAUDE_CONFIG_DIR names it (the keychain item's name on a Mac): the own
                // folder by its path when the server runs with that set (Docker), else as the CLI's own
                let named = !a.dir.is_empty() || std::env::var_os("CLAUDE_CONFIG_DIR").is_some();
                let limits = agent_claude::usage_log::fetch_limits(&home, if named { &path } else { "" }).json();
                json!({"dir": a.dir, "email": agent_claude::usage_log::login_email(&home, &path), "limits": limits})
            })
        }).collect();
        let accounts = json!(reads.into_iter().filter_map(|t| t.join().ok()).collect::<Vec<_>>());
        self.note_limits(&accounts);
        json!({"accounts": accounts})
    }
    /// A file shared from the phone: into the mirrored vault under `Attachments/Shared/`, where every conversation here
    /// starts, so the agent reads it by the path in the reply. The name is cut down to what any disk takes.
    fn attach_put(&self, ns: &str, name: &str, body: &[u8]) -> Result<Value, String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let rel = format!("Attachments/Shared/{}-{}", now.as_millis(), attach_name(name));
        self.mirror.put(ns, "vault", &rel, body, now.as_secs() as i64, None)?;
        Ok(json!({"path": self.mirror.work_of(ns).join("vault").join(&rel).to_string_lossy()}))
    }

    /// Whose sessions the login here can go on with (AgentProvider::session_owner).
    fn session_owner(&self, ns: &str, req: &Value) -> Result<Option<String>, String> {
        let agent = self.agent_asked(ns, req);
        self.agent_home(ns, agent)?;
        self.reading(ns, agent, &self.info.home, |e| agent.session_owner(e))
    }
    /// The transcript of a session here, for a conversation that moves away.
    fn session_get(&self, ns: &str, req: &Value) -> Result<Vec<u8>, String> {
        let (agent, sid) = (self.agent_asked(ns, req), req["sid"].as_str().unwrap_or(""));
        if agents::kept_apart(agent) { return self.reading(ns, agent, "", |e| agent.read_session(e, sid)); }
        self.bring_back(ns, sid);
        self.session_find(sid).and_then(|p| fs::read(p).ok()).ok_or_else(|| "no such session here".into())
    }
    /// A conversation moves here: its transcript goes where its agent looks for a session started in `cwd`, and any
    /// older copy of it here goes, so a resume finds this one.
    fn session_put(&self, ns: &str, req: &Value, body: &[u8]) -> Result<Value, String> {
        let (sid, cwd) = (req["sid"].as_str().unwrap_or(""), req["cwd"].as_str().unwrap_or(""));
        if !sid_ok(sid) { return Err("bad session id".into()); }
        if !cwd.starts_with('/') || !Path::new(cwd).is_dir() { return Err(format!("folder {cwd} does not exist on {}", self.info.host)); }
        if Path::new(cwd).starts_with(self.mirror.work_of(ns)) && !self.mirror.is_open(ns) {
            return Err(self.locked());
        }
        let agent = self.agent_asked(ns, req);
        if self.agent_home(ns, agent)?.is_some() { self.reading(ns, agent, cwd, |e| agent.write_session(e, sid, body))?; }
        else {
            self.bring_back(ns, sid); // an archived copy is an older one too
            while let Some(old) = self.session_find(sid) { fs::remove_file(old).map_err(|e| e.to_string())?; }
            let to = self.projects().join(agent_claude::slug(cwd)).join(format!("{sid}.jsonl"));
            relay_remote::sync::write_atomic(&to, body, None).map_err(|e| e.to_string())?;
        }
        // a moved conversation: the phone finds and resumes it by its key (older clients send none)
        if let Some(k) = req["key"].as_str().filter(|k| !k.is_empty()) {
            let k = format!("{ns}:{k}");
            self.note_arrival(&k, agent.id());
            self.set_sid(&k, Some(sid));
            // the transcript that had no title was the one before
            let mut titles = self.titles.lock().unwrap();
            if titles.get(&k).is_some_and(|t| t.is_empty()) { titles.remove(&k); }
        }
        Ok(json!({}))
    }

    /// The host that has the card open takes the answer and applies one per card (a second gets "answered already"). The
    /// pending folder takes it for a broker without the protocol, and for a card only the folder has.
    fn answer(&self, ns: &str, pending: &Path, id: &str, decision: &Value) -> Result<Value, String> {
        let pre = format!("{ns}:");
        let owner = self.cards.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, v)| k.starts_with(&pre) && v.iter().any(|c| c.id == id)).map(|(k, _)| k.clone());
        match owner {
            Some(key) => if let Some(r) = host_cmd(&key, None, None, "answer", json!({"id": id, "decision": decision})) { return r.map(|_| json!({})); },
            // in neither: it was answered (or ended) before this request
            None if agent_core::pending::read(pending, id).is_none() => return Err("answered already".into()),
            None => {}
        }
        agent_core::pending::answer(pending, id, decision).map(|_| json!({}))
    }

    fn forget(&self, key: &str) -> Value {
        self.sup.stop_any(key);
        // the follower's last state (the agent's exit) carries the session: it must land before the session goes, or it puts it back
        let t = Instant::now();
        while self.watching.lock().unwrap().contains(key) && t.elapsed() < Duration::from_secs(3) { thread::sleep(Duration::from_millis(10)); }
        self.set_sid(key, None);
        self.forget_switch(key);
        self.titles.lock().unwrap().remove(key);
        self.cards.lock().unwrap().remove(key);
        self.busy.lock().unwrap().remove(key);
        self.tasks.lock().unwrap().remove(key);
        json!({})
    }

    /// A device follows a conversation while this lives.
    fn attach_guard(&self, key: &str, fp: &str) -> Attached<'_> {
        self.attached.lock().unwrap().entry(key.into()).or_default().push(fp.into());
        Attached { s: self, key: key.into(), fp: fp.into() }
    }
    /// Follow every running conversation (watch), also the ones from before this process.
    fn watch_all(self: &Arc<Self>) {
        for m in fs::read_dir(broker::dir()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).filter_map(|p| broker::load_meta(&p)) {
            if m.key.contains(':') { self.watch_key(&m.key); }
        }
    }
    /// Follow a conversation unless it is followed already: connected here, read on a thread of its own.
    fn watch_key(self: &Arc<Self>, key: &str) {
        if !self.watching.lock().unwrap().insert(key.into()) { return; }
        let Some(s) = broker::dial(key) else { self.watching.lock().unwrap().remove(key); return };
        let (me, key) = (self.clone(), key.to_string());
        let (ready, subscribed) = std::sync::mpsc::channel();
        thread::spawn(move || {
            // shortcut: a broker from before the numbered protocol is followed by its line protocol and `track_state`; delete both
            // (and this fallback) when no such broker can still run: brokers outlive a server update by up to GRACE_SECS
            if !me.watch_host(&key, s, ready) { if let Some(c) = broker::follow(&key, "notify") { me.watch(&key, c); } }
            me.watching.lock().unwrap().remove(&key);
        });
        // a new conversation's first line (its session) must not come before this follows it: as with the line protocol, whose backlog had it
        subscribed.recv_timeout(HANDSHAKE).ok();
    }
    /// Follow one conversation as a subscriber of its broker's host: the state it sends is what `pending` answers
    /// from, so a restarted server knows every open card at once; the lines in its events do what `watch` does with them.
    /// Reconnects with its cursor while the broker's socket accepts. False when the broker does not speak the protocol.
    /// `ready` gets a message once the host's state is here (and is dropped when this returns).
    fn watch_host(self: &Arc<Self>, key: &str, first: UnixStream, ready: std::sync::mpsc::Sender<()>) -> bool {
        // a worker's tool call or turn end from while this server was down is still to be handled (orch.rs)
        let caps: &[&str] = if relay_orch::is_worker(plain(key)) { &[rp::CAP_BACKLOG] } else { &[] };
        let mut sub = rp::Subscriber::new("notify", false, u64::from_str_radix(&agent_core::pending::new_id(), 16).unwrap_or(1)).with_caps(caps);
        let (mut conn, mut pid, mut fails) = (Some(first), 0, 0u32);
        let agent = agent_of(key);
        let mut tracker = switch::Tracker::new(agent);
        let exited = loop {
            let Some(s) = conn.take().or_else(|| { thread::sleep(Duration::from_millis(200 << fails.min(4))); broker::dial(key) }) else { break None };
            match self.host_session(key, agent, &mut sub, &mut tracker, s, &mut pid, &ready) {
                HostEnd::Old => return false,
                HostEnd::Exited(code) => break Some(code),
                HostEnd::Dropped(progressed) => fails = if progressed { 0 } else { fails + 1 },
            }
        };
        match exited {
            Some(code) => { eprintln!("relay-server: {} agent of {key} exited, code {code} (128+n: killed by signal n)", stamp()); mark_gone(key, pid); }
            None => eprintln!("relay-server: {} lost {key}'s broker without an exit line", stamp()),
        }
        self.forget_state(key);
        self.orch_exited(key);
        true
    }
    /// One connection to the host, until it ends.
    fn host_session(self: &Arc<Self>, key: &str, agent: &dyn AgentProvider, sub: &mut rp::Subscriber, tracker: &mut switch::Tracker, s: UnixStream, pid: &mut u32, ready: &std::sync::mpsc::Sender<()>) -> HostEnd {
        // the host pings every heartbeat: silence for two is a dead connection
        s.set_read_timeout(Some(Duration::from_millis(2 * rp::HEARTBEAT_MS))).ok();
        s.set_write_timeout(Some(HANDSHAKE)).ok();
        let (Ok(mut w), mut r) = (s.try_clone(), BufReader::new(s)) else { return HostEnd::Dropped(false) };
        let mut first = String::new();
        if r.read_line(&mut first).unwrap_or(0) == 0 { return HostEnd::Dropped(false); }
        // only a broker that says `p <pid> ?` takes an id line, so a numbered hello: any other would write it to its agent
        let mut p = first.trim_end().splitn(3, ' ');
        let (Some("p"), Some(id), Some("?")) = (p.next(), p.next(), p.next()) else { return HostEnd::Old };
        *pid = id.parse().unwrap_or(0);
        for f in sub.connect() { if writeln!(w, "{}", f.encode()).is_err() { return HostEnd::Dropped(false); } }
        let (mut progressed, mut backlog, mut heard) = (false, 0, true);
        for l in r.lines().map_while(Result::ok) {
            let Ok(f) = rp::Frame::decode(&l) else { continue };
            progressed = true;
            let step = sub.receive(f);
            // a host that is gone takes no reply, but its last events, the exit too, are still to be read
            for f in step.reply { heard = heard && writeln!(w, "{}", f.encode()).is_ok(); }
            if step.reconnect { break; }
            match step.update {
                Some(rp::Update::State(st)) => { backlog = st[rp::REPLAY_TO].as_u64().unwrap_or(0); self.apply_state(key, sub.epoch(), &st); ready.send(()).ok(); self.push_missed(key); }
                Some(rp::Update::Event(n, e)) => {
                    // the state first: the push for a turn's end asks whether tasks still run
                    if e["state"].is_object() { self.apply_state(key, sub.epoch(), &e["state"]); }
                    let ended = e["out"].as_str().and_then(|o| tracker.line(o)).filter(|_| n > backlog);
                    if let Some(ev) = e["out"].as_str().and_then(|o| serde_json::from_str::<Value>(o).ok()) {
                        // a question the host answered itself (the conversation's `auto`) is not in its state: nothing waits, no push
                        let open = |c: agent_core::pending::Request| self.cards.lock().unwrap_or_else(|e| e.into_inner()).get(key).is_some_and(|v| v.iter().any(|o| o.id == c.id));
                        if agent.standing(plain(key), &ev).card.is_none_or(open) { self.on_line(key, agent, &ev); }
                        self.orch_line(key, agent, &ev, ended.as_ref().is_some_and(|t| t.limited));
                    }
                    // a turn refused for the limit (not one replayed after a reconnect: its moment is long gone)
                    if let Some(end) = ended { self.turn_ended(key, end); }
                    if let Some(code) = e["exit"].as_i64() {
                        // the Mac's Stop goes to the host itself, not through `kill`; the server's own stops (a move, a replacement) are no user's
                        if e["stopped"].as_str().is_some_and(|by| !by.starts_with(CMD_DEVICE)) { self.drop_retry(key); }
                        return HostEnd::Exited(code);
                    }
                }
                None => {}
            }
        }
        // a broker that closes on the first line has not heard of the protocol
        if progressed || sub.epoch().is_some() { HostEnd::Dropped(progressed) } else { HostEnd::Old }
    }
    /// The host's state of a conversation into the maps `pending` answers from.
    fn apply_state(&self, key: &str, epoch: Option<u64>, st: &Value) {
        let cards: Vec<agent_core::pending::Request> = serde_json::from_value(st["cards"].clone()).unwrap_or_default();
        let open: Vec<String> = cards.iter().map(|c| c.id.clone()).collect();
        let mut m = self.cards.lock().unwrap_or_else(|e| e.into_inner());
        if cards.is_empty() { m.remove(key); } else { m.insert(key.into(), cards); }
        drop(m);
        let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        if st["turn"] == "running" { busy.insert(key.into()); } else { busy.remove(key); }
        drop(busy);
        // from the first state on: a session or title first said while this server was down is in it, not in any live line
        if let Some(sid) = st["sid"].as_str().filter(|s| agent_core::safe_id(s)) { self.set_sid(key, Some(sid)); }
        if let Some(t) = st["title"].as_str() { self.say_title(key, t.into()); }
        let mut tasks = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if st["tasks"].is_null() { tasks.remove(key); } else { tasks.insert(key.into(), st["tasks"].clone()); }
        drop(tasks);
        self.edit_pushed(|m| m.get_mut(key).is_some_and(|ids| { let n = ids.len(); ids.retain(|i| open.contains(i)); ids.len() != n }));
        // a host from before a protocol change goes once it is idle; one that is not is looked at again at its next state
        if let Some(e) = self.sup.stale(epoch, st) {
            let (sup, key) = (self.sup.clone(), key.to_string());
            thread::spawn(move || match sup.stop(&key, e, true) { Ok(_) => eprintln!("relay-server: {} replaced the idle host of {key} (older protocol)", stamp()), Err(e) => eprintln!("relay-server: {key}: not replaced: {e}") });
        }
    }
    /// Change the record of pushed cards and keep it on disk (written outside the lock; `f` says whether it changed anything).
    /// shortcut: two writers may land out of order, leaving a stale file: a card is then pushed once more after a restart
    fn edit_pushed(&self, f: impl FnOnce(&mut HashMap<String, Vec<String>>) -> bool) {
        let mut m = self.pushed.lock().unwrap_or_else(|e| e.into_inner());
        let changed = f(&mut m);
        m.retain(|_, ids| !ids.is_empty());
        let json = changed.then(|| serde_json::to_string(&*m).unwrap());
        drop(m);
        if let Some(j) = json { if let Err(e) = write_private(&self.data.join("pushed.json"), &j) { eprintln!("relay-server: pushed.json: {e}"); } }
    }
    /// A card the host has open that this server never pushed for: the state it got on subscribing came without the line.
    fn push_missed(&self, key: &str) {
        let open = self.cards.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned().unwrap_or_default();
        for c in open {
            let seen = self.pushed.lock().unwrap_or_else(|e| e.into_inner()).get(key).is_some_and(|ids| ids.contains(&c.id));
            if !seen { self.push_card(key, &waits(agent_of(key)), Some(&c), None); }
        }
    }
    /// What a conversation that ended leaves in memory.
    fn forget_state(&self, key: &str) {
        self.titles.lock().unwrap().remove(key);
        self.cards.lock().unwrap().remove(key);
        self.busy.lock().unwrap().remove(key);
        self.tasks.lock().unwrap().remove(key);
        self.edit_pushed(|m| m.remove(key).is_some());
    }
    /// Follow one conversation as `notify`, by its line protocol: see `watch_host`, which does the same for a broker that
    /// has the numbered one.
    fn watch(&self, key: &str, c: broker::Conn) {
        let _stdin = c.stdin;
        let (pid, agent) = (c.agent.id(), agent_of(key));
        let mut exited = false;
        for l in c.frames.lines().map_while(Result::ok) {
            let broker::Frame::Out(o) = broker::frame(&l) else {
                if let Some(code) = l.strip_prefix("x ") { eprintln!("relay-server: {} agent of {key} exited, code {code} (128+n: killed by signal n)", stamp()); exited = true; break } else { continue }
            };
            let Ok(ev) = serde_json::from_str::<Value>(&o) else { continue };
            self.track_state(key, agent, &ev);
            self.on_line(key, agent, &ev);
        }
        if !exited { eprintln!("relay-server: {} lost {key}'s broker without an exit line", stamp()); } else { mark_gone(key, pid); }
        self.forget_state(key);
    }
    /// Interrupts the turn that agent `pid` of `key` runs, before it is killed: what it wrote so far is in its transcript
    /// then. Returns once the turn ended, or after TURN_END_WAIT (the kill comes anyway).
    fn interrupt(&self, key: &str, pid: u32) {
        let busy = || self.busy.lock().unwrap_or_else(|e| e.into_inner()).contains(key);
        // shortcut: an orchestrator's queued reports go out when its turn ends, into the agent about to be killed: its turn
        // is cut off as before, until its stop can hold those back
        if !busy() || relay_orch::is_orch(plain(key)) { return; }
        let Some(m) = broker::load_meta(&broker::meta_path(key)) else { return };
        let Some(line) = agent_registry::get_or_first(Some(&m.provider)).interrupt() else { return };
        if host_cmd(key, Some(pid), None, "input", json!({"line": line})) != Some(Ok(())) { return; }
        let until = Instant::now() + broker::TURN_END_WAIT;
        while busy() && Instant::now() < until { thread::sleep(Duration::from_millis(20)); }
    }
    /// What a line of a conversation's output does here: its session (for `list`), its title, and, when the device's
    /// laptop gave an ntfy topic (in its profile), a permission card or a turn that ended while no device follows it goes
    /// there. Nothing of the conversation goes along (ntfy.sh is a public server), only that something waits.
    fn on_line(&self, key: &str, agent: &dyn AgentProvider, ev: &Value) {
        let s = agent.standing(plain(key), ev);
        if s.session.is_some() { self.set_sid(key, s.session.as_deref()); }
        // the first thing said in it names it in a phone's list
        if let Some(t) = s.title { self.say_title(key, t); }
        let what = if s.card.is_some() { waits(agent) }
            // a turn that ends with background tasks still running is not done: they wake it again when they end
            else if s.running == Some(false) && !s.interrupted && !self.tasks.lock().unwrap().contains_key(key) { format!("{} finished", agent.short_name()) } else { return };
        self.push_card(key, &what, s.card.as_ref(), s.said.as_deref());
    }
    /// The push for a card that waits or a turn that ended, and the record of it (a card is pushed once).
    fn push_card(&self, key: &str, what: &str, card: Option<&agent_core::pending::Request>, said: Option<&str>) {
        let ns = key.split_once(':').map_or("", |x| x.0);
        if let Some(c) = card { self.edit_pushed(|m| { let ids = m.entry(key.into()).or_default(); let new = !ids.contains(&c.id); if new { ids.push(c.id.clone()); } new }); }
        // a device that follows the conversation sees it already: no push to it, the others still get theirs (a laptop
        // that follows it does not silence a locked phone)
        let following = self.attached.lock().unwrap().get(key).cloned().unwrap_or_default();
        let url = fs::read_to_string(self.profile_path(ns)).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|p| p["notify"].as_str().map(String::from));
        // tapped on the phone: relay://conversation/<key>, the key without the device's namespace (no content)
        let click = format!("relay://conversation/{}", percent(plain(key)));
        let text = format!("{what} on {}", self.info.host);
        let title = self.titles.lock().unwrap().get(key).filter(|t| !t.is_empty()).cloned();
        let (data, ns, key, card, said) = (self.data.clone(), ns.to_string(), plain(key).to_string(), card.cloned(), said.map(String::from));
        push::queue(move || {
            push::notify(&data, &ns, &text, &key, card.as_ref(), title.as_deref(), said.as_deref(), &following);
            // the laptop's ntfy topic is no one device's: only while no device follows
            if let Some(url) = url.filter(|u| following.is_empty() && push::valid(u)) { notify(&url, &text, &click); }
        });
    }
    /// The permission cards a conversation has open, from the lines it passes: a request opens one (its id the one the
    /// app derives, so a device that follows the conversation later sees the same card), its answer or the end of the
    /// turn closes it. This is what `pending` answers for conversations no device
    /// follows now (a phone lists them as waiting before it opens any).
    fn track_state(&self, key: &str, agent: &dyn AgentProvider, ev: &Value) {
        let s = agent.standing(plain(key), ev);
        match s.running {
            Some(true) => { self.busy.lock().unwrap().insert(key.into()); }
            Some(false) => { self.busy.lock().unwrap().remove(key); }
            None => {}
        }
        if let Some(set) = s.tasks {
            let mut tasks = self.tasks.lock().unwrap();
            if set.is_null() { tasks.remove(key); } else { tasks.insert(key.into(), set); }
        }
        let mut cards = self.cards.lock().unwrap();
        if let Some(card) = s.card {
            let open = cards.entry(key.into()).or_default();
            if !open.iter().any(|c| c.id == card.id) { open.push(card); }
        } else if s.closing {
            if let Some(open) = cards.get_mut(key) { open.retain(|c| !agent.closes(c, ev, false)); }
        }
    }
    /// The device's conversations whose turn runs, by the app's names.
    fn busy_keys(&self, ns: &str) -> Vec<String> {
        let pre = format!("{ns}:");
        self.busy.lock().unwrap().iter().filter_map(|k| k.strip_prefix(&pre).map(String::from)).collect()
    }
    /// How many conversations work now, of every device: a turn runs, or a background task goes on after it.
    fn working(&self) -> usize {
        let mut keys = self.busy.lock().unwrap().clone();
        keys.extend(self.tasks.lock().unwrap().keys().cloned());
        keys.len()
    }
    /// The background tasks of one device's conversations, as Claude last listed them, by the app's names.
    fn running_tasks(&self, ns: &str) -> serde_json::Map<String, Value> {
        let pre = format!("{ns}:");
        self.tasks.lock().unwrap().iter().filter_map(|(k, t)| k.strip_prefix(&pre).map(|k| (k.to_string(), t.clone()))).collect()
    }
    /// The open cards of one device's conversations, keyed by the app's names (no namespace).
    fn open_cards(&self, ns: &str) -> Vec<Value> {
        let pre = format!("{ns}:");
        let cards = self.cards.lock().unwrap();
        let mut out: Vec<&agent_core::pending::Request> = cards.iter().filter(|(k, _)| k.starts_with(&pre)).flat_map(|(_, v)| v).collect();
        out.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
        out.into_iter().map(|r| serde_json::to_value(r).unwrap_or_default()).collect()
    }
    /// A conversation's session, kept in sids.json too: after a restart its broker still runs, the line is long gone. It outlives the broker: a stopped conversation resumes from it.
    fn set_sid(&self, key: &str, sid: Option<&str>) {
        let mut sids = self.sids.lock().unwrap();
        let changed = match sid { Some(s) => sids.insert(key.into(), s.into()).as_deref() != Some(s), None => sids.remove(key).is_some() };
        if changed { write_private(&self.data.join("sids.json"), &serde_json::to_string(&*sids).unwrap()).ok(); }
    }

    /// The pipeline snapshot of a laptop (work_put): its file, `{rev, work}`, rev the time of the put in ms.
    fn work_path(&self, ns: &str) -> PathBuf { self.data.join("work").join(format!("{ns}.json")) }
    fn work_put(&self, ns: &str, body: &[u8]) -> Result<Value, String> {
        let work: Value = serde_json::from_slice(body).map_err(|_| "not JSON")?;
        if !work.is_object() { return Err("not a snapshot".into()); }
        let rev = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        write_private(&self.work_path(ns), &json!({"rev": rev, "work": work}).to_string()).map_err(|e| e.to_string())?;
        Ok(json!({}))
    }
    /// `{rev, work}`; `work` left out when `rev` is the one the phone has, null before the laptop put one.
    fn work_get(&self, ns: &str, rev: u64) -> Value {
        let saved: Value = fs::read_to_string(self.work_path(ns)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
        let now = saved["rev"].as_u64().unwrap_or(0);
        if now != 0 && now == rev { json!({"rev": now}) } else { json!({"rev": now, "work": saved["work"]}) }
    }
    /// What the laptop sends about how it starts its agents here (profile_put): Claude's settings with the mirror's flags,
    /// and those of the others under `agents`.
    fn profile_path(&self, ns: &str) -> PathBuf { self.data.join("profiles").join(format!("{ns}.json")) }
    pub(crate) fn profile(&self, ns: &str) -> Option<Value> { fs::read_to_string(self.profile_path(ns)).ok().and_then(|s| serde_json::from_str(&s).ok()) }

    /// Start a conversation in the device's mirrored vault without the laptop (a phone): the command is built here with the
    /// provider's own code, the way the laptop builds it, from the laptop's last profile. `resume` goes on with a session.
    /// It runs on the agent it ran on before, a new one on `provider` (Claude Code without). No mail tools: those are answered by the laptop.
    fn start<R: Read, W: Peer>(self: &Arc<Self>, ns: &str, fp: &str, req: &Value, r: R, mut w: W) -> io::Result<()> {
        let Some(profile) = self.profile(ns) else {
            return bang(&mut w, "no way to start Claude here yet: open Relay on the laptop once while this machine is online");
        };
        let s = |k: &str| req[k].as_str().unwrap_or("");
        // voice mode's Desk (the phone's src/domain/mobile/desk.ts): it answers only from the state the phone sends with
        // each question, so it runs in a folder of its own (none of the vault's CLAUDE.md to read first), with no tools,
        // none of the user's MCP servers or settings, and not the laptop's extra arguments, whatever its profile allows
        let desk = s("key").starts_with(DESK_PREFIX);
        let known = self.known_agent(&format!("{ns}:{}", s("key")));
        let agent = agent_registry::get_or_first(if desk { None } else { known.as_deref().or(req["provider"].as_str()) });
        if agents::kept_apart(agent) { return self.start_other(ns, fp, req, agent, &profile["agents"][agent.id()], r, w); }
        let cwd = if desk { self.data.join("desk") } else { self.mirror.work_of(ns).join("vault") };
        if desk { fs::create_dir_all(&cwd)?; }
        let cwd = cwd.to_string_lossy().into_owned();
        let launch = agent_core::Launch { key: s("key"), name: s("name"), model: s("model"), effort: s("effort"), resume: Some(s("resume")).filter(|x| !x.is_empty()), fork: None, turn: None };
        // Claude in Chrome comes with its own switch, not an MCP config
        match self.from_profile(ns, &cwd, &launch, |g| if desk { g.deny.push("mcp__claude-in-chrome".into()) }) {
            Ok(req) => self.launch(ns, fp, &req, agent_claude::PROVIDER.control_init(&[]), r, w),
            Err(e) => bang(&mut w, &e),
        }
    }
    /// Claude Code's `launch` request for a conversation started here, from the laptop's last profile. `more`: what this
    /// conversation is granted besides.
    fn from_profile(&self, ns: &str, cwd: &str, launch: &agent_core::Launch, more: impl FnOnce(&mut agent_core::Grants)) -> Result<Value, String> {
        let profile = self.profile(ns).unwrap_or_default();
        let desk = launch.key.starts_with(DESK_PREFIX);
        let pending = self.data.join("pending").join(ns);
        let opts = profile["opts"].clone();
        // no mail tools: those are answered by the laptop
        // a profile put by an app from before `grants` has them in `opts` under the same keys
        let given = if profile["grants"].is_object() { &profile["grants"] } else { &profile["opts"] };
        let mut grants = agent_core::Grants { mail: false, ..serde_json::from_value(given.clone()).unwrap_or_default() };
        more(&mut grants);
        let env = agent_core::Env { home: &self.info.home, vault: cwd, path: &self.info.path, bin: &self.info.claude, pending: &pending, grants: &grants, opts: &opts };
        let mut cmd = agent_claude::PROVIDER.command(&env, launch)?;
        cmd.current_dir(cwd).env("PATH", &self.info.path);
        if desk { cmd.args(["--tools", "", "--strict-mcp-config", "--setting-sources", ""]); }
        else { cmd.args(profile["args"].as_array().into_iter().flatten().filter_map(Value::as_str)); }
        for kv in profile["env"].as_array().into_iter().flatten() { if let (Some(k), Some(v)) = (kv[0].as_str(), kv[1].as_str()) { cmd.env(k, v); } }
        // the profile says whether a spent login may be passed over: then the first free one (the server's own is "")
        let switch = serde_json::from_value::<proto::Switch>(profile["switch"].clone()).unwrap_or_default();
        let account = self.first_free("", launch.model, switch);
        let meta = Meta { key: launch.key.into(), provider: "claude".into(), model: launch.model.into(), effort: launch.effort.into(), tainted: false, pid: 0, account, turns: 0, hosted: false };
        Ok(json!({"meta": meta, "spec": Spec::of(&cmd), "switch": switch}))
    }

    /// `start` for an agent besides Claude Code, from its part of the profile: `launch` gives it this device's folder and login.
    #[allow(clippy::too_many_arguments)]
    fn start_other<R: Read, W: Peer>(self: &Arc<Self>, ns: &str, fp: &str, req: &Value, agent: &dyn AgentProvider, profile: &Value, r: R, mut w: W) -> io::Result<()> {
        let s = |k: &str| req[k].as_str().unwrap_or("");
        let bin = agents::program(agent, &self.info);
        if bin.is_empty() { return bang(&mut w, &format!("{} is not installed on {}", agent.name(), self.info.host)); }
        if !profile.is_object() { return bang(&mut w, &format!("no way to start {} here yet: switch it on in Relay on the laptop, and keep that open once while this machine is online", agent.name())); }
        let cwd = self.mirror.work_of(ns).join("vault").to_string_lossy().into_owned();
        let pending = self.data.join("pending").join(ns);
        let grants = agent_core::Grants { mail: false, machine: true, ..serde_json::from_value(profile["grants"].clone()).unwrap_or_default() };
        let env = agent_core::Env { home: &self.info.home, vault: &cwd, path: &self.info.path, bin: &bin, pending: &pending, grants: &grants, opts: &profile["opts"] };
        let launch = agent_core::Launch { key: s("key"), name: s("name"), model: s("model"), effort: s("effort"), resume: Some(s("resume")).filter(|x| !x.is_empty()), fork: None, turn: None };
        let mut cmd = match agent.command(&env, &launch) { Ok(c) => c, Err(e) => return bang(&mut w, &e) };
        cmd.current_dir(&cwd).env("PATH", &self.info.path);
        let meta = Meta { key: s("key").into(), provider: agent.id().into(), model: s("model").into(), effort: s("effort").into(), tainted: false, pid: 0, account: String::new(), turns: 0, hosted: false };
        self.launch(ns, fp, &json!({"meta": meta, "spec": Spec::of(&cmd), "switch": profile["switch"]}), agent.control_init(&[]), r, w)
    }

    /// The login the laptop picked here for a launch (accounts.rs; "" the own one) in its environment, and the transcript of a
    /// resumed conversation that ran on another login carried to it, as on the laptop. True: it is not the one asked for.
    fn on_login(&self, agent: &dyn AgentProvider, meta: &mut Meta, spec: &mut Spec, switch: proto::Switch) -> Result<bool, String> {
        let logins = self.logins();
        // a conversation this server moved to another login at its limit stays there, whatever the app still believes
        let (account, moved) = self.launch_account(&meta.key, &meta.account, switch, &logins);
        meta.account = account;
        let login = logins.iter().find(|a| a.dir == meta.account).ok_or_else(|| format!("no claude.ai login in {} on {}", meta.account, self.info.host))?;
        if let Some(k) = agent.account_env().filter(|_| !login.dir.is_empty()) { spec.env.push((k.into(), Some(login.dir.clone()))); }
        if let (Some(sid), Some(cwd)) = (agent.resumes(&spec.args), spec.cwd.as_deref()) { self.carry(agent, &logins, login, &sid, cwd)?; }
        Ok(moved)
    }
    /// What session `sid` of folder `cwd` needs of the login it ran on goes to `login`.
    pub(crate) fn carry(&self, agent: &dyn AgentProvider, logins: &[accounts::Account], login: &accounts::Account, sid: &str, cwd: &str) -> Result<(), String> {
        let dirs: Vec<Value> = logins.iter().map(|a| json!({"dir": a.path.to_string_lossy()})).collect();
        let opts = json!({"account": login.path.to_string_lossy(), "accounts": dirs});
        let cwd = fs::canonicalize(cwd).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| cwd.to_string());
        let pending = self.data.join("pending");
        let env = agent_core::Env { home: &self.info.home, vault: &cwd, path: &self.info.path, bin: &self.info.claude, pending: &pending, grants: &agent_core::NO_GRANTS, opts: &opts };
        agent.carry(&env, sid)
    }

    /// `init`: a first line for a new agent's stdin (Claude's initialize), not sent to one that already runs. `fp`: the
    /// device that asked, which gets every line from the start when it attaches.
    fn launch<R: Read, W: Peer>(self: &Arc<Self>, ns: &str, fp: &str, req: &Value, init: Option<String>, r: R, mut w: W) -> io::Result<()> {
        // a worker's process is this server's to start (orch.rs): a device that opens it does not know its tools
        let key = req["meta"]["key"].as_str().unwrap_or("");
        let up = if relay_orch::is_worker(key) { self.worker_up(ns, key, key, req["meta"]["model"].as_str().unwrap_or("")) } else { self.ensure_up(ns, fp, req, init) };
        match up { Ok(key) => attach(&key, r, w), Err(e) => bang(&mut w, &e) }
    }
    /// The conversation's agent, started when none runs; its namespaced key. `fp`: as for `launch`.
    fn ensure_up(self: &Arc<Self>, ns: &str, fp: &str, req: &Value, init: Option<String>) -> Result<String, String> {
        let parsed = serde_json::from_value::<Meta>(req["meta"].clone()).and_then(|m| Ok((m, serde_json::from_value::<Spec>(req["spec"].clone())?)));
        let (mut meta, mut spec) = match parsed { Ok(x) => x, Err(e) => return Err(format!("bad launch: {e}")) };
        meta.key = format!("{ns}:{}", meta.key);
        // what the app says about a usage limit of this conversation; absent (an app from before): off
        let switch = serde_json::from_value::<proto::Switch>(req["switch"].clone()).unwrap_or_default();
        // the server's own Claude config folder wins: the laptop's (a path there, or removed for ~/.claude) would send
        // Claude here to ~/.claude.json, outside the volume, gone with every new container
        let agent = agent_registry::get_or_first(Some(&meta.provider));
        spec.env.retain(|(k, _)| Some(k.as_str()) != agent.account_env());
        // an agent behind a bridge of Relay's own: that is this binary here, not the laptop's
        if spec.args.first().is_some_and(|a| *a == format!("--{}-bridge", agent.id())) {
            spec.program = match std::env::current_exe() { Ok(p) => p.to_string_lossy().into_owned(), Err(e) => return Err(e.to_string()) };
        }
        if let Some(sid) = agent.resumes(&spec.args) { self.bring_back(ns, &sid); }
        let apart = self.agent_home(ns, agent)?;
        let moved = match apart {
            Some(dir) => {
                meta.account = String::new();
                if let Some(k) = agent.account_env() { spec.env.push((k.into(), Some(dir.to_string_lossy().into_owned()))); }
                if !agents::sandboxed(agent, &agents::program(agent, &self.info), &self.info.path) { agent.without_sandbox(&mut spec.args); }
                false
            }
            None => self.on_login(agent, &mut meta, &mut spec, switch)?,
        };
        // git with this device's GitHub token: the credential helper and the commit identity, never the token itself
        for (k, v) in self.github.agent_env(ns) { spec.env.retain(|(x, _)| *x != k); spec.env.push((k, Some(v))); }
        if spec.cwd.as_deref().is_some_and(|d| Path::new(d).starts_with(self.mirror.work_of(ns))) && !self.mirror.is_open(ns) {
            return Err(self.locked());
        }
        if let Some(cwd) = spec.cwd.as_deref().filter(|d| !Path::new(d).is_dir()) { return Err(format!("folder {cwd} does not exist on {}", self.info.host)); }
        // its broker still runs (the app asked before it had taken the conversation back after a restart): that one
        // goes on, a second agent on the same session would write the transcript twice. Unless the app moved the
        // conversation to another login here (by hand, or auto-switch at a limit) and no turn runs: its agent is
        // stopped and a new one starts on the login asked for (launch_spec clears the socket's path)
        // only this conversation's other operations wait for it
        let op = self.sup.op(&meta.key);
        if UnixStream::connect(sock_of(&meta.key)).is_ok() {
            let running = broker::load_meta(&broker::meta_path(&meta.key));
            let busy = self.busy.lock().unwrap().contains(&meta.key);
            match running.filter(|m| replaces(m, &meta.account, busy)) {
                Some(m) => { self.sup.kill_in(&op, &meta.key, m.pid).ok(); }
                // the caller attaches for as long as the device: not under the lock
                None => return Ok(meta.key),
            }
        }
        let resume = agent.resumes(&spec.args).unwrap_or_else(|| "none".into());
        eprintln!("relay-server: {} no running agent for {}, starting one (resume {resume})", stamp(), meta.key);
        // the broker connection launch makes is dropped at once: attach takes it over with a hello of its own
        let launched = broker::launch_spec(&meta, &spec, &fp[..16]);
        if launched.is_ok() { self.note_launch(&meta, &spec, switch, moved); }
        drop(op);
        match launched {
            Ok(mut c) => {
                // followed before any device: the session line at the start goes nowhere else first
                self.watch_key(&meta.key);
                if let Some(l) = init { writeln!(c.stdin, "{l}").and_then(|_| c.stdin.flush()).ok(); }
                Ok(meta.key)
            }
            Err(e) => Err(e),
        }
    }
}

/// A conversation's key as the app has it, without its device's namespace.
fn plain(key: &str) -> &str { key.split_once(':').map_or(key, |x| x.1) }
fn waits(agent: &dyn AgentProvider) -> String { format!("{} is waiting for your answer", agent.short_name()) }
/// The agent a conversation runs on here, as its launch named it.
fn agent_of(key: &str) -> &'static dyn AgentProvider { agent_registry::get_or_first(broker::load_meta(&broker::meta_path(key)).as_ref().map(|m| m.provider.as_str())) }

/// Now, for a log line: the server's stderr has no timestamps of its own.
pub(crate) fn stamp() -> String { agent_core::usage::rfc3339(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64, false) }

/// The title in a Claude transcript: its first user message with text.
fn transcript_title(path: &Path) -> Option<String> {
    let f = fs::File::open(path).ok()?;
    BufReader::new(f).lines().map_while(Result::ok).take(2000).filter_map(|l| serde_json::from_str::<Value>(&l).ok()).find_map(|ev| agent_claude::stream::title_of(&ev))
}

struct Attached<'a> { s: &'a Server, key: String, fp: String }
impl Drop for Attached<'_> {
    fn drop(&mut self) {
        let mut a = self.s.attached.lock().unwrap();
        if let Some(fps) = a.get_mut(&self.key) {
            if let Some(i) = fps.iter().position(|f| *f == self.fp) { fps.swap_remove(i); }
            if fps.is_empty() { a.remove(&self.key); }
        }
    }
}

/// A conversation key in a URL path: letters, digits and -._~ as they are, every other byte as %XX.
pub(crate) fn percent(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// One notification to an ntfy topic, with curl (on a Mac and in the image): no HTTP client in this binary for it.
fn notify(url: &str, text: &str, click: &str) {
    let ok = cmd("curl").args(["-fsS", "-m", "10", "-H", "Title: Relay", "-H", &format!("Click: {click}"), "-d", text, url])
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
    if !ok { eprintln!("relay-server: a notification to {url} failed"); }
}

pub(crate) fn reply(w: &mut tls::Writer, res: Result<Value, String>) -> io::Result<()> {
    let v = match res { Ok(mut v) => { v["ok"] = json!(true); v } Err(e) => json!({"ok": false, "error": e}) };
    proto::write_json(w, &v)?;
    w.shutdown();
    Ok(())
}
/// A broker-protocol refusal (`! why`), what the app reads where it expected the broker's hello.
fn bang(w: &mut impl Peer, why: &str) -> io::Result<()> {
    writeln!(w, "! {}", why.replace('\n', " "))?;
    w.flush()?;
    w.shutdown();
    Ok(())
}

/// A device's running brokers: the conversations it can take back, under its own keys.
fn metas(ns: &str) -> Vec<Meta> {
    let Ok(dir) = fs::read_dir(broker::dir()) else { return vec![] };
    let pre = format!("{ns}:");
    dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).filter_map(|p| broker::load_meta(&p))
        .filter(|m| m.key.starts_with(&pre) && UnixStream::connect(sock_of(&m.key)).is_ok())
        .map(|m| Meta { key: m.key[pre.len()..].to_string(), ..m }).collect()
}
/// How often the idle transcripts are looked for.
const ARCHIVE_EVERY: Duration = Duration::from_secs(600);
/// A Claude session id: a UUID, so it is safe in a file name.
fn sid_ok(s: &str) -> bool { s.len() == 36 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-') }
fn sock_of(key: &str) -> PathBuf { broker::meta_path(key).with_extension("sock") }
/// A launch for a conversation whose agent still runs here: it replaces that agent when it asks for another login
/// (`asked`, "" the own one) and no turn runs. Attaching would send the next turn to the old login, which a switch at
/// its limit has just left: refused again.
fn replaces(running: &Meta, asked: &str, busy: bool) -> bool { running.account != asked && !busy }
/// After a crash or a restart the brokers are gone but their files are not: a socket nobody answers on, and its
/// meta, would list a dead conversation as running. Swept at start.
pub fn sweep_brokers() {
    for f in fs::read_dir(broker::dir()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")) {
        let sock = f.with_extension("sock");
        if UnixStream::connect(&sock).is_err() { fs::remove_file(&sock).ok(); fs::remove_file(&f).ok(); }
    }
}

/// The agent with this pid exited on its own: its meta says pid 0, as a stopped conversation's does, so a later stop
/// signals nothing (the OS may have given the pid to another process). Not if a newer agent already wrote its own.
fn mark_gone(key: &str, pid: u32) {
    if let Some(m) = broker::load_meta(&broker::meta_path(key)).filter(|m| m.pid == pid) { broker::save_meta(&Meta { pid: 0, ..m }); }
}

/// How long a command to a host may wait for its result.
const CMD_WAIT: Duration = Duration::from_secs(5);
/// How the server's own commands name themselves to a host.
const CMD_DEVICE: &str = "cmd-";
/// What a command meant for one epoch gets from a host of another (the host's own word for it, too).
pub(crate) const EPOCH_CHANGED: &str = "epoch changed";

/// One command to a conversation's host and its outcome. It goes over a connection of its own, passive so it keeps
/// nothing up: the follower's thread is parked in a blocking read, so reusing its subscription would need a writer lock
/// and a shared subscriber for the sake of one frame. None when the broker does not speak the numbered protocol (or,
/// with `pid`, runs another agent): the caller falls back to what it did before. With `epoch`, a host of another epoch
/// is sent nothing and answers EPOCH_CHANGED.
fn host_cmd(key: &str, pid: Option<u32>, epoch: Option<u64>, kind: &str, body: Value) -> Option<Result<(), String>> {
    let s = broker::dial(key)?;
    s.set_write_timeout(Some(HANDSHAKE)).ok();
    let deadline = Instant::now() + CMD_WAIT;
    let (Ok(mut w), mut r) = (s.try_clone(), BufReader::new(s)) else { return None };
    let line = |r: &mut BufReader<UnixStream>| {
        r.get_ref().set_read_timeout(Some(deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)))).ok();
        let mut l = String::new();
        r.read_line(&mut l).ok().filter(|n| *n > 0).map(|_| l)
    };
    // as in host_session: only a broker that says `p <pid> ?` is sent a numbered hello
    let first = line(&mut r)?;
    let mut p = first.trim_end().splitn(3, ' ');
    let (Some("p"), Some(id), Some("?")) = (p.next(), p.next(), p.next()) else { return None };
    if pid.is_some_and(|x| id != x.to_string()) { return None; }
    let mut sub = rp::Subscriber::new(format!("{CMD_DEVICE}{}", agent_core::pending::new_id()), true, u64::from_str_radix(&agent_core::pending::new_id(), 16).unwrap_or(1));
    for f in sub.connect() { writeln!(w, "{}", f.encode()).ok(); }
    let mut body = Some(body);
    while let Some(l) = line(&mut r) {
        let Ok(f) = rp::Frame::decode(l.trim_end()) else { continue };
        let step = sub.receive(f);
        for f in step.reply { writeln!(w, "{}", f.encode()).ok(); }
        if let Some((_, o)) = step.done.into_iter().next() { return Some(match o { rp::Outcome::Applied => Ok(()), rp::Outcome::Rejected(why) => Err(why) }); }
        if let (Some(rp::Update::State(_)), Some(e)) = (&step.update, epoch) { if sub.epoch() != Some(e) { return Some(Err(EPOCH_CHANGED.into())); } }
        // the command carries the epoch of the state it follows
        if let (Some(rp::Update::State(_)), Some(b)) = (step.update, body.take()) { writeln!(w, "{}", sub.command(kind, b).1.encode()).ok(); }
    }
    // no state ever came: a broker that closes on the hello has not heard of the protocol
    sub.epoch().map(|_| Err("the conversation's host did not answer".into()))
}

/// The device's end of a conversation's stream: a connection of its own, or a stream of its session (mux.rs).
pub(crate) trait Peer: Write + Clone + Send + 'static {
    fn shutdown(&self);
    /// A write that takes longer than `d` fails, where a write can wait at all.
    fn limit_writes(&self, d: Duration);
}
impl Peer for tls::Writer {
    fn shutdown(&self) { tls::Writer::shutdown(self) }
    fn limit_writes(&self, d: Duration) { self.set_write_timeout(d).ok(); }
}
impl Peer for mux::StreamWriter {
    fn shutdown(&self) { mux::StreamWriter::shutdown(self) }
    // a write waits for room in the stream's queue that long, then the stream is closed
    fn limit_writes(&self, d: Duration) { self.set_write_limit(d); }
}

/// Pass a broker's frames through, both ways, until either side goes. The broker sends its hello (`p <pid>
/// <backlog>`, then the backlog) to every new connection, so the app reads exactly what a local broker would send.
fn attach<R: Read>(key: &str, mut r: R, mut w: impl Peer) -> io::Result<()> {
    let Ok(sock) = UnixStream::connect(sock_of(key)) else { return bang(&mut w, "gone") };
    let mut from_broker = sock.try_clone()?;
    let w2 = w.clone();
    // a device that stopped reading is dropped, it gets the lines again when it comes back
    w.limit_writes(Duration::from_secs(30));
    let out = thread::spawn(move || { io::copy(&mut from_broker, &mut w).ok(); w.shutdown(); });
    // what the app writes goes to the agent's stdin, through the broker; the app gone closes our side of the socket
    let mut to_broker = sock.try_clone()?;
    io::copy(&mut r, &mut to_broker).ok();
    sock.shutdown(std::net::Shutdown::Both).ok();
    w2.shutdown();
    out.join().ok();
    Ok(())
}

/// Two TLS connections through each other, both ways, until either side goes: a phone and its laptop (share_forward).
/// What the phone sent after its request line, still in its reader's buffer, goes first.
fn splice(mut r: BufReader<tls::Reader>, w: tls::Writer, mut mr: BufReader<tls::Reader>, mut mw: tls::Writer) {
    let (mut w2, mw2) = (w.clone(), mw.clone());
    let out = thread::spawn(move || { io::copy(&mut mr, &mut w2).ok(); w2.shutdown(); mw2.shutdown(); });
    let buffered = r.buffer().to_vec();
    mw.write_all(&buffered).ok();
    r.consume(buffered.len());
    io::copy(r.get_mut(), &mut mw).ok();
    mw.shutdown();
    w.shutdown();
    out.join().ok();
}

/// The LAN address other devices reach this machine at: the source address of a route out (no packet is sent).
pub fn lan_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip().to_string())
}

/// For `relay-server pair`: open a code and the line to paste in Relay.
/// A team server's link for the invite `inv` (team::init): this machine's address as `pair_line` finds it.
pub fn team_link(data: &Path, host: Option<String>, port: Option<u16>, inv: &Value) -> io::Result<String> {
    let port = port.or_else(|| fs::read_to_string(data.join("serve.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["port"].as_u64()).map(|p| p as u16)).unwrap_or(proto::PORT);
    let host = host.or_else(lan_ip).ok_or_else(|| io::Error::other("no LAN address found, pass --host"))?;
    let s = |k: &str| inv[k].as_str().unwrap_or_default().to_string();
    Ok(relay_remote::team::Link { host, port, fp: identity(data)?.fingerprint(), invite: Some((s("invite"), s("code"))) }.format())
}
pub fn pair_line(data: &Path, host: Option<String>, port: Option<u16>) -> io::Result<String> {
    let port = port.or_else(|| fs::read_to_string(data.join("serve.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["port"].as_u64()).map(|p| p as u16)).unwrap_or(proto::PORT);
    let host = host.or_else(lan_ip).ok_or_else(|| io::Error::other("no LAN address found, pass --host"))?;
    let fp = identity(data)?.fingerprint();
    let code = open_pairing(data)?;
    Ok(proto::PairLine { host, port, fp, code, key: None, link: None, ..Default::default() }.format())
}


/// The label of relay-server's LaunchAgent, also the one the Relay app installs for "this Mac as a machine".
pub const LAUNCH_LABEL: &str = "be.laurentmeersman.relay-server";

/// A LaunchAgent that runs `args` (the program first) at login and restarts it when it stops.
pub fn launch_agent(args: &[String]) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let args: String = args.iter().map(|a| format!("<string>{}</string>", esc(a))).collect();
    format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>{LAUNCH_LABEL}</string>
  <key>ProgramArguments</key><array>{args}</array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>SoftResourceLimits</key><dict><key>NumberOfFiles</key><integer>4096</integer></dict>
  <key>StandardErrorPath</key><string>/tmp/relay-server.err</string>
</dict></plist>
"#)
}

/// The name of the scheduled task that runs relay-server at logon on Windows, the LaunchAgent's counterpart.
pub const TASK_NAME: &str = "Relay server";

/// A Task Scheduler task that runs `exe args` when `user` (`DOMAIN\user`) logs on, restarts it when it fails, never
/// stops it for a time limit or on battery, and runs one at a time. As the user, without elevation, so no window
/// and no admin rights: a GUI program (the Relay app) or relay-server.exe started by the task shows nothing.
/// `version` goes in the description, so a new Relay reads as a change. For `schtasks /Create /XML`, which wants UTF-16.
pub fn task_xml(exe: &str, args: &str, user: &str, version: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let (exe, args, user) = (esc(exe), esc(args), esc(user));
    format!(r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Relay {version}: runs Relay conversations from other computers on this one</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
    <RestartOnFailure><Interval>PT1M</Interval><Count>999</Count></RestartOnFailure>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>{args}</Arguments></Exec></Actions>
</Task>
"#)
}
/// The user a task runs as: `DOMAIN\user` from the environment, as Windows sets it at logon.
pub fn task_user() -> String {
    let v = |k: &str| std::env::var(k).unwrap_or_default();
    if v("USERDOMAIN").is_empty() { v("USERNAME") } else { format!("{}\\{}", v("USERDOMAIN"), v("USERNAME")) }
}

/// A service definition that keeps `relay-server serve` running and restarts it: a LaunchAgent on a Mac (the working
/// copy on a RAM disk), a systemd user unit on Linux, a scheduled task on Windows, with the steps to install it.
pub fn service_file() -> String {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "relay-server".into());
    if cfg!(windows) {
        let xml = task_xml(&exe, "serve", &task_user(), env!("CARGO_PKG_VERSION"));
        return format!("{xml}<!-- In PowerShell:\n     relay-server service | Out-File -Encoding Unicode relay-server.xml\n     schtasks /Create /TN \"{TASK_NAME}\" /XML relay-server.xml /F\n     schtasks /Run /TN \"{TASK_NAME}\" -->\n");
    }
    if cfg!(target_os = "macos") {
        let agent = launch_agent(&[exe, "serve".into(), "--ram-disk".into()]);
        format!("# ~/Library/LaunchAgents/{LAUNCH_LABEL}.plist, then:\n#   launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/{LAUNCH_LABEL}.plist\n\n{agent}")
    } else {
        format!("# ~/.config/systemd/user/relay-server.service, then:\n#   systemctl --user enable --now relay-server\n#   loginctl enable-linger $USER   (keeps it running without a login)\n\
[Unit]\nDescription=Relay server\nAfter=network-online.target\n\n[Service]\nExecStart={exe} serve\nRestart=always\nRestartSec=3\n\n[Install]\nWantedBy=default.target\n")
    }
}

#[cfg(test)]
mod windows_tests {
    use super::*;
    #[test]
    fn the_scheduled_task_runs_at_logon_restarts_and_never_times_out() {
        let x = task_xml(r"C:\Users\a&b\AppData\Local\Relay\relay.exe", "--relay-server serve", r"PC\a&b", "1.2.3");
        assert!(x.starts_with(r#"<?xml version="1.0" encoding="UTF-16"?>"#));
        assert!(x.contains(r"<Command>C:\Users\a&amp;b\AppData\Local\Relay\relay.exe</Command><Arguments>--relay-server serve</Arguments>"));
        assert!(x.contains(r"<LogonTrigger><Enabled>true</Enabled><UserId>PC\a&amp;b</UserId></LogonTrigger>"));
        assert!(x.contains("<RunLevel>LeastPrivilege</RunLevel>") && x.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(x.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"), "Task Scheduler stops a task after 72 hours otherwise");
        assert!(x.contains("<RestartOnFailure><Interval>PT1M</Interval><Count>999</Count></RestartOnFailure>"));
        assert!(x.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>") && x.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(x.contains("<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>") && x.contains("<Hidden>false</Hidden>"));
        assert!(x.contains("Relay 1.2.3:"), "a new version reads as a change");
    }
    #[test]
    fn the_private_folder_is_the_users_alone() {
        assert_eq!(dacl_sddl("S-1-5-21-1-2-3-1001"), "D:P(A;OICI;FA;;;S-1-5-21-1-2-3-1001)");
    }
}

#[cfg(test)]
mod launch_tests {
    use super::*;
    #[test]
    fn an_agent_that_exited_leaves_pid_0_and_stops_nothing() {
        fs::create_dir_all(broker::dir()).unwrap();
        let key = format!("test-gone-{}", std::process::id());
        let meta = |pid| Meta { key: key.clone(), provider: "claude".into(), model: String::new(), effort: String::new(), tainted: false, pid, account: String::new(), turns: 1, hosted: false };
        broker::save_meta(&meta(7));
        mark_gone(&key, 8); // an exit line of another process of the conversation: not this file
        assert_eq!(broker::load_meta(&broker::meta_path(&key)).unwrap().pid, 7);
        mark_gone(&key, 7);
        let m = broker::load_meta(&broker::meta_path(&key)).unwrap();
        assert_eq!((m.pid, m.turns), (0, 1));
        let sup = supervisor::Supervisor::default();
        assert!([7, 0].iter().all(|pid| sup.kill_in(&sup.op(&key), &key, *pid).is_err()), "nothing to signal");
        fs::remove_file(broker::meta_path(&key)).ok();
    }
    // a stand-in host on the conversation's socket: `p <pid> ?`, then a numbered host's answers; its listener serves one connection
    // and the thread gives back the command it applied
    fn fake_host(key: &str, outcome: Option<rp::Outcome>) -> thread::JoinHandle<Option<(String, Value)>> {
        let l = relay_remote::sock::UnixListener::bind(broker::meta_path(key).with_extension("sock")).unwrap();
        thread::spawn(move || {
            let (c, _) = l.accept().unwrap();
            let (mut w, r) = (c.try_clone().unwrap(), BufReader::new(c));
            writeln!(w, "p 4242 ?").unwrap();
            // a broker that does not know the protocol closes on the hello
            let Some(outcome) = outcome else { return None };
            let (mut host, mut seen) = (rp::Host::new(7, json!({"cards": []}), 8), None);
            for l in r.lines().map_while(Result::ok) {
                for f in host.receive("cmd", rp::Frame::decode(&l).unwrap(), 0, |k, b| { seen = Some((k.to_string(), b.clone())); outcome.clone() }) { writeln!(w, "{}", f.encode()).unwrap(); }
            }
            seen
        })
    }
    #[test]
    fn a_command_reaches_the_host_and_its_outcome_comes_back() {
        fs::create_dir_all(broker::dir()).unwrap();
        let key = format!("test-host-{}", std::process::id());
        let sock = broker::meta_path(&key).with_extension("sock");
        let h = fake_host(&key, Some(rp::Outcome::Applied));
        assert_eq!(host_cmd(&key, Some(4242), None, "stop", json!({})), Some(Ok(())));
        assert_eq!(h.join().unwrap(), Some(("stop".to_string(), json!({}))));
        fs::remove_file(&sock).ok();
        let h = fake_host(&key, Some(rp::Outcome::Rejected("answered already".into())));
        assert_eq!(host_cmd(&key, None, None, "answer", json!({"id": "x"})), Some(Err("answered already".into())));
        assert_eq!(h.join().unwrap(), Some(("answer".to_string(), json!({"id": "x"}))));
        // another agent than the one asked about: no command is sent
        fs::remove_file(&sock).ok();
        let h = fake_host(&key, Some(rp::Outcome::Applied));
        assert_eq!(host_cmd(&key, Some(1), None, "stop", json!({})), None);
        assert_eq!(h.join().unwrap(), None);
        // a broker without the protocol, and none at all
        fs::remove_file(&sock).ok();
        let h = fake_host(&key, None);
        assert_eq!(host_cmd(&key, Some(4242), None, "stop", json!({})), None);
        h.join().unwrap();
        fs::remove_file(&sock).ok();
        assert_eq!(host_cmd(&key, None, None, "stop", json!({})), None);
    }
    // a stop meant for one epoch does nothing to a host that runs under another, and says so; the pid is never signalled then
    #[test]
    fn a_stop_for_another_epoch_does_nothing() {
        fs::create_dir_all(broker::dir()).unwrap();
        let key = format!("test-epoch-{}", std::process::id());
        let sock = broker::meta_path(&key).with_extension("sock");
        broker::save_meta(&Meta { key: key.clone(), provider: "claude".into(), model: String::new(), effort: String::new(), tainted: false, pid: 4242, account: String::new(), turns: 0, hosted: false });
        let sup = supervisor::Supervisor::default();
        // the fake host runs under epoch 7
        let h = fake_host(&key, Some(rp::Outcome::Applied));
        assert_eq!(host_cmd(&key, Some(4242), Some(8), "stop", json!({})), Some(Err(EPOCH_CHANGED.into())));
        assert_eq!(h.join().unwrap(), None, "no command was sent");
        fs::remove_file(&sock).ok();
        let h = fake_host(&key, Some(rp::Outcome::Applied));
        assert_eq!(sup.stop(&key, 8, false), Ok(supervisor::Stopped::Gone));
        h.join().unwrap();
        assert!(broker::load_meta(&broker::meta_path(&key)).is_some(), "the conversation is still there");
        fs::remove_file(&sock).ok();
        let h = fake_host(&key, Some(rp::Outcome::Applied));
        assert_eq!(sup.stop(&key, 7, true), Ok(supervisor::Stopped::Done));
        assert_eq!(h.join().unwrap(), Some(("stop".to_string(), json!({"if_idle": true}))));
        assert!(broker::load_meta(&broker::meta_path(&key)).is_none());
        // and once it is gone, a stop for any epoch finds nothing
        assert_eq!(sup.stop(&key, 7, false), Ok(supervisor::Stopped::Gone));
        fs::remove_file(&sock).ok();
    }
    fn on(account: &str) -> Meta { Meta { key: "ns:c:k".into(), provider: "claude".into(), model: String::new(), effort: String::new(), tainted: false, pid: 7, account: account.into(), turns: 0, hosted: false } }
    // an account switch on a work machine (by hand or auto-switch at a limit) went on attaching to the agent on the
    // old login: every turn was refused again on the account it had just left
    #[test]
    fn another_login_replaces_an_idle_agent() {
        assert!(replaces(&on(""), "/Users/k/claude-cti", false));
        assert!(replaces(&on("/Users/k/claude-cti"), "", false));
        // the same login: the app taking its conversation back after a restart attaches, as before
        assert!(!replaces(&on(""), "", false));
        assert!(!replaces(&on("/Users/k/claude-cti"), "/Users/k/claude-cti", false));
        // a turn running is never cut off
        assert!(!replaces(&on(""), "/Users/k/claude-cti", true));
    }
}

#[cfg(test)]
mod sweep_tests {
    use super::*;
    #[test]
    fn only_a_conversation_of_a_device_that_is_gone_is_swept() {
        let known = vec!["0123456789abcdef".to_string()];
        assert!(unpaired_key("fedcba9876543210:c:1", &known));
        assert!(unpaired_key("fedcba9876543210:c:desk-7", &known));
        assert!(!unpaired_key("0123456789abcdef:c:1", &known), "a paired device's");
        assert!(!unpaired_key("C0123456789ABCDEF:1700000000.1", &known), "a Slack route");
        assert!(!unpaired_key("c:desk-7", &known), "a Desk key without its device");
        assert!(!unpaired_key("nocolon", &known));
        assert!(!unpaired_key("FEDCBA9876543210:c:1", &known), "not a fingerprint's shape");
        assert!(!unpaired_key("fedcba987654321g:c:1", &known));
    }
    #[test]
    fn only_a_list_that_was_read_and_parsed_counts() {
        let d = std::env::temp_dir().join(format!("relay-clients-checked-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = d.join("clients.json");
        fs::remove_file(&p).ok();
        assert!(clients_checked(&d).unwrap_err().contains("missing"));
        fs::write(&p, r#"[{"name":"a","fp":"0123456789abcdef0123","added":1"#).unwrap();
        assert!(clients_checked(&d).unwrap_err().contains("damaged"));
        fs::write(&p, "garbage").unwrap();
        assert!(clients_checked(&d).is_err());
        assert!(revoke(&d, "laptop").is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), "garbage", "a damaged list is never written over");
        fs::write(&p, "[]").unwrap();
        assert_eq!(clients_checked(&d).unwrap().len(), 0, "a genuinely empty list is an answer");
        fs::remove_dir_all(&d).ok();
    }
}

#[cfg(test)]
mod title_tests {
    use super::*;
    #[test]
    fn a_title_is_the_first_thing_said() {
        let p = std::env::temp_dir().join(format!("relay-title-{}.jsonl", std::process::id()));
        let lines = [
            json!({"type": "system", "subtype": "init"}),
            json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t", "content": "x"}]}}),
            json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": "Check  the\nportal redirect"}]}}),
            json!({"type": "user", "message": {"role": "user", "content": "later"}}),
        ];
        fs::write(&p, lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
        assert_eq!(transcript_title(&p).as_deref(), Some("Check the portal redirect"));
        assert_eq!(agent_claude::stream::title_of(&json!({"type": "user", "message": {"content": "x".repeat(100)}})).unwrap().len(), 80);
        fs::remove_file(p).ok();
    }
}

#[cfg(test)]
mod kept_title_tests {
    use super::*;
    #[test]
    fn a_title_read_late_does_not_replace_what_came_meanwhile() {
        let d = std::env::temp_dir().join(format!("relay-kept-title-{}", std::process::id()));
        let s = Server::new(&d).unwrap();
        let title = |k: &str| s.titles.lock().unwrap().get(k).cloned();
        s.set_sid("ns:a", Some("s1"));
        s.say_title("ns:a", "Said live".into());
        s.keep_title("ns:a", "s1", "Read from disk".into());
        assert_eq!(title("ns:a").as_deref(), Some("Said live"));
        // another session since, or forgotten
        s.set_sid("ns:b", Some("s2"));
        s.keep_title("ns:b", "s1", "Of the old session".into());
        s.keep_title("ns:c", "s1", "Of a forgotten one".into());
        assert_eq!((title("ns:b"), title("ns:c")), (None, None));
        // a transcript without a title is not read again, and the first thing said still names it
        s.keep_title("ns:b", "s2", String::new());
        assert_eq!(title("ns:b").as_deref(), Some(""));
        s.say_title("ns:b", "First".into());
        s.say_title("ns:b", "Second".into());
        assert_eq!(title("ns:b").as_deref(), Some("First"));
        fs::remove_dir_all(d).ok();
    }
}

#[cfg(test)]
mod task_tests {
    use super::*;
    #[test]
    fn a_turn_end_with_background_tasks_running_is_no_finish() {
        let d = std::env::temp_dir().join(format!("relay-tasks-{}", std::process::id()));
        let s = Server::new(&d).unwrap();
        let tasks = |t: Value| json!({"type": "system", "subtype": "background_tasks_changed", "tasks": t});
        s.track_state("ns:c", &agent_claude::PROVIDER, &tasks(json!([{"task_id": "b1", "task_type": "local_bash"}])));
        assert!(s.tasks.lock().unwrap().contains_key("ns:c"));
        // kept for a phone that opens the conversation later, under the app's name
        assert_eq!(s.running_tasks("ns")["c"][0]["task_id"], "b1");
        assert!(s.running_tasks("other").is_empty());
        // only an ambient one left (a socket Claude keeps open): nothing that wakes the turn again
        s.track_state("ns:c", &agent_claude::PROVIDER, &tasks(json!([{"task_id": "w1", "ambient": true}])));
        assert!(!s.tasks.lock().unwrap().contains_key("ns:c"));
        fs::remove_dir_all(d).ok();
    }
    #[test]
    fn a_tool_result_closes_only_the_card_of_its_call() {
        let d = std::env::temp_dir().join(format!("relay-cards-{}", std::process::id()));
        let s = Server::new(&d).unwrap();
        let ask = json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": {}, "tool_use_id": "t1"}});
        let result = |id: &str| json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id}]}});
        s.track_state("ns:c", &agent_claude::PROVIDER, &ask);
        // a subagent's tool result is a `user` line too
        s.track_state("ns:c", &agent_claude::PROVIDER, &result("t2"));
        assert_eq!(s.open_cards("ns").len(), 1);
        s.track_state("ns:c", &agent_claude::PROVIDER, &result("t1"));
        assert!(s.open_cards("ns").is_empty());
        s.track_state("ns:c", &agent_claude::PROVIDER, &ask);
        s.track_state("ns:c", &agent_claude::PROVIDER, &json!({"type": "result"}));
        assert!(s.open_cards("ns").is_empty());
        fs::remove_dir_all(d).ok();
    }
    // a broker from before the numbered protocol closes on a `{` first line; one from before ids takes no hello and must get none
    #[cfg(unix)]
    #[test]
    fn a_broker_without_the_numbered_protocol_is_left_to_the_line_protocol() {
        let d = std::env::temp_dir().join(format!("relay-oldbroker-{}", std::process::id()));
        let s = Arc::new(Server::new(&d).unwrap());
        for (first, hears_hello) in [("p 5 ?\n", true), ("p 5 3\n", false)] {
            let (ours, mut theirs) = UnixStream::pair().unwrap();
            let broker = thread::spawn(move || {
                theirs.write_all(first.as_bytes()).unwrap();
                let mut got = String::new();
                BufReader::new(theirs.try_clone().unwrap()).read_line(&mut got).ok(); // the old broker reads one line, then drops the connection
                got
            });
            assert!(!s.watch_host("ns:c", ours, std::sync::mpsc::channel().0));
            let got = broker.join().unwrap();
            assert_eq!(got.starts_with('{'), hears_hello, "{got:?}");
        }
        fs::remove_dir_all(d).ok();
    }
    #[test]
    fn a_linked_device_reads_only_its_own_laptops_sessions_in_its_working_copy() {
        let d = std::env::temp_dir().join(format!("relay-linked-history-{}", std::process::id()));
        let s = Server::new(&d).unwrap();
        s.set_sid("aaaaaaaaaaaaaaaa:Orchard", Some("sid-a"));
        s.set_sid("bbbbbbbbbbbbbbbb:Orchard", Some("sid-b"));
        let work = s.mirror.work_of("aaaaaaaaaaaaaaaa").join("vault").to_string_lossy().into_owned();
        // by key or by its own sid, and always in its working copy, whatever folder it names
        assert_eq!(s.linked_session("aaaaaaaaaaaaaaaa", &json!({"key": "Orchard", "cwd": "/Users/owner"})).unwrap(), ("sid-a".into(), work.clone()));
        assert_eq!(s.linked_session("aaaaaaaaaaaaaaaa", &json!({"sid": "sid-a", "cwd": "/Users/owner"})).unwrap(), ("sid-a".into(), work));
        // another laptop's session, or one only the request knows: refused, for a subagent's transcript too
        assert!(s.linked_session("aaaaaaaaaaaaaaaa", &json!({"sid": "sid-b"})).is_err());
        assert!(s.linked_session("aaaaaaaaaaaaaaaa", &json!({"key": "Nope"})).is_err());
        assert!(s.history("aaaaaaaaaaaaaaaa", &json!({"sid": "sid-b", "agent": "a1", "cwd": "/"}), true).is_err());
        assert!(s.history("aaaaaaaaaaaaaaaa", &json!({"sid": "owners-own"}), true).is_err());
        fs::remove_dir_all(d).ok();
    }
}
