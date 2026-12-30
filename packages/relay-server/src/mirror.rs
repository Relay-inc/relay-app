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
//! A transcript only grows, so a `sessions` file is sealed in appended chunks: its first blob is a whole-file blob as
//! before, and what it grew by since goes into `sessions.chunks/` as further blobs, each naming the file, its position
//! and the head it continues. A file that changed anywhere but at its end is sealed whole again.
//!
//! The working copy is RAM, and a long conversation spawns dozens of subagents whose transcripts are never removed.
//! So the ones that finished (nothing in them for an hour) move out of RAM into `archive`, one more sealed folder
//! that is never unpacked into the working copy: not at the next unlock either (`archive_finished`, `restore`).
//!
//! A conversation nobody used for `IDLE` leaves RAM too, in another way: its sealed copy in `sessions` stays where it is
//! and only the working copy's file goes. The sealed list `archived` says which, so an unlock does not unpack them and
//! no flush takes them for deleted. The first thing that needs one brings it back (`archive_idle`, `bring_back`). A
//! server from before does not know the list and unpacks them all, as it always did.

use relay_remote::sync::{self, Filter, Manifest, Walker};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::{digest, hkdf, hmac};
use ring::rand::{SecureRandom, SystemRandom};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{fs, thread};

/// The folders a device may mirror. Anything else is refused.
pub const ROOTS: [&str; 4] = ["context", "plugins", "vault", "memory"];
/// Every root sealed here: the mirrored ones and the transcripts, which never come from the app.
const SEALED: [&str; 5] = ["context", "plugins", "vault", "memory", "sessions"];
/// How often what the agents wrote is sealed back to disk: what a hard reboot can lose of a conversation. A round only
/// stats the files, but every one of them: the other roots, with far more files that change far less, take each `FULL`th
/// round, so a hard reboot can lose their last 5 seconds.
const FLUSH: Duration = Duration::from_secs(1);
const FULL: u32 = 5;
/// One file at most; the app skips bigger ones already (20 MB in the vault).
pub const MAX_FILE: u64 = 64 << 20;
/// Only `sessions` files are sealed in chunks. A chunk is at most `MAX_FILE`; once a file has `MAX_CHUNKS` the newest
/// are merged into one with the next append, back to one that is more than twice what comes after it: a few new KB never
/// seal tens of old MB again. Chunks left standing so grow by a factor three, so at most 17 of them come on top of
/// `MAX_CHUNKS`, and of the full ones twice the file's size over `MAX_FILE`. A file over `MAX_CHUNKED` is not sealed at all.
const CHUNKED: &str = "sessions";
const CHUNKS: &str = "sessions.chunks";
const CHUNK_AAD: &[u8] = b"sessions\0chunk";
const MAX_CHUNKS: usize = 32;
pub const MAX_CHUNKED: u64 = 2 << 30;
/// A subagent transcript whose last line is older than this is finished.
const FINISHED: u64 = 3600;
/// A conversation whose last line is older than this leaves RAM. Longer than the 8 days of token usage the app asks for
/// (agent_core::usage::KEEP_MS), so no record in it is still counted.
const IDLE: u64 = 8 * 86400;
/// One that was asked for stays in RAM this long, however old its last line is.
const LOOKED_AT: u64 = 86400;
const ARCHIVED: &str = "archived";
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
            // skipped, it would stay sealed with the old key and be lost
            let bytes = fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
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
    // `sessions` path -> how its sealed copy is laid out; paths whose chunks did not all prove out at the last load
    tails: HashMap<String, Tail>,
    damaged: HashSet<String>,
    // root -> blobs that could not be read or opened: a file is missing from the working copy that nobody deleted
    unreadable: HashMap<String, HashSet<String>>,
    // root -> what the manifest last was: its digest and how many times it changed
    revs: HashMap<String, (Vec<u8>, u64)>,
    // names this unlock's revisions: a restart or a new unlock never repeats one the app may still hold
    epoch: String,
}

/// A root's manifest as the app asks for it.
pub struct Listing {
    /// None: the revision the app holds is still the current one.
    pub manifest: Option<Manifest>,
    pub rev: String,
    /// Files that are here and not in the manifest (too big, a name that cannot travel): not to be taken for deleted.
    pub skipped: Vec<String>,
    /// How many sealed files cannot be read, so are missing from the manifest without anybody having deleted them.
    pub unreadable: usize,
}

/// A chunked file's sealed layout: the length of its whole blob (`head`, and the hash of it that chunks name), the
/// length of each chunk after it (chunk i is `<store>/sessions.chunks/<name of (path, i)>`), and chunks past a hole
/// that cannot be used, which go when the file is sealed again.
#[derive(Clone, Default)]
struct Tail { head: u64, head_hash: Vec<u8>, chunks: Vec<u64>, junk: Vec<PathBuf> }
impl Tail { fn len(&self) -> u64 { self.head + self.chunks.iter().sum::<u64>() } }
/// A chunk's header, sealed with its data as pack(path, index || start || head hash || data).
struct Chunk { idx: u32, start: u64, end: u64, head: Vec<u8>, path: PathBuf }
struct Walked { hash: String, tail: Tail, damaged: bool }

// `unlocking`: one unlock at a time. A first unlock of a big store (converting it, unpacking thousands of files) takes
// longer than the app waits, and its next round asks again: two at once would convert the same blobs.
// ponytail: one lock for every device, per-device locks if several laptops unlock big stores at the same moment
pub struct Mirror { data: PathBuf, work: PathBuf, projects: Mutex<Vec<PathBuf>>, pub in_ram: bool, open: Mutex<HashMap<String, Open>>, unlocking: Mutex<()>,
    // by device; taken after `open` where both are, never before it
    away: Mutex<HashMap<String, Away>> }
/// `titles`: the archived sessions, each with its title (its transcript cannot be asked); `asked`: when a session was last asked for.
#[derive(Default)]
struct Away { titles: BTreeMap<String, String>, asked: HashMap<String, u64> }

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
        let m = Arc::new(Mirror { data: data.into(), work, projects: Mutex::new(vec![claude_projects()]), in_ram, open: Mutex::new(HashMap::new()), unlocking: Mutex::new(()), away: Mutex::default() });
        let m2 = m.clone();
        thread::spawn(move || for round in (1..=FULL).cycle() {
            thread::sleep(FLUSH);
            m2.flush_all(if round == FULL { &SEALED } else { &[CHUNKED] });
        });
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
    /// The working copy was on a RAM disk that is not there any more (ejected): its folder is one on the disk, where the
    /// plaintext never goes.
    fn ram_gone(&self) -> bool { self.in_ram && !on_ram(&self.work) }
    /// Before the RAM disk goes: seal what changed since the last round, then lock every mirror.
    pub fn close_all(&self) {
        self.flush_all(&SEALED);
        self.open.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
    fn store(&self, ns: &str) -> PathBuf { self.data.join("mirror").join(ns) }
    /// The working copy of a device, where its agents run (`<work>/<root>`).
    pub fn work_of(&self, ns: &str) -> PathBuf { self.work.join(ns) }
    pub fn opened(&self) -> Vec<String> { self.open.lock().unwrap().keys().cloned().collect() }
    /// Free and total bytes of the working copy's volume.
    pub fn free(&self) -> Option<(u64, u64)> { space(&self.work) }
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
        let mut o = Open { id, key, names, sealed: HashMap::new(), walkers: HashMap::new(), gone: HashMap::new(), hold: HashMap::new(), tails: HashMap::new(), damaged: HashSet::new(), unreadable: HashMap::new(), revs: HashMap::new(), epoch: relay_remote::tls::random_key()[..16].into() };
        // a list that does not open archives nothing: every transcript is unpacked again
        let titles = match sync::read_state(&store.join(ARCHIVED))? {
            Some(b) => open(&o.key, ARCHIVED.as_bytes(), &b).and_then(|p| serde_json::from_slice(&p).ok()).unwrap_or_else(|| { eprintln!("relay-server: the list of archived transcripts of {ns} is damaged: all of them come back"); BTreeMap::new() }),
            None => BTreeMap::new(),
        };
        self.away.lock().unwrap().insert(ns.into(), Away { titles, ..Default::default() });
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
        if self.ram_gone() { return Err("the RAM disk of the working copy is gone: restart relay-server".into()); }
        let store = self.store(ns);
        fs::remove_file(self.work_of(ns).join(MARKER)).ok();
        o.tails.clear();
        o.damaged.clear();
        o.unreadable.clear();
        for root in SEALED {
            let (dir, work) = (store.join(root), self.work_of(ns).join(root));
            if clear { fs::remove_dir_all(&work).ok(); }
            fs::create_dir_all(&dir).ok();
            fs::create_dir_all(&work).ok();
            let mut sealed = HashMap::new();
            let index = if root == CHUNKED { self.chunk_index(ns, &o.key) } else { HashMap::new() };
            // newest first: of two spellings of one file the content written last is the one that comes back
            let mut blobs = vec![];
            for e in fs::read_dir(&dir).map_err(|e| format!("reading {}: {e}", dir.display()))? {
                let e = e.map_err(|e| format!("reading {}: {e}", dir.display()))?;
                blobs.push((e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), e.path()));
            }
            blobs.sort_by(|a, b| b.cmp(a));
            let mut names: HashMap<String, String> = HashMap::new();
            // an archived transcript stays sealed; one that is in the working copy all the same is not archived
            let away: HashSet<PathBuf> = if root == CHUNKED {
                let mut a = self.away.lock().unwrap();
                let a = a.entry(ns.into()).or_default();
                a.titles.retain(|sid, _| !work.join(format!("{sid}.jsonl")).exists());
                a.titles.keys().map(|sid| dir.join(blob_name(&o.names, root, &format!("{sid}.jsonl")))).collect()
            } else { HashSet::new() };
            for (_, blob) in blobs {
                if away.contains(&blob) { continue; }
                let bytes = match fs::read(&blob) { Ok(b) => Some(b), Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue, Err(_) => None };
                let Some(plain) = bytes.and_then(|b| open(&o.key, root.as_bytes(), &b)) else {
                    eprintln!("relay-server: unreadable blob {}", blob.display());
                    if let Some(n) = blob.file_name() { o.unreadable.entry(root.into()).or_default().insert(n.to_string_lossy().into()); }
                    continue
                };
                let Some((path, content)) = unpack(&plain) else { continue };
                if !sync::safe_rel(&path) { continue; }
                let target = work.join(&path);
                if root != CHUNKED {
                    if let Some(kept) = names.get(&sync::fold(&path)).filter(|k| same_file(&work.join(k), &target)).cloned() {
                        self.one_spelling(o, ns, root, &kept, &path, &mut sealed, &mut names)?;
                        continue;
                    }
                    names.insert(sync::fold(&path), path.clone());
                }
                if root == CHUNKED {
                    let hash = self.unpack_chunked(o, ns, &path, content, index.get(&path).map_or(&[][..], |v| &v[..]))?;
                    sealed.insert(path, hash);
                    continue;
                }
                if !target.exists() { sync::write_atomic(&target, content, None).map_err(|e| e.to_string())?; }
                sealed.insert(path, sync::sha256_hex(content));
            }
            // chunks of a file whose whole blob is gone: left by a delete or an archive that was interrupted
            for (_, cs) in index.iter().filter(|(rel, _)| !o.tails.contains_key(*rel) && !dir.join(blob_name(&o.names, root, rel)).exists()) {
                for c in cs { fs::remove_file(&c.path).ok(); }
            }
            o.sealed.insert(root.into(), sealed);
            o.walkers.insert(root.into(), if root == CHUNKED { Walker::growing() } else { Walker::default() });
        }
        sync::write_atomic(&self.work_of(ns).join(MARKER), o.id.as_bytes(), None).map_err(|e| e.to_string())
    }
    /// A `sessions` file rebuilt from its sealed parts, in a temp file beside its place so a long one never sits in memory
    /// whole; one that is there stays as it is. Returns the hash of what is sealed.
    fn unpack_chunked(&self, o: &mut Open, ns: &str, rel: &str, head: &[u8], found: &[Chunk]) -> Result<String, String> {
        let target = self.work_of(ns).join(CHUNKED).join(rel);
        let tmp = target.with_file_name(format!("{}load", sync::TMP));
        let mut out = if target.exists() { None } else { if let Some(d) = target.parent() { fs::create_dir_all(d).map_err(|e| e.to_string())?; } Some(fs::File::create(&tmp).map_err(|e| e.to_string())?) };
        let made = self.walk(&o.key, &o.names, ns, rel, head, found, true, &mut |b| match out.as_mut() { Some(f) => std::io::Write::write_all(f, b), None => Ok(()) })
            .and_then(|w| { if let Some(f) = out { f.sync_all().and_then(|_| fs::rename(&tmp, &target)).map_err(|e| e.to_string())?; } Ok(w) });
        // a full disk: the half of it does not stay there
        let w = made.inspect_err(|_| { fs::remove_file(&tmp).ok(); })?;
        if w.damaged { eprintln!("relay-server: {ns}/{CHUNKED}/{rel} is damaged: a chunk is missing or unreadable, restored its first {} bytes", w.tail.len()); o.damaged.insert(rel.into()); }
        o.tails.insert(rel.into(), w.tail);
        Ok(w.hash)
    }
    /// Whether the working copy's marker names another store; none, or one that cannot be read, is not foreign.
    fn foreign_marker(&self, ns: &str, id: &str) -> bool {
        matches!(sync::read_state(&self.work_of(ns).join(MARKER)), Ok(Some(m)) if m != id.as_bytes())
    }

    /// The manifest of a root's working copy, as the app compares it.
    pub fn manifest(&self, ns: &str, root: &str) -> Result<Manifest, String> { self.manifest_rev(ns, root, None).map(|l| l.manifest.unwrap_or_default()) }
    /// The manifest and its revision, which goes up whenever the manifest differs from the one before (each answer scans
    /// the working copy, so an agent's write is seen at once, not at the next flush). With `seen`, the revision the app
    /// holds, no manifest when it is still the current one. Revisions live in memory and carry this unlock's epoch, so a
    /// restart can only make the next answer a full one.
    pub fn manifest_rev(&self, ns: &str, root: &str, seen: Option<&str>) -> Result<Listing, String> {
        let mut open = self.open.lock().unwrap();
        let o = open.get_mut(ns).ok_or("mirror locked")?;
        if !o.walkers.contains_key(root) { return Err("unknown root".into()); }
        let (m, mut skipped) = self.scan(o, ns, root).map_err(|e| e.to_string())?;
        // looked at after the scan: a copy that is gone or half restored would read as files the user deleted
        if !self.marked(ns, o) { return Err("the working copy is being restored: try again".into()); }
        skipped.sort();
        let mut ctx = digest::Context::new(&digest::SHA256);
        for e in m.values() { ctx.update(format!("{}\0{}\0{}\0{}\n", e.path, e.size, e.mtime, e.hash).as_bytes()); }
        for p in &skipped { ctx.update(format!("{p}\0\n").as_bytes()); }
        let d = ctx.finish().as_ref().to_vec();
        let r = o.revs.entry(root.into()).or_insert_with(|| (d.clone(), 0));
        if r.0 != d { *r = (d, r.1 + 1); }
        let rev = format!("{}.{}", o.epoch, r.1);
        Ok(Listing { manifest: (seen != Some(&rev)).then_some(m), rev, skipped, unreadable: o.unreadable.get(root).map_or(0, HashSet::len) })
    }
    /// What is in a root's working copy, by the names its files were sealed under: a Mac OS Extended disk hands `é` back
    /// as `e` and an accent, and that file is still the one it was written as, not another one.
    fn scan(&self, o: &mut Open, ns: &str, root: &str) -> std::io::Result<(Manifest, Vec<String>)> {
        let dir = self.work_of(ns).join(root);
        let (mut m, mut skipped) = o.walkers.get_mut(root).unwrap().scan(&dir, &Filter::for_root(root))?;
        let Some(sealed) = o.sealed.get(root) else { return Ok((m, skipped)) };
        let strange: Vec<String> = m.keys().filter(|p| !p.is_ascii() && !sealed.contains_key(*p)).cloned().collect();
        if strange.is_empty() && skipped.iter().all(|p| p.is_ascii()) { return Ok((m, skipped)); }
        let known: HashMap<String, &String> = sealed.keys().filter(|p| !p.is_ascii() && !m.contains_key(*p)).map(|p| (sync::decomposed(p), p)).collect();
        let as_sealed = |p: &str| known.get(&sync::decomposed(p)).filter(|k| same_file(&dir.join(k), &dir.join(p))).map(|k| k.to_string());
        for p in strange { if let Some(k) = as_sealed(&p) { let mut e = m.remove(&p).unwrap(); e.path = k.clone(); m.insert(k, e); } }
        for p in &mut skipped { if let Some(k) = as_sealed(p) { *p = k; } }
        Ok((m, skipped))
    }
    /// `other` is a second sealed spelling of the file `kept` (`é` in one and in two characters, or another case) on a
    /// disk where both are one file: `kept`, sealed last, keeps its content and `other` goes. The one-character spelling
    /// is the one the app wrote, so that name stays.
    #[allow(clippy::too_many_arguments)] // the two maps of the load that calls it
    fn one_spelling(&self, o: &mut Open, ns: &str, root: &str, kept: &str, other: &str, sealed: &mut HashMap<String, String>, names: &mut HashMap<String, String>) -> Result<(), String> {
        let dir = self.work_of(ns).join(root);
        let gone = if sync::decomposed(kept) == sync::decomposed(other) && kept == sync::decomposed(kept) {
            // under the new name first, so a crash in between leaves both
            let store = self.store(ns).join(root);
            let plain = fs::read(store.join(blob_name(&o.names, root, kept))).ok().and_then(|b| open(&o.key, root.as_bytes(), &b)).ok_or_else(|| format!("{root}/{kept}: unreadable"))?;
            let (_, content) = unpack(&plain).ok_or_else(|| format!("{root}/{kept}: unreadable"))?;
            sync::write_atomic(&store.join(blob_name(&o.names, root, other)), &seal(&o.key, root.as_bytes(), &pack(other, content))?, None).map_err(|e| e.to_string())?;
            fs::rename(dir.join(kept), dir.join(other)).map_err(|e| e.to_string())?;
            if let Some(h) = sealed.remove(kept) { sealed.insert(other.into(), h); }
            names.insert(sync::fold(other), other.into());
            kept
        } else { other };
        eprintln!("relay-server: {ns}/{root}: a file was sealed under two spellings of its name, the one written last is kept");
        fs::remove_file(self.blob(o, ns, root, gone)).map_err(|e| e.to_string())
    }
    fn marked(&self, ns: &str, o: &Open) -> bool { sync::read_state(&self.work_of(ns).join(MARKER)).ok().flatten().as_deref() == Some(o.id.as_bytes()) }
    /// A write of the app's changes the manifest whatever the next scan will say.
    fn bump(o: &mut Open, root: &str) { if let Some(r) = o.revs.get_mut(root) { r.1 += 1; } }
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
        Self::bump(o, root);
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
        Self::bump(o, root);
        if let Some(h) = o.sealed.get(root).and_then(|s| s.get(rel)) { self.journal(ns, &o.key, root, rel, h)?; }
        fs::remove_file(self.blob(o, ns, root, rel)).ok();
        if let Some(u) = o.unreadable.get_mut(root) { u.remove(&blob_name(&o.names, root, rel)); }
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
        self.away.lock().unwrap().remove(ns);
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
        if let Some(u) = o.unreadable.get_mut(root) { u.remove(&blob_name(&o.names, root, rel)); }
        if root == CHUNKED {
            o.damaged.remove(rel);
            // the new whole blob holds everything: the chunks of the old one go after it, so a crash in between leaves both
            let new = Tail { head: data.len() as u64, head_hash: digest::digest(&digest::SHA256, data).as_ref().to_vec(), ..Default::default() };
            if let Some(old) = o.tails.insert(rel.into(), new) { self.remove_chunks(ns, &o.names, rel, &old); }
        }
        Ok(())
    }
    fn chunk_path(&self, ns: &str, names: &hmac::Key, rel: &str, idx: u32) -> PathBuf {
        self.store(ns).join(CHUNKS).join(blob_name(names, CHUNKED, &format!("{rel}\0{idx}")))
    }
    /// Newest first, so an interrupted run leaves a chain that is only shorter, never one with a hole.
    fn remove_chunks(&self, ns: &str, names: &hmac::Key, rel: &str, t: &Tail) {
        for i in (1..=t.chunks.len() as u32).rev() { fs::remove_file(self.chunk_path(ns, names, rel, i)).ok(); }
        for p in &t.junk { fs::remove_file(p).ok(); }
    }
    /// The file is gone from the sealed store (its whole blob was removed): its chunks go too.
    fn drop_chunks(&self, o: &mut Open, ns: &str, rel: &str) {
        o.damaged.remove(rel);
        if let Some(t) = o.tails.remove(rel) { self.remove_chunks(ns, &o.names, rel, &t); }
    }
    /// Every chunk on disk by the path it belongs to (those that do not open are reported and left).
    fn chunk_index(&self, ns: &str, key: &LessSafeKey) -> HashMap<String, Vec<Chunk>> {
        let mut m: HashMap<String, Vec<Chunk>> = HashMap::new();
        for e in fs::read_dir(self.store(ns).join(CHUNKS)).into_iter().flatten().flatten() {
            match open_chunk(key, &e.path()) { Some((rel, c, _)) => m.entry(rel).or_default().push(c), None => eprintln!("relay-server: unreadable chunk {}", e.path().display()) }
        }
        m
    }
    /// A file from its whole blob `head` and the chunks `found` for its path, in order, each handed to `sink`: the chain
    /// stops at the first chunk that is not the next one (wrong place or another head) or does not open. Whatever is not
    /// on the chain is either left over from a merge or a reseal (ends inside the chain, or continues another head),
    /// or lies beyond a hole: then the file is damaged and what the chain holds is what can be proven. `clean` removes
    /// the leftovers.
    #[allow(clippy::too_many_arguments)] // one walk, each input needed
    fn walk(&self, key: &LessSafeKey, names: &hmac::Key, ns: &str, rel: &str, head: &[u8], found: &[Chunk], clean: bool, sink: &mut dyn FnMut(&[u8]) -> std::io::Result<()>) -> Result<Walked, String> {
        let head_hash = digest::digest(&digest::SHA256, head).as_ref().to_vec();
        let mut ctx = digest::Context::new(&digest::SHA256);
        ctx.update(head);
        sink(head).map_err(|e| e.to_string())?;
        let mut t = Tail { head: head.len() as u64, head_hash, ..Default::default() };
        let (mut cur, mut damaged) = (t.head, false);
        loop {
            let i = t.chunks.len() as u32 + 1;
            let Some(c) = found.iter().find(|c| c.idx == i && c.head == t.head_hash) else { damaged = self.chunk_path(ns, names, rel, i).exists(); break };
            if c.start != cur { break; }
            let Some((_, _, data)) = open_chunk(key, &c.path) else { damaged = true; break };
            ctx.update(&data);
            sink(&data).map_err(|e| e.to_string())?;
            cur = c.end;
            t.chunks.push(data.len() as u64);
        }
        for c in found.iter().filter(|c| c.head != t.head_hash || c.idx as usize > t.chunks.len()) {
            if c.head == t.head_hash && c.start > cur { damaged = true; t.junk.push(c.path.clone()); }
            else if clean { fs::remove_file(&c.path).ok(); }
        }
        Ok(Walked { hash: relay_remote::tls::hex(ctx.finish().as_ref()), tail: t, damaged })
    }
    /// Seal what a `sessions` file grew by since it was sealed as one more chunk (or, with `MAX_CHUNKS` chunks already,
    /// merged into the newest ones). Ok(false): it did not only grow (its sealed prefix is not what it starts with
    /// now, by hash: the scan's, or read again when the scan does not know it), so it is sealed whole again. At most `MAX_FILE` new bytes at a time: the next flush takes the rest.
    fn append(&self, o: &mut Open, ns: &str, rel: &str, src: &Path, size: u64) -> Result<bool, String> {
        use std::io::{Read, Seek};
        let (Some(t), Some(sealed)) = (o.tails.get(rel).cloned(), o.sealed.get(CHUNKED).and_then(|s| s.get(rel)).cloned()) else { return Ok(false) };
        let have = t.len();
        if size <= have { return Ok(false); }
        let (n, new_n) = (t.chunks.len(), (size - have).min(MAX_FILE));
        let (mut a, mut merged) = (n + 1, new_n);
        while n >= MAX_CHUNKS && a > 1 && t.chunks[a - 2] <= 2 * merged && t.chunks[a - 2] + merged <= MAX_FILE { a -= 1; merged += t.chunks[a - 1]; }
        let start = t.head + t.chunks[..a - 1].iter().sum::<u64>();
        let mut f = fs::File::open(src).map_err(|e| e.to_string())?;
        // the scan just hashed what was sealed on its way to the new end: only what is merged and what is new is read
        let known = o.walkers.get(CHUNKED).and_then(|w| w.grew(rel)).filter(|g| g.len == have && g.hash == sealed).map(|g| g.ctx.clone());
        // else one pass: the prefix before what is merged, the merged part, the whole prefix proven against the sealed hash, the new bytes
        let mut ctx = digest::Context::new(&digest::SHA256);
        if known.is_some() { f.seek(std::io::SeekFrom::Start(start)).map_err(|e| e.to_string())?; }
        let (mut buf, mut left) = (vec![0u8; 1 << 20], if known.is_some() { 0 } else { start });
        while left > 0 {
            let k = f.read(&mut buf[..left.min(1 << 20) as usize]).map_err(|e| e.to_string())?;
            if k == 0 { return Ok(false); }
            ctx.update(&buf[..k]);
            left -= k as u64;
        }
        let mut data = Vec::new();
        f.by_ref().take(have - start).read_to_end(&mut data).map_err(|e| e.to_string())?;
        if data.len() as u64 != have - start { return Ok(false); }
        ctx.update(&data);
        let mut ctx = match known { Some(c) => c, None if sync::hex(&ctx) == sealed => ctx, None => return Ok(false) };
        let mut fresh = Vec::new();
        f.by_ref().take(new_n).read_to_end(&mut fresh).map_err(|e| e.to_string())?;
        if fresh.is_empty() { return Ok(true); }
        ctx.update(&fresh);
        data.extend(fresh);
        self.seal_chunk(o, ns, rel, a as u32, start, &t.head_hash, &data)?;
        let t = o.tails.get_mut(rel).unwrap();
        t.chunks.truncate(a - 1);
        t.chunks.push(data.len() as u64);
        let junk = std::mem::take(&mut t.junk);
        // the merged-away chunks, newest first, and what lay beyond a hole this chunk now closes
        for i in (a as u32 + 1..=n as u32).rev() { fs::remove_file(self.chunk_path(ns, &o.names, rel, i)).ok(); }
        for p in junk { fs::remove_file(p).ok(); }
        o.sealed.get_mut(CHUNKED).unwrap().insert(rel.into(), relay_remote::tls::hex(ctx.finish().as_ref()));
        o.damaged.remove(rel);
        Ok(true)
    }
    #[allow(clippy::too_many_arguments)] // the header's fields
    fn seal_chunk(&self, o: &Open, ns: &str, rel: &str, idx: u32, start: u64, head_hash: &[u8], data: &[u8]) -> Result<(), String> {
        let mut body = Vec::with_capacity(44 + data.len());
        body.extend_from_slice(&idx.to_be_bytes());
        body.extend_from_slice(&start.to_be_bytes());
        body.extend_from_slice(head_hash);
        body.extend_from_slice(data);
        let blob = seal(&o.key, CHUNK_AAD, &pack(rel, &body))?;
        sync::write_atomic(&self.chunk_path(ns, &o.names, rel, idx), &blob, None).map_err(|e| e.to_string())
    }
    /// The files of a device whose chunks did not all prove out at the last unlock (restored as far as they did).
    pub fn damaged(&self, ns: &str) -> Vec<String> {
        let mut v: Vec<String> = self.open.lock().unwrap().get(ns).map(|o| o.damaged.iter().cloned().collect()).unwrap_or_default();
        v.sort();
        v
    }

    /// Seal what the agents changed in a device's working copy since the last time, and drop what they deleted.
    pub fn flush(&self, ns: &str) { self.flush_at(ns, crate::now()) }
    fn flush_at(&self, ns: &str, at: u64) { self.flush_roots(ns, at, &SEALED) }
    fn flush_roots(&self, ns: &str, at: u64, roots: &[&str]) {
        let mut open = self.open.lock().unwrap();
        let Some(o) = open.get_mut(ns) else { return };
        // Absence reads as "deleted" below, so only a working copy with its marker is trusted: one without (a RAM disk
        // that came back empty) gets what it lacks restored from the sealed store, another store's is cleared first;
        // neither round seals or removes anything.
        if !self.marked(ns, o) {
            eprintln!("relay-server: the working copy of {ns} has no marker of this store: restoring it from the sealed store");
            let clear = self.foreign_marker(ns, &o.id);
            if let Err(e) = self.load(ns, o, clear) {
                eprintln!("relay-server: rebuilding the working copy of {ns}: {e}");
                if self.ram_gone() { open.remove(ns); return; } // locked: nothing may write into what is a folder on disk now
            }
            o.hold.clear();
            o.gone.clear(); // the two looks of a delete are consecutive rounds with the marker in place
            return;
        }
        for &root in roots {
            let dir = self.work_of(ns).join(root);
            let Ok((now, _)) = self.scan(o, ns, root) else { o.gone.remove(root); o.hold.remove(root); continue };
            let sealed = o.sealed.get(root).cloned().unwrap_or_default();
            for (path, e) in &now {
                if sealed.get(path) == Some(&e.hash) || e.size > if root == CHUNKED { MAX_CHUNKED } else { MAX_FILE } { continue; }
                if root == CHUNKED {
                    match self.append(o, ns, path, &dir.join(path), e.size) { Ok(true) => continue, Ok(false) => {} Err(err) => { eprintln!("relay-server: sealing the growth of {root}/{path} for {ns}: {err}"); continue } }
                    // whole, or its first `MAX_FILE` bytes: the rest follows as chunks
                    let first = fs::File::open(dir.join(path)).and_then(|f| { let mut b = Vec::new(); std::io::Read::read_to_end(&mut std::io::Read::take(f, MAX_FILE), &mut b).map(|_| b) });
                    if let Ok(b) = first { self.seal_file(o, ns, root, path, &b).ok(); }
                    continue;
                }
                if let Ok(b) = fs::read(dir.join(path)) { self.seal_file(o, ns, root, path, &b).ok(); }
            }
            // Absence in the scan is not intent: the filter may have changed, so a blob goes only with its file, absent in
            // two rounds in a row (the marker held in both) and recorded in the journal first; a mass delete waits `HOLD` more.
            let mut absent: HashSet<String> = sealed.keys().filter(|p| !now.contains_key(*p)).cloned().collect();
            // a name that only changed its case is still found under the old one on a Mac's disk: that one goes once the new one is sealed
            let listed: HashMap<String, &String> = if absent.is_empty() { HashMap::new() } else { now.keys().map(|p| (sync::fold(p), p)).collect() };
            absent.retain(|p| !dir.join(p).exists() || listed.get(&sync::fold(p)).is_some_and(|l| same_file(&dir.join(l), &dir.join(p)) && o.sealed[root].get(*l) == Some(&now[*l].hash)));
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
                    if root == CHUNKED { self.drop_chunks(o, ns, &path); }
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
        let mut index = None;
        for (_, root, hash, rel) in &recs {
            // absent because it is archived, not because somebody deleted it (again)
            if root == CHUNKED && rel.strip_suffix(".jsonl").is_some_and(|sid| self.is_archived(ns, sid)) { continue; }
            if !trusted || !SEALED.contains(&root.as_str()) || !sync::safe_rel(rel) || self.work_of(ns).join(root).join(rel).exists() { continue; }
            let blob = self.store(ns).join(root).join(blob_name(&o.names, root, rel));
            let head = fs::read(&blob).ok().and_then(|b| open(&o.key, root.as_bytes(), &b));
            let sealed_hash = head.as_deref().and_then(unpack).and_then(|(_, c)| if root == CHUNKED {
                let found = index.get_or_insert_with(|| self.chunk_index(ns, &o.key));
                self.walk(&o.key, &o.names, ns, rel, c, found.get(rel).map_or(&[][..], |v| &v[..]), false, &mut |_| Ok(())).ok().map(|w| w.hash)
            } else { Some(sync::sha256_hex(c)) });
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
                    self.drop_chunks(o, ns, &rel);
                    if let Some(s) = o.sealed.get_mut("sessions") { s.remove(&rel); }
                    n += 1;
                }
            }
        }
        n
    }
    fn is_archived(&self, ns: &str, sid: &str) -> bool { self.away.lock().unwrap().get(ns).is_some_and(|a| a.titles.contains_key(sid)) }
    /// The title of an archived session, "" when it has none; None when it is not archived.
    pub fn archived_title(&self, ns: &str, sid: &str) -> Option<String> { self.away.lock().unwrap().get(ns)?.titles.get(sid).cloned() }
    fn save_away(&self, o: &Open, ns: &str, titles: &BTreeMap<String, String>) -> Result<(), String> {
        let plain = serde_json::to_vec(titles).map_err(|e| e.to_string())?;
        sync::write_atomic(&self.store(ns).join(ARCHIVED), &seal(&o.key, ARCHIVED.as_bytes(), &plain)?, None).map_err(|e| e.to_string())
    }
    /// The chunks of one file, by their names: `chunk_index` opens those of all.
    fn chunks_of(&self, o: &Open, ns: &str, rel: &str) -> Vec<Chunk> {
        (1..).map(|i| self.chunk_path(ns, &o.names, rel, i)).take_while(|p| p.exists()).filter_map(|p| open_chunk(&o.key, &p).map(|(_, c, _)| c)).collect()
    }
    fn sealed_head(&self, o: &Open, ns: &str, rel: &str) -> Result<Vec<u8>, String> {
        let b = fs::read(self.blob(o, ns, CHUNKED, rel)).map_err(|e| e.to_string())?;
        open(&o.key, CHUNKED.as_bytes(), &b).as_deref().and_then(unpack).map(|(_, c)| c.to_vec()).ok_or_else(|| "its sealed copy does not open".into())
    }
    /// Take the transcripts out of the working copy whose last line is older than `IDLE`, except of the sessions in
    /// `live` (their agent runs) and those asked for lately; how many went, and their bytes. A file only goes after its
    /// sealed copy was read back and is the same, byte for byte.
    pub fn archive_idle(&self, ns: &str, now: u64, live: &HashSet<String>) -> (usize, u64) {
        let dir = self.work_of(ns).join(CHUNKED);
        let (mut n, mut bytes) = (0, 0);
        for f in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let rel = f.file_name().to_string_lossy().into_owned();
            let Some(sid) = rel.strip_suffix(".jsonl").filter(|s| crate::sid_ok(s) && !live.contains(*s)) else { continue };
            let path = dir.join(&rel);
            let quiet = || fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > 60);
            if !quiet() || !last_active(&path).is_some_and(|t| t + IDLE < now) { continue; }
            // the lock per file: a sync waits for one transcript at most
            let mut open = self.open.lock().unwrap();
            let Some(o) = open.get_mut(ns) else { break };
            if !self.marked(ns, o) { break; }
            let same = self.sealed_head(o, ns, &rel).and_then(|head| self.walk(&o.key, &o.names, ns, &rel, &head, &self.chunks_of(o, ns, &rel), false, &mut |_| Ok(())))
                .is_ok_and(|w| !w.damaged && hash_of(&path).is_ok_and(|h| h == w.hash));
            if !same { continue; } // not sealed yet, or not whole: another round
            let title = crate::transcript_title(&path).unwrap_or_default();
            let size = fs::metadata(&path).map_or(0, |m| m.len());
            {
                let mut away = self.away.lock().unwrap();
                let a = away.entry(ns.into()).or_default();
                if !quiet() || a.asked.get(sid).is_some_and(|t| t + LOOKED_AT > now) { continue; }
                a.titles.insert(sid.into(), title);
                // the list first: a crash in between leaves the file, and one that is there is not archived
                if let Err(e) = self.save_away(o, ns, &a.titles).and_then(|_| fs::remove_file(&path).map_err(|e| e.to_string())) {
                    eprintln!("relay-server: archiving the transcript {sid}: {e}");
                    a.titles.remove(sid);
                    continue;
                }
            }
            if let Some(s) = o.sealed.get_mut(CHUNKED) { s.remove(&rel); }
            o.tails.remove(&rel);
            n += 1;
            bytes += size;
        }
        (n, bytes)
    }
    /// Session `sid` is about to be read or resumed: it stays in the working copy from now on, and comes back first when
    /// it was archived (true).
    pub fn bring_back(&self, ns: &str, sid: &str) -> Result<bool, String> {
        {
            let mut away = self.away.lock().unwrap();
            let Some(a) = away.get_mut(ns) else { return Ok(false) };
            a.asked.insert(sid.into(), crate::now());
            if !a.titles.contains_key(sid) { return Ok(false); }
        }
        let mut open = self.open.lock().unwrap();
        let o = open.get_mut(ns).ok_or("mirror locked")?;
        if !self.is_archived(ns, sid) { return Ok(false); } // another request brought it back meanwhile
        if !self.marked(ns, o) { return Err("the working copy is being restored: try again".into()); }
        let rel = format!("{sid}.jsonl");
        let head = self.sealed_head(o, ns, &rel)?;
        let found = self.chunks_of(o, ns, &rel);
        let hash = self.unpack_chunked(o, ns, &rel, &head, &found)?;
        o.sealed.entry(CHUNKED.into()).or_default().insert(rel, hash);
        let mut away = self.away.lock().unwrap();
        let a = away.entry(ns.into()).or_default();
        a.titles.remove(sid);
        // a list that still names it does no harm: a file that is there is not archived
        if let Err(e) = self.save_away(o, ns, &a.titles) { eprintln!("relay-server: the list of archived transcripts of {ns}: {e}"); }
        Ok(true)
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
    fn flush_all(&self, roots: &[&str]) {
        for ns in self.opened() { let _work = crate::diag::begin("seal", &ns); self.flush_roots(&ns, crate::now(), roots); }
    }
}

/// Whether two paths lead to one file: two spellings of a name on a disk that does not tell them apart.
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    { use std::os::unix::fs::MetadataExt; matches!((fs::symlink_metadata(a), fs::symlink_metadata(b)), (Ok(a), Ok(b)) if (a.dev(), a.ino()) == (b.dev(), b.ino())) }
    #[cfg(not(unix))]
    { matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b) }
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

/// The newest `timestamp` near the end of a transcript, seconds since the epoch: its last lines often have none.
fn last_active(path: &Path) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut win = 64u64 << 10;
    loop {
        f.seek(SeekFrom::Start(len.saturating_sub(win))).ok()?;
        let mut buf = Vec::new();
        f.by_ref().take(win).read_to_end(&mut buf).ok()?;
        let at = String::from_utf8_lossy(&buf).lines().rev().filter_map(|l| parse_ts(serde_json::from_str::<serde_json::Value>(l).ok()?["timestamp"].as_str()?)).next();
        if at.is_some() || win >= len.min(MAX_FILE) { return at; }
        win *= 4;
    }
}
fn hash_of(path: &Path) -> std::io::Result<String> {
    let (mut f, mut ctx, mut buf) = (fs::File::open(path)?, digest::Context::new(&digest::SHA256), vec![0; 1 << 20]);
    loop {
        match std::io::Read::read(&mut f, &mut buf)? { 0 => break, n => ctx.update(&buf[..n]) }
    }
    Ok(relay_remote::tls::hex(ctx.finish().as_ref()))
}

/// The share of the volume under `dir` that is free; None where unknown.
fn free_ratio(dir: &Path) -> Option<f64> { space(dir).filter(|s| s.1 > 0).map(|(free, all)| free as f64 / all as f64) }
#[cfg(unix)]
fn space(dir: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 { return None; }
    #[allow(clippy::unnecessary_cast)] // the fields' types differ per platform
    Some((st.f_bavail as u64 * st.f_frsize as u64, st.f_blocks as u64 * st.f_frsize as u64))
}
#[cfg(not(unix))]
fn space(_: &Path) -> Option<(u64, u64)> { None }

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
fn open_chunk(key: &LessSafeKey, path: &Path) -> Option<(String, Chunk, Vec<u8>)> {
    let plain = open(key, CHUNK_AAD, &fs::read(path).ok()?)?;
    let (rel, body) = unpack(&plain)?;
    let h = body.get(..44)?;
    let (idx, start) = (u32::from_be_bytes(h[..4].try_into().ok()?), u64::from_be_bytes(h[4..12].try_into().ok()?));
    let data = body[44..].to_vec();
    Some((rel, Chunk { idx, start, end: start + data.len() as u64, head: h[12..].to_vec(), path: path.into() }, data))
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
        Mirror { data: base.join("data"), work: base.join("work"), projects: Mutex::new(vec![base.join("projects")]), in_ram: false, open: Mutex::new(HashMap::new()), unlocking: Mutex::new(()), away: Mutex::default() }
    }
    fn names_in(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into()).collect();
        v.sort();
        v
    }

    /// In RAM once, and now a plain folder: a round locks the mirror and writes no plaintext there, nor does an unlock.
    #[test]
    fn an_ejected_ram_disk_gets_no_plaintext() {
        let mut m = mirror("ejected");
        m.unlock("dev", &hex(&RAW)).unwrap();
        m.put("dev", "vault", "a.md", b"secret", 0, None).unwrap();
        m.flush("dev");
        fs::remove_dir_all(m.work_of("dev")).unwrap();
        m.in_ram = true;
        m.flush("dev");
        assert!(!m.is_open("dev") && !m.work_of("dev").join("vault/a.md").exists());
        assert!(m.unlock("dev", &hex(&RAW)).unwrap_err().contains("RAM disk"));
        assert!(!m.work_of("dev").join("vault/a.md").exists());
        // back in RAM (here: not asked for), the store gives it back
        m.in_ram = false;
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(fs::read(m.work_of("dev").join("vault/a.md")).unwrap(), b"secret");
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

    #[test]
    fn an_idle_conversation_leaves_ram_and_comes_back_equal_when_asked_for() {
        const OLD: &str = "0b1e2c3d-0000-4000-8000-000000000001";
        const LIVE: &str = "0b1e2c3d-0000-4000-8000-000000000002";
        const NEW: &str = "0b1e2c3d-0000-4000-8000-000000000003";
        let m = mirror("idle");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let file = |sid: &str| sess(&m).join(format!("{sid}.jsonl"));
        let now = parse_ts("2026-12-20T10:00:00Z").unwrap();
        let first = "{\"type\":\"user\",\"timestamp\":\"2026-12-01T08:00:00Z\",\"message\":{\"role\":\"user\",\"content\":\"Plan the launch\"}}\n";
        for sid in [OLD, LIVE] { fs::write(file(sid), first).unwrap(); }
        fs::write(file(NEW), first.replace("12-01", "12-15")).unwrap();
        m.flush("dev");
        // it grew after it was sealed: a chunk; and its last line has no time
        let whole = format!("{first}{}{{\"type\":\"cost-state\"}}\n", first.replace("Plan", "Then plan"));
        fs::write(file(OLD), &whole).unwrap();
        m.flush("dev");
        assert_eq!(names_in(&m.store("dev").join(CHUNKS)).len(), 1);
        let live = HashSet::from([LIVE.to_string()]);
        assert_eq!(m.archive_idle("dev", now, &live).0, 0, "written a moment ago: not yet");
        for sid in [OLD, LIVE, NEW] { backdate(&file(sid)); }
        assert_eq!(m.archive_idle("dev", now, &live), (1, whole.len() as u64));
        assert!(!file(OLD).exists() && file(LIVE).exists() && file(NEW).exists());
        assert_eq!(m.archived_title("dev", OLD).as_deref(), Some("Plan the launch"));

        // no flush takes it for deleted, no unlock unpacks it, not even with an old journaled delete of the same content
        for _ in 0..3 { m.flush("dev"); }
        { let g = m.open.lock().unwrap(); m.journal("dev", &g["dev"].key, CHUNKED, &format!("{OLD}.jsonl"), &sync::sha256_hex(whole.as_bytes())).unwrap(); }
        m.open.lock().unwrap().clear();
        m.away.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert!(!file(OLD).exists());
        assert_eq!(m.archived_title("dev", OLD).as_deref(), Some("Plan the launch"));

        assert_eq!(m.bring_back("dev", OLD), Ok(true));
        assert_eq!(fs::read_to_string(file(OLD)).unwrap(), whole);
        assert_eq!((m.bring_back("dev", OLD), m.archived_title("dev", OLD)), (Ok(false), None));
        // it goes on where it was, sealed as it grows, and stays although its last line is old
        fs::write(file(OLD), format!("{whole}{first}")).unwrap();
        m.flush("dev");
        backdate(&file(OLD));
        assert_eq!(m.archive_idle("dev", crate::now(), &HashSet::from([LIVE.to_string(), NEW.to_string()])).0, 0, "asked for just now");
        m.open.lock().unwrap().clear();
        fs::remove_dir_all(m.work_of("dev")).unwrap();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(fs::read_to_string(file(OLD)).unwrap(), format!("{whole}{first}"));
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_transcript_whose_sealed_copy_is_not_the_same_stays_in_ram() {
        const SID: &str = "0b1e2c3d-0000-4000-8000-000000000004";
        let m = mirror("idlebad");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let file = sess(&m).join(format!("{SID}.jsonl"));
        fs::write(&file, "{\"timestamp\":\"2026-12-01T08:00:00Z\"}\n").unwrap();
        m.flush("dev");
        fs::write(&file, "{\"timestamp\":\"2026-12-01T09:00:00Z\"}\n").unwrap(); // not flushed
        backdate(&file);
        let now = parse_ts("2026-12-20T10:00:00Z").unwrap();
        assert_eq!(m.archive_idle("dev", now, &HashSet::new()).0, 0);
        assert!(file.exists());
        m.flush("dev");
        assert_eq!(m.archive_idle("dev", now, &HashSet::new()).0, 1);
        // a server that lost the list, or does not know it, unpacks it as before
        fs::write(m.store("dev").join(ARCHIVED), b"damaged").unwrap();
        m.open.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "{\"timestamp\":\"2026-12-01T09:00:00Z\"}\n");
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    fn backdate(p: &Path) {
        let t = std::time::SystemTime::now() - Duration::from_secs(3600);
        fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
    }


    fn sess(m: &Mirror) -> PathBuf { m.work_of("dev").join("sessions") }
    fn nchunks(m: &Mirror) -> usize { fs::read_dir(m.store("dev").join(CHUNKS)).map(|d| d.flatten().count()).unwrap_or(0) }
    fn chunk(m: &Mirror, rel: &str, i: u32) -> PathBuf { m.chunk_path("dev", &derive(&RAW).1, rel, i) }
    fn grow(p: &Path, b: &[u8]) { std::io::Write::write_all(&mut fs::OpenOptions::new().append(true).create(true).open(p).unwrap(), b).unwrap(); }
    fn head_blob(m: &Mirror, rel: &str) -> PathBuf { m.store("dev").join("sessions").join(blob_name(&derive(&RAW).1, "sessions", rel)) }
    fn restart(m: &Mirror) { m.open.lock().unwrap().clear(); fs::remove_dir_all(m.work_of("dev")).unwrap(); m.unlock("dev", &hex(&RAW)).unwrap(); }
    fn sealed_hash(m: &Mirror, rel: &str) -> String { m.open.lock().unwrap()["dev"].sealed["sessions"][rel].clone() }

    #[test]
    fn a_transcript_that_grew_adds_one_chunk_and_is_not_resealed() {
        let m = mirror("grow");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let f = sess(&m).join("s1.jsonl");
        fs::write(&f, b"turn one\n").unwrap();
        m.flush("dev");
        let head = fs::read(head_blob(&m, "s1.jsonl")).unwrap();
        assert_eq!(nchunks(&m), 0);
        grow(&f, b"turn two\n");
        m.flush("dev");
        assert_eq!(nchunks(&m), 1);
        grow(&f, b"turn three\n");
        m.flush("dev");
        assert_eq!(nchunks(&m), 2);
        assert_eq!(fs::read(head_blob(&m, "s1.jsonl")).unwrap(), head, "the first blob is as it was");
        assert_eq!(sealed_hash(&m, "s1.jsonl"), sync::sha256_hex(&fs::read(&f).unwrap()), "the manifest hash is of the whole content");
        m.flush("dev");
        assert_eq!(nchunks(&m), 2, "nothing new, nothing sealed");
        let want = fs::read(&f).unwrap();
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), want, "rebuilt byte for byte");
        assert_eq!(sealed_hash(&m, "s1.jsonl"), sync::sha256_hex(&want));
        assert!(m.damaged("dev").is_empty());
        // and it keeps growing after the rebuild
        grow(&f, b"turn four\n");
        m.flush("dev");
        assert_eq!(nchunks(&m), 3);
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), [&want[..], b"turn four\n"].concat());
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_transcript_changed_elsewhere_is_sealed_whole_again() {
        let m = mirror("rewrite");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let f = sess(&m).join("s1.jsonl");
        fs::write(&f, b"aaaa\nbbbb\n").unwrap();
        m.flush("dev");
        grow(&f, b"cccc\n");
        m.flush("dev");
        assert_eq!(nchunks(&m), 1);
        let head = fs::read(head_blob(&m, "s1.jsonl")).unwrap();
        // the same length with one byte changed in the middle, then longer: both are not appends
        fs::write(&f, b"aaaa\nbXbb\ncccc\n").unwrap();
        m.flush("dev");
        assert_ne!(fs::read(head_blob(&m, "s1.jsonl")).unwrap(), head);
        assert_eq!(nchunks(&m), 0, "the old chunks went with the old blob");
        fs::write(&f, b"aaaa\nbXbb\ncccc\ndddd\n").unwrap();
        grow(&f, b"eeee\n");
        fs::write(&f, b"zzzz\nbXbb\ncccc\ndddd\neeee\nffff\n").unwrap();
        m.flush("dev");
        assert_eq!(nchunks(&m), 0);
        // shorter than what was sealed
        fs::write(&f, b"zz\n").unwrap();
        m.flush("dev");
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), b"zz\n");
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    /// A line added to a long transcript reads that line, not the transcript; a rewrite is still sealed whole.
    #[test]
    fn only_what_a_transcript_grew_by_is_read() {
        let m = mirror("reads");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let f = sess(&m).join("s1.jsonl");
        let read = || m.open.lock().unwrap()["dev"].walkers["sessions"].read;
        let mut all = b"0123456789abcde\n".repeat(1 << 16); // 1 MB
        fs::write(&f, &all).unwrap();
        m.flush("dev");
        assert_eq!(read(), 1 << 20);
        // past the chunk limit too, where appends merge
        for i in 0..MAX_CHUNKS + 5 { let l = format!("line {i}\n"); grow(&f, l.as_bytes()); all.extend(l.as_bytes()); m.flush("dev"); }
        assert_eq!(read(), all.len() as u64, "each byte once");
        assert_eq!((nchunks(&m) <= MAX_CHUNKS, sealed_hash(&m, "s1.jsonl")), (true, sync::sha256_hex(&all)));
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), all);
        // the first growth after a restart, then a file replaced by another that is longer
        grow(&f, b"more\n");
        m.flush("dev");
        let other = b"another file\n".repeat(1 << 17);
        fs::write(f.with_extension("tmp"), &other).unwrap();
        fs::rename(f.with_extension("tmp"), &f).unwrap();
        m.flush("dev");
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), other);
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_crash_after_a_chunk_is_sealed_and_before_it_is_recorded_loses_nothing() {
        let m = mirror("unrecorded");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let f = sess(&m).join("s1.jsonl");
        fs::write(&f, b"one\n").unwrap();
        m.flush("dev");
        grow(&f, b"two\n");
        // the chunk is on disk, the state in memory does not know it
        {
            let o = m.open.lock().unwrap();
            let t = o["dev"].tails["s1.jsonl"].clone();
            m.seal_chunk(&o["dev"], "dev", "s1.jsonl", 1, t.head, &t.head_hash, b"two\n").unwrap();
        }
        // a restart finds it
        m.open.lock().unwrap().clear();
        fs::remove_dir_all(m.work_of("dev")).unwrap();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"one\ntwo\n");
        // the same process goes on instead: the next flush seals the same chunk again, over the one there
        let g = sess(&m).join("s2.jsonl");
        fs::write(&g, b"one\n").unwrap();
        m.flush("dev");
        grow(&g, b"two\n");
        {
            let o = m.open.lock().unwrap();
            let t = o["dev"].tails["s2.jsonl"].clone();
            m.seal_chunk(&o["dev"], "dev", "s2.jsonl", 1, t.head, &t.head_hash, b"two\n").unwrap();
        }
        let before = nchunks(&m);
        m.flush("dev");
        assert_eq!(nchunks(&m), before, "chunk 1 was replaced, not added to");
        restart(&m);
        assert_eq!(fs::read(&g).unwrap(), b"one\ntwo\n");
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    fn chunked(m: &Mirror, rel: &str, parts: &[&[u8]]) -> PathBuf {
        let f = sess(m).join(rel);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, parts[0]).unwrap();
        m.flush("dev");
        for p in &parts[1..] { grow(&f, p); m.flush("dev"); }
        f
    }

    #[test]
    fn a_missing_or_damaged_chunk_is_found_and_what_is_proven_is_restored() {
        let m = mirror("hole");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let f = chunked(&m, "s1.jsonl", &[b"one\n", b"two\n", b"three\n", b"four\n"]);
        assert_eq!(nchunks(&m), 3);
        // chunk 2 is gone: the head and chunk 1 are all that can be proven
        fs::remove_file(chunk(&m, "s1.jsonl", 2)).unwrap();
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), b"one\ntwo\n", "no file with a hole in it");
        assert_eq!(m.damaged("dev"), ["s1.jsonl"]);
        m.flush("dev");
        assert_eq!(fs::read(&f).unwrap(), b"one\ntwo\n");
        // the conversation goes on: the file is sealed from the proven part on, and the chunk beyond the hole goes
        grow(&f, b"five\n");
        m.flush("dev");
        assert!(m.damaged("dev").is_empty());
        assert_eq!(nchunks(&m), 2);
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), b"one\ntwo\nfive\n");
        assert!(m.damaged("dev").is_empty());
        // the newest chunk is damaged: it does not open, and it is still named
        grow(&f, b"six\n");
        m.flush("dev");
        let last = chunk(&m, "s1.jsonl", 3);
        let mut b = fs::read(&last).unwrap();
        let n = b.len();
        b[n - 3] ^= 1;
        fs::write(&last, b).unwrap();
        restart(&m);
        assert_eq!((fs::read(&f).unwrap(), m.damaged("dev")), (b"one\ntwo\nfive\n".to_vec(), vec!["s1.jsonl".to_string()]));
        // a working copy that survived keeps what it has, and heals the store from it
        fs::write(&f, b"one\ntwo\nfive\nsix\nseven\n").unwrap();
        m.open.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert!(m.damaged("dev").is_empty(), "the flush at the unlock sealed it again from the surviving copy");
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), b"one\ntwo\nfive\nsix\nseven\n");
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_whole_blob_from_before_loads_and_then_grows_by_chunks() {
        let m = mirror("oldblob");
        let (key, names) = derive(&RAW);
        let store = m.store("dev");
        fs::create_dir_all(&store).unwrap();
        fs::write(store.join("check"), seal(&key, b"check", CHECK).unwrap()).unwrap();
        // what the server wrote before chunks existed: one blob, no chunk folder
        sync::write_atomic(&store.join("sessions").join(blob_name(&names, "sessions", "old.jsonl")), &seal(&key, b"sessions", &pack("old.jsonl", b"early\n")).unwrap(), None).unwrap();
        m.unlock("dev", &hex(&RAW)).unwrap();
        let f = sess(&m).join("old.jsonl");
        assert_eq!(fs::read(&f).unwrap(), b"early\n");
        assert_eq!(sealed_hash(&m, "old.jsonl"), sync::sha256_hex(b"early\n"));
        let head = fs::read(head_blob(&m, "old.jsonl")).unwrap();
        grow(&f, b"later\n");
        m.flush("dev");
        assert_eq!((nchunks(&m), fs::read(head_blob(&m, "old.jsonl")).unwrap()), (1, head), "from the next append on: a chunk, the blob untouched");
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), b"early\nlater\n");
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn deleting_a_chunked_transcript_needs_two_looks_and_takes_every_chunk() {
        let m = mirror("chunkdel");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let f = chunked(&m, "s1.jsonl", &[b"one\n", b"two\n", b"three\n"]);
        chunked(&m, "keep.jsonl", &[b"a\n", b"b\n"]);
        assert_eq!(nchunks(&m), 3);
        fs::remove_file(&f).unwrap();
        m.flush("dev");
        assert_eq!((nchunks(&m), head_blob(&m, "s1.jsonl").exists()), (3, true), "the first look only notes it");
        m.flush("dev");
        assert_eq!((nchunks(&m), head_blob(&m, "s1.jsonl").exists()), (1, false));
        let j = m.read_journal("dev", &derive(&RAW).0).unwrap();
        assert_eq!((j.len(), j[0].2.as_str()), (1, sync::sha256_hex(b"one\ntwo\nthree\n").as_str()), "recorded with the hash of the whole content");
        restart(&m);
        assert!(!f.exists());
        // a crash between the record and the removal: completed at the next unlock, chunks included
        let g = chunked(&m, "g.jsonl", &[b"x\n", b"y\n"]);
        m.journal("dev", &derive(&RAW).0, "sessions", "g.jsonl", &sync::sha256_hex(b"x\ny\n")).unwrap();
        fs::remove_file(&g).unwrap();
        m.open.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert!(!g.exists() && !head_blob(&m, "g.jsonl").exists());
        assert_eq!(nchunks(&m), 1, "only the other file's");
        // chunks left by a removal that stopped after the blob went: cleared at the unlock
        fs::write(&g, b"p\n").unwrap();
        m.flush("dev");
        grow(&g, b"q\n");
        m.flush("dev");
        fs::remove_file(head_blob(&m, "g.jsonl")).unwrap();
        m.open.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!(nchunks(&m), 1);
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_chunked_subagent_transcript_is_archived_whole_and_restored() {
        let m = mirror("chunkarchive");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let line = |ts: &str| format!("{{\"type\":\"user\",\"timestamp\":\"{ts}\"}}\n");
        let (a, b) = (line("2026-12-09T08:00:00.000Z"), line("2026-12-09T09:00:00.000Z"));
        let f = chunked(&m, "c1/subagents/agent-x.jsonl", &[a.as_bytes(), b.as_bytes()]);
        assert_eq!(nchunks(&m), 1);
        backdate(&f);
        assert_eq!(m.archive_finished("dev", parse_ts("2026-12-09T10:30:00Z").unwrap()), 1);
        assert!(!f.exists() && !head_blob(&m, "c1/subagents/agent-x.jsonl").exists());
        assert_eq!(nchunks(&m), 0, "the chunks left RAM's sealed copy with it");
        assert_eq!(names_in(&m.store("dev").join("archive")).len(), 1);
        restart(&m);
        assert!(!f.exists());
        assert_eq!(m.restore("dev", "c1").unwrap(), 1);
        assert_eq!(fs::read(&f).unwrap(), [a.as_bytes(), b.as_bytes()].concat());
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn a_transcript_past_the_old_size_limit_keeps_being_sealed() {
        let m = mirror("big");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let f = sess(&m).join("big.jsonl");
        let big: Vec<u8> = (0..(MAX_FILE + (3 << 20))).map(|i| (i % 251) as u8).collect();
        fs::write(&f, &big).unwrap();
        m.flush("dev");
        assert_eq!(nchunks(&m), 0, "the first blob takes what the limit allows");
        m.flush("dev");
        assert_eq!(nchunks(&m), 1, "the rest follows");
        assert_eq!(sealed_hash(&m, "big.jsonl"), sync::sha256_hex(&big));
        grow(&f, b"more\n");
        m.flush("dev");
        assert_eq!(nchunks(&m), 2);
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), [&big[..], b"more\n"].concat());
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn many_small_appends_are_merged_and_the_count_stays_bounded() {
        let m = mirror("merge");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let f = sess(&m).join("s1.jsonl");
        let mut want = b"head\n".to_vec();
        fs::write(&f, &want).unwrap();
        m.flush("dev");
        let mut most = 0;
        for i in 0..100 {
            let line = format!("line {i}\n");
            grow(&f, line.as_bytes());
            want.extend(line.as_bytes());
            m.flush("dev");
            most = most.max(nchunks(&m));
        }
        assert_eq!(most, MAX_CHUNKS, "never more than the limit while they are small");
        assert!(nchunks(&m) < MAX_CHUNKS);
        assert_eq!(sealed_hash(&m, "s1.jsonl"), sync::sha256_hex(&want));
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), want);
        assert!(m.damaged("dev").is_empty());
        // a crash during a merge: the merged chunk is there, the ones it replaced are not all removed yet
        let saved: Vec<(PathBuf, Vec<u8>)> = fs::read_dir(m.store("dev").join(CHUNKS)).unwrap().flatten().map(|e| (e.path(), fs::read(e.path()).unwrap())).collect();
        let before = nchunks(&m);
        while nchunks(&m) >= before { grow(&f, b"z\n"); want.extend(b"z\n"); m.flush("dev"); }
        let after = nchunks(&m);
        for (p, b) in saved { if !p.exists() { fs::write(p, b).unwrap(); } }
        assert!(nchunks(&m) > after, "some of the replaced chunks are back");
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), want);
        assert!(m.damaged("dev").is_empty(), "leftovers inside the chain are not damage");
        assert_eq!(nchunks(&m), after, "and they are cleared");
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn small_appends_leave_a_big_chunk_as_it_is() {
        let m = mirror("bigchunk");
        m.unlock("dev", &hex(&RAW)).unwrap();
        let f = sess(&m).join("s1.jsonl");
        let mut want = b"head\n".to_vec();
        fs::write(&f, &want).unwrap();
        m.flush("dev");
        // sealed again it would differ: every seal has its own nonce
        let big = |m: &Mirror| fs::read_dir(m.store("dev").join(CHUNKS)).unwrap().flatten().map(|e| fs::read(e.path()).unwrap()).max_by_key(Vec::len).unwrap();
        let mut grown = |add: &[u8]| { grow(&f, add); want.extend(add); m.flush("dev"); };
        grown(&b"0123456789abcde\n".repeat(1 << 16));
        let sealed = big(&m);
        for i in 0..200 { grown(format!("line {i}\n").as_bytes()); assert!(nchunks(&m) <= MAX_CHUNKS + 1); }
        assert!(big(&m) == sealed);
        assert_eq!(sealed_hash(&m, "s1.jsonl"), sync::sha256_hex(&want));
        restart(&m);
        assert_eq!(fs::read(&f).unwrap(), want);
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn the_manifest_revision_goes_up_with_every_change_and_never_says_unchanged_when_it_changed() {
        let m = mirror("rev");
        m.unlock("dev", &hex(&RAW)).unwrap();
        m.put("dev", "vault", "a.md", b"one", 0, None).unwrap();
        let rev = |m: &Mirror, seen: Option<&str>| { let l = m.manifest_rev("dev", "vault", seen).unwrap(); (l.manifest, l.rev) };
        let (full, r0) = rev(&m, None);
        assert_eq!(full.unwrap().len(), 1);
        let (none, again) = rev(&m, Some(&r0));
        assert!(none.is_none() && again == r0, "nothing changed: unchanged, the same revision");
        assert!(rev(&m, Some("not a revision")).0.is_some() && rev(&m, Some("")).0.is_some());
        // an agent writes (no flush yet): seen at once
        fs::write(m.work_of("dev").join("vault/b.md"), b"agent").unwrap();
        let (full, r1) = rev(&m, Some(&r0));
        assert!(full.unwrap().contains_key("b.md") && r1 != r0);
        // the flush seals it: the manifest is the same, so is the revision
        m.flush("dev");
        assert_eq!(rev(&m, Some(&r1)).0, None);
        // an agent edits, then deletes
        fs::write(m.work_of("dev").join("vault/b.md"), b"agent, again").unwrap();
        let (full, r2) = rev(&m, Some(&r1));
        assert!(full.is_some() && r2 != r1);
        fs::remove_file(m.work_of("dev").join("vault/b.md")).unwrap();
        let (full, r3) = rev(&m, Some(&r2));
        assert!(full.unwrap().len() == 1 && r3 != r2);
        // a write from the app, and one that changes nothing the scan could see, and a delete from the app
        m.put("dev", "vault", "c.md", b"app", 5, None).unwrap();
        let (full, r4) = rev(&m, Some(&r3));
        assert!(full.is_some() && r4 != r3);
        m.put("dev", "vault", "c.md", b"app", 5, None).unwrap();
        let r5 = rev(&m, Some(&r4));
        assert!(r5.0.is_some() && r5.1 != r4, "a write always counts");
        m.delete("dev", "vault", "c.md", &sync::sha256_hex(b"app")).unwrap();
        let r6 = rev(&m, Some(&r5.1));
        assert!(r6.0.is_some() && r6.1 != r5.1);
        // each root has its own
        assert_eq!(m.manifest_rev("dev", "memory", Some(&r6.1)).unwrap().manifest.map(|m| m.len()), Some(0), "another root's revision is not this one's");
        // a restart: the same files, a revision that was never given out
        m.open.lock().unwrap().clear();
        m.unlock("dev", &hex(&RAW)).unwrap();
        let (full, r7) = rev(&m, Some(&r6.1));
        assert!(full.is_some() && r7 != r6.1, "the next round after a restart is a full one");
        // and a manifest that is the same by content as before the restart is still not the old revision
        assert_ne!(r7, r0);
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    /// Two spellings of one name are one file on a Mac's disk (two on Linux and Windows): only the content written last comes back,
    /// under the name the app wrote, and nothing is removed where they are two files.
    #[test]
    fn two_sealed_spellings_of_one_file_keep_the_newest_content() {
        let (composed, split) = ("n/caf\u{E9}.md", "n/cafe\u{301}.md");
        for newest in [composed, split] {
            let m = mirror(&format!("spelling-{}", newest.len()));
            m.unlock("dev", &hex(&RAW)).unwrap();
            m.put("dev", "vault", "other.md", b"other", 0, None).unwrap();
            let (key, names) = derive(&RAW);
            let dir = m.store("dev").join("vault");
            for (rel, data, age) in [(composed, &b"composed"[..], 0), (split, b"split", 0), (if newest == composed { split } else { composed }, b"old", 100)] {
                let p = dir.join(blob_name(&names, "vault", rel));
                sync::write_atomic(&p, &seal(&key, b"vault", &pack(rel, data)).unwrap(), Some(crate::now() as i64 - age)).unwrap();
            }
            m.open.lock().unwrap().clear();
            fs::remove_dir_all(m.work_of("dev")).unwrap();
            fs::create_dir_all(m.work_of("dev")).unwrap();
            fs::write(m.work_of("dev").join("\u{E9}"), "").unwrap();
            let one = same_file(&m.work_of("dev").join("\u{E9}"), &m.work_of("dev").join("e\u{301}"));
            m.unlock("dev", &hex(&RAW)).unwrap();
            let want = if newest == composed { "composed" } else { "split" };
            assert_eq!(fs::read_to_string(m.work_of("dev").join("vault").join(newest)).unwrap(), want);
            for at in [10, 20, 30] { m.flush_at("dev", at); }
            let all: Vec<String> = m.manifest("dev", "vault").unwrap().into_keys().collect();
            if one {
                assert_eq!(all, vec![composed.to_string(), "other.md".into()], "one file, by the name the app wrote");
                assert_eq!(names_in(&dir).len(), 2);
            } else { assert_eq!((all.len(), names_in(&dir).len()), (3, 3), "two files there, both stay"); }
            // once more from the store alone
            m.open.lock().unwrap().clear();
            fs::remove_dir_all(m.work_of("dev")).unwrap();
            m.unlock("dev", &hex(&RAW)).unwrap();
            assert_eq!(fs::read_to_string(m.work_of("dev").join("vault").join(newest)).unwrap(), want);
            fs::remove_dir_all(m.data.parent().unwrap()).ok();
        }
    }
    /// The rounds between two full ones: a conversation is sealed, the vault waits, and a working copy that lost its
    /// marker in between is restored, never read as deletes.
    #[test]
    fn a_light_round_seals_the_conversations_and_still_minds_the_marker() {
        let m = mirror("light");
        m.unlock("dev", &hex(&RAW)).unwrap();
        m.put("dev", "vault", "gone.md", b"kept", 0, None).unwrap();
        let (vault, sessions) = (m.work_of("dev").join("vault"), m.work_of("dev").join("sessions"));
        fs::create_dir_all(&sessions).unwrap();
        fs::write(vault.join("new.md"), b"note").unwrap();
        fs::write(sessions.join("s.jsonl"), b"{}\n").unwrap();
        let sealed = |root: &str, rel: &str| m.open.lock().unwrap()["dev"].sealed.get(root).is_some_and(|s| s.contains_key(rel));
        m.flush_roots("dev", 10, &[CHUNKED]);
        assert_eq!((sealed("sessions", "s.jsonl"), sealed("vault", "new.md")), (true, false));
        m.flush_at("dev", 11);
        assert!(sealed("vault", "new.md"));
        // a delete seen once, then the marker gone: that look no longer counts
        fs::remove_file(vault.join("gone.md")).unwrap();
        m.flush_at("dev", 12);
        fs::remove_file(m.work_of("dev").join(MARKER)).unwrap();
        m.flush_roots("dev", 13, &[CHUNKED]);
        assert_eq!(fs::read(vault.join("gone.md")).unwrap(), b"kept");
        // seen twice, light rounds in between: deleted
        fs::remove_file(vault.join("gone.md")).unwrap();
        m.flush_at("dev", 14);
        m.flush_roots("dev", 15, &[CHUNKED]);
        assert!(sealed("vault", "gone.md"));
        m.flush_at("dev", 16);
        assert!(!sealed("vault", "gone.md"));
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }
    /// An agent's rename that only changes the case: the old name does not stay sealed and come back after a restart.
    #[test]
    fn a_rename_that_only_changes_the_case_is_sealed_once() {
        let m = mirror("case");
        m.unlock("dev", &hex(&RAW)).unwrap();
        m.put("dev", "vault", "Plan.md", b"old", 0, None).unwrap();
        let dir = m.work_of("dev").join("vault");
        fs::rename(dir.join("Plan.md"), dir.join("plan.md")).unwrap();
        fs::write(dir.join("plan.md"), b"newer").unwrap();
        for at in [10, 20] { m.flush_at("dev", at); }
        assert_eq!(names_in(&m.store("dev").join("vault")).len(), 1);
        m.open.lock().unwrap().clear();
        fs::remove_dir_all(m.work_of("dev")).unwrap();
        m.unlock("dev", &hex(&RAW)).unwrap();
        assert_eq!((names_in(&dir), fs::read(dir.join("plan.md")).unwrap()), (vec!["plan.md".to_string()], b"newer".to_vec()));
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }
    /// What the app would take for a delete says why it is not there: a file over the limit, a blob that does not open.
    #[test]
    fn a_file_missing_for_another_reason_than_a_delete_is_reported() {
        let m = mirror("missing");
        m.unlock("dev", &hex(&RAW)).unwrap();
        for f in ["a.md", "b.md"] { m.put("dev", "vault", f, f.as_bytes(), 0, None).unwrap(); }
        let before = m.manifest_rev("dev", "vault", None).unwrap();
        assert_eq!((before.skipped.len(), before.unreadable), (0, 0));
        fs::File::create(m.work_of("dev").join("vault/a.md")).unwrap().set_len(Filter::for_root("vault").max_size + 1).unwrap();
        let l = m.manifest_rev("dev", "vault", Some(&before.rev)).unwrap();
        assert_eq!((l.manifest.unwrap().into_keys().collect::<Vec<_>>(), &l.skipped), (vec!["b.md".to_string()], &vec!["a.md".to_string()]));
        let l = m.manifest_rev("dev", "vault", Some(&l.rev)).unwrap();
        assert!(l.manifest.is_none() && l.skipped == ["a.md"], "said with every answer");
        // a restart with a blob that rotted: counted until the file is sealed again
        let blob = m.store("dev").join("vault").join(blob_name(&derive(&RAW).1, "vault", "b.md"));
        m.open.lock().unwrap().clear();
        fs::remove_dir_all(m.work_of("dev")).unwrap();
        fs::write(&blob, b"rotten").unwrap();
        m.unlock("dev", &hex(&RAW)).unwrap();
        let l = m.manifest_rev("dev", "vault", None).unwrap();
        assert_eq!((l.unreadable, l.manifest.unwrap().contains_key("b.md"), blob.exists()), (1, false, true));
        m.put("dev", "vault", "b.md", b"b.md", 0, Some("")).unwrap();
        assert_eq!(m.manifest_rev("dev", "vault", None).unwrap().unreadable, 0);
        // the working copy is gone and not restored yet: no manifest at all, never an empty one
        fs::remove_dir_all(m.work_of("dev")).unwrap();
        assert!(m.manifest_rev("dev", "vault", None).is_err());
        fs::remove_dir_all(m.data.parent().unwrap()).ok();
    }

    #[test]
    fn timestamps_parse() {
        assert_eq!(parse_ts("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_ts("2026-12-09T06:20:08.999Z"), Some(1796797208));
        assert_eq!(parse_ts("2024-02-29T00:00:00Z"), Some(1709164800));
        assert_eq!(parse_ts("garbage"), None);
    }
}
