//! The mirror: per paired device, copies of folders the app keeps in sync (its global Claude context, its plugins, its
//! vault and the vault's memory), so an agent here can read and write them while the laptop is closed.
//!
//! On disk only ciphertext: each file is one blob in data/mirror/<device>/<root>/, named by an HMAC of its path,
//! holding ChaCha20-Poly1305 over (path, content). The key belongs to the laptop: it sends it with `unlock` and the
//! server keeps it in memory only. Two subkeys are derived from it with HKDF-SHA256, one to seal and one to name the
//! blobs. A store from before (v1 sealed and named with the raw key) is migrated in place on the first unlock. Unlocked, the blobs are unpacked into a working copy (RELAY_SERVER_WORKDIR, meant
//! to be a RAM disk) where the agents work; what they change is sealed back every few seconds. After a restart the
//! mirror is locked until the laptop connects again: conversations in the vault wait for it, the rest runs.
//!
//! The transcripts of a device's conversations are sealed the same way, as one more root (`sessions`) that only this
//! server writes: Claude Code keeps them in `<config>/projects/<slug of the cwd>/`, and for a conversation in the
//! device's vault that folder is a link into the working copy (`link_sessions`). Each claude.ai login here has its
//! own config folder (accounts.rs), and each gets that link: a conversation that moves to another account finds its
//! transcript there, and every transcript is sealed.
//!
//! The working copy is RAM, and a long conversation spawns dozens of subagents whose transcripts are never removed.
//! So the ones that finished (nothing in them for an hour) move out of RAM into `archive`, one more sealed folder
//! that is never unpacked into the working copy: not at the next unlock either (`archive_finished`, `restore`).

use relay_remote::sync::{self, Filter, Manifest, Walker};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::{hkdf, hmac};
use ring::rand::{SecureRandom, SystemRandom};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{fs, thread};

/// The folders a device may mirror. Anything else is refused.
pub const ROOTS: [&str; 4] = ["context", "plugins", "vault", "memory"];
/// Every root sealed here: the mirrored ones and the transcripts, which never come from the app.
const SEALED: [&str; 5] = ["context", "plugins", "vault", "memory", "sessions"];
/// How often what the agents wrote is sealed back to disk: what a hard reboot can lose. A round only stats the files.
const FLUSH: Duration = Duration::from_secs(1);
/// One file at most; the app skips bigger ones already (20 MB in the vault).
pub const MAX_FILE: u64 = 64 << 20;
/// A subagent transcript whose last line is older than this is finished.
const FINISHED: u64 = 3600;
/// Archive at least this often, and at once when the working copy's volume has less than `LOW_FREE` left.
const ARCHIVE_EVERY: Duration = Duration::from_secs(600);
const LOW_FREE: f64 = 0.20;
const CHECK: &[u8] = b"relay mirror key check v2";
const CHECK_V1: &[u8] = b"relay mirror key check v1";
const SALT: &[u8] = b"relay mirror v2";
/// Names a store (`<store>/id`, random, not secret) and, in the root of its working copy, the working copy that was
/// built from it. Never sealed or synced: it sits beside the roots, not in one.
const ID: &str = "id";
const MARKER: &str = ".relay-store-id";
/// Every blob the flush removed for a file that is gone, one sealed record per line (hex), appended and fsynced before
/// the blob goes: <store>/deletes.journal. Records older than `JOURNAL_KEEP` are dropped at an unlock.
const JOURNAL: &str = "deletes.journal";
const JOURNAL_KEEP: u64 = 30 * 86400;
/// A mass delete (over a fifth of a root, `sync::delete_cap_of`) waits this long, continuously over the cap with the marker
/// verified in every round, before it goes through: a working copy that is being unmounted or wiped loses its marker
/// meanwhile, a real clean-up by an agent does not.
const HOLD: u64 = 600;

/// The sealing key and the naming key, both derived from the device's raw key.
fn derive(raw: &[u8]) -> (LessSafeKey, hmac::Key) {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, SALT).extract(raw);
    // expand only fails above 255 hash lengths, 32 bytes never does
    let enc = UnboundKey::from(prk.expand(&[b"enc"], &CHACHA20_POLY1305).unwrap());
    let names = hmac::Key::from(prk.expand(&[b"names"], hmac::HMAC_SHA256).unwrap());
    (LessSafeKey::new(enc), names)
}
fn blob_name(names: &hmac::Key, root: &str, rel: &str) -> String {
    relay_remote::tls::hex(hmac::sign(names, format!("{root}\0{rel}").as_bytes()).as_ref())
}

/// Reseal a v1 store (raw key for both sealing and naming) with the derived keys, blob by blob. The new blob is
/// written before the old one goes, and the caller writes the v2 check last, so an interrupted run is simply redone.
fn migrate(store: &Path, old: &LessSafeKey, key: &LessSafeKey, names: &hmac::Key) -> Result<(), String> {
    for root in SEALED {
        let dir = store.join(root);
        let blobs: Vec<PathBuf> = fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        for path in blobs {
            let Ok(bytes) = fs::read(&path) else { continue };
            // already migrated by an earlier run, or unreadable: the unlock that follows deals with it
            let Some(plain) = open(old, root.as_bytes(), &bytes) else { continue };
            let Some((rel, _)) = unpack(&plain) else { continue };
            let new = dir.join(blob_name(names, root, &rel));
            sync::write_atomic(&new, &seal(key, root.as_bytes(), &plain)?, None).map_err(|e| e.to_string())?;
            if new != path { fs::remove_file(&path).map_err(|e| e.to_string())?; }
        }
    }
    Ok(())
}

struct Open {
    id: String,
    key: LessSafeKey,
    names: hmac::Key,
    // root -> path -> hash, of what is sealed on disk
    sealed: HashMap<String, HashMap<String, String>>,
    walkers: HashMap<String, Walker>,
    // root -> paths that were sealed and absent in the last flush round: a delete needs a second look (in memory, a restart only delays it)
    gone: HashMap<String, HashSet<String>>,
    // root -> (when the over-cap wait began, how many deletes wait), in memory like `gone`
    hold: HashMap<String, (u64, usize)>,
}

// `unlocking`: one unlock at a time. A first unlock of a big store (converting it, unpacking thousands of files) takes
// longer than the app waits, and its next round asks again: two at once would convert the same blobs.
// ponytail: one lock for every device, per-device locks if several laptops unlock big stores at the same moment
pub struct Mirror { data: PathBuf, work: PathBuf, projects: Mutex<Vec<PathBuf>>, pub in_ram: bool, open: Mutex<HashMap<String, Open>>, unlocking: Mutex<()> }

/// Whether `dir` is on a RAM disk: a tmpfs or ramfs on Linux (from /proc/mounts), `serve --ram-disk`'s on a Mac.
#[cfg(target_os = "macos")]
fn on_ram(dir: &Path) -> bool { crate::ramdisk::device_at(dir).is_some() }
#[cfg(not(target_os = "macos"))]
fn on_ram(dir: &Path) -> bool {
    let Ok(m) = fs::read_to_string("/proc/mounts") else { return false };
    let d = dir.to_string_lossy();
    m.lines().filter_map(|l| { let f: Vec<&str> = l.split(' ').collect(); (f.len() > 2).then(|| (f[1], f[2])) })
        .filter(|(mnt, _)| d == *mnt || d.starts_with(&format!("{}/", mnt.trim_end_matches('/'))))
        .max_by_key(|(mnt, _)| mnt.len()).is_some_and(|(_, ty)| ty == "tmpfs" || ty == "ramfs")
}

/// The working copy's folder: RELAY_SERVER_WORKDIR (a tmpfs), else `<data>/work`.
pub fn work_dir(data: &Path) -> PathBuf { std::env::var_os("RELAY_SERVER_WORKDIR").map(PathBuf::from).unwrap_or_else(|| data.join("work")) }

impl Mirror {
    pub fn new(data: &Path) -> Arc<Mirror> {
        let work = work_dir(data);
        fs::create_dir_all(&work).ok();
        let in_ram = on_ram(&work);
        if !in_ram && cfg!(windows) { eprintln!("relay-server: the mirror's working copy {} is on disk, readable by this user only (Windows has no RAM disk without a driver: keep the disk encrypted, BitLocker)", work.display()); }
        else if !in_ram { eprintln!("relay-server: the mirror's working copy {} is not on a RAM disk, plaintext lands on disk (set RELAY_SERVER_WORKDIR to a tmpfs, or serve --ram-disk on a Mac)", work.display()); }
        let m = Arc::new(Mirror { data: data.into(), work, projects: Mutex::new(vec![claude_projects()]), in_ram, open: Mutex::new(HashMap::new()), unlocking: Mutex::new(()) });
        let m2 = m.clone();
        thread::spawn(move || loop { thread::sleep(FLUSH); m2.flush_all(); });
        let m3 = m.clone();
        thread::spawn(move || {
            let mut last = std::time::Instant::now();
            loop {
                thread::sleep(Duration::from_secs(30));
                if last.elapsed() >= ARCHIVE_EVERY || free_ratio(&m3.work).is_some_and(|f| f < LOW_FREE) { m3.archive_all(); last = std::time::Instant::now(); }
            }
        });
        m
    }
    fn store(&self, ns: &str) -> PathBuf { self.data.join("mirror").join(ns) }
    /// The working copy of a device, where its agents run (`<work>/<root>`).
    pub fn work_of(&self, ns: &str) -> PathBuf { self.work.join(ns) }
    pub fn is_open(&self, ns: &str) -> bool { self.open.lock().unwrap().contains_key(ns) }

    /// Take the device's key (64 hex), check it against the store, unpack every root into the working copy.
    pub fn unlock(&self, ns: &str, key_hex: &str) -> Result<(), String> {
        if self.is_open(ns) { return Ok(()); }
        let _one = self.unlocking.lock().unwrap_or_else(|e| e.into_inner());
        if self.is_open(ns) { return Ok(()); } // the unlock this one waited for opened it
        let raw = relay_remote::tls::unhex(key_hex).filter(|k| k.len() == 32).ok_or("bad mirror key")?;
        let (key, names) = derive(&raw);
        let store = self.store(ns);
        fs::create_dir_all(&store).map_err(|e| e.to_string())?;
        let check = store.join("check");
        match sync::read_state(&check)? {
            Some(c) if open(&key, b"check", &c).as_deref() == Some(CHECK) => {}
            Some(c) => {
                let old = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &raw).map_err(|_| "bad mirror key")?);
                if open(&old, b"check", &c).as_deref() != Some(CHECK_V1) { return Err("this mirror was made with another key: wipe it from Relay first".into()); }
                migrate(&store, &old, &key, &names)?;
                sync::write_atomic(&check, &seal(&key, b"check", CHECK)?, None).map_err(|e| e.to_string())?;
            }
            // blobs without their check file is a damaged store, not a new one: a new check would bless any key
            None if SEALED.iter().any(|r| fs::read_dir(store.join(r)).is_ok_and(|mut d| d.next().is_some())) => return Err(format!("the check file {} is missing from a store that has files: wipe it from Relay first", check.display())),
            None => sync::write_atomic(&check, &seal(&key, b"check", CHECK)?, None).map_err(|e| e.to_string())?,
        }
        let id = match sync::read_state(&store.join(ID))? {
            Some(b) if b.len() == 32 && b.iter().all(u8::is_ascii_hexdigit) => String::from_utf8(b).unwrap(),
            Some(_) => return Err(format!("the store id {} is damaged", store.join(ID).display())),
            None => { let id = relay_remote::tls::random_key()[..32].to_string(); sync::write_atomic(&store.join(ID), id.as_bytes(), None).map_err(|e| e.to_string())?; id }
        };
        let mut o = Open { id, key, names, sealed: HashMap::new(), walkers: HashMap::new(), gone: HashMap::new(), hold: HashMap::new() };
        self.recover(ns, &o)?;
        // The working folder is per device, so a copy without a marker (from before markers, or a remounted disk) is
        // this store's: load restores what it lacks and keeps the rest. Only another store's marker clears it.
        let clear = self.foreign_marker(ns, &o.id);
        self.load(ns, &mut o, clear)?;
        self.link_sessions(ns)?;
        self.open.lock().unwrap().insert(ns.into(), o);
        self.flush(ns); // what the working copy had that the store did not
        Ok(())
    }

    /// Unpack every sealed root into the working copy and read what is sealed; `clear` first empties the roots' working
    /// folders (a copy that is not this store's). A working copy that survived keeps its newer edits. The marker is
    /// written last: a copy without it is never flushed.
    fn load(&self, ns: &str, o: &mut Open, clear: bool) -> Result<(), String> {
        let store = self.store(ns);
        fs::remove_file(self.work_of(ns).join(MARKER)).ok();
        for root in SEALED {
            let (dir, work) = (store.join(root), self.work_of(ns).join(root));
            if clear { fs::remove_dir_all(&work).ok(); }
            fs::create_dir_all(&dir).ok();
            fs::create_dir_all(&work).ok();
            let mut sealed = HashMap::new();
            for blob in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let Ok(bytes) = fs::read(blob.path()) else { continue };
                let Some(plain) = open(&o.key, root.as_bytes(), &bytes) else { eprintln!("relay-server: unreadable blob {}", blob.path().display()); continue };
                let Some((path, content)) = unpack(&plain) else { continue };
                if !sync::safe_rel(&path) { continue; }
                let target = work.join(&path);
                if !target.exists() { sync::write_atomic(&target, content, None).map_err(|e| e.to_string())?; }
                sealed.insert(path, sync::sha256_hex(content));
            }
            o.sealed.insert(root.into(), sealed);
            o.walkers.insert(root.into(), Walker::default());
        }
        sync::write_atomic(&self.work_of(ns).join(MARKER), o.id.as_bytes(), None).map_err(|e| e.to_string())
    }
    /// Whether the working copy's marker names another store; none, or one that cannot be read, is not foreign.
    fn foreign_marker(&self, ns: &str, id: &str) -> bool {
        matches!(sync::read_state(&self.work_of(ns).join(MARKER)), Ok(Some(m)) if m != id.as_bytes())
    }

    /// The manifest of a root's working copy, as the app compares it.
    pub fn manifest(&self, ns: &str, root: &str) -> Result<Manifest, String> {
        let mut open = self.open.lock().unwrap();
        let o = open.get_mut(ns).ok_or("mirror locked")?;
        let w = o.walkers.get_mut(root).ok_or("unknown root")?;
        w.scan(&self.work_of(ns).join(root), &Filter::for_root(root)).map(|(m, _)| m).map_err(|e| e.to_string())
    }
    pub fn get(&self, ns: &str, root: &str, rel: &str) -> Result<Vec<u8>, String> {
        self.check(ns, root, rel)?;
        fs::read(self.work_of(ns).join(root).join(rel)).map_err(|e| e.to_string())
    }
    /// Write a file from the app: the working copy, and sealed at once so it survives a restart. With `expect` only
    /// while the file still has that hash ("" = absent): an agent here may have written it since the app's manifest.
    pub fn put(&self, ns: &str, root: &str, rel: &str, data: &[u8], mtime: i64, expect: Option<&str>) -> Result<(), String> {
        self.check(ns, root, rel)?;
        let p = self.work_of(ns).join(root).join(rel);
        // ponytail: checked, then written: an agent that writes between the two still loses, a lock against agents does not exist
        if let Some(want) = expect {
            if fs::read(&p).map(|b| sync::sha256_hex(&b)).unwrap_or_default() != want { return Err("changed meanwhile".into()); }
        }
        sync::write_atomic(&p, data, Some(mtime)).map_err(|e| e.to_string())?;
        let mut open = self.open.lock().unwrap();
        let o = open.get_mut(ns).ok_or("mirror locked")?;
        self.seal_file(o, ns, root, rel, data)
    }
    /// Delete a file, only while it still has `hash`.
    pub fn delete(&self, ns: &str, root: &str, rel: &str, hash: &str) -> Result<(), String> {
        self.check(ns, root, rel)?;
        let p = self.work_of(ns).join(root).join(rel);
        match fs::read(&p) {
            Ok(b) if sync::sha256_hex(&b) != hash => return Err("changed meanwhile".into()),
            Ok(_) => { fs::remove_file(&p).map_err(|e| e.to_string())?; }
            Err(_) => {} // already gone
        }
        let mut open = self.open.lock().unwrap();
        let o = open.get_mut(ns).ok_or("mirror locked")?;
        if let Some(h) = o.sealed.get(root).and_then(|s| s.get(rel)) { self.journal(ns, &o.key, root, rel, h)?; }
        fs::remove_file(self.blob(o, ns, root, rel)).ok();
        if let Some(s) = o.sealed.get_mut(root) { s.remove(rel); }
        Ok(())
    }
    /// A small secret of a device (its GitHub token), sealed with its key like the blobs, in `<store>/<name>.secret`
    /// with associated data of its own, so no root's blob opens as one. Reading or writing one needs the mirror open,
    /// knowing that there is one does not.
    fn secret_path(&self, ns: &str, name: &str) -> PathBuf { self.store(ns).join(format!("{name}.secret")) }
    pub fn has_secret(&self, ns: &str, name: &str) -> bool { self.secret_path(ns, name).is_file() }
    pub fn put_secret(&self, ns: &str, name: &str, data: &[u8]) -> Result<(), String> {
        let g = self.open.lock().unwrap();
        let o = g.get(ns).ok_or("mirror locked")?;
        sync::write_atomic(&self.secret_path(ns, name), &seal(&o.key, format!("secret\0{name}").as_bytes(), data)?, None).map_err(|e| e.to_string())
    }
    /// None when there is none, an error when the mirror is locked or the secret does not open with this key.
    pub fn get_secret(&self, ns: &str, name: &str) -> Result<Option<Vec<u8>>, String> {
        let g = self.open.lock().unwrap();
        let o = g.get(ns).ok_or("mirror locked")?;
        let Some(b) = sync::read_state(&self.secret_path(ns, name))? else { return Ok(None) };
        open(&o.key, format!("secret\0{name}").as_bytes(), &b).map(Some).ok_or_else(|| format!("{name}: unreadable"))
    }
    pub fn remove_secret(&self, ns: &str, name: &str) { fs::remove_file(self.secret_path(ns, name)).ok(); }

    /// Forget everything of a device here: store, working copy, key.
    pub fn wipe(&self, ns: &str) {
        self.open.lock().unwrap().remove(ns);
        for l in self.sessions_links(ns) { fs::remove_file(&l).or_else(|_| fs::remove_dir(&l)).ok(); } // a junction on Windows
        fs::remove_dir_all(self.store(ns)).ok();
        fs::remove_dir_all(self.work_of(ns)).ok();
    }

    /// A device that is no longer paired: its key and working copy go (the CLI's revoke removed the store).
    pub fn drop_unknown(&self, known: &[String]) {
        let gone: Vec<String> = self.open.lock().unwrap().keys().filter(|ns| !known.contains(ns)).cloned().collect();
        for ns in gone { self.wipe(&ns); }
    }
    /// The transcript folders of the logins here (accounts.rs), the own one first: a link to every device's sessions
    /// goes in each. Devices already open get theirs now.
    pub fn set_projects(&self, roots: Vec<PathBuf>) {
        if *self.projects.lock().unwrap() == roots { return; }
        *self.projects.lock().unwrap() = roots;
        let open: Vec<String> = self.open.lock().unwrap().keys().cloned().collect();
        for ns in open { if let Err(e) = self.link_sessions(&ns) { eprintln!("relay-server: linking the transcripts of another account: {e}"); } }
    }
    /// Those transcript folders.
    pub fn projects(&self) -> Vec<PathBuf> { self.projects.lock().unwrap().clone() }
    /// Where Claude Code keeps the transcripts of a device's conversations, one folder per login: they run in its
    /// vault's working copy.
    fn sessions_links(&self, ns: &str) -> Vec<PathBuf> {
        let slug = agent_claude::slug(&self.work_of(ns).join("vault").to_string_lossy());
        self.projects.lock().unwrap().iter().map(|p| p.join(&slug)).collect()
    }
    /// Make each of those folders a link to the working copy's `sessions`, so the transcripts live in RAM and are
    /// sealed with the rest. Transcripts written there before (a real folder, plaintext on disk) move in and are
    /// sealed by the flush after the unlock; their folder goes.
    fn link_sessions(&self, ns: &str) -> Result<(), String> {
        let dir = self.work_of(ns).join("sessions");
        for link in self.sessions_links(ns) {
            match fs::symlink_metadata(&link) {
                Ok(m) if m.is_dir() => {
                    move_into(&link, &dir).map_err(|e| format!("moving the transcripts in: {e}"))?;
                    fs::remove_dir_all(&link).map_err(|e| e.to_string())?;
                }
                // the link of an earlier run (a junction is a folder to Windows: remove_dir takes it, not what it leads to)
                Ok(_) => { fs::remove_file(&link).or_else(|_| fs::remove_dir(&link)).ok(); }
                Err(_) => {}
            }
            if let Some(p) = link.parent() { fs::create_dir_all(p).map_err(|e| e.to_string())?; }
            #[cfg(unix)]
            std::os::unix::fs::symlink(&dir, &link).map_err(|e| e.to_string())?;
            // a directory junction: no Developer Mode or admin rights needed, as for a vault's `.claude` in the app
            #[cfg(windows)]
            fs::create_dir_all(&dir).and_then(|_| junction::create(&dir, &link)).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn check(&self, ns: &str, root: &str, rel: &str) -> Result<(), String> {
        if !ROOTS.contains(&root) { return Err("unknown root".into()); }
        if !sync::safe_rel(rel) { return Err("bad path".into()); }
        if !self.is_open(ns) { return Err("mirror locked".into()); }
        Ok(())
    }
    fn blob(&self, o: &Open, ns: &str, root: &str, rel: &str) -> PathBuf {
        self.store(ns).join(root).join(blob_name(&o.names, root, rel))
    }
    fn seal_file(&self, o: &mut Open, ns: &str, root: &str, rel: &str, data: &[u8]) -> Result<(), String> {
        let blob = seal(&o.key, root.as_bytes(), &pack(rel, data))?;
        sync::write_atomic(&self.blob(o, ns, root, rel), &blob, None).map_err(|e| e.to_string())?;
        o.sealed.entry(root.into()).or_default().insert(rel.into(), sync::sha256_hex(data));
        Ok(())
    }

    /// Seal what the agents changed in a device's working copy since the last time, and drop what they deleted.
    pub fn flush(&self, ns: &str) { self.flush_at(ns, crate::now()) }
    fn flush_at(&self, ns: &str, at: u64) {
        let mut open = self.open.lock().unwrap();
        let Some(o) = open.get_mut(ns) else { return };
        // Absence reads as "deleted" below, so only a working copy with its marker is trusted: one without (a RAM disk
        // that came back empty) gets what it lacks restored from the sealed store, another store's is cleared first;
        // neither round seals or removes anything.
        if sync::read_state(&self.work_of(ns).join(MARKER)).ok().flatten().as_deref() != Some(o.id.as_bytes()) {
            eprintln!("relay-server: the working copy of {ns} has no marker of this store: restoring it from the sealed store");
            let clear = self.foreign_marker(ns, &o.id);
            if let Err(e) = self.load(ns, o, clear) { eprintln!("relay-server: rebuilding the working copy of {ns}: {e}"); }
            o.hold.clear();
            o.gone.clear(); // the two looks of a delete are consecutive rounds with the marker in place
            return;
        }
        for root in SEALED {
            let dir = self.work_of(ns).join(root);
            let Ok((now, _)) = o.walkers.get_mut(root).unwrap().scan(&dir, &Filter::for_root(root)) else { o.gone.remove(root); o.hold.remove(root); continue };
            let sealed = o.sealed.get(root).cloned().unwrap_or_default();
            for (path, e) in &now {
                if sealed.get(path) == Some(&e.hash) || e.size > MAX_FILE { continue; }
                if let Ok(b) = fs::read(dir.join(path)) { self.seal_file(o, ns, root, path, &b).ok(); }
            }
            // Absence in the scan is not intent: the filter may have changed, so a blob goes only with its file, absent in
            // two rounds in a row (the marker held in both) and recorded in the journal first; a mass delete waits `HOLD` more.
            let mut absent: HashSet<String> = sealed.keys().filter(|p| !now.contains_key(*p) && !dir.join(p).exists()).cloned().collect();
            let due: Vec<String> = o.gone.remove(root).map(|before| absent.intersection(&before).cloned().collect()).unwrap_or_default();
            let over = due.len() > sync::delete_cap_of(sealed.len());
            // the wait restarts when files come back (fewer waiting than before)
            let began = if over { let h = o.hold.entry(root.into()).or_insert_with(|| { eprintln!("relay-server: {ns}/{root}: {} of {} sealed files are gone from the working copy at once: their blobs wait {HOLD}s before they go", due.len(), sealed.len()); (at, due.len()) }); if due.len() < h.1 { *h = (at, due.len()); } Some(h.0) } else { None };
            if began.is_some_and(|t| at < t + HOLD) {
            } else {
                if began.is_some() { eprintln!("relay-server: {ns}/{root}: the {} deletes waited {HOLD}s with the marker in place: removing their blobs", due.len()); }
                else if o.hold.contains_key(root) { eprintln!("relay-server: {ns}/{root}: the deletes that waited are back within the limit or gone: nothing held"); }
                o.hold.remove(root);
                for path in due {
                    if let Err(e) = self.journal(ns, &o.key, root, &path, &sealed[&path]) { eprintln!("relay-server: the delete journal of {ns}: {e}; {root}/{path} stays sealed"); continue; }
                    match fs::remove_file(self.blob(o, ns, root, &path)) { Ok(()) => {} Err(e) if e.kind() == std::io::ErrorKind::NotFound => {} Err(_) => continue }
                    o.sealed.get_mut(root).unwrap().remove(&path);
                    absent.remove(&path);
                }
            }
            o.gone.insert(root.into(), absent);
        }
    }
    fn journal_path(&self, ns: &str) -> PathBuf { self.store(ns).join(JOURNAL) }
    /// Append one record, durably: the line is written and fsynced (and the folder entry of a new journal) before this
    /// returns, and callers remove the blob only after that.
    fn journal(&self, ns: &str, key: &LessSafeKey, root: &str, rel: &str, hash: &str) -> Result<(), String> {
        use std::io::Write;
        let line = relay_remote::tls::hex(&seal(key, b"journal", format!("{}\0{root}\0{hash}\0{rel}", crate::now()).as_bytes())?);
        let path = self.journal_path(ns);
        let new = !path.exists();
        let mut f = fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| e.to_string())?;
        writeln!(f, "{line}").and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
        if new { if let Some(d) = path.parent() { fs::File::open(d).and_then(|d| d.sync_all()).ok(); } }
        Ok(())
    }
    /// (when, root, hash, path) of every record that opens; a torn last line or another key's record is skipped.
    fn read_journal(&self, ns: &str, key: &LessSafeKey) -> Result<Vec<(u64, String, String, String)>, String> {
        let Some(b) = sync::read_state(&self.journal_path(ns))? else { return Ok(vec![]) };
        Ok(String::from_utf8_lossy(&b).lines().filter_map(|l| {
            let plain = String::from_utf8(open(key, b"journal", &relay_remote::tls::unhex(l)?)?).ok()?;
            let mut f = plain.splitn(4, '\0');
            Some((f.next()?.parse().ok()?, f.next()?.into(), f.next()?.into(), f.next()?.into()))
        }).collect())
    }
    /// At an unlock, before the working copy is loaded: finish a delete that was journaled but not carried out (a crash
    /// between the record and the removal). The blob goes only when the working copy is this store's, the file is still
    /// absent and the blob is still the content that was recorded; otherwise the record is void. Records older than
    /// `JOURNAL_KEEP` are dropped.
    fn recover(&self, ns: &str, o: &Open) -> Result<(), String> {
        let recs = self.read_journal(ns, &o.key)?;
        let trusted = sync::read_state(&self.work_of(ns).join(MARKER))?.as_deref() == Some(o.id.as_bytes());
        for (_, root, hash, rel) in &recs {
            if !trusted || !SEALED.contains(&root.as_str()) || !sync::safe_rel(rel) || self.work_of(ns).join(root).join(rel).exists() { continue; }
            let blob = self.store(ns).join(root).join(blob_name(&o.names, root, rel));
            let sealed_hash = fs::read(&blob).ok().and_then(|b| open(&o.key, root.as_bytes(), &b)).and_then(|p| unpack(&p).map(|(_, c)| sync::sha256_hex(c)));
            if sealed_hash.as_deref() == Some(hash) { fs::remove_file(&blob).map_err(|e| e.to_string())?; eprintln!("relay-server: completed the journaled delete of {root}/{rel} for {ns}"); }
        }
        let now = crate::now();
        if recs.iter().any(|r| r.0 + JOURNAL_KEEP < now) {
            let keep: String = recs.iter().filter(|r| r.0 + JOURNAL_KEEP >= now).map(|(at, root, hash, rel)| Ok(format!("{}\n", relay_remote::tls::hex(&seal(&o.key, b"journal", format!("{at}\0{root}\0{hash}\0{rel}").as_bytes())?)))).collect::<Result<_, String>>()?;
            sync::write_atomic(&self.journal_path(ns), keep.as_bytes(), None).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn archive_dir(&self, ns: &str) -> PathBuf { self.store(ns).join("archive") }

    /// Move the finished subagent transcripts (`<id>/subagents/agent-*.jsonl` and their `.meta.json`) of a device out
    /// of the working copy into the sealed archive; returns how many files moved. Finished: the last line's
    /// `timestamp` is older than an hour (a file's mtime says nothing, a restore resets it) and the file was not
    /// written in the last minute. The conversation's own transcript is never touched. Each file is sealed in the
    /// archive before it leaves RAM and its blob in `sessions`, so a crash in between loses nothing.
    pub fn archive_finished(&self, ns: &str, now: u64) -> usize {
        let mut open = self.open.lock().unwrap();
        let Some(o) = open.get_mut(ns) else { return 0 };
        let dir = self.work_of(ns).join("sessions");
        let mut n = 0;
        for conv in fs::read_dir(&dir).into_iter().flatten().flatten().filter(|e| e.path().is_dir()) {
            let subs = conv.path().join("subagents");
            for f in fs::read_dir(&subs).into_iter().flatten().flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                let Some(stem) = name.strip_prefix("agent-").and_then(|r| r.strip_suffix(".jsonl")) else { continue };
                let quiet = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > 60);
                if !quiet || !last_timestamp(&f.path()).is_some_and(|t| t + FINISHED < now) { continue; }
                for file in [name.clone(), format!("agent-{stem}.meta.json")] {
                    let rel = format!("{}/subagents/{file}", conv.file_name().to_string_lossy());
                    let Ok(data) = fs::read(dir.join(&rel)) else { continue };
                    let Ok(blob) = seal(&o.key, b"archive", &pack(&rel, &data)) else { continue };
                    if sync::write_atomic(&self.archive_dir(ns).join(blob_name(&o.names, "archive", &rel)), &blob, None).is_err() { continue; }
                    if fs::remove_file(dir.join(&rel)).is_err() { continue; }
                    fs::remove_file(self.blob(o, ns, "sessions", &rel)).ok();
                    if let Some(s) = o.sealed.get_mut("sessions") { s.remove(&rel); }
                    n += 1;
                }
            }
        }
        n
    }
    fn archive_all(&self) {
        let open: Vec<String> = self.open.lock().unwrap().keys().cloned().collect();
        for ns in open { let n = self.archive_finished(&ns, crate::now()); if n > 0 { eprintln!("relay-server: archived {n} finished subagent transcript files off the RAM disk"); } }
    }
    /// Put the archived files of one conversation (its session id) back into the working copy, where the next flush
    /// seals them as `sessions` again; returns how many. Nothing calls this on its own: Claude Code reads subagent
    /// transcripts straight off the disk, so a conversation that needs them again is restored first.
    pub fn restore(&self, ns: &str, session: &str) -> Result<usize, String> {
        let mut open = self.open.lock().unwrap();
        let o = open.get_mut(ns).ok_or("mirror locked")?;
        let dir = self.work_of(ns).join("sessions");
        let (mut n, prefix) = (0, format!("{session}/"));
        for blob in fs::read_dir(self.archive_dir(ns)).into_iter().flatten().flatten() {
            let Ok(bytes) = fs::read(blob.path()) else { continue };
            let Some(plain) = open_blob(&o.key, b"archive", &bytes) else { continue };
            let Some((rel, content)) = unpack(&plain) else { continue };
            if !rel.starts_with(&prefix) || !sync::safe_rel(&rel) { continue; }
            sync::write_atomic(&dir.join(&rel), content, None).map_err(|e| e.to_string())?;
            fs::remove_file(blob.path()).ok();
            n += 1;
        }
        Ok(n)
    }
    fn flush_all(&self) {
        let open: Vec<String> = self.open.lock().unwrap().keys().cloned().collect();
        for ns in open { self.flush(&ns); }
    }
}

/// Seconds since the epoch of the last line's `timestamp` ("2026-12-09T06:20:08.999Z"), None when it has none.
fn last_timestamp(path: &Path) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut win = 64u64 << 10;
    loop {
        let start = len.saturating_sub(win);
        f.seek(SeekFrom::Start(start)).ok()?;
        let mut buf = Vec::new();
        f.by_ref().take(win).read_to_end(&mut buf).ok()?;
        let text = String::from_utf8_lossy(&buf);
        let text = text.trim_end();
        match text.rfind('\n') {
            Some(i) => return parse_ts(serde_json::from_str::<serde_json::Value>(&text[i + 1..]).ok()?["timestamp"].as_str()?),
            None if start == 0 => return parse_ts(serde_json::from_str::<serde_json::Value>(text).ok()?["timestamp"].as_str()?),
            None => win *= 4, // the last line is longer than the window
        }
    }
}
fn parse_ts(s: &str) -> Option<u64> {
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d, h, mi, sec) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    // days since 1970-01-01 of a civil date (Howard Hinnant's algorithm)
    let (y, era_m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * era_m + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    u64::try_from(days * 86400 + h * 3600 + mi * 60 + sec).ok()
}

/// The share of the volume under `dir` that is free; None where unknown.
#[cfg(unix)]
fn free_ratio(dir: &Path) -> Option<f64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 || st.f_blocks == 0 { return None; }
    Some(st.f_bavail as f64 / st.f_blocks as f64)
}
#[cfg(not(unix))]
fn free_ratio(_: &Path) -> Option<f64> { None }

/// Claude Code's transcripts on this server: `<CLAUDE_CONFIG_DIR or ~/.claude>/projects`.
pub fn claude_projects() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(crate::home()).join(".claude")).join("projects")
}

/// Copy `from` into `to`, files overwritten (they are newer than what the store had). A copy, not a rename: the
/// working copy is on another file system (the RAM disk).
fn move_into(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.file_type()?.is_dir() { move_into(&src, &dst)?; } else if e.file_type()?.is_file() { fs::copy(&src, &dst)?; }
    }
    Ok(())
}

fn pack(path: &str, data: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(4 + path.len() + data.len());
    v.extend_from_slice(&(path.len() as u32).to_be_bytes());
    v.extend_from_slice(path.as_bytes());
    v.extend_from_slice(data);
    v
}
fn unpack(v: &[u8]) -> Option<(String, &[u8])> {
    let n = u32::from_be_bytes(v.get(..4)?.try_into().ok()?) as usize;
    Some((String::from_utf8(v.get(4..4 + n)?.to_vec()).ok()?, v.get(4 + n..)?))
}
/// nonce (12) || ciphertext+tag, the root as associated data so a blob cannot be moved to another root.
fn seal(key: &LessSafeKey, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>, String> {
    let mut nonce = [0u8; 12];
    SystemRandom::new().fill(&mut nonce).map_err(|_| "no randomness")?;
    let mut buf = plain.to_vec();
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(aad), &mut buf).map_err(|_| "seal failed")?;
    let mut out = nonce.to_vec();
    out.extend(buf);
    Ok(out)
}
fn open_blob(key: &LessSafeKey, aad: &[u8], blob: &[u8]) -> Option<Vec<u8>> { open(key, aad, blob) }
fn open(key: &LessSafeKey, aad: &[u8], blob: &[u8]) -> Option<Vec<u8>> {
    let (n, c) = (blob.get(..12)?, blob.get(12..)?);
    let mut buf = c.to_vec();
    let plain = key.open_in_place(Nonce::try_assume_unique_for_key(n).ok()?, Aad::from(aad), &mut buf).ok()?;
    Some(plain.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: [u8; 32] = [7; 32];

    use relay_remote::tls::hex;
    // built by hand, not with new(), so no env var is read and no flush thread runs
    fn mirror(name: &str) -> Mirror {
        let base = std::env::temp_dir().join(format!("relay-mirror-{name}-{}", std::process::id()));
        fs::remove_dir_all(&base).ok();
        Mirror { data: base.join("data"), work: base.join("work"), projects: Mutex::new(vec![base.join("projects")]), in_ram: false, open: Mutex::new(HashMap::new()), unlocking: Mutex::new(()) }
    }
    fn names_in(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into()).collect();
        v.sort();
        v
    }

    #[test]
    fn unlocks_at_the_same_time_convert_once() {
        let m = Arc::new(mirror("concurrent"));
        let store = m.store("dev");
        let v1 = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &RAW).unwrap());
        let v1_names = hmac::Key::new(hmac::HMAC_SHA256, &RAW);
        fs::create_dir_all(&store).unwrap();
        fs::write(store.join("check"), seal(&v1, b"check", CHECK_V1).unwrap()).unwrap();
        for i in 0..300 {
            let rel = format!("n/{i}.md");
            let p = store.join("vault").join(blob_name(&v1_names, "vault", &rel));
            sync::write_atomic(&p, &seal(&v1, b"vault", &pack(&rel, rel.as_bytes())).unwrap(), None).unwrap();
        }
        let threads: Vec<_> = (0..4).map(|_| { let m = m.clone(); std::thread::spawn(move || m.unlock("dev", &hex(&RAW))) }).collect();
        for t in threads { t.join().unwrap().unwrap(); }
        assert_eq!(names_in(&store.join("vault")).len(), 300);
        assert_eq!(fs::read(m.work_of("dev").join("vault/n/299.md")).unwrap(), b"n/299.md");
    }

    #[test]
    fn v1_store_is_migrated() {
        let m = mirror("migrate");
        let store = m.store("dev");
        let v1 = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &RAW).unwrap());
        let v1_names = hmac::Key::new(hmac::HMAC_SHA256, &RAW);
        fs::create_dir_all(&store).unwrap();
        fs::write(store.join("check"), seal(&v1, b"check", CHECK_V1).unwrap()).unwrap();
        let files = [("vault", "a.md", &b"alpha"[..]), ("vault", "sub/b.md", b"beta"), ("memory", "m.md", b"mem")];
        for (root, rel, data) in files {
            let p = store.join(root).join(blob_name(&v1_names, root, rel));
            sync::write_atomic(&p, &seal(&v1, root.as_bytes(), &pack(rel, data)).unwrap(), None).unwrap();
        }

        m.unlock("dev", &hex(&RAW)).unwrap();
        let (key, names) = derive(&RAW);
        for (root, rel, data) in files {
            assert_eq!(fs::read(m.work_of("dev").join(root).join(rel)).unwrap(), data);
            assert!(!store.join(root).join(blob_name(&v1_names, root, rel)).exists(), "old blob gone");
            let b = fs::read(store.join(root).join(blob_name(&names, root, rel))).unwrap();
            assert_eq!(open(&key, root.as_bytes(), &b).unwrap(), pack(rel, data));
        }
        assert_eq!(names_in(&store.join("vault")).len(), 2);
        assert_eq!(open(&key, b"check", &fs::read(store.join("check")).unwrap()).as_deref(), Some(CHECK));

        // locked again (a restart), the working copy gone: the v2 store opens on its own
        m.open.lock().unwrap().clear();
        fs::remove_dir_all(m.work_of("dev")).unwrap();
        let before = names_in(&store.join("vault"));
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(fs::read(m.work_of("dev").join("vault/sub/b.md")).unwrap(), b"beta");
        assert_eq!(names_in(&store.join("vault")), before);
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn interrupted_migration_keeps_migrated_blobs() {
        let m = mirror("interrupted");
        let store = m.store("dev");
        let v1 = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &RAW).unwrap());
        let v1_names = hmac::Key::new(hmac::HMAC_SHA256, &RAW);
        let (key, names) = derive(&RAW);
        fs::create_dir_all(&store).unwrap();
        fs::write(store.join("check"), seal(&v1, b"check", CHECK_V1).unwrap()).unwrap();
        // one blob already moved to v2, one still v1
        sync::write_atomic(&store.join("vault").join(blob_name(&names, "vault", "done.md")), &seal(&key, b"vault", &pack("done.md", b"done")).unwrap(), None).unwrap();
        sync::write_atomic(&store.join("vault").join(blob_name(&v1_names, "vault", "todo.md")), &seal(&v1, b"vault", &pack("todo.md", b"todo")).unwrap(), None).unwrap();

        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(fs::read(m.work_of("dev").join("vault/done.md")).unwrap(), b"done");
        assert_eq!(fs::read(m.work_of("dev").join("vault/todo.md")).unwrap(), b"todo");
        let mut want = vec![blob_name(&names, "vault", "done.md"), blob_name(&names, "vault", "todo.md")];
        want.sort();
        assert_eq!(names_in(&store.join("vault")), want);
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn wrong_key_is_refused() {
        let m = mirror("wrongkey");
        m.unlock("dev", &hex(&RAW)).unwrap();
        m.open.lock().unwrap().clear();
        let err = m.unlock("dev", &hex(&[9; 32])).unwrap_err();
        assert!(err.contains("another key"), "{err}");
        // a v1 store under another key is refused too, and left as it was
        let store = m.store("old");
        fs::create_dir_all(&store).unwrap();
        let v1 = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &RAW).unwrap());
        let c = seal(&v1, b"check", CHECK_V1).unwrap();
        fs::write(store.join("check"), &c).unwrap();
        assert!(m.unlock("old", &hex(&[9; 32])).unwrap_err().contains("another key"));
        assert_eq!(fs::read(store.join("check")).unwrap(), c);
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn every_login_writes_to_the_same_sealed_transcripts() {
        let m = mirror("accounts");
        let base = m.data.parent().unwrap().to_path_buf();
        // another login's folder had a transcript of its own before: it moves in too
        let other = base.join("work-login/projects");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let slug = m.sessions_links("dev").remove(0).file_name().unwrap().to_owned();
        fs::create_dir_all(other.join(&slug)).unwrap();
        fs::write(other.join(&slug).join("s0.jsonl"), b"earlier").unwrap();
        m.set_projects(vec![base.join("projects"), other.clone()]);
        assert!(fs::symlink_metadata(other.join(&slug)).unwrap().file_type().is_symlink());
        fs::write(other.join(&slug).join("s1.jsonl"), b"on the other account").unwrap();
        assert_eq!(fs::read(base.join("projects").join(&slug).join("s1.jsonl")).unwrap(), b"on the other account");
        assert_eq!(fs::read(base.join("projects").join(&slug).join("s0.jsonl")).unwrap(), b"earlier");
        m.flush("dev");
        assert_eq!(names_in(&m.store("dev").join("sessions")).len(), 2, "sealed like the rest");
        m.wipe("dev");
        assert!(fs::symlink_metadata(other.join(&slug)).is_err(), "a wipe takes every link");
        fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn transcripts_are_sealed_and_come_back_after_a_restart() {
        let m = mirror("sessions");
        // a transcript written before the link: plaintext in Claude Code's projects folder
        let old = m.sessions_links("dev").remove(0);
        fs::create_dir_all(old.join("s1/subagents")).unwrap();
        fs::write(old.join("s1.jsonl"), b"turn one").unwrap();
        fs::write(old.join("s1/subagents/a.jsonl"), b"sub").unwrap();

        m.unlock("dev", &hex(&RAW)).unwrap();
        assert!(fs::symlink_metadata(&old).unwrap().file_type().is_symlink(), "the folder became a link");
        assert_eq!(fs::read(m.work_of("dev").join("sessions/s1.jsonl")).unwrap(), b"turn one");
        assert_eq!(names_in(&m.store("dev").join("sessions")).len(), 2, "both files sealed");
        // Claude Code writes through the link, the flush seals it
        fs::write(old.join("s2.jsonl"), b"turn two").unwrap();
        m.flush("dev");
        assert_eq!(names_in(&m.store("dev").join("sessions")).len(), 3);

        // a restart: the key and the RAM working copy are gone, only blobs are left
        m.open.lock().unwrap().clear();
        fs::remove_dir_all(m.work_of("dev")).unwrap();
        assert!(fs::read(old.join("s2.jsonl")).is_err(), "nothing readable while locked");
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(fs::read(old.join("s2.jsonl")).unwrap(), b"turn two");
        assert_eq!(fs::read(old.join("s1/subagents/a.jsonl")).unwrap(), b"sub");

        m.wipe("dev");
        assert!(fs::symlink_metadata(&old).is_err(), "forget removes the link");
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_secret_is_sealed_needs_the_key_and_goes_with_a_wipe() {
        let m = mirror("secret");
        let token = b"gho_secretvalue0123456789";
        assert!(m.put_secret("dev", "github", token).unwrap_err().contains("locked"));
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(m.get_secret("dev", "github").unwrap(), None);
        m.put_secret("dev", "github", token).unwrap();
        assert!(m.has_secret("dev", "github"));
        let on_disk = fs::read(m.store("dev").join("github.secret")).unwrap();
        assert!(!on_disk.windows(token.len()).any(|w| w == token), "the token in plaintext on disk");
        assert_eq!(m.get_secret("dev", "github").unwrap().as_deref(), Some(&token[..]));
        // locked again (a restart): it is there, but does not open
        m.open.lock().unwrap().clear();
        assert!(m.has_secret("dev", "github"));
        assert!(m.get_secret("dev", "github").unwrap_err().contains("locked"));
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(m.get_secret("dev", "github").unwrap().as_deref(), Some(&token[..]));
        m.wipe("dev");
        assert!(!m.has_secret("dev", "github"));
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_put_with_expect_refuses_a_file_changed_meanwhile() {
        let m = mirror("expect");
        m.unlock("dev", &hex(&RAW)).unwrap();
        m.put("dev", "vault", "a.md", b"one", 0, Some("")).unwrap();
        assert!(m.put("dev", "vault", "a.md", b"two", 0, Some("")).unwrap_err().contains("changed meanwhile"), "it exists now");
        let one = sync::sha256_hex(b"one");
        m.put("dev", "vault", "a.md", b"two", 0, Some(&one)).unwrap();
        assert!(m.put("dev", "vault", "a.md", b"three", 0, Some(&one)).is_err(), "an agent's two is not pushed over");
        m.put("dev", "vault", "a.md", b"three", 0, None).unwrap(); // an older app sends no expect: no check
        assert_eq!(fs::read(m.work_of("dev").join("vault/a.md")).unwrap(), b"three");
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_vanished_working_copy_keeps_the_store() {
        let m = mirror("vanished");
        m.unlock("dev", &hex(&RAW)).unwrap();
        m.put("dev", "vault", "a.md", b"alpha", 0, None).unwrap();
        m.put("dev", "vault", "b.md", b"beta", 0, None).unwrap();
        let blobs = m.store("dev").join("vault");
        assert_eq!(names_in(&blobs).len(), 2);
        // the RAM disk was ejected or remounted empty: the working folder is gone
        fs::remove_dir_all(m.work_of("dev")).unwrap();
        m.flush("dev");
        assert_eq!(names_in(&blobs).len(), 2, "an empty working copy deletes nothing");
        assert_eq!(fs::read(m.work_of("dev").join("vault/b.md")).unwrap(), b"beta", "and is rebuilt from the store");
        // an agent deletes one file of two: only its blob goes
        fs::create_dir_all(m.work_of("dev").join("vault")).unwrap();
        fs::write(m.work_of("dev").join("vault/a.md"), b"alpha").unwrap();
        fs::write(m.work_of("dev").join("vault/b.md"), b"beta").unwrap();
        fs::remove_file(m.work_of("dev").join("vault/a.md")).unwrap();
        m.flush("dev");
        assert_eq!(names_in(&blobs).len(), 2, "one look does not delete");
        m.flush("dev");
        assert_eq!(names_in(&blobs).len(), 1);
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    fn blobs(m: &Mirror, root: &str) -> usize { names_in(&m.store("dev").join(root)).len() }
    fn marker(m: &Mirror) -> PathBuf { m.work_of("dev").join(MARKER) }

    #[test]
    fn a_foreign_marker_clears_the_copy_and_removes_nothing() {
        let m = mirror("foreign");
        m.unlock("dev", &hex(&RAW)).unwrap();
        m.put("dev", "vault", "a.md", b"alpha", 0, None).unwrap();
        let id = fs::read(m.store("dev").join(ID)).unwrap();
        assert_eq!(fs::read(marker(&m)).unwrap(), id, "written when the copy is built");
        // another device's files in the working copy, under another store's marker
        fs::write(marker(&m), b"another store").unwrap();
        fs::remove_file(m.work_of("dev").join("vault/a.md")).unwrap();
        fs::write(m.work_of("dev").join("vault/foreign.md"), b"not ours").unwrap();
        m.flush("dev");
        assert_eq!(blobs(&m, "vault"), 1, "nothing sealed, nothing removed");
        assert!(!m.work_of("dev").join("vault/foreign.md").exists());
        assert_eq!(fs::read(m.work_of("dev").join("vault/a.md")).unwrap(), b"alpha");
        assert_eq!(fs::read(marker(&m)).unwrap(), id);
        // the same at an unlock
        fs::write(marker(&m), b"another store").unwrap();
        fs::write(m.work_of("dev").join("vault/foreign.md"), b"not ours").unwrap();
        m.open.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert!(!m.work_of("dev").join("vault/foreign.md").exists());
        assert_eq!(blobs(&m, "vault"), 1);
        // a copy with its marker is trusted: an agent's delete goes through
        fs::remove_file(m.work_of("dev").join("vault/a.md")).unwrap();
        fs::write(m.work_of("dev").join("vault/b.md"), b"beta").unwrap();
        m.flush("dev");
        m.flush("dev");
        assert_eq!(blobs(&m, "vault"), 1);
        assert_eq!(m.get("dev", "vault", "b.md").unwrap(), b"beta");
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_working_copy_without_a_marker_is_completed_never_cleared() {
        let m = mirror("nomarker");
        m.unlock("dev", &hex(&RAW)).unwrap();
        m.put("dev", "vault", "a.md", b"alpha", 0, None).unwrap();
        m.put("dev", "vault", "b.md", b"beta", 0, None).unwrap();
        let w = m.work_of("dev").join("vault");
        let restart = |m: &Mirror| { m.open.lock().unwrap().clear(); fs::remove_file(marker(m)).unwrap(); m.unlock("dev", &hex(&RAW)).unwrap(); };
        // written during the restart: an edit and a new file survive and are sealed
        fs::write(w.join("a.md"), b"alpha 2").unwrap();
        fs::write(w.join("new.md"), b"new").unwrap();
        restart(&m);
        assert_eq!(fs::read(marker(&m)).unwrap(), fs::read(m.store("dev").join(ID)).unwrap());
        assert_eq!((fs::read(w.join("a.md")).unwrap(), fs::read(w.join("new.md")).unwrap()), (b"alpha 2".to_vec(), b"new".to_vec()));
        m.flush("dev");
        assert_eq!(blobs(&m, "vault"), 3, "sealed by the flush");
        // one sealed file missing: restored, its blob kept
        fs::remove_file(w.join("b.md")).unwrap();
        restart(&m);
        assert_eq!((blobs(&m, "vault"), fs::read(w.join("b.md")).unwrap()), (3, b"beta".to_vec()));
        // an empty copy: everything restored, no blob removed
        fs::remove_dir_all(m.work_of("dev")).unwrap();
        m.open.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!((blobs(&m, "vault"), fs::read(w.join("a.md")).unwrap()), (3, b"alpha 2".to_vec()));
        // the marker lost mid-run, with an unsealed edit: the next flush restores, keeps the edit, removes nothing
        fs::write(w.join("a.md"), b"alpha 3").unwrap();
        fs::remove_file(w.join("b.md")).unwrap();
        fs::remove_file(marker(&m)).unwrap();
        m.flush("dev");
        assert_eq!((blobs(&m, "vault"), fs::read(w.join("a.md")).unwrap(), fs::read(w.join("b.md")).unwrap()), (3, b"alpha 3".to_vec(), b"beta".to_vec()));
        assert!(marker(&m).exists());
        m.flush("dev");
        assert_eq!(m.open.lock().unwrap()["dev"].sealed["vault"]["a.md"], sync::sha256_hex(b"alpha 3"));
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_damaged_state_file_is_an_error_not_an_empty_default() {
        let m = mirror("damaged");
        m.unlock("dev", &hex(&RAW)).unwrap();
        m.put("dev", "vault", "a.md", b"alpha", 0, None).unwrap();
        let store = m.store("dev");
        let relock = |m: &Mirror| m.open.lock().unwrap().clear();
        // the id
        relock(&m);
        let id = fs::read(store.join(ID)).unwrap();
        fs::write(store.join(ID), b"garbage").unwrap();
        assert!(m.unlock("dev", &hex(&RAW)).unwrap_err().contains("damaged"));
        fs::write(store.join(ID), &id).unwrap();
        // the check file: unreadable is not absent (a directory stands in for an unreadable file)
        let c = fs::read(store.join("check")).unwrap();
        fs::remove_file(store.join("check")).unwrap();
        fs::create_dir(store.join("check")).unwrap();
        assert!(m.unlock("dev", &hex(&RAW)).is_err());
        fs::remove_dir(store.join("check")).unwrap();
        // a missing one beside blobs: no new check that any key would pass
        assert!(m.unlock("dev", &hex(&RAW)).unwrap_err().contains("missing"));
        assert!(!store.join("check").exists());
        // a truncated one
        fs::write(store.join("check"), &c[..5]).unwrap();
        assert!(m.unlock("dev", &hex(&RAW)).is_err());
        assert_eq!(fs::read(store.join("check")).unwrap(), &c[..5], "left as it was");
        fs::write(store.join("check"), &c).unwrap();
        assert_eq!(blobs(&m, "vault"), 1, "no blob touched");
        m.unlock("dev", &hex(&RAW)).unwrap();
        // a secret that cannot be read is an error, not "none"
        fs::create_dir(m.secret_path("dev", "github")).unwrap();
        assert!(m.get_secret("dev", "github").is_err());
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn the_server_skips_what_devices_skip_but_deletes_no_blob_for_it() {
        let m = mirror("filter");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let w = m.work_of("dev");
        for p in ["vault/n.md", "vault/app/node_modules/x/index.js", "vault/.git/config", "plugins/p/node_modules/y.js", "plugins/p/run.md", "sessions/s.jsonl"] {
            fs::create_dir_all(w.join(p).parent().unwrap()).unwrap();
            fs::write(w.join(p), b"x").unwrap();
        }
        m.flush("dev");
        assert_eq!((blobs(&m, "vault"), blobs(&m, "plugins"), blobs(&m, "sessions")), (1, 1, 1), "new files the filter skips are never sealed");
        assert_eq!(m.manifest("dev", "vault").unwrap().keys().collect::<Vec<_>>(), ["n.md"]);
        // sealed before the filter existed: the blob stays while its file does, and goes with it
        let rel = "app/node_modules/x/index.js";
        let blob = { let mut o = m.open.lock().unwrap(); let o = o.get_mut("dev").unwrap(); o.sealed.get_mut("vault").unwrap().insert(rel.into(), "h".into()); m.blob(o, "dev", "vault", rel) };
        fs::write(&blob, b"old").unwrap();
        m.flush("dev");
        assert!(blob.exists() && w.join("vault").join(rel).exists());
        fs::remove_file(w.join("vault").join(rel)).unwrap();
        m.flush("dev");
        m.flush("dev");
        assert!(!blob.exists());
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    fn journal_of(m: &Mirror) -> Vec<(u64, String, String, String)> { m.read_journal("dev", &derive(&RAW).0).unwrap() }
    fn seed(m: &Mirror, n: usize) {
        m.unlock("dev", &hex(&RAW)).unwrap();
        for i in 0..n { m.put("dev", "vault", &format!("n{i}.md"), format!("note {i}").as_bytes(), 0, None).unwrap(); }
    }

    #[test]
    fn a_delete_needs_two_looks_and_leaves_a_record() {
        let m = mirror("twolooks");
        seed(&m, 3);
        let w = m.work_of("dev").join("vault");
        fs::remove_file(w.join("n0.md")).unwrap();
        m.flush("dev");
        assert_eq!((blobs(&m, "vault"), journal_of(&m).len()), (3, 0), "the first look only notes it");
        m.flush("dev");
        assert_eq!(blobs(&m, "vault"), 2);
        let j = journal_of(&m);
        assert_eq!((j.len(), j[0].1.as_str(), j[0].2.as_str(), j[0].3.as_str()), (1, "vault", sync::sha256_hex(b"note 0").as_str(), "n0.md"));
        let on_disk = fs::read(m.journal_path("dev")).unwrap();
        assert!(!String::from_utf8_lossy(&on_disk).contains("n0.md"), "sealed, like the blobs");
        // a file that comes back between the looks is kept, and its first look is forgotten
        fs::remove_file(w.join("n1.md")).unwrap();
        m.flush("dev");
        fs::write(w.join("n1.md"), b"note 1").unwrap();
        m.flush("dev");
        fs::remove_file(w.join("n1.md")).unwrap();
        m.flush("dev");
        assert_eq!((blobs(&m, "vault"), journal_of(&m).len()), (2, 1), "back in between: the count starts again");
        // a round without the marker in between breaks the run of looks too
        fs::remove_file(marker(&m)).unwrap();
        m.flush("dev");
        fs::remove_file(w.join("n1.md")).unwrap();
        m.flush("dev");
        assert_eq!(blobs(&m, "vault"), 2);
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_journaled_delete_is_completed_only_while_the_file_is_still_absent() {
        let m = mirror("crash");
        seed(&m, 3);
        let (key, w) = (derive(&RAW).0, m.work_of("dev").join("vault"));
        let record = |rel: &str, body: &[u8]| m.journal("dev", &key, "vault", rel, &sync::sha256_hex(body)).unwrap();
        // the crash fell between the record and the removal: n0 is gone from the copy, n1 is back, n2 changed since
        record("n0.md", b"note 0"); record("n1.md", b"note 1"); record("n2.md", b"note 2 as it was");
        fs::remove_file(w.join("n0.md")).unwrap();
        m.open.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(blobs(&m, "vault"), 2, "n0 completed");
        assert!(!w.join("n0.md").exists(), "and not restored");
        assert_eq!(fs::read(w.join("n1.md")).unwrap(), b"note 1", "the record of n1 is void");
        assert_eq!(fs::read(w.join("n2.md")).unwrap(), b"note 2", "so is the one of another content");
        // the working copy lost its marker: absence proves nothing, the record is void
        record("n1.md", b"note 1");
        fs::remove_file(w.join("n1.md")).unwrap();
        fs::remove_file(marker(&m)).unwrap();
        m.open.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!((blobs(&m, "vault"), fs::read(w.join("n1.md")).unwrap()), (2, b"note 1".to_vec()));
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn the_journal_drops_old_records_at_an_unlock() {
        let m = mirror("bound");
        seed(&m, 1);
        let key = derive(&RAW).0;
        m.journal("dev", &key, "vault", "new.md", "h").unwrap();
        let old = format!("{}\0vault\0h\0old.md", crate::now() - JOURNAL_KEEP - 10);
        let mut f = fs::OpenOptions::new().append(true).open(m.journal_path("dev")).unwrap();
        std::io::Write::write_all(&mut f, format!("{}\ntorn line", hex(&seal(&key, b"journal", old.as_bytes()).unwrap())).as_bytes()).unwrap();
        assert_eq!(journal_of(&m).len(), 2);
        m.open.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(journal_of(&m).iter().map(|r| r.3.as_str()).collect::<Vec<_>>(), ["new.md"]);
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_mass_delete_waits_and_then_goes_through() {
        let m = mirror("mass");
        seed(&m, 30);
        let w = m.work_of("dev").join("vault");
        let t0 = crate::now();
        for i in 0..10 { fs::remove_file(w.join(format!("n{i}.md"))).unwrap(); } // the cap of 30 is 6
        m.flush_at("dev", t0);
        m.flush_at("dev", t0 + 1); // confirmed, over the cap: the wait begins
        m.flush_at("dev", t0 + HOLD - 1);
        assert_eq!((blobs(&m, "vault"), journal_of(&m).len()), (30, 0), "nothing before the time");
        // a round without the marker restarts the wait
        fs::remove_file(marker(&m)).unwrap();
        m.flush_at("dev", t0 + HOLD); // restores the files from the store
        for i in 0..10 { fs::remove_file(w.join(format!("n{i}.md"))).unwrap(); }
        m.flush_at("dev", t0 + HOLD + 1);
        m.flush_at("dev", t0 + HOLD + 2);
        m.flush_at("dev", t0 + 2 * HOLD);
        assert_eq!(blobs(&m, "vault"), 30, "the clock began again at {}", t0 + HOLD + 2);
        m.flush_at("dev", t0 + HOLD + 2 + HOLD);
        assert_eq!((blobs(&m, "vault"), journal_of(&m).len()), (20, 10), "after the time they go, each journaled");
        assert!(m.open.lock().unwrap()["dev"].hold.is_empty());
        // files that come back before the time: nothing goes, and a delete within the cap is never delayed
        for i in 10..20 { fs::remove_file(w.join(format!("n{i}.md"))).unwrap(); }
        let t1 = t0 + 10 * HOLD;
        m.flush_at("dev", t1);
        m.flush_at("dev", t1 + 1);
        for i in 10..20 { fs::write(w.join(format!("n{i}.md")), format!("note {i}")).unwrap(); }
        m.flush_at("dev", t1 + HOLD + 5);
        assert_eq!(blobs(&m, "vault"), 20);
        for i in 10..15 { fs::remove_file(w.join(format!("n{i}.md"))).unwrap(); }
        m.flush_at("dev", t1 + HOLD + 6);
        m.flush_at("dev", t1 + HOLD + 7);
        assert_eq!((blobs(&m, "vault"), journal_of(&m).len()), (15, 15), "within the cap (5): no wait");
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn the_last_file_of_a_root_can_be_deleted() {
        let m = mirror("last");
        seed(&m, 2);
        let w = m.work_of("dev").join("vault");
        fs::remove_file(w.join("n0.md")).unwrap();
        fs::remove_file(w.join("n1.md")).unwrap();
        m.flush("dev");
        m.flush("dev");
        assert_eq!((blobs(&m, "vault"), journal_of(&m).len()), (0, 2));
        m.open.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert!(!w.join("n0.md").exists(), "stays deleted after a restart");
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn fresh_store_gets_v2_check() {
        let m = mirror("fresh");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let (key, _) = derive(&RAW);
        assert_eq!(open(&key, b"check", &fs::read(m.store("dev").join("check")).unwrap()).as_deref(), Some(CHECK));
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn finished_subagents_leave_ram_sealed_and_come_back_equal() {
        let m = mirror("archive");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let sess = m.work_of("dev").join("sessions");
        let line = |ts: &str| format!("{{\"type\":\"user\",\"timestamp\":\"{ts}\"}}\n");
        let old = format!("{}{}", line("2026-12-09T08:00:00.000Z"), line("2026-12-09T09:00:00.000Z"));
        let now = parse_ts("2026-12-09T10:30:00Z").unwrap();
        fs::create_dir_all(sess.join("c1/subagents")).unwrap();
        fs::write(sess.join("c1.jsonl"), line("2026-12-09T01:00:00.000Z")).unwrap(); // the conversation itself: old but never archived
        fs::write(sess.join("c1/subagents/agent-old.jsonl"), &old).unwrap();
        fs::write(sess.join("c1/subagents/agent-old.meta.json"), b"{\"t\":1}").unwrap();
        fs::write(sess.join("c1/subagents/agent-new.jsonl"), line("2026-12-09T10:00:00.000Z")).unwrap(); // 30 min ago
        // a last line longer than the read window
        let big = format!("{}{{\"timestamp\":\"2026-12-09T08:00:00.000Z\",\"x\":\"{}\"}}\n", line("2026-12-09T07:00:00.000Z"), "y".repeat(300_000));
        fs::write(sess.join("c1/subagents/agent-big.jsonl"), &big).unwrap();
        m.flush("dev");
        assert_eq!(m.archive_finished("dev", now), 0, "written a moment ago: not yet");
        for f in ["agent-old.jsonl", "agent-old.meta.json", "agent-big.jsonl"] { backdate(&sess.join("c1/subagents").join(f)); }
        backdate(&sess.join("c1/subagents/agent-new.jsonl"));
        assert_eq!(m.archive_finished("dev", now), 3, "old and big with their meta; not the recent one");
        assert!(!sess.join("c1/subagents/agent-old.jsonl").exists() && !sess.join("c1/subagents/agent-big.jsonl").exists());
        assert!(sess.join("c1.jsonl").exists() && sess.join("c1/subagents/agent-new.jsonl").exists());
        m.flush("dev");
        assert_eq!(names_in(&m.store("dev").join("sessions")).len(), 2, "only the main transcript and the recent subagent stay sealed there");
        assert_eq!(names_in(&m.store("dev").join("archive")).len(), 3);
        let on_disk = fs::read(names_in(&m.store("dev").join("archive")).iter().map(|n| m.store("dev").join("archive").join(n)).next().unwrap()).unwrap();
        assert!(!String::from_utf8_lossy(&on_disk).contains("timestamp"), "ciphertext only");

        // a restart does not bring them back into RAM
        m.open.lock().unwrap().clear();
        fs::remove_dir_all(m.work_of("dev")).unwrap();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert!(!sess.join("c1/subagents/agent-old.jsonl").exists());
        assert!(sess.join("c1/subagents/agent-new.jsonl").exists());

        assert_eq!(m.restore("dev", "c1").unwrap(), 3);
        assert_eq!(fs::read(sess.join("c1/subagents/agent-old.jsonl")).unwrap(), old.as_bytes());
        assert_eq!(fs::read(sess.join("c1/subagents/agent-big.jsonl")).unwrap(), big.as_bytes());
        assert_eq!(fs::read(sess.join("c1/subagents/agent-old.meta.json")).unwrap(), b"{\"t\":1}");
        m.flush("dev");
        assert_eq!(names_in(&m.store("dev").join("sessions")).len(), 5, "sealed as sessions again");
        assert_eq!(names_in(&m.store("dev").join("archive")).len(), 0);
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    fn backdate(p: &Path) {
        let t = std::time::SystemTime::now() - Duration::from_secs(3600);
        fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn timestamps_parse() {
        assert_eq!(parse_ts("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_ts("2026-12-09T06:20:08.999Z"), Some(1796797208));
        assert_eq!(parse_ts("2024-02-29T00:00:00Z"), Some(1709164800));
        assert_eq!(parse_ts("garbage"), None);
    }
}
