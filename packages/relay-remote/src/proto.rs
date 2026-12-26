//! What the app and a relay-server say to each other once TLS is up. Every connection starts with one JSON line from
//! the app, the request. Most get one JSON line back, `{"ok":true,…}` or `{"ok":false,"error":"…"}`, and close.
//! `launch` and `attach` then carry the broker's own frames (broker.rs) both ways, untouched, until either side goes.
//!
//! Requests: `info`, `list` (the brokers that run), `kill {key,pid}`, `pending` (open permission cards), `answer
//! {id,decision}`, `history {sid,from,cwd}`, `exists {path}`, `launch {meta,spec}`, `attach {key}`, the mirror's
//! `unlock {key}`, `sync_manifest {root}`, `sync_get {root,path}` (the reply line has `len`, the bytes follow),
//! `sync_put {root,path,len,mtime,expect}` (the bytes follow the request line; `expect` the hash the file there must
//! still have, "" absent, left out by an older app: no check), `sync_put_many {root,files:[{path,len,mtime,expect}]}`
//! (the files' bytes follow one after the other, the reply has `errors` per path), `sync_delete {root,path,hash}`, `wipe`, moving
//! a conversation's `session_get {provider,sid}` (len and bytes like sync_get), `session_put {provider,sid,cwd,len}` (bytes
//! follow) and `session_owner {provider}` (the account its sessions are tied to),
//! `attach_put {name,len}` (a file the phone shares; the bytes follow, the reply has the `path` to read it at),
//! `update {version,sha256,len}` (relay-server's binary follows, the server goes on in it after the reply),
//! GitHub there (github.rs on the server): `github_status`, `github_login_start` (a device flow: the code to type),
//! `github_login_poll`, `github_logout`, and its repos: `repos`, `repo_ensure {repo}` (an `owner/repo` on GitHub,
//! cloned when it is not there yet), `repo_push {name}`, `repo_snapshot {name,branch}` (the work there as one commit on
//! `relay/…`, pushed), and from a device that is not paired yet only `pair {name,proof}`.
//! A laptop's conversations shared with its phone (share.rs): `share {convs}` stays open and gets `{"open":token}` lines,
//! each answered with a new connection `share_open {token}` that the server joins to the phone's request; such a request
//! (`attach`, `kill`, `history {key}`) is answered with `{"challenge"}` first, then takes only signed lines.
//! Shared vaults (docs/workspaces.md), ciphertext only: `vault_create {name}`, `vault_info {vault}`,
//! `vault_invite {vault,role,wrapped}`, `vault_invite_revoke {vault,invite}`, `vault_join {vault,invite,name,proof}` (also
//! from a device that is not paired, which then becomes a vault-only client), `vault_remove {vault,fp}`, `vault_manifest
//! {vault}`, `vault_get {vault,name}` (len, etag and bytes like sync_get), `vault_put {vault,name,len,expect}` (the record
//! follows; `expect` the etag the record there must still have, "" absent), `vault_put_many {vault,files:[{name,len,
//! expect}]}` (the records follow, the reply has `etags` and `errors` per name) and `vault_delete {vault,name,expect}`.
//! A vault-only client may send only these (no `info`), a linked device none of them.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, BufRead, Read, Write};

/// The port a relay-server listens on unless told otherwise.
pub const PORT: u16 = 47800;
/// Bumped when a request changes shape; the app refuses a server that speaks another one.
pub const PROTO: u32 = 3;
/// A request line is small; a line this long is refused before it fills memory. A launch carries the whole command
/// (Claude's MCP config included), which stays well under this.
pub const MAX_LINE: u64 = 1 << 20;

/// What a server tells the app about itself, so the app can build commands for that machine: its paths, its login
/// PATH, where its `claude` is and its pending folder.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub host: String,
    pub os: String,
    pub version: String,
    pub proto: u32,
    pub home: String,
    pub path: String,
    pub claude: String,
    pub pending: String,
    /// The device's mirror working copy (`<work>/<root>`), whether its key is there, and whether it is on a RAM disk.
    #[serde(default)]
    pub work: String,
    #[serde(default)]
    pub mirror_open: bool,
    #[serde(default)]
    pub in_ram: bool,
    /// The CPU (`x86_64`, `aarch64`), and whether the server takes an `update` (not Relay on a Mac).
    #[serde(default)]
    pub arch: String,
    #[serde(default)]
    pub update: bool,
    /// Where its repos are cloned; empty for a server from before GitHub there.
    #[serde(default)]
    pub repos: String,
    /// Claude Code's version there (`claude --version`); empty when it does not run, or a server from before. Where
    /// `update` is true it also takes `claude_update`.
    #[serde(default)]
    pub claude_version: String,
    /// The server moves a conversation to another claude.ai login itself when its turn hits a usage limit (and waits
    /// for the reset when none is free), given the [`Switch`] of its launch: the app then neither moves it nor retries.
    #[serde(default)]
    pub account_switch: bool,
    /// The server is the Relay app on a Mac, which `update_release` updates itself (`update` stays false there).
    #[serde(default)]
    pub app_update: bool,
    /// The other agents that run there, by provider id; empty for a server from before it ran any but Claude Code.
    #[serde(default)]
    pub agents: std::collections::BTreeMap<String, AgentInfo>,
}
/// An agent on a server: its program, its version ("" when it does not run), whether the server's own login is there, and
/// whether its sandbox works there (without it, it asks before what it runs). `starts`: a phone can start it there now, from
/// the laptop's profile, which also says the `models` and `efforts` to pick from.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct AgentInfo { pub bin: String, pub version: String, pub signed_in: bool, pub sandbox: bool, pub starts: bool, pub models: Vec<agent_core::Choice>, pub efforts: Vec<agent_core::Choice> }

/// What the app says per conversation about limit handling on a server (`launch`, and the profile for a conversation a
/// phone starts): Settings › Agents' auto-switch and auto-retry as the conversation's pin resolves them. Absent (an app
/// from before): both off.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Switch { pub auto: bool, pub retry: bool }

/// GitHub on a server for one device. `state`: `off` (no token), `pending` (a device flow waits for the user),
/// `on`, `locked` (a token, but the mirror's key is not there yet), `expired`, `denied` or `error` (with `error`).
/// `since` is the day the token came (YYYY-MM-DD); `name` and `email` what the server's commits say.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Github { pub state: String, pub login: String, pub since: String, pub name: String, pub email: String, pub error: String }

/// A device flow under way: type `user_code` at `verification_uri`; it expires after `expires_in` s, ask every `interval` s.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct DeviceCode { pub user_code: String, pub verification_uri: String, pub expires_in: u64, pub interval: u64 }

/// One repo there: its folder `name` under the repos folder, `repo` the `owner/repo` of its origin, the branch checked
/// out, whether there is work not committed, and how many commits its upstream lacks.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct RepoStatus { pub name: String, pub path: String, pub repo: String, pub branch: String, pub dirty: bool, pub unpushed: u32 }

/// A snapshot pushed: the branch on GitHub and its commit.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Snapshot { pub branch: String, pub commit: String }

/// One JSON line, at most `max` bytes. EOF before any byte is an error too: a request or an answer always comes.
pub fn read_json<R: BufRead>(r: &mut R, max: u64) -> io::Result<Value> {
    let mut s = String::new();
    let n = r.by_ref().take(max).read_line(&mut s)?;
    if n == 0 { return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "connection closed")); }
    if !s.ends_with('\n') { return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long")); }
    serde_json::from_str(&s).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}
pub fn write_json<W: Write>(w: &mut W, v: &Value) -> io::Result<()> {
    // in one write: piece by piece, a server that answers and closes at once could lose the end of its answer
    w.write_all(format!("{v}\n").as_bytes())?;
    w.flush()
}

/// A reply can be big (a manifest of a few thousand files); still bounded.
pub const MAX_REPLY: u64 = 64 << 20;
/// A Claude session's transcript, moved with its conversation: long sessions run to tens of MB.
pub const MAX_SESSION: u64 = 512 << 20;
/// relay-server's binary in an `update`.
pub const MAX_BINARY: u64 = 128 << 20;
/// Exactly `len` raw bytes after a JSON line: a file in `sync_get` and `sync_put`.
pub fn read_body<R: BufRead>(r: &mut R, len: u64, max: u64) -> io::Result<Vec<u8>> {
    if len > max { return Err(io::Error::new(io::ErrorKind::InvalidData, "file too big")); }
    let mut v = vec![0; len as usize];
    r.read_exact(&mut v)?;
    Ok(v)
}

/// Every link Relay hands around to join a server (a pairing line, a workspace invite, a team server's link) is
/// `relay://join?server=<host>:<port>&<params>`: `join` as the link's host is what a `relay://` link opened from
/// outside (a mail, a browser) is told apart by, like `ask` or `ticket`. A custom scheme goes to the app and never over
/// the network, so the secrets in the query are as private as in a fragment. Returns the address (IPv6 in brackets,
/// also when a browser escaped them) and the other params in order.
pub fn join_parts(s: &str) -> Option<(String, Vec<&str>)> {
    let q = s.trim().strip_prefix("relay://join?")?;
    let (mut server, mut rest) = (None, vec![]);
    for kv in q.split('&') {
        match kv.strip_prefix("server=") {
            Some(v) if server.is_none() => server = Some(v.replace("%5B", "[").replace("%5b", "[").replace("%5D", "]").replace("%5d", "]").replace("%3A", ":").replace("%3a", ":")),
            _ => rest.push(kv),
        }
    }
    Some((server?, rest))
}
/// The join link to `host`:`port` with `params` (each `&name=value`, or `&flag`).
pub fn join_link(host: &str, port: u16, params: &str) -> String { format!("relay://join?server={}{params}", addr(host, port)) }

/// The line `relay-server pair` prints: where the server is, the fingerprint of its certificate and the one-time code.
/// `relay://join?server=192.168.1.2:47800&fp=<64 hex>&code=<32 hex>`. A line Relay makes for a phone (pair_device) also carries the
/// key to the laptop's mirror there, `&key=<64 hex>`, so the phone can open it while the laptop is closed, and a secret
/// only the laptop and the phone know, `&link=<64 hex>`, with which the phone proves its signing key to the laptop
/// (share.rs). The server never sees `link`. An invite to a shared vault (docs/workspaces.md) carries the vault,
/// the invite and the secret that unwraps the vault key, `&vault=<16 hex>&invite=<16 hex>&secret=<64 hex>`; the server
/// never sees `secret` either. From key rotation on it also carries the vault creator's identity and the member list's
/// head at invite time, `&creator=<64 hex>&head=<64 hex>` (members.rs): the joiner checks the list the server gives.
/// A phone's line also lists the machine's other addresses, one `&also=<host>` each (`alts`, IPv6 without brackets),
/// so the phone can pair from whichever network it is on; a phone from before them ignores the key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PairLine {
    pub host: String, pub port: u16, pub fp: String, pub code: String, pub key: Option<String>, pub link: Option<String>,
    pub vault: Option<String>, pub invite: Option<String>, pub secret: Option<String>, pub creator: Option<String>, pub head: Option<String>,
    pub alts: Vec<String>,
}
impl PairLine {
    pub fn parse(s: &str) -> Option<PairLine> {
        let (addr, params) = join_parts(s)?;
        let (host, port) = addr.rsplit_once(':')?;
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let mut alts = vec![];
        let hex = |v: &str, n: usize| v.len() == n && v.chars().all(|c| c.is_ascii_hexdigit());
        let (mut fp, mut code, mut key, mut link, mut vault, mut invite, mut secret) = (None, None, None, None, None, None, None);
        let (mut creator, mut head) = (None, None);
        for kv in params {
            match kv.split_once('=') {
                Some(("fp", v)) if hex(v, 64) => fp = Some(v.to_lowercase()),
                Some(("code", v)) if hex(v, 32) => code = Some(v.to_lowercase()),
                Some(("key", v)) if hex(v, 64) => key = Some(v.to_lowercase()),
                Some(("link", v)) if hex(v, 64) => link = Some(v.to_lowercase()),
                Some(("vault", v)) if hex(v, 16) => vault = Some(v.to_lowercase()),
                Some(("invite", v)) if hex(v, 16) => invite = Some(v.to_lowercase()),
                Some(("secret", v)) if hex(v, 64) => secret = Some(v.to_lowercase()),
                Some(("creator", v)) if hex(v, 64) => creator = Some(v.to_lowercase()),
                Some(("head", v)) if hex(v, 64) => head = Some(v.to_lowercase()),
                Some(("also", v)) if valid_host(v) => alts.push(v.to_string()),
                _ => {}
            }
        }
        valid_host(host).then_some(())?;
        Some(PairLine { host: host.into(), port: port.parse().ok()?, fp: fp?, code: code?, key, link, vault, invite, secret, creator, head, alts })
    }
    pub fn format(&self) -> String {
        let opt = |name: &str, v: &Option<String>| v.as_ref().map(|v| format!("&{name}={v}")).unwrap_or_default();
        let (key, link) = (opt("key", &self.key), opt("link", &self.link));
        let (vault, invite, secret) = (opt("vault", &self.vault), opt("invite", &self.invite), opt("secret", &self.secret));
        let (creator, head) = (opt("creator", &self.creator), opt("head", &self.head));
        let also: String = self.alts.iter().map(|a| format!("&also={a}")).collect();
        join_link(&self.host, self.port, &format!("&fp={}&code={}{key}{link}{vault}{invite}{secret}{creator}{head}{also}", self.fp, self.code))
    }
    /// A line with a vault, an invite and its secret: an invite to a shared vault, not a pairing.
    pub fn is_invite(&self) -> bool { self.vault.is_some() && self.invite.is_some() && self.secret.is_some() }
    /// "host:port" for a TCP connect, IPv6 in brackets.
    pub fn addr(&self) -> String { addr(&self.host, self.port) }
    /// `host` first, then the alternatives: the order a client tries them in.
    pub fn hosts(&self) -> Vec<String> { std::iter::once(self.host.clone()).chain(self.alts.iter().cloned()).collect() }
}
/// An address as a pairing line carries it: letters, digits and ".-:" up to 253 characters (an IPv6 address has its colons).
pub fn valid_host(h: &str) -> bool { !h.is_empty() && h.len() <= 253 && h.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c)) }
pub fn addr(host: &str, port: u16) -> String { if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pair_line_round_trip() {
        let fp = "a".repeat(64);
        let code = "0123456789abcdef0123456789ABCDEF";
        let l = PairLine::parse(&format!("  relay://join?server=192.168.1.2:47800&fp={fp}&code={code}\n")).unwrap();
        assert_eq!((l.host.as_str(), l.port, l.code.as_str()), ("192.168.1.2", 47800, "0123456789abcdef0123456789abcdef"));
        assert_eq!(PairLine::parse(&l.format()), Some(l.clone()));
        let v6 = PairLine { host: "fe80::1".into(), ..l.clone() };
        assert_eq!(PairLine::parse(&v6.format()), Some(v6.clone()));
        assert_eq!(v6.addr(), "[fe80::1]:47800");
        let phone = PairLine { key: Some("b".repeat(64)), link: Some("c".repeat(64)), ..l.clone() };
        assert_eq!(PairLine::parse(&phone.format()), Some(phone.clone()));
        assert_eq!(PairLine::parse(&format!("{}&key=short", l.format())).unwrap().key, None);
        let many = PairLine { alts: vec!["100.84.12.7".into(), "fe80::2".into()], ..phone.clone() };
        assert_eq!(PairLine::parse(&many.format()), Some(many.clone()));
        assert_eq!(many.hosts(), ["192.168.1.2", "100.84.12.7", "fe80::2"]);
        assert_eq!(PairLine::parse(&format!("{}&also=bad host&also=", l.format())).unwrap().alts, Vec::<String>::new());
        assert!(!l.is_invite() && !phone.is_invite());
        let inv = PairLine { vault: Some("0123456789abcdef".into()), invite: Some("fedcba9876543210".into()), secret: Some("d".repeat(64)), ..l.clone() };
        assert_eq!(PairLine::parse(&inv.format()), Some(inv.clone()));
        assert!(inv.is_invite());
        assert_eq!(PairLine::parse(&format!("{}&vault=0123456789ABCDEF&invite=short&secret={}", l.format(), "e".repeat(64))).map(|x| (x.is_invite(), x.vault, x.invite)),
                   Some((false, Some("0123456789abcdef".into()), None)));
        assert_eq!(PairLine::parse(&format!("relay://join?server=%5Bfe80::1%5D:47800&fp={fp}&code={code}")).unwrap().host, "fe80::1");
        for bad in ["relay://join?server=h:1&fp=abc&code=0123456789abcdef0123456789abcdef", "http://join?server=h:1&fp=&code=", &format!("relay://join?server=h x:1&fp={fp}&code={code}"),
                    &format!("relay://join?server=h:99999&fp={fp}&code={code}"), &format!("relay://join?server=h:1&fp={fp}"),
                    &format!("relay://h:1#fp={fp}&code={code}"), &format!("relay://join?fp={fp}&code={code}")] {
            assert!(PairLine::parse(bad).is_none(), "{bad}");
        }
    }
    #[test]
    fn json_lines_are_bounded() {
        let mut ok = io::Cursor::new(b"{\"op\":\"info\"}\n".to_vec());
        assert_eq!(read_json(&mut ok, 100).unwrap()["op"], "info");
        let mut long = io::Cursor::new(format!("{{\"x\":\"{}\"}}\n", "y".repeat(200)).into_bytes());
        assert!(read_json(&mut long, 100).is_err());
        assert!(read_json(&mut io::Cursor::new(vec![]), 100).is_err());
    }
}
