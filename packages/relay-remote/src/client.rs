//! The app's side of a work machine: pairing once, then one TLS connection per request (proto.rs). Each call opens
//! its own connection, so a server that hangs costs that call its timeout and nothing else; on a LAN a handshake is
//! a few milliseconds.

use crate::broker::{self, Conn, Meta, Spec, Stop};
use crate::mux;
use crate::proto::{self, DeviceCode, Github, Info, PairLine, RepoStatus, Snapshot, Switch, MAX_REPLY, MAX_SESSION, PROTO};
use crate::share;
use crate::sync::{self, Manifest};
use crate::tls::{self, Identity};
use crate::vault::{self, Keys, SealedRemote};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Connecting and the handshake; a work machine is in the LAN, so this is generous.
const CONNECT: Duration = Duration::from_secs(4);
/// A try at one of several addresses; the last one keeps CONNECT, and a single address is never shortened.
const FIRST: Duration = Duration::from_millis(1500);
/// The address that worked last for each server (by fingerprint), tried first next time. In memory only: the server
/// is pinned by its certificate, not by where it was reached, so a stale entry costs one failed try.
static LAST_GOOD: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
/// The address that last connected to the server with this fingerprint ("host:port").
pub fn last_good(fp: &str) -> Option<String> { LAST_GOOD.lock().unwrap().get(&fp.to_lowercase()).cloned() }

/// A request's answer.
const ANSWER: Duration = Duration::from_secs(10);
/// On top of it for a transcript: a long conversation with pictures is 20 MB, half a minute on a phone's connection.
const TRANSCRIPT: Duration = Duration::from_secs(60);

/// A paired machine: where it is and the certificate it must show. `link`: a phone's secret from the laptop's QR, to
/// sign what it sends to the laptop's shared conversations (share.rs); without one a phone cannot reach them.
#[derive(Clone)]
pub struct Client { pub addr: String, alts: Vec<String>, pub fp: String, id: Identity, link: Option<String> }

/// Join a shared vault with an invite link (docs/workspaces.md): connect pinned to the link's server with this
/// device's identity, prove the link's code, and unwrap the vault key the server kept for the invite with the link's
/// secret, which never went to the server. Returns the line, the vault and the role, and the keys.
pub fn vault_join(line: &str, id: &Identity, name: &str) -> Result<(PairLine, Joined, Keys), String> {
    let l = PairLine::parse(line).filter(PairLine::is_invite).ok_or("not an invite link (relay://join?server=host:port&fp=…&vault=…&invite=…&secret=…)")?;
    let (vault, invite, secret) = (l.vault.clone().unwrap_or_default(), l.invite.clone().unwrap_or_default(), l.secret.clone().unwrap_or_default());
    let c = Client::with_hosts(&l.hosts(), l.port, &l.fp, id.clone());
    let proof = tls::proof(&l.code, &id.fingerprint(), &l.fp);
    let v = c.call(json!({"op": "vault_join", "vault": vault, "invite": invite, "name": name, "proof": proof}))?;
    let r: VaultRef = field(v.clone(), "vault")?;
    if r.id != vault { return Err("the server answered for another vault".into()); }
    let mut key = vault::unwrap(v["wrapped"].as_str().unwrap_or_default(), &secret, &vault)?;
    // the member list is checked from the creator the link names, up to the head it named; until an admin adds this
    // Mac, it proves its keys with the link's secret
    (key.creator, key.expect, key.joined) = (l.creator.clone(), l.head.clone(), Some(secret.clone()));
    Ok((l, Joined { id: r.id, name: r.name, role: v["role"].as_str().unwrap_or_default().into() }, key))
}

/// A shared vault: its id (16 hex) and name.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct VaultRef { pub id: String, pub name: String }
/// A shared vault in full: its members and, for an admin, the invites still open.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
/// On a team server (docs/workspaces.md, Teams) also `team`, `nohistory` and its members by email (`accounts`).
pub struct VaultInfo { pub id: String, pub name: String, pub role: String, pub members: Vec<Member>, pub invites: Vec<Invite>,
    pub team: bool, pub nohistory: bool, pub accounts: Vec<Account> }
/// A member of a team workspace: its account's email and its role there.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Account { pub email: String, pub role: String }
/// A device in a shared vault: its name, its certificate's fingerprint, its role and when it was added (unix seconds).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Member { pub name: String, pub fp: String, pub role: String, pub added: u64 }
/// An open invite: the role it gives and when it expires (unix seconds).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Invite { pub id: String, pub role: String, pub expires: u64 }
/// The vault an invite joined, and the role it gave.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Joined { pub id: String, pub name: String, pub role: String }

/// Pair with the line `relay-server pair` printed: connect, check the server's certificate against the line, prove
/// the code. Returns the line and what the server says about itself, for the settings.
pub fn pair(line: &str, id: &Identity, name: &str) -> Result<(PairLine, Info), String> {
    let l = PairLine::parse(line).ok_or("not a pairing line (relay://join?server=host:port&fp=…&code=…)")?;
    // an invite would burn one of the owner's pairing tries and answer with a meaningless error
    if l.is_invite() { return Err("this is an invite to a shared vault: use Join with a link under Settings › General › Shared vaults".into()); }
    let c = Client::with_hosts(&l.hosts(), l.port, &l.fp, id.clone());
    let proof = tls::proof(&l.code, &id.fingerprint(), &l.fp);
    c.call(json!({"op": "pair", "name": name, "proof": proof}))?;
    let info = c.info()?;
    Ok((l, info))
}

/// A request's connection as its caller watches it: the bytes that went over it either way, and the end of it.
#[derive(Default)]
struct Line { bytes: AtomicU64, w: Mutex<(bool, Option<tls::Writer>)> }
impl Line {
    fn moved(&self, n: usize) { self.bytes.fetch_add(n as u64, Ordering::Relaxed); }
    /// Connected; false when the caller gave up meanwhile.
    fn up(&self, w: &tls::Writer) -> bool {
        let mut g = self.w.lock().unwrap();
        if g.0 { w.shutdown(); } else { g.1 = Some(w.clone()); }
        !g.0
    }
    fn give_up(&self) { let mut g = self.w.lock().unwrap(); g.0 = true; if let Some(w) = g.1.take() { w.shutdown(); } }
}
struct Moving(tls::Reader, Arc<Line>);
impl Read for Moving { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { let n = self.0.read(b)?; self.1.moved(n); Ok(n) } }

/// What `update_release` did: the server goes to this version, or so many conversations work there and it waits for `force`.
#[derive(Debug, PartialEq)]
pub enum Updating { To(String), Busy(u64) }

impl Client {
    pub fn new(host: &str, port: u16, fp: &str, id: Identity) -> Client { Client { addr: proto::addr(host, port), alts: vec![], fp: fp.to_lowercase(), id, link: None } }
    /// A server with several addresses, one port: `hosts` in order (the first is `addr`), the one that worked last first.
    pub fn with_hosts(hosts: &[String], port: u16, fp: &str, id: Identity) -> Client {
        let mut c = Client::new(hosts.first().map_or("", String::as_str), port, fp, id);
        c.alts = hosts.iter().skip(1).map(|h| proto::addr(h, port)).collect();
        c
    }
    pub fn with_link(self, link: Option<String>) -> Client { Client { link, ..self } }

    /// A request answered by the laptop of a shared conversation starts with its challenge instead of the answer:
    /// the request again, signed for that challenge (share.rs), and what signs this connection's next lines.
    fn sign(&self, challenge: &str, req: &Value, w: &mut tls::Writer) -> Result<share::Signer, String> {
        let link = self.link.as_deref().ok_or("this phone cannot reach the Mac's conversations yet: pair it again from the Mac (Settings › Machines › Add phone)")?;
        let mut s = share::Signer::new(&self.id, link, challenge, req["key"].as_str().unwrap_or(""))?;
        proto::write_json(w, &s.envelope(&req.to_string())).map_err(|e| e.to_string())?;
        Ok(s)
    }

    fn open(&self) -> Result<(BufReader<tls::Reader>, tls::Writer), String> {
        let mut order: Vec<&String> = std::iter::once(&self.addr).chain(&self.alts).collect();
        let good = last_good(&self.fp);
        if let Some(i) = order.iter().position(|a| Some(a.as_str()) == good.as_deref()) { order[..=i].rotate_right(1); }
        let mut errs = vec![];
        for (i, a) in order.iter().enumerate() {
            match tls::connect(a, &self.id, &self.fp, if i + 1 < order.len() { FIRST } else { CONNECT }) {
                Ok(d) => {
                    LAST_GOOD.lock().unwrap().insert(self.fp.clone(), a.to_string());
                    let (r, w) = d.split();
                    return Ok((BufReader::new(r), w));
                }
                Err(e) => errs.push(format!("{a}: {e}")),
            }
        }
        Err(errs.join("; "))
    }

    /// One request and its answer, given up when nothing moved for ANSWER. The work runs on its own thread so a hung
    /// server never holds the caller longer than that.
    pub fn call(&self, req: Value) -> Result<Value, String> { self.call_bin(req, None, None, Duration::ZERO).map(|(v, _)| v) }
    /// The same with raw bytes: `body` sent after the request line (`sync_put`), or the reply's `len` bytes read after
    /// its line, at most `want_body` (`sync_get`). The wait is for a connection that stands still, however long a big
    /// file takes over a slow link; giving up closes the connection. `longer`: on top of the usual wait, for a request
    /// that is slow there.
    fn call_bin(&self, req: Value, body: Option<Vec<u8>>, want_body: Option<u64>, longer: Duration) -> Result<(Value, Vec<u8>), String> {
        let wait = ANSWER + CONNECT + FIRST * self.alts.len() as u32 + longer + Duration::from_secs(body.as_ref().map_or(0, |b| b.len() as u64 >> 20));
        self.exchange(req, body, want_body, wait)
    }
    fn exchange(&self, req: Value, body: Option<Vec<u8>>, want_body: Option<u64>, wait: Duration) -> Result<(Value, Vec<u8>), String> {
        let (tx, rx) = mpsc::channel();
        let me = self.clone();
        let line = Arc::new(Line::default());
        let on = line.clone();
        std::thread::spawn(move || {
            let res = (|| {
                let (r, mut w) = me.open()?;
                // nothing was read yet: the buffer is empty
                let mut r = BufReader::new(Moving(r.into_inner(), on.clone()));
                if !on.up(&w) { return Err("given up".into()); }
                // TLS 1.3: a server that refuses this device may only say so after the handshake ended here, so the
                // first write can fail on the closed socket; its alert, still to read, is the reason
                if let Err(e) = proto::write_json(&mut w, &req) {
                    let alert = proto::read_json(&mut r, MAX_REPLY).err().map(|e| e.to_string()).filter(|e| e.contains("alert"));
                    return Err(alert.unwrap_or_else(|| e.to_string()));
                }
                let sent = body.iter().flat_map(|b| b.chunks(64 << 10)).try_for_each(|c| { std::io::Write::write_all(&mut w, c)?; on.moved(c.len()); Ok::<(), std::io::Error>(()) });
                let got = proto::read_json(&mut r, MAX_REPLY).map_err(|e| e.to_string());
                // a server that refuses closes before it has all of the body: why is still there to read
                let mut v = match sent { Ok(()) => got?, Err(e) => got.ok().filter(|v| v["ok"] == false).ok_or(e.to_string())? };
                if let Some(ch) = v["challenge"].as_str() {
                    me.sign(ch, &req, &mut w)?;
                    v = proto::read_json(&mut r, MAX_REPLY).map_err(|e| e.to_string())?;
                }
                let data = match want_body { Some(max) if v["ok"] == true => proto::read_body(&mut r, v["len"].as_u64().unwrap_or(0), max).map_err(|e| e.to_string())?, _ => vec![] };
                w.shutdown();
                Ok::<(Value, Vec<u8>), String>((v, data))
            })();
            tx.send(res).ok();
        });
        let mut seen = 0;
        let (v, data) = loop {
            match rx.recv_timeout(wait) {
                Ok(r) => break r?,
                Err(e) => {
                    let n = line.bytes.load(Ordering::Relaxed);
                    if e == mpsc::RecvTimeoutError::Disconnected || n == seen { line.give_up(); return Err(format!("{}: no answer", self.addr)); }
                    seen = n;
                }
            }
        };
        if v["ok"] == true { Ok((v, data)) } else { Err(v["error"].as_str().unwrap_or("refused").to_string()) }
    }

    // ---------- the mirror (relay-server mirror.rs): this device's copies there, sealed with a key only it holds
    /// The first unlock of a big mirror converts or unpacks thousands of files there: it may take a minute.
    pub fn unlock(&self, key_hex: &str) -> Result<(), String> {
        self.call_bin(json!({"op": "unlock", "key": key_hex}), None, None, Duration::from_secs(120)).map(|_| ())
    }
    /// Open a pairing for a device linked to this one (a phone): the code, for a line with the address that device
    /// reaches the server at. It works once, for 10 minutes; the device then shares this one's conversations.
    pub fn pair_device(&self) -> Result<String, String> {
        Ok(self.call(json!({"op": "pair_device"}))?["code"].as_str().unwrap_or_default().to_string())
    }
    pub fn wipe(&self) -> Result<(), String> { self.call(json!({"op": "wipe"})).map(|_| ()) }
    /// Put a file the phone shares in the mirrored vault there: the path the conversations' agents read it at.
    pub fn attach_put(&self, name: &str, data: &[u8]) -> Result<String, String> {
        let (v, _) = self.call_bin(json!({"op": "attach_put", "name": name, "len": data.len()}), Some(data.to_vec()), None, Duration::ZERO)?;
        Ok(v["path"].as_str().unwrap_or_default().to_string())
    }
    /// `agent`'s [`agent_core::AgentProvider::session_owner`] there.
    pub fn session_owner(&self, agent: &str) -> Result<Option<String>, String> { Ok(self.call(json!({"op": "session_owner", "provider": agent}))?["owner"].as_str().map(String::from)) }
    /// A session's transcript of `agent` there, to move its conversation to another place.
    pub fn session_get(&self, agent: &str, sid: &str) -> Result<Vec<u8>, String> {
        self.call_bin(json!({"op": "session_get", "provider": agent, "sid": sid}), None, Some(MAX_SESSION), Duration::ZERO).map(|(_, b)| b)
    }
    /// Put a session's transcript there, for a conversation that moves there and goes on in `cwd`.
    pub fn session_put(&self, agent: &str, key: &str, sid: &str, cwd: &str, data: &[u8]) -> Result<(), String> {
        self.call_bin(json!({"op": "session_put", "provider": agent, "key": key, "sid": sid, "cwd": cwd, "len": data.len()}), Some(data.to_vec()), None, Duration::ZERO).map(|_| ())
    }
    /// Send relay-server's binary of `version` there, with the release's `.sig` of it when there is one (a vault admin's
    /// update needs it): it checks it and goes on in it once it has answered.
    pub fn update(&self, version: &str, data: &[u8], signature: Option<&str>) -> Result<(), String> {
        let req = json!({"op": "update", "version": version, "sha256": crate::sync::sha256_hex(data), "signature": signature, "len": data.len()});
        self.call_bin(req, Some(data.to_vec()), None, Duration::from_secs(60)).map(|_| ())
    }
    /// The server updated to official release `version`, which it downloads from GitHub itself (relay-server
    /// upgrade.rs install_release): for a phone, which has no binary to send. It restarts right after. Relay on a Mac
    /// goes to the newest release instead, and stops the conversations it runs for others: while one works it answers
    /// how many do and leaves it there, unless `force`.
    pub fn update_release(&self, version: &str, force: bool) -> Result<Updating, String> {
        let (v, _) = self.call_bin(json!({"op": "update_release", "version": version, "force": force}), None, None, Duration::from_secs(330))?;
        Ok(match v["busy"].as_u64() { Some(n) => Updating::Busy(n), None => Updating::To(v["version"].as_str().unwrap_or(version).to_string()) })
    }
    /// Whether an updated server is back with `version`: it restarts first, a few seconds, longer for Relay on a Mac.
    pub fn back_with(&self, version: &str) -> bool {
        let until = Instant::now() + Duration::from_secs(90);
        while Instant::now() < until {
            std::thread::sleep(Duration::from_secs(1));
            if self.info_any().is_ok_and(|i| i.version == version) { return true; }
        }
        false
    }
    /// `agent` there updated with its own `update`, or installed when it is not there (relay-server upgrade.rs):
    /// {before, after, output}, the versions and its last lines. It downloads, so it may take minutes. Err with what it
    /// said when it failed. An agent besides Claude Code only on a server whose `info` lists it.
    pub fn agent_update(&self, agent: &str) -> Result<Value, String> {
        self.call_bin(json!({"op": "claude_update", "agent": agent}), None, None, Duration::from_secs(300)).map(|(v, _)| v)
    }
    /// The server's own login of `agent` (relay-server sign_in.rs), `step` one of `start` ({url, code}, the code when the
    /// page asks for one), `code` (the code the page shows; the status once signed in), `status` ({loggedIn, email,
    /// pending, error}) and `cancel`. As with `agent_update`, only for an agent the server's `info` lists.
    pub fn agent_login(&self, agent: &str, step: &str, code: &str) -> Result<Value, String> {
        self.call_bin(json!({"op": format!("claude_login_{step}"), "agent": agent, "code": code}), None, None, Duration::from_secs(40)).map(|(v, _)| v)
    }
    /// The claude.ai logins there (relay-server accounts.rs), its own first (dir ""): [{dir, email, limits}]. Each
    /// login's limits are read there (one request to Anthropic each, side by side), so it waits up to 20 s longer. Err
    /// from a server from before accounts.
    pub fn claude_accounts(&self) -> Result<Vec<Value>, String> {
        field(self.call_bin(json!({"op": "claude_accounts"}), None, None, Duration::from_secs(20))?.0, "accounts")
    }
    // ---------- GitHub there (github.rs on the server): its token is sealed like the mirror, so it works once unlocked
    pub fn github(&self) -> Result<Github, String> { field(self.call(json!({"op": "github_status"}))?, "github") }
    /// Start a device flow there: the code for the user to type on GitHub. The server waits for GitHub itself.
    pub fn github_login(&self) -> Result<DeviceCode, String> { field(self.call(json!({"op": "github_login_start"}))?, "device") }
    /// Where the device flow stands: `pending` until the code is typed, then `on` (or `expired`, `denied`, `error`).
    pub fn github_poll(&self) -> Result<Github, String> { field(self.call(json!({"op": "github_login_poll"}))?, "github") }
    pub fn github_logout(&self) -> Result<(), String> { self.call(json!({"op": "github_logout"})).map(|_| ()) }
    pub fn repos(&self) -> Result<Vec<RepoStatus>, String> { field(self.call(json!({"op": "repos"}))?, "repos") }
    /// `owner/repo` cloned there (a fetch when it is there already). A clone may take minutes.
    pub fn repo_ensure(&self, repo: &str) -> Result<RepoStatus, String> { self.slow(json!({"op": "repo_ensure", "repo": repo}), "repo") }
    /// Push the branch checked out in the repo folder `name`.
    pub fn repo_push(&self, name: &str) -> Result<RepoStatus, String> { self.slow(json!({"op": "repo_push", "name": name}), "repo") }
    /// The work in `name` (commits, changes, new files) as one commit, force-pushed to `branch` (`relay/…`); the
    /// working tree and index there stay as they are.
    pub fn repo_snapshot(&self, name: &str, branch: &str) -> Result<Snapshot, String> {
        self.slow(json!({"op": "repo_snapshot", "name": name, "branch": branch}), "snapshot")
    }
    fn slow<T: serde::de::DeserializeOwned>(&self, req: Value, key: &str) -> Result<T, String> {
        field(self.call_bin(req, None, None, Duration::from_secs(300))?.0, key)
    }

    /// One mirrored folder there, as the other side of a sync round.
    pub fn root(&self, root: &str) -> RemoteRoot { self.root_since(root, None) }
    /// The same, asking for the manifest only when it is not the revision `seen` (an earlier answer's `RemoteRoot::rev`).
    pub fn root_since(&self, root: &str, seen: Option<String>) -> RemoteRoot { RemoteRoot { c: self.clone(), root: root.into(), seen, rev: Mutex::new(None), gen: String::new(), said: Mutex::default() } }

    // ---------- shared vaults there (docs/workspaces.md): ciphertext only, the key stays with the members
    /// A new shared vault there, with this device as its admin.
    pub fn vault_create(&self, name: &str) -> Result<VaultRef, String> { field(self.call(json!({"op": "vault_create", "name": name}))?, "vault") }
    pub fn vault_info(&self, vault: &str) -> Result<VaultInfo, String> { field(self.call(json!({"op": "vault_info", "vault": vault}))?, "vault") }
    /// An invite to `vault` with `role` (`admin` or `member`): the link to hand over, for the server at `host:port` as the
    /// other device reaches it. The vault key goes to the server wrapped under a fresh secret that only the link holds.
    pub fn vault_invite(&self, vault: &str, role: &str, key: &Keys, host: &str, port: u16) -> Result<(String, Invite), String> {
        let secret = tls::random_key();
        // the epoch of the newest key sealed in: a server past it refuses (`key changed`), and the caller fetches the new key
        let v = self.call(json!({"op": "vault_invite", "vault": vault, "role": role, "wrapped": vault::wrap(key, &secret, vault)?, "epoch": key.epoch()}))?;
        // the link pins the certificate this connection checked
        let inv = &v["invite"];
        let s = |k: &str| inv[k].as_str().map(String::from);
        let l = PairLine { host: host.into(), port, fp: self.fp.clone(), code: s("code").unwrap_or_default(), vault: Some(vault.into()), invite: s("id"), secret: Some(secret),
            creator: key.creator.clone(), head: key.head.as_ref().map(|(_, h)| h.clone()), ..Default::default() };
        // parsed back, so a malformed id or code from the server never makes a link that cannot be joined
        let line = l.format();
        PairLine::parse(&line).filter(|p| p.is_invite() && *p == l).ok_or("the server's invite is malformed")?;
        Ok((line, Invite { id: s("id").unwrap_or_default(), role: role.into(), expires: inv["expires"].as_u64().unwrap_or_default() }))
    }
    pub fn vault_invite_revoke(&self, vault: &str, invite: &str) -> Result<(), String> {
        self.call(json!({"op": "vault_invite_revoke", "vault": vault, "invite": invite})).map(|_| ())
    }
    /// Take the device `fp` out of `vault` (an admin), or leave it (`fp` this device's own).
    pub fn vault_remove(&self, vault: &str, fp: &str) -> Result<(), String> { self.call(json!({"op": "vault_remove", "vault": vault, "fp": fp})).map(|_| ()) }
    /// A shared vault there, as the other side of a sync round. A record (up to 64 MiB) or a manifest after a restart
    /// there (every record hashed again) comes back with no body to size the wait by, so those two wait `longer`, as
    /// long as `slow`: the usual wait fails them every round over a slow link. A put's wait already grows with its body.
    pub fn sealed(&self, vault: &str, key: impl Into<Keys>) -> SealedRemote {
        let c = self.clone();
        SealedRemote::new(vault, key.into(), Box::new(move |req, body, want| {
            let longer = if matches!(req["op"].as_str(), Some("vault_get" | "vault_manifest")) { Duration::from_secs(300) } else { Duration::ZERO };
            c.call_bin(req, body, want, longer)
        }))
    }

    /// A shared vault's documents (docs.rs), their state kept in `dir` on this Mac; `me` this device's fingerprint.
    pub fn docs(&self, vault: &str, key: impl Into<Keys>, dir: &std::path::Path, me: &str) -> crate::docs::Docs {
        let c = self.clone();
        let longer = |req: &Value| if req["op"] == "doc_pull" { Duration::from_secs(300) } else { Duration::ZERO };
        crate::docs::Docs::new(vault, key.into(), Box::new(move |req, body, want| { let l = longer(&req); c.call_bin(req, body, want, l) }), dir, &me[..16.min(me.len())])
    }

    pub fn info(&self) -> Result<Info, String> {
        let info = self.info_any()?;
        if info.proto != PROTO { return Err(format!("relay-server {} speaks protocol {}, this Relay {PROTO}: update one of them", info.version, info.proto)); }
        Ok(info)
    }
    /// What the server says about itself, also when it speaks another protocol (to say which side to update).
    pub fn info_any(&self) -> Result<Info, String> {
        serde_json::from_value(self.call(json!({"op": "info"}))?["info"].clone()).map_err(|e| e.to_string())
    }
    /// The brokers that run there, to take their conversations back after the app restarts.
    pub fn list(&self) -> Result<Vec<Meta>, String> {
        let metas: Vec<Meta> = serde_json::from_value(self.call(json!({"op": "list"}))?["metas"].clone()).map_err(|e| e.to_string())?;
        Ok(metas.into_iter().filter(|m| m.pid > 0).collect()) // the list also carries stopped ones (pid 0)
    }
    /// The same with each one's Claude session id where the server saw it: (metas, key -> session id).
    pub fn list_sessions(&self) -> Result<(Vec<Meta>, std::collections::HashMap<String, String>), String> {
        self.list_named().map(|(m, s, _)| (m, s))
    }
    /// The same with each one's title too, the first thing said in it (key -> title), where the server saw it.
    pub fn list_named(&self) -> Result<(Vec<Meta>, std::collections::HashMap<String, String>, std::collections::HashMap<String, String>), String> {
        self.listing().map(|(m, s, t, _)| (m, s, t))
    }
    /// The same, and for a phone the conversations among them that run on its laptop (shared from there, share.rs).
    #[allow(clippy::type_complexity)]
    pub fn listing(&self) -> Result<(Vec<Meta>, std::collections::HashMap<String, String>, std::collections::HashMap<String, String>, Vec<String>), String> {
        let v = self.call(json!({"op": "list"}))?;
        let metas = serde_json::from_value(v["metas"].clone()).map_err(|e| e.to_string())?;
        Ok((metas, serde_json::from_value(v["sids"].clone()).unwrap_or_default(), serde_json::from_value(v["titles"].clone()).unwrap_or_default(),
            serde_json::from_value(v["shared"].clone()).unwrap_or_default()))
    }
    pub fn kill(&self, key: &str, pid: u32) -> Result<(), String> { self.call(json!({"op": "kill", "key": key, "pid": pid})).map(|_| ()) }
    /// Forget a conversation there: its agent stops if one runs, and its session leaves the list.
    pub fn forget(&self, key: &str) -> Result<(), String> { self.call(json!({"op": "forget", "key": key})).map(|_| ()) }
    /// Close a conversation shared from the laptop's Mac there, as its close: stopped, session kept, no longer shared.
    pub fn close(&self, key: &str) -> Result<(), String> { self.call(json!({"op": "close", "key": key})).map(|_| ()) }
    pub fn pending(&self) -> Result<Vec<Value>, String> {
        Ok(self.call(json!({"op": "pending"}))?["pending"].as_array().cloned().unwrap_or_default())
    }
    /// The open cards as the server tracked them from the conversations' lines (also of conversations this device does not
    /// follow) and the conversations whose turn runs there.
    pub fn pending_state(&self) -> Result<(Vec<Value>, Vec<String>), String> {
        let v = self.call(json!({"op": "pending"}))?;
        Ok((v["pending"].as_array().cloned().unwrap_or_default(), serde_json::from_value(v["busy"].clone()).unwrap_or_default()))
    }
    /// The background tasks of the conversations there, as Claude last listed them (`{key: [task, ...]}`): the
    /// `background_tasks_changed` line only comes when the set changes, so one that opens a conversation later needs it.
    pub fn tasks(&self) -> Result<Value, String> { Ok(self.call(json!({"op": "pending"}))?["tasks"].take()) }
    /// The laptop's Today for its phone: the Mac publishes `snapshot` with the `results` of commands it ran, and gets the
    /// commands the phone queued since.
    pub fn today_put(&self, snapshot: &Value, results: &[Value]) -> Result<Vec<Value>, String> {
        Ok(self.call(json!({"op": "today_put", "snapshot": snapshot, "results": results}))?["cmds"].as_array().cloned().unwrap_or_default())
    }
    /// The phone's read of it: {snapshot, age (seconds, null before the Mac published), results, queued}.
    pub fn today_get(&self) -> Result<Value, String> { self.call(json!({"op": "today_get"})) }
    /// The phone's command for the Mac: `{id, kind, ...}`, signed with this phone's key (share::sign_command) so the
    /// server can queue it but not make one, change one or send one twice; the Mac checks it when it takes it.
    pub fn today_cmd(&self, cmd: &Value) -> Result<(), String> {
        let link = self.link.as_deref().ok_or("this phone cannot command the Mac yet: pair it again from the Mac (Settings › Machines › Add phone)")?;
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        self.call(json!({"op": "today_cmd", "cmd": share::sign_command(&self.id, link, cmd, ms)?})).map(|_| ())
    }
    /// This device's UnifiedPush endpoint for the server's notifications (an empty url removes it).
    /// `keys`: the device's Web Push public key and auth secret (base64url), so the server seals what it pushes.
    pub fn push_put(&self, url: &str, keys: Option<(&str, &str)>) -> Result<(), String> {
        let (p256dh, auth) = keys.unwrap_or_default();
        self.call(json!({"op": "push_put", "url": url, "p256dh": p256dh, "auth": auth})).map(|_| ())
    }
    pub fn answer(&self, id: &str, decision: &Value) -> Result<(), String> { self.call(json!({"op": "answer", "id": id, "decision": decision})).map(|_| ()) }
    /// A Claude session's messages there, from byte offset `from`: (items, next offset).
    pub fn history(&self, sid: &str, from: u64, cwd: &str) -> Result<(Value, u64), String> {
        let v = self.call_bin(json!({"op": "history", "sid": sid, "from": from, "cwd": cwd}), None, None, TRANSCRIPT)?.0;
        Ok((v["items"].clone(), v["next"].as_u64().unwrap_or(0)))
    }
    /// One of a conversation's subagents' transcript from byte `from`: (items, next offset). The server finds the
    /// session from the conversation's key, in this device's working copy. An older server refuses the op.
    pub fn agent_history(&self, key: &str, id: &str, from: u64) -> Result<(Value, u64), String> {
        let v = self.call_bin(json!({"op": "agent_history", "key": key, "agent": id, "from": from}), None, None, TRANSCRIPT)?.0;
        Ok((v["items"].clone(), v["next"].as_u64().unwrap_or(0)))
    }
    /// A conversation's messages for a linked device, from the server or from the laptop that shares it, as
    /// agent_core::history_reply answers. `have`: the session and the offset up to where this device has them.
    pub fn history_key(&self, key: &str, have: Option<(&str, u64)>) -> Result<Value, String> {
        let mut req = json!({"op": "history", "key": key});
        if let Some((of, from)) = have { (req["of"], req["from"]) = (json!(of), json!(from)); }
        Ok(self.call_bin(req, None, None, TRANSCRIPT)?.0)
    }
    /// One of a conversation's files (agent_core::files) from where it runs: by `key` from a linked device (a
    /// conversation shared from its laptop's Mac comes from that Mac), by `sid` and `cwd` from the device that owns it.
    pub fn file_get(&self, key: Option<&str>, sid: &str, cwd: &str, path: &str) -> Result<Vec<u8>, String> {
        let req = match key { Some(k) => json!({"op": "file_get", "key": k, "path": path}), None => json!({"op": "file_get", "sid": sid, "cwd": cwd, "path": path}) };
        self.call_bin(req, None, Some(agent_core::files::MAX), Duration::from_secs(60)).map(|(_, b)| b)
    }
    pub fn is_dir(&self, path: &str) -> Result<bool, String> { Ok(self.call(json!({"op": "exists", "path": path}))?["dir"] == true) }

    /// Start a broker there for `spec` and connect to it: the same Conn a local broker gives, its agent stopped
    /// through the server.
    pub fn launch(&self, meta: &Meta, spec: &Spec) -> Result<Conn, String> { self.launch_switch(meta, spec, Switch::default()) }
    /// `launch` saying how the server handles a usage limit of this conversation (proto::Switch).
    pub fn launch_switch(&self, meta: &Meta, spec: &Spec, switch: Switch) -> Result<Conn, String> {
        self.stream(json!({"op": "launch", "meta": meta, "spec": spec, "switch": switch}), &meta.key)?.ok_or_else(|| "relay-server: no broker".into())
    }
    /// A request about this laptop's orchestrator workers there (`do`: start, message, stop, restart, workers, automations, run), its answer
    /// `{at, workers}`. A start may have to clone the repo first.
    pub fn orch(&self, mut ask: Value) -> Result<Value, String> {
        ask["op"] = json!("orch");
        let longer = if ["start", "restart", "run"].iter().any(|d| ask["do"] == *d) { Duration::from_secs(300) } else { Duration::ZERO };
        self.call_bin(ask, None, None, longer).map(|(v, _)| v)
    }
    /// How this Mac starts its agents there, for a phone that starts conversations while this Mac is closed: its Claude
    /// settings (`opts`), the mirror's flags (`args`, `env`), the other agents' settings (`agents`, by id), and what the
    /// orchestrator's workers there need (`orch`).
    pub fn profile_put(&self, profile: &Value) -> Result<(), String> { self.call(json!({"op": "profile_put", "profile": profile})).map(|_| ()) }
    /// What the Mac's board pipelines look like now (`snapshot`, one JSON text), kept there for the phone (`work_get`).
    pub fn work_put(&self, snapshot: &str) -> Result<(), String> {
        self.call_bin(json!({"op": "work_put", "len": snapshot.len()}), Some(snapshot.as_bytes().to_vec()), None, Duration::ZERO).map(|_| ())
    }
    /// The snapshot the Mac put there: `{rev, work}`. `rev` counts the puts; a phone that sends the `rev` it has gets
    /// no `work` back when nothing changed, and `work` is null before the Mac put one.
    pub fn work_get(&self, rev: u64) -> Result<Value, String> { self.call(json!({"op": "work_get", "rev": rev})) }
    /// A command for the Mac's pipeline, signed like a shared conversation's lines (the server only passes it on):
    /// `{op: "pause" | "ignore" | "unignore" | "answer" | "change" | "merge", ...}`. The Mac's answer, or why not.
    pub fn work_cmd(&self, cmd: &Value) -> Result<Value, String> { self.call(json!({"op": "work_cmd", "key": share::WORK_KEY, "cmd": cmd})) }
    /// Start a conversation there, built by the server from the laptop's profile, in the mirrored vault. `agent`: the one a
    /// new conversation runs on ("" Claude Code); one the server knows goes on with its own.
    pub fn start(&self, key: &str, name: &str, agent: &str, model: &str, effort: &str, resume: Option<&str>) -> Result<Conn, String> {
        self.stream(json!({"op": "start", "key": key, "name": name, "provider": agent, "model": model, "effort": effort, "resume": resume}), key)?.ok_or_else(|| "relay-server: no broker".into())
    }
    /// Offer this laptop's shared conversations to its phone there (`convs`: [{key, title, provider}]). The connection
    /// stays open: the server writes `{"open": token}` on it for each request of the phone, answered with share_open.
    pub fn share(&self, convs: &Value) -> Result<(BufReader<tls::Reader>, tls::Writer), String> {
        let (mut r, mut w) = self.open()?;
        let v = hello(&mut r, &mut w, &json!({"op": "share", "convs": convs}))?;
        if v["ok"] != true { return Err(v["error"].as_str().unwrap_or("refused").to_string()); }
        Ok((r, w))
    }
    /// A shared vault's live stream (channel.rs): the hello line, then the connection both ways. Err with the server's
    /// own words when it refuses (an older server says `unknown request`).
    pub fn vault_stream(&self, vault: &str, since: u64, epoch: &str) -> Result<(Value, BufReader<tls::Reader>, tls::Writer), String> {
        let (mut r, mut w) = self.open()?;
        let v = hello(&mut r, &mut w, &json!({"op": "vault_stream", "vault": vault, "v": crate::channel::VERSION, "since": since, "epoch": epoch}))?;
        if v["ok"] != true { w.shutdown(); return Err(v["error"].as_str().unwrap_or("refused").to_string()); }
        Ok((v, r, w))
    }
    /// The team's shared Slack bot (a team server): the hello (`bot` and `me`, the bot's and this account's Slack user
    /// IDs, `team` the workspace), then one line per mention, DM or click of this account:
    /// `{"event": {id, kind: "app_mention" | "message.im" | "interactive" | "app_home_opened", channel, user, payload}}`, Slack's payload
    /// as relay_slack's `Incoming` has it. Handle one only after `slack_claim` of its id said yes.
    pub fn slack_listen(&self) -> Result<(Value, BufReader<tls::Reader>, tls::Writer), String> {
        let (mut r, mut w) = self.open()?;
        let v = hello(&mut r, &mut w, &json!({"op": "slack_listen"}))?;
        if v["ok"] != true { w.shutdown(); return Err(v["error"].as_str().unwrap_or("refused").to_string()); }
        Ok((v, r, w))
    }
    /// Whether this device handles event `id`: the first of the account's devices to claim it does.
    pub fn slack_claim(&self, id: &str) -> Result<bool, String> { Ok(self.call(json!({"op": "slack_claim", "id": id}))?["claimed"] == true) }
    /// Post as the bot in `channel` (`"dm"`: this account's DM with the bot), in `thread` ("" none): only in a thread
    /// routed to this account or its DM. `blocks` as chat.postMessage takes them (Null none). Returns (channel, ts).
    pub fn slack_post(&self, channel: &str, thread: &str, text: &str, blocks: &Value) -> Result<(String, String), String> {
        let v = self.call(json!({"op": "slack_post", "channel": channel, "thread": thread, "text": text, "blocks": blocks}))?;
        Ok((v["channel"].as_str().unwrap_or("").into(), v["ts"].as_str().unwrap_or("").into()))
    }
    /// Rewrite a message this account posted with `slack_post`.
    pub fn slack_update(&self, channel: &str, ts: &str, text: &str, blocks: &Value) -> Result<(), String> {
        self.call(json!({"op": "slack_update", "channel": channel, "ts": ts, "text": text, "blocks": blocks})).map(|_| ())
    }
    /// The messages of a thread routed to this account, before `before` (a ts), oldest first: each
    /// {ts, user, name, text, bot}, as relay_slack::thread gives them.
    pub fn slack_thread(&self, channel: &str, thread: &str, before: &str) -> Result<Vec<Value>, String> {
        Ok(self.call(json!({"op": "slack_thread", "channel": channel, "thread": thread, "before": before}))?["messages"].as_array().cloned().unwrap_or_default())
    }
    /// The agent panel in this account's DM with the bot: a conversation's state ("processing" or "active"), its
    /// title, and the suggested prompts ([{title, message}], at most four) at the top of the panel.
    pub fn slack_status(&self, channel: &str, thread: &str, status: &str) -> Result<(), String> {
        self.call(json!({"op": "slack_status", "channel": channel, "thread": thread, "status": status})).map(|_| ())
    }
    pub fn slack_title(&self, channel: &str, thread: &str, title: &str) -> Result<(), String> {
        self.call(json!({"op": "slack_title", "channel": channel, "thread": thread, "title": title})).map(|_| ())
    }
    pub fn slack_prompts(&self, channel: &str, title: &str, prompts: &[Value]) -> Result<(), String> {
        self.call(json!({"op": "slack_prompts", "channel": channel, "title": title, "prompts": prompts})).map(|_| ())
    }
    /// The public and private channels the team's bot is in, as [{id, name}].
    pub fn slack_channels(&self) -> Result<Vec<Value>, String> { Ok(self.call(json!({"op": "slack_channels"}))?["channels"].as_array().cloned().unwrap_or_default()) }
    /// This device's fingerprint, as the server sees it in the handshake.
    pub fn me(&self) -> String { self.id.fingerprint() }
    /// The connection for one request of the phone (share::serve): the server passes it through from here.
    pub fn share_open(&self, token: &str) -> Result<(BufReader<tls::Reader>, tls::Writer), String> {
        let (r, mut w) = self.open()?;
        proto::write_json(&mut w, &json!({"op": "share_open", "token": token})).map_err(|e| e.to_string())?;
        Ok((r, w))
    }
    /// Take back a conversation whose broker runs there. None when there is none any more.
    pub fn attach(&self, key: &str) -> Result<Option<Conn>, String> { self.stream(json!({"op": "attach", "key": key}), key) }

    /// `attach` for a client of the numbered protocol (relay_protocol): the connection with nothing said on it, after the
    /// broker's own greeting.
    pub fn attach_host(&self, key: &str) -> Result<Host, String> { self.stream_host(json!({"op": "attach", "key": key})) }
    /// `attach_host` for a conversation shared from the Mac: its host is reached through the Mac, every line this phone
    /// sends signed (share.rs). Old when the Mac or its broker does not speak the numbered protocol: follow it with `attach`.
    pub fn attach_shared_host(&self, key: &str) -> Result<Host, String> { self.stream_host(json!({"op": "attach", "key": key, "numbered": true})) }
    /// The device id this phone has on a Mac's host (share::device_of).
    pub fn phone_device(&self) -> Result<String, String> { Ok(share::Signer::new(&self.id, "", "", "")?.device()) }
    /// `launch` the same way.
    pub fn launch_host(&self, meta: &Meta, spec: &Spec, switch: Switch) -> Result<Host, String> { self.stream_host(json!({"op": "launch", "meta": meta, "spec": spec, "switch": switch})) }
    /// `start` the same way.
    pub fn start_host(&self, key: &str, name: &str, agent: &str, model: &str, effort: &str, resume: Option<&str>) -> Result<Host, String> {
        self.stream_host(json!({"op": "start", "key": key, "name": name, "provider": agent, "model": model, "effort": effort, "resume": resume}))
    }
    /// The numbered stream of a conversation: on the device's session to this server when it has one (mux.rs), else on a
    /// connection of its own, as an older server takes it. The shared path (`numbered`) signs every line it sends and
    /// stays on its own connection.
    fn stream_host(&self, req: Value) -> Result<Host, String> {
        if req["numbered"] != true {
            if let Some(m) = self.session() {
                // a session that ended since `session` looked is the connection's own path again
                if let Ok((sr, sw)) = m.open(&req.to_string()) {
                    // `shared`: a conversation its Mac shares, which a connection of its own reaches, signed
                    if let Some(h) = self.session_host(sr, sw)? { return Ok(h); }
                }
            }
        }
        self.stream_alone(req)
    }
    fn session_host(&self, sr: mux::StreamReader, sw: mux::StreamWriter) -> Result<Option<Host>, String> {
        // the server pings every heartbeat: a stream silent for two is dead
        sr.set_read_timeout(Duration::from_millis(2 * relay_protocol::HEARTBEAT_MS)).map_err(|e| e.to_string())?;
        let (mut r, w) = (BufReader::new(HostReader::Stream(sr)), HostWriter::Stream(sw));
        let mut first = String::new();
        // the end before the greeting is the session's: the caller follows again, it is not an older broker
        if r.read_line(&mut first).map_err(|e| e.to_string())? == 0 { return Err("the session ended".into()); }
        if first.trim_end() == "! shared" { w.shutdown(); return Ok(None); }
        greeting(first, r, w).map(Some)
    }
    fn stream_alone(&self, req: Value) -> Result<Host, String> {
        let (r, mut w) = self.open()?;
        // nothing was read yet: the buffer is empty
        let mut r = BufReader::new(HostReader::Tls(r.into_inner()));
        // the host pings every heartbeat: a connection silent for two is dead, and a write that stalls is too
        r.get_ref().set_read_timeout(Duration::from_millis(2 * relay_protocol::HEARTBEAT_MS)).map_err(|e| e.to_string())?;
        w.set_write_timeout(ANSWER).map_err(|e| e.to_string())?;
        proto::write_json(&mut w, &req).map_err(|e| e.to_string())?;
        let mut first = String::new();
        r.read_line(&mut first).map_err(|e| e.to_string())?;
        // a conversation shared from a Mac starts with the Mac's challenge. A phone that asks for the numbered protocol
        // answers it with its request signed (that is the only part of this connection the server cannot change) if the
        // Mac says it forwards it; from then on every line it sends is signed.
        if let Some(ch) = serde_json::from_str::<Value>(&first).ok().filter(|v| v["challenge"].is_string()) {
            if req["numbered"] != true || ch["numbered"] != true { w.shutdown(); return Ok(Host::Old); }
            let s = self.sign(ch["challenge"].as_str().unwrap_or(""), &req, &mut w)?;
            w = w.signing(s);
            first.clear();
            r.read_line(&mut first).map_err(|e| e.to_string())?;
            // the Mac refused the request (a key it never paired, a conversation no longer shared)
            if let Some(why) = serde_json::from_str::<Value>(&first).ok().filter(|v| v["ok"] == false) { w.shutdown(); return Err(why["error"].as_str().unwrap_or("refused").into()); }
        }
        greeting(first, r, HostWriter::Tls(w))
    }

    // ---------- the session (mux.rs): one connection per server and device that every conversation's stream shares
    /// The session to this server, made on first use and again once it has ended. None: use a connection of its own, now
    /// (an older server that has no sessions, which is not asked again for OLD_FOR; a server that cannot be reached, which is
    /// asked again after a wait that doubles up to 30 s; or one that is being connected to for longer than a request waits).
    fn session(&self) -> Option<mux::Mux> {
        let slot = self.slot();
        let mut g = slot.state.lock().unwrap_or_else(|e| e.into_inner());
        let fails = loop {
            match &*g {
                Ses::Up(m) if m.alive() => return Some(m.clone()),
                Ses::Connecting => {
                    let (n, t) = slot.cv.wait_timeout(g, CONNECT * 2).unwrap_or_else(|e| e.into_inner());
                    g = n;
                    if t.timed_out() && matches!(&*g, Ses::Connecting) { return None; }
                }
                Ses::Old(t) if t.elapsed() < OLD_FOR => return None,
                Ses::Down(until, _) if Instant::now() < *until => return None,
                Ses::Down(_, f) => break *f,
                _ => break 0,
            }
        };
        *g = Ses::Connecting;
        drop(g);
        let made = self.connect_session();
        let mut g = slot.state.lock().unwrap_or_else(|e| e.into_inner());
        let out = match made {
            Ok(m) => { *g = Ses::Up(m.clone()); Some(m) }
            Err(Refused::Old) => { *g = Ses::Old(Instant::now()); None }
            Err(Refused::Failed) => { *g = Ses::Down(Instant::now() + Duration::from_secs(1 << fails.min(5)), fails + 1); None }
        };
        slot.cv.notify_all();
        out
    }
    fn slot(&self) -> Arc<SessionSlot> {
        SESSIONS.lock().unwrap_or_else(|e| e.into_inner()).entry(format!("{}/{}", self.fp, self.id.fingerprint())).or_default().clone()
    }
    fn up(&self) -> Option<mux::Mux> { match &*self.slot().state.lock().unwrap_or_else(|e| e.into_inner()) { Ses::Up(m) if m.alive() => Some(m.clone()), _ => None } }
    /// How many conversation streams the session to this server carries now; None without a session.
    pub fn session_streams(&self) -> Option<usize> { self.up().map(|m| m.streams()) }
    /// End the session to this server, and every stream on it (a network that changed: the streams follow again on a new one).
    pub fn close_session(&self) { if let Some(m) = self.up() { m.close(); } }
    fn connect_session(&self) -> Result<mux::Mux, Refused> {
        let (mut r, mut w) = self.open().map_err(|_| Refused::Failed)?;
        let beat = Duration::from_millis(relay_protocol::HEARTBEAT_MS);
        r.get_ref().set_read_timeout(ANSWER).map_err(|_| Refused::Failed)?;
        w.set_write_timeout(ANSWER).map_err(|_| Refused::Failed)?;
        proto::write_json(&mut w, &json!({"op": "session"})).map_err(|_| Refused::Failed)?;
        // a server without sessions answers any request it does not know with an error and closes
        match proto::read_json(&mut r, MAX_REPLY) { Ok(v) if v["ok"] == true => {} Ok(_) => { w.shutdown(); return Err(Refused::Old) } Err(_) => { w.shutdown(); return Err(Refused::Failed) } }
        r.get_ref().set_read_timeout(2 * beat).map_err(|_| Refused::Failed)?;
        let kill = w.clone();
        Ok(mux::Mux::start(r, w, beat, move || kill.shutdown(), None))
    }

    fn stream(&self, req: Value, key: &str) -> Result<Option<Conn>, String> {
        let (mut r, mut w) = self.open()?;
        proto::write_json(&mut w, &req).map_err(|e| e.to_string())?;
        // a shared conversation of the laptop: a challenge first, then every line to it signed
        let mut first = String::new();
        r.read_line(&mut first).map_err(|e| e.to_string())?;
        let challenge = serde_json::from_str::<Value>(&first).ok().and_then(|v| v["challenge"].as_str().map(String::from));
        let (stdin, frames): (Box<dyn std::io::Write + Send>, Box<dyn BufRead + Send>) = match challenge {
            Some(ch) => { let s = self.sign(&ch, &req, &mut w)?; (Box::new(share::SignedLines::new(w, s)), Box::new(r)) }
            None => (Box::new(w), Box::new(BufReader::new(std::io::Cursor::new(first).chain(r)))),
        };
        // this device's own id at the broker: the laptop and its phone each get what they missed
        match broker::open(stdin, frames, &self.id.fingerprint()[..16]).map_err(|e| e.to_string())? {
            Ok(mut c) => { c.agent = broker::Agent::remote(c.agent.id(), self.stop(key)); Ok(Some(c)) }
            Err(e) if e == "gone" => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn stop(&self, key: &str) -> Stop {
        let (me, key) = (self.clone(), key.to_string());
        std::sync::Arc::new(move |pid| me.kill(&key, pid).map_err(std::io::Error::other))
    }
}

/// What a conversation's connection starts with (`Client::attach_host`).
pub enum Host {
    Gone,
    /// not `p <pid> ?`: its broker predates the numbered protocol, follow it with `attach`
    Old,
    /// the broker's pid and the connection, whose first line is the caller's `relay_protocol` hello. A broker that
    /// does not know the protocol (also `p <pid> ?`) closes after it: nothing ever comes back on the connection.
    Numbered { pid: u32, r: BufReader<HostReader>, w: HostWriter },
}

/// What the broker said first, and what the connection becomes: only a broker that says `p <pid> ?` takes a numbered hello
/// as its first line, any other would write it to its agent.
fn greeting(first: String, r: BufReader<HostReader>, w: HostWriter) -> Result<Host, String> {
    let mut p = first.trim_end().splitn(3, ' ');
    let host = match (p.next(), p.next(), p.next()) {
        (Some("p"), Some(pid), Some("?")) => return Ok(Host::Numbered { pid: pid.parse().unwrap_or(0), r, w }),
        (Some("!"), Some("gone"), None) => Host::Gone,
        // a Mac whose broker does not speak it
        (Some("!"), Some("old"), None) => Host::Old,
        (Some("!"), ..) => { w.shutdown(); return Err(first.get(2..).unwrap_or("").trim().to_string()) }
        // an older broker: the caller follows it the old way
        _ => Host::Old,
    };
    w.shutdown();
    Ok(host)
}

/// A conversation's stream as the follow loops read it: a connection's reader or a stream of the session.
pub enum HostReader { Tls(tls::Reader), Stream(mux::StreamReader) }
impl Read for HostReader {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { match self { HostReader::Tls(r) => r.read(b), HostReader::Stream(r) => r.read(b) } }
}
impl HostReader {
    /// A read that waits longer than `d` fails, for a peer that may go silent.
    pub fn set_read_timeout(&self, d: Duration) -> std::io::Result<()> { match self { HostReader::Tls(r) => r.set_read_timeout(d), HostReader::Stream(r) => r.set_read_timeout(d) } }
}
/// The write half of `HostReader`'s: clones share the stream, `shutdown` ends it (and the reader's wait with it).
#[derive(Clone)]
pub enum HostWriter { Tls(tls::Writer), Stream(mux::StreamWriter) }
impl std::io::Write for HostWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { match self { HostWriter::Tls(w) => w.write(b), HostWriter::Stream(w) => w.write(b) } }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}
impl HostWriter {
    pub fn shutdown(&self) { match self { HostWriter::Tls(w) => w.shutdown(), HostWriter::Stream(w) => w.shutdown() } }
    pub fn is_closed(&self) -> bool { match self { HostWriter::Tls(w) => w.is_closed(), HostWriter::Stream(w) => w.is_closed() } }
}

/// The device's session to each server (by the server's and the device's fingerprints), in this process.
static SESSIONS: Mutex<BTreeMap<String, Arc<SessionSlot>>> = Mutex::new(BTreeMap::new());
#[derive(Default)]
struct SessionSlot { state: Mutex<Ses>, cv: Condvar }
#[derive(Default)]
enum Ses { #[default] None, Connecting, Up(mux::Mux), /// not before, failed tries in a row
    Down(Instant, u32), /// when the server said it has no sessions
    Old(Instant) }
enum Refused { Old, Failed }
/// How long a server that has no sessions is believed to have none (an update brings them).
const OLD_FOR: Duration = Duration::from_secs(600);

/// A mirrored folder on the server, for sync::run.
/// `gen`: the server's store generation at the last settled round. `said`: what the last answer said besides the files
/// (all of it missing from an older server).
pub struct RemoteRoot { c: Client, root: String, seen: Option<String>, rev: Mutex<Option<String>>, gen: String, said: Mutex<Said> }
#[derive(Default)]
struct Said { left_out: Vec<String>, unreadable: usize, gen: String }
impl RemoteRoot {
    /// The store generation the base was made with ("" none yet), to notice a server put back from a backup.
    pub fn since_gen(self, gen: String) -> RemoteRoot { RemoteRoot { gen, ..self } }
    /// The generation the last answer named; "" when it named none.
    pub fn gen(&self) -> String { self.said.lock().unwrap().gen.clone() }
    /// The revision of the manifest the last answer was about; None from a server that has none.
    pub fn rev(&self) -> Option<String> { self.rev.lock().unwrap().clone() }
    fn ask(&self, seen: Option<&String>) -> Result<Option<Manifest>, String> {
        let mut req = json!({"op": "sync_manifest", "root": self.root});
        if let Some(s) = seen { req["rev"] = json!(s); }
        let v = self.c.call(req)?;
        *self.rev.lock().unwrap() = v["rev"].as_str().map(String::from);
        *self.said.lock().unwrap() = Said { left_out: serde_json::from_value(v["skipped"].clone()).unwrap_or_default(), unreadable: v["unreadable"].as_u64().unwrap_or(0) as usize, gen: v["gen"].as_str().unwrap_or("").into() };
        if v["unchanged"] == true && seen.is_some() { return Ok(None); }
        serde_json::from_value(v["manifest"].clone()).map(Some).map_err(|e| e.to_string())
    }
}
impl sync::Remote for RemoteRoot {
    fn manifest(&self) -> Result<Manifest, String> { self.ask(None).map(Option::unwrap_or_default) }
    fn manifest_unless_same(&self) -> Result<Option<Manifest>, String> { self.ask(self.seen.as_ref()) }
    fn left_out(&self) -> Vec<String> { self.said.lock().unwrap().left_out.clone() }
    fn unreadable(&self) -> usize { self.said.lock().unwrap().unreadable }
    fn restored(&self) -> bool { let g = self.gen(); !g.is_empty() && g != self.gen }
    fn get(&self, path: &str) -> Result<Vec<u8>, String> {
        self.c.call_bin(json!({"op": "sync_get", "root": self.root, "path": path}), None, Some(MAX_REPLY), Duration::ZERO).map(|(_, b)| b)
    }
    fn put(&self, path: &str, data: &[u8], mtime: i64, expect: &str) -> Result<(), String> {
        self.c.call_bin(json!({"op": "sync_put", "root": self.root, "path": path, "len": data.len(), "mtime": mtime, "expect": expect}), Some(data.to_vec()), None, Duration::ZERO).map(|_| ())
    }
    fn put_many(&self, files: &[(String, Vec<u8>, i64, String)]) -> Result<Vec<Option<String>>, String> {
        let head: Vec<Value> = files.iter().map(|(p, d, m, x)| json!({"path": p, "len": d.len(), "mtime": m, "expect": x})).collect();
        let body: Vec<u8> = files.iter().flat_map(|(_, d, ..)| d.iter().copied()).collect();
        let (v, _) = self.c.call_bin(json!({"op": "sync_put_many", "root": self.root, "files": head}), Some(body), None, Duration::ZERO)?;
        Ok(files.iter().map(|(p, ..)| v["errors"][p].as_str().map(String::from)).collect())
    }
    fn delete(&self, path: &str, hash: &str) -> Result<(), String> {
        self.c.call(json!({"op": "sync_delete", "root": self.root, "path": path, "hash": hash})).map(|_| ())
    }
}

/// The first line a connection that stays open answers `req` with, given up after ANSWER; after it silence is normal.
fn hello(r: &mut BufReader<tls::Reader>, w: &mut tls::Writer, req: &Value) -> Result<Value, String> {
    r.get_ref().set_read_timeout(ANSWER).map_err(|e| e.to_string())?;
    let v = proto::write_json(w, req).and_then(|_| proto::read_json(r, MAX_REPLY)).map_err(|e| { w.shutdown(); e.to_string() })?;
    r.get_ref().wait_forever().map_err(|e| e.to_string())?;
    Ok(v)
}
/// A reply's `key`, as T.
fn field<T: serde::de::DeserializeOwned>(v: Value, key: &str) -> Result<T, String> { serde_json::from_value(v[key].clone()).map_err(|e| format!("{key}: {e}")) }

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// A server that answers every request with {"ok": true}: its address and how many requests it has served.
    fn server(id: &Identity) -> (String, Arc<AtomicUsize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (addr, hits, acc) = (l.local_addr().unwrap().to_string(), Arc::new(AtomicUsize::new(0)), tls::Acceptor::new(id));
        let h = hits.clone();
        std::thread::spawn(move || {
            for tcp in l.incoming().flatten() {
                let Ok((d, _)) = acc.accept(tcp, Duration::from_secs(5), Arc::new(|_| true)) else { continue };
                let (r, mut w) = d.split();
                proto::read_json(&mut BufReader::new(r), MAX_REPLY).ok();
                h.fetch_add(1, Ordering::SeqCst);
                proto::write_json(&mut w, &json!({"ok": true})).ok();
                w.shutdown();
            }
        });
        (addr, hits)
    }
    /// A server that answers every request with `reply`: its address and the requests it got.
    fn canned(id: &Identity, reply: Value) -> (String, Arc<Mutex<Vec<Value>>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (addr, seen, acc) = (l.local_addr().unwrap().to_string(), Arc::new(Mutex::new(vec![])), tls::Acceptor::new(id));
        let s = seen.clone();
        std::thread::spawn(move || {
            for tcp in l.incoming().flatten() {
                let Ok((d, _)) = acc.accept(tcp, Duration::from_secs(5), Arc::new(|_| true)) else { continue };
                let (r, mut w) = d.split();
                if let Ok(req) = proto::read_json(&mut BufReader::new(r), MAX_REPLY) { s.lock().unwrap().push(req); }
                proto::write_json(&mut w, &reply).ok();
                w.shutdown();
            }
        });
        (addr, seen)
    }
    #[test]
    fn an_upload_refused_halfway_says_why() {
        let srv = Identity::generate().unwrap();
        let (addr, _) = canned(&srv, json!({"ok": false, "error": "too big"}));
        let c = client(&[&addr], &srv);
        for size in [2, 8 << 20] { assert_eq!(c.attach_put("a.bin", &vec![0; size]).unwrap_err(), "too big", "{size} bytes"); }
    }
    #[test]
    fn a_server_without_revisions_answers_in_full_and_one_with_them_can_say_unchanged() {
        use sync::Remote;
        let srv = Identity::generate().unwrap();
        // from before revisions: it ignores `rev` and sends no revision back
        let (old, got) = canned(&srv, json!({"ok": true, "manifest": {"a.md": {"path": "a.md", "size": 1, "mtime": 0, "hash": "h"}}}));
        let r = client(&[&old], &srv).root_since("vault", Some("e.3".into()));
        assert_eq!(r.manifest_unless_same().unwrap().unwrap().len(), 1, "full, as every round was");
        assert_eq!(r.rev(), None, "and nothing to remember");
        assert_eq!(got.lock().unwrap()[0]["rev"], "e.3", "it was asked with the revision, which an older server does not read");
        // with revisions
        let (new, _) = canned(&srv, json!({"ok": true, "unchanged": true, "rev": "e.3", "skipped": ["big.mov"], "unreadable": 2, "gen": "g1"}));
        let r = client(&[&new], &srv).root_since("vault", Some("e.3".into()));
        assert_eq!(r.manifest_unless_same().unwrap(), None);
        assert_eq!(r.rev().as_deref(), Some("e.3"));
        assert_eq!((r.left_out(), r.unreadable(), r.gen(), r.restored()), (vec!["big.mov".to_string()], 2, "g1".to_string(), true));
        let r = client(&[&new], &srv).root_since("vault", None).since_gen("g1".into());
        r.manifest_unless_same().unwrap_err();
        assert!(!r.restored(), "the generation the base was made with");
        // an older server says none of it, also to an app that knew a generation
        let r = client(&[&old], &srv).root("vault").since_gen("g1".into());
        r.manifest().unwrap();
        assert_eq!((r.left_out().len(), r.unreadable(), r.restored()), (0, 0, false));
        // a round that cannot say unchanged (something changed here) asks without it, as does one with no revision known
        let (full, got) = canned(&srv, json!({"ok": true, "manifest": {}, "rev": "e.4"}));
        let r = client(&[&full], &srv).root_since("vault", Some("e.3".into()));
        assert!(r.manifest().unwrap().is_empty());
        assert_eq!(r.rev().as_deref(), Some("e.4"));
        let r = client(&[&full], &srv).root("vault");
        assert!(r.manifest_unless_same().unwrap().unwrap().is_empty());
        assert!(got.lock().unwrap().iter().all(|q| q["rev"].is_null()), "an app from before sends none either");
    }

    /// A big file over a slow link takes longer than the wait and still arrives; a server that stands still is given up
    /// and its connection closed.
    #[test]
    fn the_wait_is_for_a_connection_that_stands_still() {
        let srv = Identity::generate().unwrap();
        let (l, acc) = (TcpListener::bind("127.0.0.1:0").unwrap(), tls::Acceptor::new(&srv));
        let addr = l.local_addr().unwrap().to_string();
        let served = std::thread::spawn(move || {
            let next = || { let (d, _) = acc.accept(l.accept().unwrap().0, Duration::from_secs(5), Arc::new(|_| true)).unwrap(); let (r, w) = d.split(); (BufReader::new(r), w) };
            let (mut r, mut w) = next();
            let req = proto::read_json(&mut r, MAX_REPLY).unwrap();
            let got = proto::read_body(&mut r, req["len"].as_u64().unwrap(), MAX_REPLY).unwrap().len();
            proto::write_json(&mut w, &json!({"ok": true, "len": 20})).unwrap();
            for _ in 0..20 { std::thread::sleep(Duration::from_millis(100)); w.write_all(b"x").unwrap(); }
            w.shutdown();
            // the next one is never answered: the caller's end closes it
            let (mut r, _w) = next();
            proto::read_json(&mut r, MAX_REPLY).unwrap();
            (got, r.read(&mut [0u8; 1]).unwrap_or(0))
        });
        let c = client(&[&addr], &srv);
        let (_, b) = c.exchange(json!({"op": "x", "len": 200_000}), Some(vec![7; 200_000]), Some(100), Duration::from_millis(700)).unwrap();
        assert_eq!(b.len(), 20);
        assert!(c.exchange(json!({"op": "x"}), None, None, Duration::from_millis(700)).unwrap_err().contains("no answer"));
        assert_eq!(served.join().unwrap(), (200_000, 0));
    }

    /// A local port nothing listens on: connecting is refused at once.
    fn dead() -> String { TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string() }
    fn client(addrs: &[&String], server: &Identity) -> Client {
        Client { addr: addrs[0].clone(), alts: addrs[1..].iter().map(|a| a.to_string()).collect(), fp: server.fingerprint(), id: Identity::generate().unwrap(), link: None }
    }

    #[test]
    fn falls_back_to_the_next_address_and_sticks_to_the_one_that_worked() {
        let srv = Identity::generate().unwrap();
        let (live, hits) = server(&srv);
        let c = client(&[&dead(), &live], &srv);
        assert_eq!(last_good(&c.fp), None);
        c.call(json!({"op": "x"})).unwrap();
        assert_eq!(last_good(&c.fp), Some(live.clone()), "the second address answered");
        // the next call starts with it: put the dead one first again and the order still leads with the good one
        let first = dead();
        let c = client(&[&first, &live], &srv);
        c.call(json!({"op": "x"})).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!(last_good(&c.fp), Some(live));
    }

    #[test]
    fn tries_the_last_good_address_before_the_rest_in_order() {
        let srv = Identity::generate().unwrap();
        let ((a, ha), (b, hb)) = (server(&srv), server(&srv));
        let c = client(&[&a, &b], &srv);
        c.call(json!({"op": "x"})).unwrap();
        assert_eq!((ha.load(Ordering::SeqCst), hb.load(Ordering::SeqCst)), (1, 0), "in order while nothing is known");
        LAST_GOOD.lock().unwrap().insert(c.fp.clone(), b.clone());
        c.call(json!({"op": "x"})).unwrap();
        assert_eq!((ha.load(Ordering::SeqCst), hb.load(Ordering::SeqCst)), (1, 1), "the one that worked last goes first");
    }

    #[test]
    fn one_address_fails_with_its_own_error_and_all_dead_ones_are_named() {
        let srv = Identity::generate().unwrap();
        let (one, two) = (dead(), dead());
        let e = client(&[&one], &srv).call(json!({"op": "x"})).unwrap_err();
        assert!(e.starts_with(&format!("{one}: ")) && !e.contains("; "), "{e}");
        let e = client(&[&one, &two], &srv).call(json!({"op": "x"})).unwrap_err();
        assert!(e.contains(&one) && e.contains(&two), "{e}");
    }

    /// A server that answers a conversation request with `first` as the broker's first line, and nothing after it. It has no
    /// sessions: the one that is asked for first is refused, and the request then comes on a connection of its own.
    fn greeting(first: &'static str) -> Result<Host, String> {
        let srv = Identity::generate().unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (addr, acc) = (l.local_addr().unwrap().to_string(), tls::Acceptor::new(&srv));
        std::thread::spawn(move || {
            for _ in 0..2 {
                let (tcp, _) = l.accept().unwrap();
                let (d, _) = acc.accept(tcp, Duration::from_secs(5), Arc::new(|_| true)).unwrap();
                let (r, mut w) = d.split();
                let req = proto::read_json(&mut BufReader::new(r), MAX_REPLY).unwrap_or_default();
                if req["op"] == "session" { proto::write_json(&mut w, &json!({"ok": false, "error": "no such request"})).ok(); w.shutdown(); continue; }
                writeln!(w, "{first}").ok();
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        client(&[&addr], &srv).attach_host("c:1")
    }

    #[test]
    fn only_a_broker_that_says_p_pid_question_mark_gets_the_numbered_hello() {
        assert!(matches!(greeting("p 42 ?"), Ok(Host::Numbered { pid: 42, .. })));
        // an older broker says how many lines it kept instead; one from the Mac's share starts with a challenge
        assert!(matches!(greeting("p 42 3"), Ok(Host::Old)));
        assert!(matches!(greeting("{\"challenge\":\"x\"}"), Ok(Host::Old)));
        assert!(matches!(greeting("! gone"), Ok(Host::Gone)));
        assert_eq!(greeting("! no such conversation").err().as_deref(), Some("no such conversation"));
    }
}
