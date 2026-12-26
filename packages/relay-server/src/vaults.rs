//! Shared vaults (docs/workspaces.md): a vault several people share through this server. Each member's Relay syncs
//! it into a plain folder on its own Mac; here it is only ciphertext, one record per file, named by an HMAC of its path,
//! under a key this server never has. Access is by device certificate: a vault's members are fingerprints, and a device
//! that came in through an invite link is a vault-only client that may do nothing else here.
//!
//! On disk, per vault: `vaults/<id>/vault.json` (0600: name, members, open invites) and `vaults/<id>/blobs/<name>`.
//! A record is `u32 meta_len || meta || data` (`relay_remote::vault::split`); only `meta_len` is read here, to list `meta`
//! in the manifest. Every write is a compare-and-swap on the record's etag (sha256 of the file), under a lock per vault.

use crate::channel::Rooms;
use crate::{clients_to_change, device_name, now, save_clients, write_private, Client, CLIENTS};
use relay_remote::docs::READ_ONLY;
use relay_remote::members;
use relay_remote::vault::{epoch, split, MAX_EPOCH, MAX_RECORD};
use relay_remote::{sync, tls};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::{fs, io};

/// What tells a record file's version apart without reading it: inode, size and modification time.
#[cfg(unix)]
fn stamp(m: &fs::Metadata) -> (u64, u64, i64, i64) {
    use std::os::unix::fs::MetadataExt;
    (m.ino(), m.len(), m.mtime(), m.mtime_nsec())
}
// ponytail: no inode on Windows (std's file index is unstable), so a record replaced by one of the same size within
// NTFS's 100 ns clock tick lists from the cache. Every write renames a new file in, which gets its own time
#[cfg(not(unix))]
fn stamp(m: &fs::Metadata) -> (u64, u64, i64, i64) {
    let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).unwrap_or_default();
    (0, m.len(), t.as_secs() as i64, t.subsec_nanos() as i64)
}

/// How long an invite link works, and how many wrong proofs drop it.
const INVITE_SECS: u64 = 24 * 3600;
const INVITE_TRIES: u32 = 5;
/// A vault's name at most, in characters; a wrapped vault key at most, in hex characters (an invite carries every
/// epoch's key, 36 bytes each).
const MAX_NAME: usize = 100;
const MAX_WRAPPED: usize = 256 << 10;

/// A member's publication (relay_remote::vault::Keys::publication), all opaque here: `pk` its X25519 public key a
/// rotated vault key is sealed to, `id` its Ed25519 identity, `sig` the identity's signature, `mac` `<epoch>:<hex>`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
/// `imac`: proof made with the invite link it joined with, `via` that invite's id (an admin adds it to the member list).
pub(crate) struct Member { pub fp: String, pub name: String, pub role: String, pub added: u64,
    #[serde(default)] pk: String, #[serde(default)] id: String, #[serde(default)] sig: String, #[serde(default)] mac: String,
    #[serde(default)] imac: String, #[serde(default)] via: String }
/// `code`: the pairing-style secret the link holds, proven with `tls::proof`. `wrapped`: the vault key sealed under the
/// link's other secret, handed out on a good proof. `by`: the admin who made it.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub(crate) struct Invite { pub id: String, code: String, pub role: String, wrapped: String, pub expires: u64, #[serde(default)] fails: u32, by: String }
/// `epoch`: the key every record and frame is sealed under now (docs/workspaces.md, Key rotation). `keys`: per epoch
/// after 0, the vault key sealed to each member that was in at that rotation (or added after). `rekey`: someone left or
/// was removed since. `log`: the member list (relay_remote::members), which the members check; appended to only when
/// the whole list still checks, so no member can break it for the others.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Vault { pub id: String, pub name: String, pub created: u64, pub members: Vec<Member>, pub invites: Vec<Invite>,
    #[serde(default)] pub(crate) epoch: u32, #[serde(default)] keys: BTreeMap<String, BTreeMap<String, String>>, #[serde(default)] rekey: bool,
    #[serde(default)] log: Vec<members::Entry> }
impl Vault {
    fn role(&self, fp: &str) -> Option<&str> { self.members.iter().find(|m| m.fp == fp).map(|m| m.role.as_str()) }
    fn has_admin(&self) -> bool { self.members.iter().any(|m| m.role == "admin") }
}

/// Exactly `n` lowercase hex characters: every id, code and blob name. Anything else never reaches a path.
pub(crate) fn hex(s: &str, n: usize) -> bool { s.len() == n && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) }
/// The file rounds' answer for a note that is a document now (docs.rs, `doc_bind`): only a Relay from before documents
/// writes one as a file.
const BOUND: &str = "this note is a shared document now: update Relay to change it";
pub(crate) fn dir(data: &Path) -> PathBuf { data.join("vaults") }

/// A vault's file, its expired and used-up invites left out. None when there is no such vault, an error when its file is
/// there and cannot be read.
fn read(data: &Path, id: &str) -> Result<Option<Vault>, String> {
    let v: Option<Vault> = sync::read_json_state(&dir(data).join(id).join("vault.json")).map_err(|e| format!("workspace {id} on this server: {e}"))?;
    let t = now();
    Ok(v.map(|mut v| { v.invites.retain(|i| i.expires > t && i.fails < INVITE_TRIES); v }))
}
fn load(data: &Path, id: &str) -> Option<Vault> { read(data, id).ok().flatten() }
fn ids(data: &Path) -> impl Iterator<Item = String> { fs::read_dir(dir(data)).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok().filter(|n| hex(n, 16))) }
/// What is wrong with the vaults whose file cannot be read: `all` leaves them out.
pub(crate) fn damaged(data: &Path) -> Vec<String> { ids(data).filter_map(|id| read(data, &id).err()).collect() }
fn save(data: &Path, v: &Vault) -> Result<(), String> {
    write_private(&dir(data).join(&v.id).join("vault.json"), &serde_json::to_string_pretty(v).unwrap()).map_err(|e| e.to_string())
}
/// Every vault here.
pub(crate) fn all(data: &Path) -> Vec<Vault> {
    let mut v: Vec<Vault> = ids(data).filter_map(|id| load(data, &id)).collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}
/// For the handshake: a device that is not paired gets in while some vault has an invite open (it may then only join).
pub fn invite_open(data: &Path) -> bool { all(data).iter().any(|v| !v.invites.is_empty()) }

/// Whether `fp` is admin of a vault here: it keeps this server (lib.rs KEEPER_OPS).
pub(crate) fn keeps(data: &Path, fp: &str) -> bool { all(data).iter().any(|v| v.role(fp) == Some("admin")) }

/// A revoked device leaves every vault without a member list. Nobody left: the vault goes, its ciphertext is of no use
/// to anyone here. A vault with a member list is left as it is (the device cannot connect any more, but only an admin of
/// the list can take it out, which changes the key): returns those vaults' names, for the CLI to say so.
// ponytail: no lock against a running server (revoke is the CLI's own process); clients.json has the same race with pair
pub(crate) fn forget(data: &Path, fps: &[String]) -> Vec<String> {
    let mut listed = vec![];
    for mut v in all(data) {
        if !v.log.is_empty() {
            if v.members.iter().any(|m| fps.contains(&m.fp)) { listed.push(v.name.clone()); }
            continue;
        }
        let (n, members) = (v.members.len() + v.invites.len(), v.members.len());
        v.members.retain(|m| !fps.contains(&m.fp));
        // the invites they made go too: a link of someone who is out lets nobody in
        v.invites.retain(|i| !fps.contains(&i.by));
        // the owner's revoke always goes through, also on the last admin: the longest-standing member takes over, or
        // nobody left could invite, remove or even leave
        if !v.has_admin() { if let Some(m) = v.members.iter_mut().min_by_key(|m| m.added) { m.role = "admin".into(); } }
        // a revoked member still holds the key: the next admin round rotates it
        if v.members.len() != members { v.rekey = true; }
        if v.members.is_empty() { fs::remove_dir_all(dir(data).join(&v.id)).ok(); } else if v.members.len() + v.invites.len() != n { save(data, &v).ok(); }
    }
    listed
}

/// The etag of the record at `p`, "" when there is none.
fn etag_at(p: &Path) -> Result<String, String> {
    match fs::read(p) { Ok(b) => Ok(sync::sha256_hex(&b)), Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()), Err(e) => Err(e.to_string()) }
}

/// A blob as the manifest last listed it, by (inode, size, mtime): a manifest reads only what changed since. Writes
/// never trust it, they hash the file under the vault's lock.
type Stamp = (u64, u64, i64, i64);
type Listed = HashMap<String, (Stamp, Value)>;

/// `fp`: this server's certificate, which an invite's proof is bound to. `locks`: one per vault, for every write.
/// `seen`: per vault, its records as the last manifest listed them, by name. `rooms`: the vaults' live streams (channel.rs).
/// `docs`: the documents' log lengths and members' daily bytes (docs.rs).
pub struct Vaults { data: PathBuf, fp: String, locks: Mutex<HashMap<String, Arc<Mutex<()>>>>, seen: Mutex<HashMap<String, Listed>>, pub(crate) rooms: Rooms,
    pub(crate) docs: crate::docs::Kept }

impl Vaults {
    pub fn new(data: &Path, fp: &str) -> Vaults { Vaults { data: data.into(), fp: fp.into(), locks: Mutex::default(), seen: Mutex::default(), rooms: Rooms::default(), docs: Default::default() } }
    pub(crate) fn data(&self) -> &Path { &self.data }
    pub(crate) fn blobs(&self, id: &str) -> PathBuf { dir(&self.data).join(id).join("blobs") }

    /// Vault `id`, read and changed by `f` without another request in between. A vault that is not there and one the
    /// caller is not a member of answer the same.
    fn locked<T>(&self, id: &str, f: impl FnOnce(&mut Vault) -> Result<T, String>) -> Result<T, String> {
        if !hex(id, 16) || !dir(&self.data).join(id).is_dir() { return Err("no such vault".into()); }
        let l = self.locks.lock().unwrap().entry(id.into()).or_default().clone();
        let _one = l.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut read(&self.data, id)?.ok_or("no such vault")?)
    }
    /// The same for a member, with its role.
    pub(crate) fn with<T>(&self, id: &str, fp: &str, f: impl FnOnce(&mut Vault, &str) -> Result<T, String>) -> Result<T, String> {
        self.locked(id, |v| { let role = v.role(fp).ok_or("no such vault")?.to_string(); f(v, &role) })
    }
    /// The same for a write: a reader is refused (`READ_ONLY`, docs/workspaces.md, Roles).
    pub(crate) fn writing<T>(&self, id: &str, fp: &str, f: impl FnOnce(&mut Vault, &str) -> Result<T, String>) -> Result<T, String> {
        self.with(id, fp, |v, role| if role == "reader" { Err(READ_ONLY.into()) } else { f(v, role) })
    }
    /// A team workspace's members (team.rs `apply`): `list` (fingerprint, name, role) replaces what vault.json has, kept
    /// as it is when nothing changed. Returns the fingerprints that are out now.
    pub(crate) fn set_members(&self, id: &str, list: &[(String, String, String)]) -> Result<Vec<String>, String> {
        self.locked(id, |v| {
            let gone: Vec<String> = v.members.iter().filter(|m| !list.iter().any(|(fp, ..)| *fp == m.fp)).map(|m| m.fp.clone()).collect();
            let next: Vec<Member> = list.iter().map(|(fp, name, role)| {
                let added = v.members.iter().find(|m| &m.fp == fp).map_or(now(), |m| m.added);
                Member { fp: fp.clone(), name: name.clone(), role: role.clone(), added, ..Default::default() }
            }).collect();
            let same = next.len() == v.members.len() && next.iter().all(|n| v.members.iter().any(|m| m.fp == n.fp && m.name == n.name && m.role == n.role));
            if !same { v.members = next; save(&self.data, v)?; }
            Ok(gone)
        })
    }
    /// For a server made an organisation (team.rs `convert`): whether `keys` are vault `id`'s, before the server keeps
    /// them and hands them to every member. They must hold the key of the vault's epoch now, and open the meta of one
    /// record of every epoch its records are under (an empty vault has nothing to check them against).
    pub(crate) fn check_keys(&self, id: &str, keys: &relay_remote::vault::Keys) -> Result<(), String> {
        self.locked(id, |v| {
            if keys.get(v.epoch).is_none() { return Err(format!("{}: the keys end before the workspace's key {}", v.name, v.epoch)); }
            let mut seen = std::collections::BTreeSet::new();
            for e in fs::read_dir(self.blobs(id)).into_iter().flatten().flatten() {
                let Some(name) = e.file_name().to_str().filter(|n| hex(n, 64)).map(String::from) else { continue };
                let Ok(rec) = fs::read(e.path()) else { continue };
                let (Some(at), Some((meta, _))) = (epoch(&rec), split(&rec)) else { continue };
                if !seen.insert(at) { continue; }
                keys.open_meta(at, &name, meta).map_err(|_| format!("{}: these are not the workspace's keys", v.name))?;
            }
            Ok(())
        })
    }
    /// Vault `id`'s invite links gone (a server made an organisation takes no `vault_join`).
    pub(crate) fn drop_invites(&self, id: &str) -> Result<(), String> {
        self.locked(id, |v| if v.invites.is_empty() { Ok(()) } else { v.invites.clear(); save(&self.data, v) })
    }
    /// A read: the caller must be a member now, the blobs it reads are each written whole (temp file and rename).
    pub(crate) fn member(&self, id: &str, fp: &str) -> Result<Vault, String> {
        let v = if hex(id, 16) { read(&self.data, id)? } else { None };
        v.filter(|v| v.role(fp).is_some()).ok_or_else(|| "no such vault".into())
    }

    /// A new vault, `who` (the caller's device name) its admin.
    pub fn create(&self, fp: &str, who: &str, name: &str) -> Result<Value, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) { return Err(format!("a vault name is 1 to {MAX_NAME} characters")); }
        let id = tls::random_secret()[..16].to_string();
        let v = Vault { id: id.clone(), name: name.into(), created: now(), members: vec![Member { fp: fp.into(), name: who.into(), role: "admin".into(), added: now(), pk: String::new(), id: String::new(), sig: String::new(), mac: String::new(), imac: String::new(), via: String::new() }], invites: vec![],
            epoch: 0, keys: BTreeMap::new(), rekey: false, log: vec![] };
        fs::create_dir_all(self.blobs(&id)).map_err(|e| e.to_string())?;
        save(&self.data, &v)?;
        Ok(json!({"vault": {"id": id, "name": v.name}}))
    }
    /// Its members, and its open invites for an admin.
    pub fn info(&self, fp: &str, id: &str) -> Result<Value, String> {
        let v = self.member(id, fp)?;
        let role = v.role(fp).unwrap_or_default();
        let members: Vec<Value> = v.members.iter().map(|m| json!({"name": m.name, "fp": m.fp, "role": m.role, "added": m.added, "pk": m.pk, "id": m.id, "sig": m.sig, "mac": m.mac, "imac": m.imac, "via": m.via})).collect();
        let invites: Vec<Value> = if role == "admin" { v.invites.iter().map(|i| json!({"id": i.id, "role": i.role, "expires": i.expires})).collect() } else { vec![] };
        // each rotated key as sealed to the caller (nobody gets another member's), with who it was sealed to: the
        // rotating admin signed that list
        let keys: serde_json::Map<String, Value> = v.keys.iter().filter_map(|(e, by)| by.get(fp).map(|w| (e.clone(), json!({"sealed": w})))).collect();
        Ok(json!({"vault": {"id": v.id, "name": v.name, "role": role, "me": fp, "members": members, "invites": invites, "epoch": v.epoch, "rekey": v.rekey, "keys": keys}}))
    }

    /// An admin opens an invite: its code goes into the link. `epoch`: the newest key the inviter's Relay sealed into
    /// it; one behind is refused (`key changed`): that Relay fetches the new key and invites again.
    pub fn invite(&self, fp: &str, id: &str, role: &str, wrapped: &str, epoch: u64) -> Result<Value, String> {
        if role != "admin" && role != "member" { return Err("role is admin or member".into()); }
        if wrapped.is_empty() || wrapped.len() > MAX_WRAPPED || !hex(wrapped, wrapped.len()) { return Err("bad wrapped key".into()); }
        self.with(id, fp, |v, me| {
            if me != "admin" { return Err("only an admin can invite".into()); }
            if epoch != v.epoch as u64 { return Err("key changed".into()); }
            let i = Invite { id: tls::random_secret()[..16].into(), code: tls::random_secret(), role: role.into(), wrapped: wrapped.into(), expires: now() + INVITE_SECS, fails: 0, by: fp.into() };
            let out = json!({"invite": {"id": i.id, "code": i.code, "expires": i.expires}});
            v.invites.push(i);
            save(&self.data, v)?;
            Ok(out)
        })
    }
    pub fn invite_revoke(&self, fp: &str, id: &str, invite: &str) -> Result<(), String> {
        self.writing(id, fp, |v, me| {
            if me != "admin" { return Err("only an admin can revoke an invite".into()); }
            v.invites.retain(|i| i.id != invite);
            save(&self.data, v)
        })
    }

    /// A device joins with an invite link: the proof binds the link's code to both certificates. A wrong one counts,
    /// the fifth drops the invite; a good one uses it up. A device new here becomes a vault-only client. One that is a
    /// member already keeps its membership, raised to admin by an admin invite, never lowered (that could leave the
    /// vault without an admin).
    pub fn join(&self, fp: &str, id: &str, invite: &str, name: &str, proof: &str) -> Result<Value, String> {
        if !hex(invite, 16) { return Err("bad invite".into()); }
        self.locked(id, |v| {
            let i = v.invites.iter().position(|i| i.id == invite).ok_or("this invite is used, expired or revoked")?;
            if !tls::verify_proof(&v.invites[i].code, fp, &self.fp, proof) {
                v.invites[i].fails += 1;
                if v.invites[i].fails >= INVITE_TRIES { v.invites.remove(i); }
                save(&self.data, v).ok();
                return Err("wrong invite code".into());
            }
            let inv = v.invites.remove(i);
            // an invite counts only while its maker is still an admin here
            if v.role(&inv.by) != Some("admin") { save(&self.data, v).ok(); return Err("this invite is used, expired or revoked".into()); }
            let _c = CLIENTS.lock().unwrap_or_else(|e| e.into_inner());
            let mut list = clients_to_change(&self.data)?;
            let known = list.iter().find(|c| c.fp == fp).map(|c| c.name.clone());
            let who = known.clone().unwrap_or_else(|| device_name(&list, name, fp));
            match v.members.iter_mut().find(|m| m.fp == fp) {
                // with a member list a promotion is an entry on it, never the server's own doing
                Some(m) => if inv.role == "admin" && v.log.is_empty() { m.role = "admin".into(); },
                None => v.members.push(Member { fp: fp.into(), name: who.clone(), role: inv.role.clone(), added: now(), pk: String::new(), id: String::new(), sig: String::new(), mac: String::new(), imac: String::new(), via: inv.id.clone() }),
            }
            // the vault first: a member that is not a client yet cannot connect, a client in no vault could
            save(&self.data, v)?;
            if known.is_none() {
                list.push(Client { name: who, fp: fp.into(), added: now(), parent: None, vaults_only: true });
                save_clients(&self.data, &list).map_err(|e| e.to_string())?;
            }
            Ok(json!({"vault": {"id": v.id, "name": v.name}, "role": v.role(fp), "wrapped": inv.wrapped}))
        })
    }

    /// An admin removes a member, or a member leaves. Never the last admin while others stay; the last member takes the
    /// vault with it. A vault-only device in no vault any more is unpaired.
    pub fn remove(&self, fp: &str, id: &str, who: &str) -> Result<(), String> {
        self.with(id, fp, |v, me| {
            // the member list decides who is in: a removal is a signed entry on it (vault_append)
            if !v.log.is_empty() { return Err("this workspace has a member list: remove members from the member list".into()); }
            self.drop_member(v, fp, me, who)
        })?;
        self.removed(id, who)
    }
    /// `who` out of `v`, asked by `fp` with role `me`, saved (or the vault gone with its last member).
    fn drop_member(&self, v: &mut Vault, fp: &str, me: &str, who: &str) -> Result<(), String> {
        if me != "admin" && fp != who { return Err("only an admin can remove someone else".into()); }
        if v.role(who).is_none() { return Err("not a member of this vault".into()); }
        let had_admin = v.has_admin();
        v.members.retain(|m| m.fp != who);
        v.invites.retain(|i| i.by != who);
        if v.members.is_empty() { return fs::remove_dir_all(dir(&self.data).join(&v.id)).map_err(|e| e.to_string()); }
        if had_admin && !v.has_admin() { return Err("that would leave the vault without an admin".into()); }
        // they keep the key they had: the next admin round rotates it (docs/workspaces.md, Key rotation)
        v.rekey = true;
        save(&self.data, v)
    }
    /// After a removal: their open stream goes now, not at the next check; a vault-only device in no vault is unpaired.
    fn removed(&self, id: &str, who: &str) -> Result<(), String> {
        self.rooms.kick(id, who);
        let _c = CLIENTS.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = clients_to_change(&self.data)?;
        // a vault that cannot be read may still have them: they stay paired
        if damaged(&self.data).is_empty() && list.iter().any(|c| c.fp == who && c.vaults_only) && !all(&self.data).iter().any(|v| v.role(who).is_some()) {
            list.retain(|c| c.fp != who);
            save_clients(&self.data, &list).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// A member publishes its own keys (`vault_pk`): checked for shape only, the members check the rest.
    pub fn set_pk(&self, fp: &str, vault: &str, p: &Value) -> Result<(), String> {
        let s = |f: &str| p[f].as_str().unwrap_or_default().to_string();
        let (pk, id, sig, mac, imac) = (s("pk"), s("id"), s("sig"), s("mac"), s("imac"));
        let ok_mac = mac.split_once(':').is_some_and(|(e, h)| e.parse::<u32>().is_ok() && hex(h, 64));
        if !hex(&pk, 64) || !hex(&id, 64) || !hex(&sig, 128) || !ok_mac || !(imac.is_empty() || hex(&imac, 64)) { return Err("bad public key".into()); }
        self.with(vault, fp, |v, _| {
            let m = v.members.iter_mut().find(|m| m.fp == fp).ok_or("no such vault")?;
            (m.pk, m.id, m.sig, m.mac, m.imac) = (pk, id, sig, mac, imac);
            save(&self.data, v)
        })
    }
    /// An admin makes the next epoch current: its key sealed to every member, each by fingerprint, none left out (a
    /// member without one could read nothing new). In one step, so an interrupted rotation never half happens. Open
    /// invites go: they carry the keys up to the old epoch.
    pub fn rotate(&self, fp: &str, id: &str, next: u64, keys: &serde_json::Map<String, Value>, entry: Option<&Value>) -> Result<Value, String> {
        self.writing(id, fp, |v, me| {
            if me != "admin" { return Err("only an admin can change the key".into()); }
            if next != v.epoch as u64 + 1 || next > MAX_EPOCH as u64 { return Err(format!("the key is at epoch {} here", v.epoch)); }
            // with a member list: the `rekey` entry goes on it in the same write, and the keys are for its members
            let holders: Vec<String> = match entry {
                Some(e) => {
                    let e: members::Entry = serde_json::from_value(e.clone()).map_err(|_| "bad member list entry")?;
                    if e.kind != "rekey" || e.epoch as u64 != next || e.by != fp { return Err("not this key change's entry".into()); }
                    let mut log = v.log.clone();
                    log.push(e);
                    members::check(&v.id, &log, None)?;
                    v.log = log;
                    members::check(&v.id, &v.log, None)?.0.members.into_keys().collect()
                }
                None if v.log.is_empty() => v.members.iter().map(|m| m.fp.clone()).collect(),
                None => return Err("this vault has a member list: the key change goes on it".into()),
            };
            let mut sealed = BTreeMap::new();
            for h in &holders {
                let w = keys.get(h).and_then(Value::as_str).filter(|w| !w.is_empty() && w.len() <= MAX_WRAPPED && hex(w, w.len())).ok_or_else(|| format!("no key sealed for {h}"))?;
                sealed.insert(h.clone(), w.to_string());
            }
            if keys.len() != sealed.len() { return Err("a key sealed for someone who is no member".into()); }
            (v.epoch, v.rekey) = (next as u32, false);
            v.keys.insert(next.to_string(), sealed);
            v.invites.clear();
            save(&self.data, v)?;
            Ok(json!({"epoch": v.epoch}))
        })
    }

    /// Every record: its name, etag, size and meta part (hex). One that cannot be read or is no record is listed too,
    /// with an empty meta (and an empty etag when unreadable): left out, it would read as deleted, and every member would
    /// delete that file. With an empty meta a member's Relay keeps it as it was (`SealedRemote::know`).
    /// The member list from entry `from` on, and its length, for a member.
    pub fn log(&self, fp: &str, id: &str, from: u64) -> Result<Value, String> {
        let v = self.member(id, fp)?;
        Ok(json!({"entries": v.log.get(from as usize..).unwrap_or_default(), "len": v.log.len()}))
    }
    /// A member appends an entry it signed (`by` is the caller), only when the whole list then still checks: no member
    /// can break it for the others. A `remove` or `leave` removes the member here too, in the same write; an `add`
    /// stores the keys sealed to the new member (`keys`: epoch -> sealed) for the epochs since its invite.
    pub fn append(&self, fp: &str, id: &str, entry: &Value, keys: &serde_json::Map<String, Value>) -> Result<(), String> {
        let e: members::Entry = serde_json::from_value(entry.clone()).map_err(|_| "bad member list entry")?;
        let mut gone = None;
        self.with(id, fp, |v, me| {
            if e.by != fp { return Err("an entry signed by someone else".into()); }
            match e.kind.as_str() {
                "create" if !v.log.is_empty() || me != "admin" => return Err("this vault has a member list".into()),
                "rekey" => return Err("a key change goes with vault_rotate".into()),
                "add" if v.role(&e.fp).is_none() => return Err("only who joined can be added".into()),
                _ => {}
            }
            let mut log = v.log.clone();
            log.push(e.clone());
            members::check(&v.id, &log, None)?;
            v.log = log;
            // the roles here follow the list: who may rotate or invite on this server is who the list says
            match e.kind.as_str() {
                "add" | "promote" | "demote" => {
                    let role = match e.kind.as_str() { "promote" => "admin", "demote" => "member", _ => e.role.as_str() };
                    if let Some(m) = v.members.iter_mut().find(|m| m.fp == e.fp) { m.role = role.into(); }
                }
                _ => {}
            }
            if e.kind == "add" {
                for (ep, w) in keys {
                    let w = w.as_str().filter(|w| !w.is_empty() && w.len() <= MAX_WRAPPED && hex(w, w.len())).ok_or("bad sealed key")?;
                    if ep.parse::<u32>().ok().filter(|x| *x >= 1 && *x <= v.epoch).is_none() { return Err("a key of an epoch that is not here".into()); }
                    v.keys.entry(ep.clone()).or_default().insert(e.fp.clone(), w.into());
                }
            }
            if e.kind == "remove" || e.kind == "leave" {
                gone = Some(e.fp.clone());
                // the list (checked above) keeps an admin; the server's own roles follow it
                v.members.retain(|m| m.fp != e.fp);
                v.invites.retain(|i| i.by != e.fp);
                v.rekey = true;
                return save(&self.data, v);
            }
            save(&self.data, v)
        })?;
        if let Some(who) = gone { self.removed(id, &who)?; }
        Ok(())
    }

    /// Besides the blobs, what a member's Relay needs for the keys (`keep_keys`): the epoch, whether a rotation is due,
    /// its role and the public key it registered.
    pub fn manifest(&self, fp: &str, id: &str) -> Result<Value, String> { self.manifest_rev(fp, id, None) }
    /// With `seen`, the revision the app holds: no records when they are still the same.
    pub fn manifest_rev(&self, fp: &str, id: &str, seen: Option<&str>) -> Result<Value, String> {
        let v = self.member(id, fp)?;
        let m = v.members.iter().find(|m| m.fp == fp).ok_or("no such vault")?;
        let state = json!({"epoch": v.epoch, "rekey": v.rekey, "role": m.role, "me": {"fp": fp, "pk": m.pk, "mac": m.mac}});
        let mut blobs = self.blobs_listed(id)?;
        // a record that is a document's now (docs.rs, `doc_bind`): said, so a Relay does not seal it again either
        let bound = self.all_bound(id)?;
        for b in &mut blobs { if b["name"].as_str().is_some_and(|n| bound.contains(n)) { b["bound"] = json!(true); } }
        // read from the folder in any order
        blobs.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        let mut out = state;
        let blobs = json!(blobs);
        // the epoch with it: after a key change the same records have to be sealed again
        let rev = sync::sha256_hex(format!("{}\n{blobs}", v.epoch).as_bytes());
        if seen == Some(rev.as_str()) { out["unchanged"] = json!(true); } else { out["blobs"] = blobs; }
        out["rev"] = json!(rev);
        Ok(out)
    }
    fn blobs_listed(&self, id: &str) -> Result<Vec<Value>, String> {
        let (mut out, mut listed) = (vec![], Listed::new());
        let seen = {
            let mut all = self.seen.lock().unwrap();
            // a vault gone (its last member left, or `revoke` in another process) leaves nothing behind here
            all.retain(|v, _| dir(&self.data).join(v).is_dir());
            all.remove(id).unwrap_or_default()
        };
        let dir = match fs::read_dir(self.blobs(id)) { Ok(d) => Some(d), Err(e) if e.kind() == std::io::ErrorKind::NotFound => None, Err(e) => return Err(e.to_string()) };
        for e in dir.into_iter().flatten() {
            let e = e.map_err(|e| e.to_string())?;
            // a write's temp file is no record
            let Some(name) = e.file_name().to_str().filter(|n| hex(n, 64)).map(String::from) else { continue };
            let p = e.path();
            let m = match e.metadata() {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                // there, only not readable now: a record left out would read as a file somebody deleted
                Err(_) => { out.push(json!({"name": name, "etag": "", "size": 0, "meta": ""})); continue; }
            };
            let stamp = stamp(&m);
            if let Some((s, v)) = seen.get(&name).filter(|(s, _)| *s == stamp) { out.push(v.clone()); listed.insert(name, (*s, v.clone())); continue; }
            let v = match fs::read(&p) {
                Ok(b) => json!({"name": name, "etag": sync::sha256_hex(&b), "size": b.len(), "meta": split(&b).map(|(m, _)| tls::hex(m)).unwrap_or_default(), "e": split(&b).and(epoch(&b)).unwrap_or(0)}),
                // not cached: the next manifest reads it again
                Err(_) => { out.push(json!({"name": name, "etag": "", "size": m.len(), "meta": ""})); continue; }
            };
            listed.insert(name, (stamp, v.clone()));
            out.push(v);
        }
        self.seen.lock().unwrap().insert(id.into(), listed);
        Ok(out)
    }
    /// A record and its etag.
    pub fn get(&self, fp: &str, id: &str, name: &str) -> Result<(Vec<u8>, String), String> {
        self.member(id, fp)?;
        if !hex(name, 64) { return Err("bad name".into()); }
        let b = fs::read(self.blobs(id).join(name)).map_err(|_| "no such file")?;
        let etag = sync::sha256_hex(&b);
        Ok((b, etag))
    }
    /// Write a record while the one there still has etag `expect` ("": none). Returns the new etag.
    pub fn put(&self, fp: &str, id: &str, name: &str, record: &[u8], expect: Option<&str>) -> Result<String, String> {
        if !hex(name, 64) { return Err("bad name".into()); }
        if record.len() as u64 > MAX_RECORD || split(record).is_none() { return Err("not a record".into()); }
        let expect = expect.ok_or("expect missing")?;
        self.writing(id, fp, |v, _| {
            // only under the current key: a Relay that has not fetched the new one fetches it and writes again
            match epoch(record).unwrap_or(0).cmp(&v.epoch) {
                std::cmp::Ordering::Less => return Err("key changed".into()),
                std::cmp::Ordering::Greater => return Err("no such key epoch".into()),
                std::cmp::Ordering::Equal => {}
            }
            if self.bound(id, name) { return Err(BOUND.into()); }
            let p = self.blobs(id).join(name);
            if etag_at(&p)? != expect { return Err("changed meanwhile".into()); }
            sync::write_atomic(&p, record, None).map_err(|e| e.to_string())?;
            Ok(sync::sha256_hex(record))
        })
    }
    /// Delete a record while it still has etag `expect`.
    pub fn delete(&self, fp: &str, id: &str, name: &str, expect: Option<&str>) -> Result<(), String> {
        if !hex(name, 64) { return Err("bad name".into()); }
        let expect = expect.ok_or("expect missing")?;
        self.writing(id, fp, |_, _| {
            if self.bound(id, name) { return Err(BOUND.into()); }
            let p = self.blobs(id).join(name);
            if etag_at(&p)? != expect { return Err("changed meanwhile".into()); }
            if !expect.is_empty() { fs::remove_file(&p).map_err(|e| e.to_string())?; }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients;
    use relay_remote::vault::MAX_META;

    const ADMIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const SERVER: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

    /// A store in a temp folder of its own, gone with it when the test ends, also when it fails.
    struct Store(Vaults);
    impl std::ops::Deref for Store { type Target = Vaults; fn deref(&self) -> &Vaults { &self.0 } }
    impl Drop for Store { fn drop(&mut self) { fs::remove_dir_all(&self.0.data).ok(); } }
    fn store(tag: &str) -> Store {
        let d = std::env::temp_dir().join(format!("relay-vaults-{tag}-{}", std::process::id()));
        fs::remove_dir_all(&d).ok();
        fs::create_dir_all(&d).unwrap();
        Store(Vaults::new(&d, SERVER))
    }
    /// A record the server accepts: a meta part of `meta` bytes, then `data`. Never decrypted here.
    fn record(meta: &[u8], data: &[u8]) -> Vec<u8> { [&(meta.len() as u32).to_be_bytes()[..], meta, data].concat() }
    fn name(c: char) -> String { c.to_string().repeat(64) }
    fn listed(s: &Vaults, id: &str) -> Vec<Value> { s.manifest(ADMIN, id).unwrap()["blobs"].as_array().unwrap().clone() }
    fn made(s: &Vaults) -> String { s.create(ADMIN, "laptop", "Team").unwrap()["vault"]["id"].as_str().unwrap().to_string() }
    fn invite(s: &Vaults, id: &str, role: &str) -> (String, String) {
        let v = s.invite(ADMIN, id, role, &"ab".repeat(32), 0).unwrap();
        (v["invite"]["id"].as_str().unwrap().into(), v["invite"]["code"].as_str().unwrap().into())
    }
    fn join(s: &Vaults, fp: &str, id: &str, role: &str) {
        let (inv, code) = invite(s, id, role);
        s.join(fp, id, &inv, "colleague", &tls::proof(&code, fp, SERVER)).unwrap();
    }

    #[test]
    fn puts_and_deletes_are_compare_and_swap() {
        let s = store("cas");
        let id = made(&s);
        let (one, two) = (record(b"m1", b"one"), record(b"m2", b"two"));
        assert!(s.put(ADMIN, &id, &name('1'), &one, None).unwrap_err().contains("expect missing"));
        assert!(s.put(ADMIN, &id, &name('1'), &one, Some("ff")).unwrap_err().contains("changed meanwhile"), "absent is \"\"");
        let e1 = s.put(ADMIN, &id, &name('1'), &one, Some("")).unwrap();
        assert_eq!(e1, sync::sha256_hex(&one));
        assert!(s.put(ADMIN, &id, &name('1'), &two, Some("")).unwrap_err().contains("changed meanwhile"), "it exists now");
        let e2 = s.put(ADMIN, &id, &name('1'), &two, Some(&e1)).unwrap();
        assert!(s.put(ADMIN, &id, &name('1'), &one, Some(&e1)).unwrap_err().contains("changed meanwhile"), "an older etag");
        assert_eq!(s.get(ADMIN, &id, &name('1')).unwrap(), (two.clone(), e2.clone()));
        assert!(s.delete(ADMIN, &id, &name('1'), Some(&e1)).unwrap_err().contains("changed meanwhile"));
        s.delete(ADMIN, &id, &name('1'), Some(&e2)).unwrap();
        assert!(s.get(ADMIN, &id, &name('1')).is_err());
        assert!(s.delete(ADMIN, &id, &name('1'), Some(&e2)).unwrap_err().contains("changed meanwhile"), "already gone");
    }

    #[test]
    fn the_manifest_lists_meta_etag_and_size_and_a_malformed_record_is_refused() {
        let s = store("manifest");
        let id = made(&s);
        let r = record(&[1, 2, 0xfe], b"ciphertext");
        let etag = s.put(ADMIN, &id, &name('a'), &r, Some("")).unwrap();
        fs::write(s.blobs(&id).join(".tmp-left-over"), b"x").unwrap();
        let m = listed(&s, &id);
        assert_eq!(m, vec![json!({"name": name('a'), "etag": etag, "size": r.len(), "meta": "0102fe", "e": 0})]);
        assert_eq!(listed(&s, &id), m, "from the cache the second time");
        // rewritten: the manifest sees the new one, not the cached one
        let r2 = record(b"", b"x");
        let e2 = s.put(ADMIN, &id, &name('a'), &r2, Some(&etag)).unwrap();
        assert_eq!(listed(&s, &id)[0]["etag"], e2);
        for bad in [vec![], vec![0, 0, 0], record(b"meta", b"")[..6].to_vec(), [&(MAX_META as u32 + 1).to_be_bytes()[..], &vec![0; MAX_META + 1]].concat()] {
            assert!(s.put(ADMIN, &id, &name('b'), &bad, Some("")).unwrap_err().contains("not a record"), "{bad:?}");
        }
        assert!(s.put(ADMIN, &id, &name('b'), &record(&vec![0; MAX_META], b""), Some("")).is_ok(), "64 KiB of meta is fine");
        for bad in ["../vault.json", &name('A'), &"a".repeat(63)] { assert!(s.put(ADMIN, &id, bad, &r, Some("")).unwrap_err().contains("bad name"), "{bad}"); }
    }

    #[test]
    fn the_manifest_says_unchanged_only_for_the_same_records() {
        let s = store("rev");
        let id = made(&s);
        let ask = |rev: Option<&str>| { let m = s.manifest_rev(ADMIN, &id, rev).unwrap(); (m["rev"].as_str().unwrap().to_string(), m["blobs"].is_array(), m["unchanged"] == true) };
        let (r0, full, _) = ask(None);
        assert!(full);
        assert_eq!(ask(Some(&r0)), (r0.clone(), false, true));
        for c in ['b', 'a', 'c'] { s.put(ADMIN, &id, &name(c), &record(b"m", b"one"), Some("")).unwrap(); }
        let (r1, full, same) = ask(Some(&r0));
        assert!(full && !same && r1 != r0);
        assert_eq!(ask(Some(&r1)), (r1.clone(), false, true));
        s.doc_bind(ADMIN, &id, &[name('a')]).unwrap();
        let (r2, full, _) = ask(Some(&r1));
        assert!(full && r2 != r1, "a record that became a document's");
        assert!(ask(None).1, "an older app asks for no revision and gets the list");
    }
    #[test]
    fn a_record_that_is_no_record_is_still_listed() {
        // left out, the members would read the file as deleted and delete it everywhere
        let s = store("garbage");
        let id = made(&s);
        for (c, b) in [('c', &b"garbage"[..]), ('d', &[0, 0][..]), ('e', &[0, 0, 0, 9, 1][..])] { fs::write(s.blobs(&id).join(name(c)), b).unwrap(); }
        let mut m = listed(&s, &id);
        m.sort_by_key(|v| v["name"].as_str().unwrap().to_string());
        assert_eq!(m, [('c', &b"garbage"[..]), ('d', &[0, 0][..]), ('e', &[0, 0, 0, 9, 1][..])].map(|(c, b)| json!({"name": name(c), "etag": sync::sha256_hex(b), "size": b.len(), "meta": "", "e": 0})));
        assert_eq!(listed(&s, &id).len(), 3, "from the cache too");
    }

    #[test]
    fn input_is_checked() {
        let s = store("input");
        assert!(s.create(ADMIN, "laptop", " ").is_err());
        assert!(s.create(ADMIN, "laptop", &"x".repeat(MAX_NAME + 1)).is_err());
        let id = made(&s);
        assert!(s.invite(ADMIN, &id, "owner", "ab", 0).unwrap_err().contains("role"));
        assert!(s.invite(ADMIN, &id, "member", &"a".repeat(MAX_WRAPPED + 1), 0).unwrap_err().contains("wrapped"));
        assert!(s.invite(ADMIN, &id, "member", "xyz", 0).unwrap_err().contains("wrapped"));
        assert!(s.invite(ADMIN, &id, "member", &"a".repeat(MAX_WRAPPED), 0).is_ok());
        assert!(s.info(ADMIN, &id.to_uppercase()).is_err());
        assert!(s.info(ADMIN, "../../clients.js").is_err());
        assert!(s.join(OTHER, &id, "nothex", "x", "00").unwrap_err().contains("bad invite"));
    }

    #[test]
    fn invites_expire_and_five_wrong_proofs_drop_one() {
        let s = store("invites");
        let id = made(&s);
        assert!(!invite_open(&s.data));
        let (inv, code) = invite(&s, &id, "member");
        assert!(invite_open(&s.data));
        for _ in 0..4 { assert!(s.join(OTHER, &id, &inv, "x", &tls::proof("0".repeat(32).as_str(), OTHER, SERVER)).unwrap_err().contains("wrong invite code")); }
        assert_eq!(s.info(ADMIN, &id).unwrap()["vault"]["invites"].as_array().unwrap().len(), 1, "four wrong ones leave it");
        assert!(s.join(OTHER, &id, &inv, "x", "00").is_err());
        assert!(s.join(OTHER, &id, &inv, "x", &tls::proof(&code, OTHER, SERVER)).unwrap_err().contains("used, expired or revoked"), "the fifth dropped it");
        assert!(!invite_open(&s.data));
        // a day later
        let (inv, code) = invite(&s, &id, "member");
        let mut v = load(&s.data, &id).unwrap();
        v.invites[0].expires = now() - 1;
        save(&s.data, &v).unwrap();
        assert!(!invite_open(&s.data));
        assert!(s.join(OTHER, &id, &inv, "x", &tls::proof(&code, OTHER, SERVER)).is_err());
        assert!(s.info(ADMIN, &id).unwrap()["vault"]["invites"].as_array().unwrap().is_empty());
        // revoked
        let (inv, code) = invite(&s, &id, "member");
        s.invite_revoke(ADMIN, &id, &inv).unwrap();
        assert!(s.join(OTHER, &id, &inv, "x", &tls::proof(&code, OTHER, SERVER)).is_err());
    }

    #[test]
    fn a_join_uses_the_invite_and_adds_a_vault_only_client() {
        let s = store("join");
        save_clients(&s.data, &[Client { name: "colleague".into(), fp: SERVER.into(), added: 1, parent: None, vaults_only: false }]).unwrap();
        let id = made(&s);
        let (inv, code) = invite(&s, &id, "member");
        // a proof for another device's certificate does not count for this one
        assert!(s.join(OTHER, &id, &inv, "colleague", &tls::proof(&code, ADMIN, SERVER)).is_err());
        let r = s.join(OTHER, &id, &inv, "colleague", &tls::proof(&code, OTHER, SERVER)).unwrap();
        assert_eq!((r["role"].as_str(), r["wrapped"].as_str(), r["vault"]["name"].as_str()), (Some("member"), Some("ab".repeat(32).as_str()), Some("Team")));
        let c = clients(&s.data).into_iter().find(|c| c.fp == OTHER).unwrap();
        assert!(c.vaults_only);
        assert_eq!(c.name, "colleague 2", "deduplicated as pair does");
        assert!(s.join(OTHER, &id, &inv, "colleague", &tls::proof(&code, OTHER, SERVER)).is_err(), "single use");
        // a member sees the members, not the invites
        invite(&s, &id, "member");
        let info = s.info(OTHER, &id).unwrap();
        assert_eq!(info["vault"]["members"].as_array().unwrap().len(), 2);
        assert!(info["vault"]["invites"].as_array().unwrap().is_empty());
        assert_eq!(s.info(ADMIN, &id).unwrap()["vault"]["invites"].as_array().unwrap().len(), 1);
        // a member may not invite; joining again with an admin invite raises it, a member invite never lowers
        assert!(s.invite(OTHER, &id, "member", "ab", 0).unwrap_err().contains("only an admin"));
        join(&s, OTHER, &id, "admin");
        join(&s, OTHER, &id, "member");
        assert_eq!(s.info(OTHER, &id).unwrap()["vault"]["role"], "admin");
        assert_eq!(clients(&s.data).len(), 2, "a known device is not added twice");
    }

    #[test]
    fn a_non_member_gets_nothing() {
        let s = store("walls");
        let id = made(&s);
        let e1 = s.put(ADMIN, &id, &name('1'), &record(b"m", b"d"), Some("")).unwrap();
        let no = |r: Result<Value, String>| assert_eq!(r.unwrap_err(), "no such vault");
        no(s.info(OTHER, &id));
        no(s.invite(OTHER, &id, "admin", "ab", 0));
        no(s.invite_revoke(OTHER, &id, "0000000000000000").map(|_| json!({})));
        no(s.remove(OTHER, &id, ADMIN).map(|_| json!({})));
        no(s.remove(OTHER, &id, OTHER).map(|_| json!({})));
        no(s.manifest(OTHER, &id).map(|m| json!(m)));
        no(s.get(OTHER, &id, &name('1')).map(|_| json!({})));
        no(s.put(OTHER, &id, &name('1'), &record(b"m", b"x"), Some(&e1)).map(|e| json!(e)));
        no(s.put(OTHER, &id, &name('2'), &record(b"m", b"x"), Some("")).map(|e| json!(e)));
        no(s.delete(OTHER, &id, &name('1'), Some(&e1)).map(|_| json!({})));
        no(s.info(OTHER, "0123456789abcdef"));
        assert_eq!(s.get(ADMIN, &id, &name('1')).unwrap().1, e1, "untouched");
    }

    #[test]
    fn the_last_admin_stays_and_a_leaver_with_no_vault_is_unpaired() {
        let s = store("admin");
        let id = made(&s);
        join(&s, OTHER, &id, "member");
        assert!(s.remove(ADMIN, &id, ADMIN).unwrap_err().contains("without an admin"));
        assert!(s.remove(OTHER, &id, ADMIN).unwrap_err().contains("only an admin"));
        // a second vault keeps the colleague paired after it leaves the first
        let id2 = made(&s);
        join(&s, OTHER, &id2, "member");
        s.remove(OTHER, &id, OTHER).unwrap();
        assert!(clients(&s.data).iter().any(|c| c.fp == OTHER));
        assert!(s.remove(OTHER, &id, OTHER).is_err(), "gone");
        // a workspace whose file is damaged says so, and nobody is unpaired on the strength of it
        let file = dir(&s.data).join(&id2).join("vault.json");
        let whole = fs::read_to_string(&file).unwrap();
        fs::write(&file, &whole[..whole.len() / 2]).unwrap();
        assert!(s.member(&id2, OTHER).err().unwrap().contains("vault.json is damaged"));
        s.removed(&id, OTHER).unwrap();
        assert!(clients(&s.data).iter().any(|c| c.fp == OTHER));
        fs::write(&file, whole).unwrap();
        // the admin removes it from the last one: no vault left, so no client either
        s.remove(ADMIN, &id2, OTHER).unwrap();
        assert!(!clients(&s.data).iter().any(|c| c.fp == OTHER));
        // the last member leaving takes the vault along
        s.remove(ADMIN, &id, ADMIN).unwrap();
        assert!(!dir(&s.data).join(&id).exists());
    }

    #[test]
    fn an_invite_dies_with_its_maker() {
        let s = store("maker");
        let id = made(&s);
        join(&s, OTHER, &id, "admin");
        let (inv, code) = invite(&s, &id, "member");
        // ADMIN made that invite; the second admin removes ADMIN, and the link lets nobody in any more
        s.remove(OTHER, &id, ADMIN).unwrap();
        let late = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
        assert!(s.join(late, &id, &inv, "late", &tls::proof(&code, late, SERVER)).is_err());
    }
    #[test]
    fn a_revoked_last_admin_hands_over_to_the_longest_member() {
        let s = store("handover");
        let id = made(&s);
        join(&s, OTHER, &id, "member");
        forget(&s.data, &[ADMIN.to_string()]);
        // OTHER is admin now: it can invite, and it can leave again
        assert!(s.invite(OTHER, &id, "member", &"ab".repeat(32), 0).is_ok());
        s.remove(OTHER, &id, OTHER).unwrap();
    }
    #[test]
    fn a_vault_admin_keeps_the_server_and_nothing_more() {
        let s = store("keeper");
        let may = |op: &str| crate::vaults_only_may(&s.data, OTHER, op);
        let (id, id2) = (made(&s), made(&s));
        join(&s, OTHER, &id, "member");
        join(&s, OTHER, &id2, "member");
        assert!(may("vault_info") && !may("info") && !may("update") && !may("claude_update") && !may("claude_login_start"), "a member only works with its vaults");
        // promoted (an admin invite raises it): it may see and update the server, not more
        join(&s, OTHER, &id, "admin");
        assert!(may("info") && may("update") && may("claude_update"));
        // the owner's Claude login stays the owner's: a vault admin may not swap or sign it out, nor read its address
        for op in ["claude_login_start", "claude_login_code", "claude_login_status", "claude_login_cancel"] { assert!(!may(op), "{op}"); }
        for op in ["launch", "attach", "start", "list", "kill", "pending", "answer", "history", "unlock", "sync_manifest", "sync_get", "sync_put",
            "wipe", "session_get", "session_put", "session_owner", "pair_device", "github_status", "repos", "repo_ensure", "vault_create", "share", "profile_put"] { assert!(!may(op), "{op}"); }
        // demoted: removed from the vault it was admin of, a member of the other one, and refused again at once
        s.remove(ADMIN, &id, OTHER).unwrap();
        assert!(!may("info") && !may("update") && !may("claude_update") && may("vault_manifest"));
    }
    #[test]
    fn a_removal_asks_for_a_new_key_and_only_an_admin_rotates_for_everyone_left() {
        let s = store("rotate");
        let id = made(&s);
        join(&s, OTHER, &id, "member");
        let third = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
        join(&s, third, &id, "member");
        let info = |fp: &str| s.info(fp, &id).unwrap()["vault"].clone();
        assert_eq!((info(ADMIN)["epoch"].as_u64(), info(ADMIN)["rekey"].as_bool()), (Some(0), Some(false)));
        // a public key: only one's own, only well-formed
        let publ = |pk: &str, mac: &str| json!({"pk": pk, "id": "d".repeat(64), "sig": "e".repeat(128), "mac": mac});
        assert!(s.set_pk(ADMIN, &id, &publ("nothex", &format!("0:{}", "a".repeat(64)))).is_err());
        assert!(s.set_pk(ADMIN, &id, &publ(&"a".repeat(64), "no mac")).is_err());
        s.set_pk(OTHER, &id, &publ(&"b".repeat(64), &format!("0:{}", "c".repeat(64)))).unwrap();
        assert_eq!(info(ADMIN)["members"].as_array().unwrap().iter().find(|m| m["fp"] == OTHER).unwrap()["pk"], "b".repeat(64));
        s.remove(ADMIN, &id, third).unwrap();
        assert_eq!(info(ADMIN)["rekey"], true);
        let (inv, _) = invite(&s, &id, "member");
        let keys = |fps: &[&str]| fps.iter().map(|f| (f.to_string(), json!("ab".repeat(46)))).collect::<serde_json::Map<_, _>>();
        assert!(s.rotate(OTHER, &id, 1, &keys(&[ADMIN, OTHER]), None).unwrap_err().contains("only an admin"));
        assert!(s.rotate(ADMIN, &id, 2, &keys(&[ADMIN, OTHER]), None).unwrap_err().contains("epoch 0"), "the next epoch only");
        assert!(s.rotate(ADMIN, &id, 1, &keys(&[ADMIN]), None).unwrap_err().contains("no key sealed"), "a member left out");
        assert!(s.rotate(ADMIN, &id, 1, &keys(&[ADMIN, OTHER, third]), None).unwrap_err().contains("no member"), "one for who is out");
        // a record under the old key goes in until the rotation, then not any more
        let rec = |e: u32| [&(1u32 | (e << 20)).to_be_bytes()[..], b"m", b"data"].concat();
        let e0 = s.put(OTHER, &id, &name('1'), &rec(0), Some("")).unwrap();
        assert!(s.put(OTHER, &id, &name('2'), &rec(1), Some("")).unwrap_err().contains("no such key epoch"));
        s.rotate(ADMIN, &id, 1, &keys(&[ADMIN, OTHER]), None).unwrap();
        let v = info(OTHER);
        assert_eq!((v["epoch"].as_u64(), v["rekey"].as_bool(), v["keys"].as_object().unwrap().len()), (Some(1), Some(false), 1));
        assert_eq!(v["keys"]["1"]["sealed"], "ab".repeat(46), "its own sealed key only");
        assert!(info(ADMIN)["invites"].as_array().unwrap().is_empty() && s.join(third, &id, &inv, "x", "00").is_err(), "invites carried the old keys");
        assert_eq!(s.invite(ADMIN, &id, "member", &"ab".repeat(32), 0).unwrap_err(), "key changed", "an invite with the old keys");
        assert!(s.invite(ADMIN, &id, "member", &"ab".repeat(32), 1).is_ok());
        assert!(s.put(OTHER, &id, &name('1'), &rec(0), Some(&e0)).unwrap_err().contains("key changed"));
        s.put(OTHER, &id, &name('1'), &rec(1), Some(&e0)).unwrap();
        assert_eq!(listed(&s, &id)[0]["e"], 1);
        assert!(s.manifest(third, &id).is_err() && s.info(third, &id).is_err(), "the removed member gets nothing");
    }
    #[test]
    fn revoke_removes_the_memberships() {
        let s = store("revoke");
        save_clients(&s.data, &[Client { name: "laptop".into(), fp: ADMIN.into(), added: 1, parent: None, vaults_only: false }]).unwrap();
        let (id, solo) = (made(&s), made(&s));
        join(&s, OTHER, &id, "member");
        let gone = crate::revoke(&s.data, "colleague").unwrap();
        assert_eq!(gone.len(), 1);
        assert_eq!(s.info(ADMIN, &id).unwrap()["vault"]["rekey"], true, "a revoked member held the key");
        assert_eq!(s.info(ADMIN, &id).unwrap()["vault"]["members"].as_array().unwrap().len(), 1);
        assert!(s.manifest(OTHER, &id).is_err());
        crate::revoke(&s.data, "laptop").unwrap();
        assert!(all(&s.data).is_empty(), "nobody left in either: {solo} and {id} are gone");
    }
}
