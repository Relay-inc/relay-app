// Folder sync between the laptop and a relay-server, so an agent on the work machine reads and writes a mirror of the
// vault while the laptop is closed. The laptop coordinates every round: it keeps the base (the manifest both sides
// agreed on after the last round), scans its own side, fetches the remote manifest, plans and executes against a
// `Remote`. The server only scans (the same Walker) and answers get, put and delete.
//
// Plans compare hashes only, never mtimes: two machines' clocks and an mtime-preserving copy both lie. Every write that
// could lose data checks first that what it replaces is still what the plan saw, on both sides, so an edit made during
// a round is kept and picked up by the next one. What a round may destroy here is braked further (`Guard`).

use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// One file: path relative to the root with '/' separators (as found, no leading '/'), size, mtime (unix seconds), lowercase hex sha256.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry { pub path: String, pub size: u64, pub mtime: i64, pub hash: String }
pub type Manifest = BTreeMap<String, Entry>;

// write_atomic's temp files: never scanned, never synced
pub const TMP: &str = ".relay-sync-";
const NS: i64 = 1_000_000_000;

/// What to skip: directory or file names matched anywhere (e.g. ".obsidian", ".git", ".trash", ".relay", "node_modules"),
/// path prefixes relative to the root (e.g. "Communication/transcripts"), and a size limit (bigger files are skipped and
/// listed, 0 = none). Under a `guarded` folder only what lies under one of `only` goes. `no_links`: a symlink is neither
/// followed nor written through, so a round stays inside the root. Names and prefixes match as APFS does, case-folded.
#[derive(Clone, Debug, Default)]
pub struct Filter { pub names: Vec<String>, pub prefixes: Vec<String>, pub max_size: u64, pub guarded: Vec<String>, pub only: Vec<String>, pub no_links: bool }
impl Filter {
    pub fn vault_default() -> Filter {
        Filter { names: [".obsidian", ".git", ".trash", ".relay", "node_modules", ".DS_Store", ".stversions", ".stfolder"].map(String::from).to_vec(), max_size: 20 << 20, ..Default::default() }
    }
    /// What a root of a mirror leaves out, for the app and the server alike: the vault's filter, a plugin or context
    /// folder without its `node_modules` and git checkouts, and the server's own transcripts untouched.
    pub fn for_root(root: &str) -> Filter {
        match root {
            "vault" => Filter::vault_default(),
            "sessions" => Filter::default(),
            _ => Filter { names: vec![".git".into(), "node_modules".into(), ".DS_Store".into()], max_size: 20 << 20, ..Default::default() },
        }
    }
    /// Every segment is checked, not only the last, so a server can judge a single incoming path the same way a walk does.
    /// Without regard to case: on a Mac's disk `.Git` or `System/Settings.json` from the other side is the very file
    /// a name here keeps out.
    pub fn skips(&self, rel: &str, is_dir: bool) -> bool { self.folded().skips_folded(&fold(rel), is_dir) }
    /// This filter with its names and paths folded (and the paths without a trailing '/'): once per scan or round, not
    /// for every segment of every path.
    fn folded(&self) -> Filter {
        let paths = |v: &[String]| v.iter().map(|p| fold(p.trim_end_matches('/'))).collect();
        Filter { names: self.names.iter().map(|n| fold(n)).collect(), prefixes: paths(&self.prefixes), guarded: paths(&self.guarded), only: paths(&self.only), ..self.clone() }
    }
    /// `skips` for a folded filter and a folded path.
    fn skips_folded(&self, rel: &str, is_dir: bool) -> bool {
        let under = |p: &str, r: &str| r == p || r.strip_prefix(p).is_some_and(|x| x.starts_with('/'));
        rel.split('/').any(|s| self.names.iter().any(|n| n == s))
            || self.prefixes.iter().any(|p| under(p, rel))
            // a folder above an allowed one is walked, to reach it
            || (self.guarded.iter().any(|g| under(g, rel)) && !self.only.iter().any(|o| under(o, rel) || (is_dir && under(rel, o))))
            || (!is_dir && rel.rsplit('/').next().is_some_and(|n| n.starts_with(TMP)))
    }
}
/// A name as APFS compares it, exact for ASCII names: lowercase (any letter), plus every character whose Unicode full case folding is
/// ASCII (ſ, the Kelvin sign, ß and ẞ, the ff/fi/fl/ffi/ffl/st ligatures) or that NFD turns into ASCII, so
/// `Syﬆem/Settings.json` still is `System/settings.json`. The format characters HFS+ ignores in a name (zero-width
/// joiners, bidi marks, BOM) are dropped, so they cannot slip a guarded name past on a Mac OS Extended disk. Others stay non-ASCII, which no ASCII name can equal; a
/// non-ASCII name is not matched as APFS would, so callers guard only ASCII ones.
pub fn fold(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    // most names, and every name of the working copy is folded each round
    if s.is_ascii() { return s.to_ascii_lowercase(); }
    // canonical decomposition first: `Caf\u{E9}` and `Cafe\u{301}` are one name on APFS and HFS+
    s.nfd().map(|c| match c {
        '\u{17F}' => "s", '\u{212A}' => "k", '\u{DF}' | '\u{1E9E}' => "ss", '\u{FB00}' => "ff", '\u{FB01}' => "fi", '\u{FB02}' => "fl",
        '\u{FB03}' => "ffi", '\u{FB04}' => "ffl", '\u{FB05}' | '\u{FB06}' => "st",
        // NFD singletons APFS also takes for the ASCII character
        '\u{37E}' => ";", '\u{1FEF}' => "`",
        // HFS+ resolves a name without these, so `.g\u{200C}it` is `.git` there
        '\u{200C}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{206A}'..='\u{206F}' | '\u{FEFF}' => "",
        c => return c.to_lowercase().to_string(),
    }.to_string()).collect()
}

/// A name as HFS+ hands it back: canonically decomposed.
pub fn decomposed(s: &str) -> String { unicode_normalization::UnicodeNormalization::nfd(s).collect() }

/// Scans a root, rehashing only files whose (size, mtime) changed since the last scan.
#[derive(Default)]
pub struct Walker {
    // path -> (size, mtime in ns, hash): nanoseconds, so an edit within the same second that keeps the size is still seen
    cache: HashMap<String, (u64, i64, String)>,
    /// Files read and hashed so far: what the cache saves is observable.
    pub hashed: u64,
    /// Of the files that only grow (`Walker::growing`): the hash so far of each, and what the last scan saw grow.
    grown: Option<HashMap<String, Running>>,
    grew: HashMap<String, Grew>,
    /// Bytes of them read so far.
    pub read: u64,
}
/// A file's hash up to `len`, to go on with once it grew. It is taken to have only grown while it is the same file and
/// its bytes before `len` still end in `tail`; `trusted`: since when that was not checked by reading it all.
struct Running { ctx: Context, len: u64, ino: u64, tail: Vec<u8>, trusted: Option<Instant> }
/// What a file that grew was before: its length, the hash of that much of it, and that hash to go on with.
#[derive(Clone)]
pub struct Grew { pub len: u64, pub hash: String, pub ctx: Context }
/// A file that grew is read whole again this long after its last whole read: a change before its end is seen by then.
const PROVE: Duration = Duration::from_secs(300);
const TAIL: usize = 512;
#[cfg(unix)]
fn inode(m: &fs::Metadata) -> u64 { std::os::unix::fs::MetadataExt::ino(m) }
#[cfg(not(unix))]
fn inode(_: &fs::Metadata) -> u64 { 0 }
struct Out { m: Manifest, skipped: Vec<String>, cache: HashMap<String, (u64, i64, String)> }
impl Walker {
    /// For a folder of files that are only written at their end (transcripts): of one that grew only what is new is
    /// read, and none is held in memory whole.
    pub fn growing() -> Walker { Walker { grown: Some(HashMap::new()), ..Default::default() } }
    /// How `rel` grew in the last scan, when it did.
    pub fn grew(&self, rel: &str) -> Option<&Grew> { self.grew.get(rel) }
    /// The hash of the first `size` bytes of a file that only grows, read from where its last hash ended or, when that
    /// may not hold, from the start; and how many bytes there were.
    fn hash_on(&mut self, rel: &str, path: &Path, size: u64) -> io::Result<(u64, String)> {
        let mut f = File::open(path)?;
        let ino = inode(&f.metadata()?);
        let last = self.grown.as_mut().unwrap().remove(rel).filter(|r| r.len <= size);
        let mut on = last.as_ref().is_some_and(|r| r.ino == ino && r.len < size && r.trusted.is_none_or(|t| t.elapsed() < PROVE));
        if let (true, Some(r)) = (on, &last) {
            let mut b = vec![0u8; r.tail.len()];
            f.seek(SeekFrom::Start(r.len - r.tail.len() as u64))?;
            on = f.read_exact(&mut b).is_ok() && b == r.tail;
        }
        let (mut ctx, mut at, mut tail, trusted) = match &last {
            Some(r) if on => (r.ctx.clone(), r.len, r.tail.clone(), r.trusted.or(Some(Instant::now()))),
            _ => { f.seek(SeekFrom::Start(0))?; (Context::new(&SHA256), 0, vec![], None) }
        };
        let was = last.map_or(0, |r| r.len);
        let mut buf = vec![0u8; 1 << 20];
        loop {
            if at == was && at > 0 && at < size { self.grew.insert(rel.into(), Grew { len: at, hash: hex(&ctx), ctx: ctx.clone() }); }
            // stops where the last hash ended, to know the hash of what was there before
            let to = if at < was { was } else { size };
            let k = f.read(&mut buf[..(to - at).min(1 << 20) as usize])?;
            if k == 0 { break; }
            ctx.update(&buf[..k]);
            (at, self.read) = (at + k as u64, self.read + k as u64);
            tail.extend_from_slice(&buf[k.saturating_sub(TAIL)..k]);
            tail.drain(..tail.len().saturating_sub(TAIL));
        }
        let hash = hex(&ctx);
        self.grown.as_mut().unwrap().insert(rel.into(), Running { ctx, len: at, ino, tail, trusted });
        Ok((at, hash))
    }
    /// The manifest of `root` (missing root = empty manifest), plus the paths skipped for size or for a name that cannot
    /// travel (not UTF-8, a backslash). A symlinked directory is followed (a vault may link .claude to System), except one
    /// that points back at a directory being walked; a symlinked file is read as a file. Any read error other than a
    /// vanished file fails the whole scan: a silently missing folder would look deleted and be deleted on the other side.
    pub fn scan(&mut self, root: &Path, filter: &Filter) -> io::Result<(Manifest, Vec<String>)> {
        let top = match fs::canonicalize(root) {
            Ok(p) => p,
            Err(e) if e.kind() == ErrorKind::NotFound => { self.cache.clear(); return Ok(Default::default()); }
            Err(e) => return Err(e),
        };
        self.grew.clear();
        let mut out = Out { m: Manifest::new(), skipped: vec![], cache: HashMap::new() };
        self.walk(root, "", &filter.folded(), &mut vec![top], &mut out)?;
        self.cache = out.cache; // deleted files leave the cache
        if let Some(g) = &mut self.grown { g.retain(|p, _| self.cache.contains_key(p)); }
        Ok((out.m, out.skipped))
    }
    // f: folded; stack: the canonical paths of the directories being walked, to catch a link back up
    fn walk(&mut self, dir: &Path, prefix: &str, f: &Filter, stack: &mut Vec<PathBuf>, out: &mut Out) -> io::Result<()> {
        for ent in fs::read_dir(dir)? {
            let ent = ent?;
            let path = ent.path();
            let Some(name) = ent.file_name().to_str().map(str::to_owned) else { out.skipped.push(format!("{prefix}{}", ent.file_name().to_string_lossy())); continue };
            let rel = format!("{prefix}{name}");
            let link = ent.file_type()?.is_symlink();
            if link && f.no_links { continue; }
            let meta = match fs::metadata(&path) {
                Ok(m) => m,
                Err(_) if link => continue, // dangling or looping link: nothing to sync
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            if meta.is_dir() {
                if f.skips_folded(&fold(&rel), true) { continue; }
                let canon = if link { fs::canonicalize(&path)? } else { stack.last().unwrap().join(&name) };
                if stack.contains(&canon) { continue; } // following it would never end
                stack.push(canon);
                self.walk(&path, &format!("{rel}/"), f, stack, out)?;
                stack.pop();
            } else if meta.is_file() {
                if f.skips_folded(&fold(&rel), false) { continue; }
                if !safe_rel(&rel) || (f.max_size > 0 && meta.len() > f.max_size) { out.skipped.push(rel); continue; }
                let (mut size, mt) = (meta.len(), nanos(meta.modified()?));
                let due = self.grown.as_ref().and_then(|g| g.get(&rel)?.trusted).is_some_and(|t| t.elapsed() >= PROVE);
                let hash = match self.cache.get(&rel) {
                    Some((s, t, h)) if *s == size && *t == mt && !due => h.clone(),
                    _ if self.grown.is_some() => match self.hash_on(&rel, &path, size) {
                        Ok((n, h)) => { self.hashed += 1; size = n; h }
                        Err(e) if e.kind() == ErrorKind::NotFound => continue,
                        Err(e) => return Err(e),
                    },
                    _ => match fs::read(&path) {
                        Ok(d) => { self.hashed += 1; sha256_hex(&d) }
                        Err(e) if e.kind() == ErrorKind::NotFound => continue,
                        Err(e) => return Err(e),
                    },
                };
                out.cache.insert(rel.clone(), (size, mt, hash.clone()));
                out.m.insert(rel.clone(), Entry { path: rel, size, mtime: mt.div_euclid(NS), hash });
            }
        }
        Ok(())
    }
    /// Tell the cache about a file just written with known content (avoids a rehash). Only exact when the file's mtime
    /// was set to `e.mtime` whole seconds, as write_atomic does when given one.
    pub fn note(&mut self, e: &Entry) { self.cache.insert(e.path.clone(), (e.size, e.mtime.saturating_mul(NS), e.hash.clone())); }
}

fn nanos(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) { Ok(d) => d.as_nanos() as i64, Err(e) => -(e.duration().as_nanos() as i64) }
}
fn time(secs: i64) -> SystemTime {
    if secs >= 0 { UNIX_EPOCH + Duration::from_secs(secs as u64) } else { UNIX_EPOCH - Duration::from_secs(secs.unsigned_abs()) }
}
fn now() -> i64 { nanos(SystemTime::now()).div_euclid(NS) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// the remote becomes an exact copy of the local side; remote changes are overwritten
    Replica,
    /// both sides may change; a file changed on both with different content keeps both
    TwoWay,
    /// only the remote changes (a reader of a shared vault): its changes come, nothing goes, a change here stays here
    /// (`Keep`), a file deleted here comes back
    Pull,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Push(String), Pull(String), DeleteRemote(String), DeleteLocal(String),
    /// both changed differently: keep local at `path`, save the remote version locally as `copy`, push both
    Conflict { path: String, copy: String },
    /// Pull: changed here, left as it is and not sent (`Report::unsent`)
    Keep(String),
    /// both changed a line-mergeable file (an index like MEMORY.md): union of the lines, written to both sides
    Merge(String),
}
fn target(a: &Action) -> &str {
    match a { Action::Push(p) | Action::Pull(p) | Action::DeleteRemote(p) | Action::DeleteLocal(p) | Action::Merge(p) | Action::Keep(p) | Action::Conflict { path: p, .. } => p }
}

/// Pure planning, by hash only. TwoWay: a change on one side goes to the other (a delete included), a delete against a
/// modification keeps the modification, a change on both is a Merge when `mergeable(path)` and a Conflict otherwise.
/// Replica: push what differs, delete on the remote what the local side lacks. Pull: what is unchanged here takes the
/// remote side, a file deleted here is pulled back, any other change here is kept and not sent. In both modes paths that are one file on
/// a Mac's disk (`fold`, as the filter compares: `a.md` and `A.md`, `first.md` and `ﬁrst.md`) are skipped and returned:
/// either would clobber the other.
pub fn plan(mode: Mode, base: &Manifest, local: &Manifest, remote: &Manifest, copy_name: &dyn Fn(&str) -> String, mergeable: &dyn Fn(&str) -> bool) -> (Vec<Action>, Vec<String>) {
    let mut folded: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for p in local.keys().chain(remote.keys()) { folded.entry(fold(p)).or_default().insert(p); }
    let clash: BTreeSet<&str> = folded.into_values().filter(|s| s.len() > 1).flatten().collect();
    let paths: BTreeSet<&String> = base.keys().chain(local.keys()).chain(remote.keys()).collect();
    let mut acts = vec![];
    for p in paths {
        if clash.contains(p.as_str()) { continue; }
        let [b, l, r] = [base, local, remote].map(|m| m.get(p).map(|e| e.hash.as_str()));
        if l == r { continue; }
        let p = p.clone();
        acts.push(match mode {
            Mode::Replica => if l.is_some() { Action::Push(p) } else { Action::DeleteRemote(p) },
            Mode::TwoWay => match (l != b, r != b) {
                (true, false) => if l.is_some() { Action::Push(p) } else { Action::DeleteRemote(p) },
                (false, true) => if r.is_some() { Action::Pull(p) } else { Action::DeleteLocal(p) },
                // both changed (both unchanged would mean l == r)
                _ => match (l, r) {
                    (None, _) => Action::Pull(p),
                    (_, None) => Action::Push(p),
                    _ if mergeable(&p) => Action::Merge(p),
                    _ => Action::Conflict { copy: copy_name(&p), path: p },
                },
            },
            Mode::Pull => match (l == b || l.is_none(), r.is_some()) {
                (true, true) => Action::Pull(p),
                (true, false) => Action::DeleteLocal(p),
                _ => Action::Keep(p),
            },
        });
    }
    (acts, clash.into_iter().map(String::from).collect())
}

/// "Notes/A.md","LServer","2026-10-02 1530" -> "Notes/A (conflict LServer 2026-10-02 1530).md". A dotfile or a name
/// without a dot gets the tag at the end, so the copy keeps its kind. No machine (a workspace without history):
/// "Notes/A (conflict 2026-10-02 1530).md".
pub fn conflict_copy(path: &str, machine: &str, stamp: &str) -> String {
    let (dir, name) = match path.rfind('/') { Some(i) => path.split_at(i + 1), None => ("", path) };
    let (stem, ext) = match name.rfind('.') { Some(i) if i > 0 => name.split_at(i), _ => (name, "") };
    let tag = if machine.is_empty() { stamp.to_string() } else { format!("{machine} {stamp}") };
    format!("{dir}{stem} (conflict {tag}){ext}")
}

/// Line union for an index: the local lines in their order, then the remote lines the local side lacks, in their order,
/// each once; a trailing newline when either side had one. A line removed on one side comes back from the other: an
/// index grows, its owner prunes it.
pub fn merge_lines(local: &str, remote: &str) -> String {
    let mut seen: HashSet<&str> = local.lines().collect();
    let mut out: Vec<&str> = local.lines().collect();
    out.extend(remote.lines().filter(|l| seen.insert(l)));
    let mut s = out.join("\n");
    if !out.is_empty() && (local.ends_with('\n') || remote.ends_with('\n')) { s.push('\n'); }
    s
}

/// The store generation the base file `base` was made with (`Remote::restored`), kept beside it; "" when none was named.
pub fn generation(base: &Path) -> String { fs::read_to_string(base.with_extension("gen")).unwrap_or_default() }
/// Kept once the base of a round that took the store for restored is saved: the other way round, a crash in between
/// would leave the old base trusted.
pub fn keep_generation(base: &Path, gen: &str) -> io::Result<()> { write_atomic(&base.with_extension("gen"), gen.as_bytes(), None) }

pub trait Remote {
    fn manifest(&self) -> Result<Manifest, String>;
    /// The manifest, or None when the remote says it has not changed since the last answer this round was started from.
    /// Only asked when nothing changed here either; a remote with no revisions always answers in full.
    fn manifest_unless_same(&self) -> Result<Option<Manifest>, String> { self.manifest().map(Some) }
    /// Of the last manifest: paths it leaves out though they are there (too big, a name that cannot travel): no deletes.
    fn left_out(&self) -> Vec<String> { vec![] }
    /// Of the last manifest: how many files the remote holds but cannot read, so it cannot say which. While there are
    /// any, a file it lacks may be one of them.
    fn unreadable(&self) -> usize { 0 }
    /// Whether the last manifest is of a store put back from a backup since the base was made: what is older or missing
    /// there is no change or delete of anybody's.
    fn restored(&self) -> bool { false }
    fn get(&self, path: &str) -> Result<Vec<u8>, String>;
    /// write only if the remote file still has `expect` ("" = it must not exist), else Err: an agent there wrote it
    /// after the manifest was taken, and the next round sees both changes
    fn put(&self, path: &str, data: &[u8], mtime: i64, expect: &str) -> Result<(), String>;
    /// delete only if the remote file still has `hash` (else Err: it changed meanwhile, the next round sees it)
    fn delete(&self, path: &str, hash: &str) -> Result<(), String>;
    /// Several files at once (path, content, mtime, expect), for a server one request instead of one per file. Per
    /// file: None when it was written, else why not. Err: none of them was.
    fn put_many(&self, files: &[(String, Vec<u8>, i64, String)]) -> Result<Vec<Option<String>>, String> {
        Ok(files.iter().map(|(p, d, m, x)| self.put(p, d, *m, x).err()).collect())
    }
}
/// A batch of pushes: at most this many files, and it closes once it holds this many bytes.
const BATCH_FILES: usize = 500;
const BATCH_BYTES: usize = 8 << 20;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Report {
    pub pushed: Vec<String>, pub pulled: Vec<String>, pub deleted_remote: Vec<String>, pub deleted_local: Vec<String>, pub merged: Vec<String>,
    /// the copy paths
    pub conflicts: Vec<String>,
    pub skipped: Vec<String>, pub errors: Vec<String>,
    /// files kept out because of their name, also in `skipped`, for the user to rename where they were made: a name
    /// Windows cannot hold (on Windows, `windows_name`), or one that is the same file as another on this disk (case)
    pub names: Vec<String>,
    /// deletes that wait for the user (`Guard`): these paths keep their base, so every round plans them again
    pub held: Vec<String>,
    /// Pull: changes here that were not sent (they keep their base, so every round finds them again)
    pub unsent: Vec<String>,
    /// the round took the remote for restored (`Remote::restored`) and the returned base is of the store as it is now
    pub restored: bool,
}

/// What a round may destroy on this side. More deletes than `max(5, a fifth of the base)` in one TwoWay round wait for
/// the user, both directions, unless `allow_deletes`: an agent's `rm -rf` or a checkout there would otherwise empty a
/// folder here (a Replica's remote is only a copy, nothing to brake). Before a file here is deleted, or a pull leaves at
/// most a fifth of it (of 200 bytes or more), `keep` gets the old content; when that fails the file stays.
/// `allowed`: deletes the user saw held and let through; they pass the brake, every other delete is still counted.
/// `moved`: (path, hash) of files the user moved away here on purpose (the Pages tab): only their delete on the other
/// side passes, and only while that side still has the content they had when moved.
pub struct Guard<'a> { pub allow_deletes: bool, pub allowed: &'a [String], pub moved: &'a [(String, String)], pub keep: &'a dyn Fn(&str, &[u8]) -> io::Result<()> }
fn delete_cap(base: &Manifest) -> usize { delete_cap_of(base.len()) }
/// The most deletes one round may make of `n` files: a fifth of them, but always 5 (a small folder is never stuck).
pub fn delete_cap_of(n: usize) -> usize { n.div_ceil(5).max(5) }
fn shrinks(old: &[u8], new: &[u8]) -> bool { old.len() >= 200 && new.len() * 5 <= old.len() }

/// One sync round: scan local, fetch the remote manifest, plan, execute, return the new base (every path both sides now
/// hold with the same hash; a path whose action failed or was skipped keeps its old base entry and is retried next
/// round). Per-action errors land in `report.errors` and the round goes on. Remote paths are filtered like local ones
/// and unsafe ones dropped. A round refuses to start when a side is empty while the base is not (a missing disk or a
/// wiped server, which would otherwise be mirrored as "delete everything"); a Replica only checks that its folder exists.
/// `progress(done, total)` follows the actions; (0, 0) while it scans and compares.
#[allow(clippy::too_many_arguments)] // the round's inputs, each one needed
pub fn run(mode: Mode, root: &Path, base: &Manifest, walker: &mut Walker, filter: &Filter, remote: &dyn Remote, copy_name: &dyn Fn(&str) -> String, mergeable: &dyn Fn(&str) -> bool, guard: &Guard, progress: &dyn Fn(usize, usize)) -> (Manifest, Report) {
    progress(0, 0);
    let mut rep = Report::default();
    let (mut local, mut skipped) = match walker.scan(root, filter) { Ok(x) => x, Err(e) => { rep.errors.push(format!("scan: {e}")); return (base.clone(), rep); } };
    // nothing here changed since the last round settled (every path as the base has it, or too big for a round) and the
    // remote may say the same: no plan
    let same_here = local.iter().all(|(p, e)| base.get(p).is_some_and(|b| b.hash == e.hash)) && base.keys().all(|p| local.contains_key(p) || skipped.contains(p));
    let fetched = if same_here { remote.manifest_unless_same() } else { remote.manifest().map(Some) };
    let fetched = match fetched { Ok(m) => m, Err(e) => { rep.errors.push(format!("remote manifest: {e}")); return (base.clone(), rep); } };
    let (mut rm, folded) = (Manifest::new(), filter.folded());
    for p in remote.left_out() { if !skipped.contains(&p) && !folded.skips_folded(&fold(&p), false) { skipped.push(p); } }
    rep.restored = remote.restored();
    let Some(all) = fetched else { rep.skipped = skipped; return (base.clone(), rep) };
    for (p, e) in all {
        // a name NTFS refuses would land as another file there (`a:b` a stream of `a`, `a.` as `a`, `CON` a device)
        if cfg!(windows) && safe_rel(&p) && !windows_name(&p) { rep.names.push(p.clone()); skipped.push(p); }
        else if !safe_rel(&p) || (filter.max_size > 0 && e.size > filter.max_size) { skipped.push(p); }
        else if !folded.skips_folded(&fold(&p), false) { rm.insert(p.clone(), Entry { path: p, ..e }); }
    }
    // with no_links, a path behind a link here stays as it is on both sides: not followed, and not read as deleted
    // either (a vault synced before no_links has such paths in its base, and the server would lose them)
    let linked: BTreeSet<String> = if filter.no_links { base.keys().chain(rm.keys()).filter(|p| through_link(root, p)).cloned().collect() } else { BTreeSet::new() };
    let had = base.keys().filter(|p| !linked.contains(*p)).count();
    // a Replica's folder is made by Relay: there and empty, the user switched the last plugin off
    let lost = local.is_empty() && !(mode == Mode::Replica && root.is_dir());
    if had > 0 && (lost || (mode != Mode::Replica && rm.is_empty() && !rep.restored)) {
        rep.restored = false;
        rep.errors.push(format!("{} side is empty while the last sync had {had} files: refusing to mirror that", if local.is_empty() { "local" } else { "remote" }));
        return (base.clone(), rep);
    }
    // a restored store went back in time: against the old base its old files would read as newer and its missing ones as
    // deleted. Without a base a file that differs keeps both, and one only one side has goes to the other.
    let none = Manifest::new();
    let base = if rep.restored { &none } else { base };
    // too big or unsyncable on either side: out of this round on both, or a file grown past the limit would read as deleted
    skipped.extend(linked);
    let hold: BTreeSet<String> = skipped.iter().cloned().collect();
    local.retain(|p, _| !hold.contains(p));
    rm.retain(|p, _| !hold.contains(p));
    let (mut acts, clashes) = plan(mode, base, &local, &rm, copy_name, mergeable);
    // a conflict an earlier round could not finish has its copy already: that one again, not one more every minute
    for a in &mut acts {
        let Action::Conflict { path, copy } = a else { continue };
        let Some((i, end)) = copy.rfind(" (conflict ").zip(copy.rfind(')')) else { continue };
        let (head, ext) = (&copy[..i + " (conflict ".len()], &copy[end..]);
        let old = local.range(head.to_string()..).take_while(|(p, _)| p.starts_with(head)).find(|(p, e)| p.ends_with(ext) && e.hash == rm[path.as_str()].hash).map(|(p, _)| p.clone());
        if let Some(old) = old { *copy = old; }
    }
    // a delete whose content arrives at another path in this same round is a move (a rename, Tidy structure), not a loss:
    // matched one to one (each arrival covers one delete of that content), and never for empty or blank content
    let hash_of = |m: &Manifest, p: &String| m.get(p).map(|e| e.hash.clone());
    let blank = |p: &String| fs::read(root.join(p)).map_or(true, |d| d.iter().all(|b| b.is_ascii_whitespace()));
    let mut arriving: HashMap<String, usize> = HashMap::new();
    for a in &acts {
        match a {
            Action::Pull(p) => if let Some(h) = hash_of(&rm, p) { *arriving.entry(h).or_default() += 1; },
            Action::Push(p) if !blank(p) => if let Some(h) = hash_of(&local, p) { *arriving.entry(h).or_default() += 1; },
            _ => {}
        }
    }
    let mut renamed: HashSet<String> = HashSet::new();
    for a in &acts {
        let (p, h) = match a {
            Action::DeleteLocal(p) if !blank(p) => (p, hash_of(&local, p)),
            Action::DeleteRemote(p) => (p, hash_of(&rm, p)),
            _ => continue,
        };
        if let Some(n) = h.and_then(|h| arriving.get_mut(&h)).filter(|n| **n > 0) { *n -= 1; renamed.insert(p.clone()); }
    }
    let moved = |p: &String| rm.get(p).is_some_and(|e| guard.moved.iter().any(|(m, h)| m == p && *h == e.hash));
    let braked = |a: &Action| match a {
        Action::DeleteRemote(p) if moved(p) => false,
        Action::DeleteLocal(p) | Action::DeleteRemote(p) if renamed.contains(p) => false,
        Action::DeleteLocal(p) | Action::DeleteRemote(p) => !guard.allowed.contains(p),
        _ => false,
    };
    // files there that cannot be read are missing from its manifest: what looks deleted there waits for the user
    let blind = if mode == Mode::Replica || guard.allow_deletes { 0 } else { remote.unreadable() };
    if blind > 0 {
        let n = rep.held.len();
        acts.retain(|a| { let wait = matches!(a, Action::DeleteLocal(_)) && braked(a); if wait { rep.held.push(target(a).into()); } !wait });
        if rep.held.len() > n { rep.errors.push(format!("{blind} files there are damaged and cannot be read: {} files missing there are kept here", rep.held.len() - n)); }
    }
    let deletes = acts.iter().filter(|a| braked(a)).count();
    if mode != Mode::Replica && !guard.allow_deletes && deletes > delete_cap(base) {
        acts.retain(|a| { if braked(a) { rep.held.push(target(a).into()); } !braked(a) });
    }
    let mut next = Manifest::new();
    for p in base.keys().chain(local.keys()).chain(rm.keys()) {
        let keep = match (local.get(p), rm.get(p)) {
            (Some(l), Some(r)) if l.hash == r.hash => Some(l),
            (None, None) if !hold.contains(p) => None,
            _ => base.get(p),
        };
        if let Some(e) = keep { next.insert(p.clone(), e.clone()); }
    }
    // the pushes in batches: a first round sends thousands of files, one request each would take minutes
    let pushes: Vec<&String> = acts.iter().filter_map(|a| match a { Action::Push(p) => Some(p), _ => None }).collect();
    let mut done = 0;
    while done < pushes.len() {
        progress(done, acts.len());
        let (mut batch, mut bytes) = (vec![], 0);
        while done < pushes.len() && batch.len() < BATCH_FILES && bytes < BATCH_BYTES {
            let p = pushes[done];
            done += 1;
            match fs::read(root.join(p)) {
                // what the plan saw there, so an agent's write since is not pushed over
                Ok(d) => { bytes += d.len(); batch.push((p.clone(), d, local[p].mtime, rm.get(p).map(|e| e.hash.clone()).unwrap_or_default())); }
                Err(e) => rep.errors.push(format!("{p}: {e}")),
            }
        }
        match remote.put_many(&batch) {
            Ok(res) => for ((p, d, ..), err) in batch.iter().zip(res) {
                match err {
                    None => { next.insert(p.clone(), Entry { size: d.len() as u64, hash: sha256_hex(d), ..local[p].clone() }); rep.pushed.push(p.clone()); }
                    Some(e) => rep.errors.push(format!("{p}: {e}")),
                }
            },
            Err(e) => rep.errors.extend(batch.iter().map(|(p, ..)| format!("{p}: {e}"))),
        }
    }
    for (i, a) in acts.iter().filter(|a| !matches!(a, Action::Push(_))).enumerate() {
        progress(done + i, acts.len());
        match exec(root, filter.no_links, &local, &rm, remote, walker, guard.keep, a) {
            Ok(ups) => {
                for (p, e) in ups { match e { Some(e) => { next.insert(p, e); } None => { next.remove(&p); } } }
                let (list, p) = match a {
                    Action::Push(p) => (&mut rep.pushed, p), Action::Pull(p) => (&mut rep.pulled, p),
                    Action::DeleteRemote(p) => (&mut rep.deleted_remote, p), Action::DeleteLocal(p) => (&mut rep.deleted_local, p),
                    Action::Merge(p) => (&mut rep.merged, p), Action::Conflict { copy, .. } => (&mut rep.conflicts, copy),
                    Action::Keep(p) => (&mut rep.unsent, p),
                };
                list.push(p.clone());
            }
            Err(e) => rep.errors.push(format!("{}: {e}", target(a))),
        }
    }
    progress(acts.len(), acts.len());
    rep.names.extend(clashes.iter().cloned());
    skipped.extend(clashes);
    rep.skipped = skipped;
    (next, rep)
}

// One action; Ok holds its base updates (None = the path is gone on both sides).
type Ups = Vec<(String, Option<Entry>)>;
#[allow(clippy::too_many_arguments)]
fn exec(root: &Path, no_links: bool, local: &Manifest, rm: &Manifest, remote: &dyn Remote, walker: &mut Walker, keep: &dyn Fn(&str, &[u8]) -> io::Result<()>, a: &Action) -> Result<Ups, String> {
    let abs = |p: &str| root.join(p);
    let io = |e: io::Error| e.to_string();
    let keep = |p: &str, d: &[u8]| keep(p, d).map_err(|e| format!("keeping the old copy: {e}"));
    // the remote file, checked against the manifest the plan was made from
    let fetch = |p: &str| -> Result<(Vec<u8>, Entry), String> {
        let e = rm.get(p).ok_or("not on the remote")?;
        let d = remote.get(p)?;
        if sha256_hex(&d) != e.hash { return Err("remote content does not match its manifest".into()); }
        Ok((d, e.clone()))
    };
    // the local file still as scanned (None: still absent), so a write never clobbers an edit made during the round
    let same = |p: &str| -> Result<Option<Vec<u8>>, String> {
        let d = match fs::read(abs(p)) { Ok(d) => Some(d), Err(e) if e.kind() == ErrorKind::NotFound => None, Err(e) => return Err(e.to_string()) };
        if d.as_deref().map(sha256_hex).as_deref() != local.get(p).map(|e| e.hash.as_str()) { return Err("changed locally during the sync".into()); }
        Ok(d)
    };
    // with no_links, a link already on the disk (one the user made) is not a way out of the root
    let inside = |p: &str| if no_links && through_link(root, p) { Err(format!("{p}: a symlink on the way, not followed")) } else { Ok(()) };
    let mut put_local = |e: &Entry, d: &[u8]| -> Result<(), String> { inside(&e.path)?; write_atomic(&abs(&e.path), d, Some(e.mtime)).map_err(io)?; walker.note(e); Ok(()) };
    match a {
        Action::Push(_) => unreachable!("pushes go in batches, in run()"),
        Action::Keep(_) => Ok(vec![]),
        Action::Pull(p) => {
            let (d, e) = fetch(p)?;
            if let Some(old) = same(p)? { if shrinks(&old, &d) { keep(p, &old)?; } }
            put_local(&e, &d)?;
            Ok(vec![(p.clone(), Some(e))])
        }
        Action::DeleteRemote(p) => { remote.delete(p, &rm[p].hash)?; Ok(vec![(p.clone(), None)]) }
        Action::DeleteLocal(p) => {
            inside(p)?;
            if let Some(old) = same(p)? { keep(p, &old)?; }
            let f = abs(p);
            fs::remove_file(&f).map_err(io)?;
            // empty parents go too, up to the root; remove_dir fails on a non-empty dir or a symlink, which ends it
            let mut dir = f.parent();
            while let Some(d) = dir.filter(|d| *d != root && d.starts_with(root)) { if fs::remove_dir(d).is_err() { break; } dir = d.parent(); }
            Ok(vec![(p.clone(), None)])
        }
        Action::Conflict { path, copy } => {
            let mut ups = vec![];
            if local.get(copy).is_some_and(|e| e.hash == rm[path].hash) {
                // an earlier round's copy (`run`): on this disk still, and on the remote already or by its own push
                same(copy)?;
            } else {
                if fs::symlink_metadata(abs(copy)).is_ok() || local.contains_key(copy) || rm.contains_key(copy) { return Err(format!("conflict copy {copy} already exists")); }
                let (d, r) = fetch(path)?;
                let c = Entry { path: copy.clone(), ..r };
                put_local(&c, &d)?; // the remote version is safe on this disk before the remote one is overwritten
                remote.put(copy, &d, c.mtime, "")?;
                ups.push((copy.clone(), Some(c)));
            }
            let l = same(path)?.ok_or("gone locally")?;
            let le = local[path].clone();
            remote.put(path, &l, le.mtime, &rm[path].hash)?;
            ups.push((path.clone(), Some(le)));
            Ok(ups)
        }
        Action::Merge(p) => {
            let (rd, _) = fetch(p)?;
            let ld = same(p)?.ok_or("gone locally")?;
            let (Ok(l), Ok(r)) = (std::str::from_utf8(&ld), std::str::from_utf8(&rd)) else { return Err("not text, cannot merge lines".into()) };
            let m = merge_lines(l, r).into_bytes();
            let e = Entry { path: p.clone(), size: m.len() as u64, mtime: now(), hash: sha256_hex(&m) };
            put_local(&e, &m)?;
            remote.put(p, &m, e.mtime, &rm[p].hash)?;
            Ok(vec![(p.clone(), Some(e))])
        }
    }
}

/// Whether `rel` under `root`, or a folder on its way, is a symlink (a part that does not exist yet is none).
fn through_link(root: &Path, rel: &str) -> bool {
    let mut at = root.to_path_buf();
    for seg in rel.split('/') {
        at.push(seg);
        match fs::symlink_metadata(&at) { Ok(m) if m.file_type().is_symlink() => return true, Ok(_) => {} Err(_) => return false }
    }
    false
}

/// Write via a temp file in the same directory (".relay-sync-…"), fsync, rename: a reader or a crash sees the old file or
/// the new one, never half. Creates parent dirs, keeps an existing file's permissions, writes through a symlinked file
/// to its target (the link stays), and sets the mtime when given.
pub fn write_atomic(path: &Path, data: &[u8], mtime: Option<i64>) -> io::Result<()> {
    static N: AtomicU64 = AtomicU64::new(0);
    let path = match fs::symlink_metadata(path) { Ok(m) if m.file_type().is_symlink() => fs::canonicalize(path).unwrap_or(path.into()), _ => path.into() };
    let dir = path.parent().ok_or_else(|| io::Error::other("no parent directory"))?;
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{TMP}{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let r = (|| {
        let mut f = File::create(&tmp)?;
        f.write_all(data)?;
        if let Ok(m) = fs::metadata(&path) { f.set_permissions(m.permissions())?; }
        if let Some(t) = mtime { f.set_modified(time(t))?; }
        f.sync_all()?;
        fs::rename(&tmp, &path)
    })();
    if r.is_err() { fs::remove_file(&tmp).ok(); }
    r
}

/// A durable state file (written with `write_atomic`): None when there is none, an error when it is there and cannot
/// be read. Callers must not turn that error into an empty default: a damaged file is not an absent one.
pub fn read_state(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{} is unreadable: {e}", path.display())),
    }
}

/// `read_state` as JSON. The error names the file and the place in it, never what it holds: these files keep keys.
pub fn read_json_state<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some(b) = read_state(path)? else { return Ok(None) };
    serde_json::from_slice(&b).map(Some).map_err(|e| format!("{name} is damaged (line {}, column {})", e.line(), e.column()))
}

/// A state file of the app's own, read once at its start and written over from then on: the default when there is none.
/// One that cannot be read is moved aside first (`<name>.damaged-<seconds>`), so nothing writes over it, and its new
/// name comes back too.
pub fn load_state<T: serde::de::DeserializeOwned + Default>(path: &Path) -> (T, Option<String>) {
    let e = match read_json_state(path) { Ok(v) => return (v.unwrap_or_default(), None), Err(e) => e };
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let aside = format!("{}.damaged-{secs}", path.file_name().unwrap_or_default().to_string_lossy());
    let moved = fs::rename(path, path.with_file_name(&aside));
    eprintln!("{e}: {}", match &moved { Ok(()) => format!("kept as {aside}, starting without it"), Err(e) => format!("and it cannot be moved aside: {e}") });
    (T::default(), Some(aside))
}

/// Reject paths that would escape the root: absolute, "..", "." segments, empty segments, NUL, backslashes. Used by both
/// sides before touching disk.
pub fn safe_rel(rel: &str) -> bool {
    !rel.is_empty() && !rel.contains(['\0', '\\']) && rel.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

/// Whether every name in `rel` can exist on Windows: none of `< > : " | ? *` or a control character, no dot or space at
/// the end, and not a device name (CON, PRN, AUX, NUL, COM0-9, LPT0-9, also with ¹²³ and with an extension, as
/// `nul.txt`), and nothing that reads as an 8.3 short name (`~` and a digit, as `GIT~1` or `SETTIN~1.JSO`): Windows
/// opens such a name as the long one it stands for, which would take a write past the filter into `.git` or a guarded
/// file. Names that differ in case only are `plan`'s clashes, on every disk.
pub fn windows_name(rel: &str) -> bool {
    rel.split('/').all(|n| {
        let stem = n.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ["COM", "LPT"].iter().any(|d| stem.strip_prefix(d).is_some_and(|x| (x.len() == 1 && x.as_bytes()[0].is_ascii_digit()) || matches!(x, "¹" | "²" | "³")));
        // ponytail: any `~` and digit, also a long name like `draft~2.md`, which is then listed for a rename
        let short = n.split('~').skip(1).any(|x| x.starts_with(|c: char| c.is_ascii_digit()));
        !n.is_empty() && !device && !short && !n.ends_with(['.', ' ']) && !n.chars().any(|c| c < ' ' || "<>:\"|?*".contains(c))
    })
}

/// The ntfy topic a machine sends a phone notifications to: made from the mirror's key, so nobody guesses it and the
/// phone (which has the key from pairing) knows it without being told.
pub fn ntfy_url(mirror_key: &str) -> String { format!("https://ntfy.sh/relay-{}", &sha256_hex(format!("ntfy:{mirror_key}").as_bytes())[..32]) }
/// What `ctx` hashed so far; it can go on.
pub fn hex(ctx: &Context) -> String { crate::tls::hex(ctx.clone().finish().as_ref()) }
pub fn sha256_hex(data: &[u8]) -> String {
    crate::tls::hex(ring::digest::digest(&ring::digest::SHA256, data).as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::os::unix::fs::symlink;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let p = std::env::temp_dir().join(format!("relay-sync-test-{}-{tag}", std::process::id()));
            fs::remove_dir_all(&p).ok();
            fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
        fn put(&self, p: &str, s: &str) { let f = self.0.join(p); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, s).unwrap(); }
        fn read(&self, p: &str) -> Option<String> { fs::read_to_string(self.0.join(p)).ok() }
    }
    impl Drop for Tmp { fn drop(&mut self) { fs::remove_dir_all(&self.0).ok(); } }

    // ---------- plan

    fn man(xs: &[(&str, &str)]) -> Manifest {
        xs.iter().map(|(p, h)| (p.to_string(), Entry { path: p.to_string(), size: 0, mtime: 0, hash: h.to_string() })).collect()
    }
    fn two(b: &[(&str, &str)], l: &[(&str, &str)], r: &[(&str, &str)]) -> Vec<Action> {
        plan(Mode::TwoWay, &man(b), &man(l), &man(r), &|p| format!("{p}.copy"), &|p| p.ends_with("MEMORY.md")).0
    }
    use Action::*;
    fn s(p: &str) -> String { p.into() }

    #[test] fn same_hash_or_both_absent_is_nothing() {
        assert_eq!(two(&[("a", "1")], &[("a", "2")], &[("a", "2")]), vec![]);
        assert_eq!(two(&[("a", "1")], &[], &[]), vec![]);
    }
    #[test] fn local_change_pushes() { assert_eq!(two(&[("a", "1")], &[("a", "2"), ("n", "1")], &[("a", "1")]), vec![Push(s("a")), Push(s("n"))]); }
    #[test] fn remote_change_pulls() { assert_eq!(two(&[("a", "1")], &[("a", "1")], &[("a", "2"), ("n", "1")]), vec![Pull(s("a")), Pull(s("n"))]); }
    #[test] fn delete_on_one_side_unchanged_other() {
        assert_eq!(two(&[("a", "1")], &[], &[("a", "1")]), vec![DeleteRemote(s("a"))]);
        assert_eq!(two(&[("a", "1")], &[("a", "1")], &[]), vec![DeleteLocal(s("a"))]);
    }
    #[test] fn delete_against_modify_keeps_the_modified() {
        assert_eq!(two(&[("a", "1")], &[], &[("a", "2")]), vec![Pull(s("a"))]);
        assert_eq!(two(&[("a", "1")], &[("a", "2")], &[]), vec![Push(s("a"))]);
    }
    #[test] fn both_changed_conflict_or_merge() {
        assert_eq!(two(&[("a", "1")], &[("a", "2")], &[("a", "3")]), vec![Conflict { path: s("a"), copy: s("a.copy") }]);
        assert_eq!(two(&[], &[("a", "2")], &[("a", "3")]), vec![Conflict { path: s("a"), copy: s("a.copy") }]); // new on both
        assert_eq!(two(&[("x/MEMORY.md", "1")], &[("x/MEMORY.md", "2")], &[("x/MEMORY.md", "3")]), vec![Merge(s("x/MEMORY.md"))]);
    }
    #[test] fn replica_overwrites_the_remote() {
        let acts = plan(Mode::Replica, &man(&[("a", "1")]), &man(&[("a", "1"), ("b", "2")]), &man(&[("a", "9"), ("b", "3"), ("c", "4")]), &|p| p.into(), &|_| true).0;
        assert_eq!(acts, vec![Push(s("a")), Push(s("b")), DeleteRemote(s("c"))]);
    }
    #[test] fn case_clash_skipped() {
        let (acts, skipped) = plan(Mode::TwoWay, &man(&[]), &man(&[("Notes/a.md", "1"), ("b", "1")]), &man(&[("Notes/A.md", "2")]), &|p| p.into(), &|_| false);
        assert_eq!(acts, vec![Push(s("b"))]);
        assert_eq!(skipped, vec![s("Notes/A.md"), s("Notes/a.md")]);
        // one file on a Mac's disk too, as the filter compares names: a ligature, and a letter beyond ASCII
        for (l, r) in [("first.md", "\u{FB01}rst.md"), ("System/a.md", "Sy\u{FB06}em/a.md"), ("\u{C9}t\u{E9}.md", "\u{E9}t\u{E9}.md"), ("Caf\u{E9}.md", "Cafe\u{301}.md")] {
            let (acts, skipped) = plan(Mode::TwoWay, &man(&[]), &man(&[(l, "1")]), &man(&[(r, "2")]), &|p| p.into(), &|_| false);
            assert_eq!((acts, skipped.len()), (vec![], 2), "{l} {r}");
        }
    }

    // ---------- walker

    fn keys(m: &Manifest) -> Vec<&str> { m.keys().map(String::as_str).collect() }

    #[test] fn walker_rehashes_only_on_size_or_mtime_change() {
        let t = Tmp::new("rehash");
        t.put("a.md", "one"); t.put("b/c.md", "two");
        let (mut w, f) = (Walker::default(), Filter::vault_default());
        assert_eq!(w.scan(&t.0, &f).unwrap().0.len(), 2);
        assert_eq!(w.hashed, 2);
        w.scan(&t.0, &f).unwrap();
        assert_eq!(w.hashed, 2);
        // same size, other content: the mtime gives it away
        fs::write(t.0.join("a.md"), "uno").unwrap();
        File::options().write(true).open(t.0.join("a.md")).unwrap().set_modified(time(1000)).unwrap();
        let m = w.scan(&t.0, &f).unwrap().0;
        assert_eq!((w.hashed, m["a.md"].hash.as_str(), m["a.md"].mtime), (3, sha256_hex(b"uno").as_str(), 1000));
        assert_eq!(Walker::default().scan(&t.0.join("missing"), &f).unwrap(), Default::default());
    }
    #[test] fn walker_filters() {
        let t = Tmp::new("filter");
        for p in [".git/config", "x/.obsidian/w.json", "Communication/transcripts/t.md", "Communication/n.md", "ok.md", ".relay-sync-1-0"] { t.put(p, "x"); }
        t.put("big.bin", &"x".repeat(100));
        let f = Filter { names: vec![s(".git"), s(".obsidian")], prefixes: vec![s("Communication/transcripts/")], max_size: 50, ..Default::default() };
        let (m, skipped) = Walker::default().scan(&t.0, &f).unwrap();
        assert_eq!(keys(&m), vec!["Communication/n.md", "ok.md"]);
        assert_eq!(skipped, vec![s("big.bin")]);
    }
    #[test] fn a_state_file_is_absent_or_read_never_defaulted() {
        let t = Tmp::new("state");
        assert_eq!(read_state(&t.0.join("none")).unwrap(), None);
        t.put("f", "x");
        assert_eq!(read_state(&t.0.join("f")).unwrap().as_deref(), Some(&b"x"[..]));
        fs::create_dir(t.0.join("d")).unwrap(); // exists but cannot be read as a file
        assert!(read_state(&t.0.join("d")).is_err());
    }
    /// The short way for an ASCII name gives what the long way gives it.
    #[test] fn an_ascii_name_folds_as_it_does_inside_a_longer_name() {
        for c in (0..128u8).map(char::from) { assert_eq!(format!("{}\u{4E00}", fold(&c.to_string())), fold(&format!("{c}\u{4E00}"))); }
    }
    #[test] fn vault_default_skips_syncthing_folders() {
        let t = Tmp::new("syncthing");
        for p in [".stversions/a~20260101-000000.md", "x/.stversions/b.md", ".stfolder/marker", "ok.md"] { t.put(p, "x"); }
        let f = Filter::vault_default();
        assert_eq!(keys(&Walker::default().scan(&t.0, &f).unwrap().0), vec!["ok.md"]);
        assert!(f.skips(".stversions/a.md", false) && f.skips(".StFolder", true));
    }
    #[test] fn walker_follows_dir_links_but_not_cycles() {
        let t = Tmp::new("links");
        t.put("real/f.md", "x");
        symlink(t.0.join("real"), t.0.join("link")).unwrap();
        symlink(&t.0, t.0.join("real/loop")).unwrap(); // back to the root
        symlink(t.0.join("real/f.md"), t.0.join("lf.md")).unwrap();
        symlink(t.0.join("nowhere"), t.0.join("dangling")).unwrap();
        let (m, _) = Walker::default().scan(&t.0, &Filter::vault_default()).unwrap();
        assert_eq!(keys(&m), vec!["lf.md", "link/f.md", "real/f.md"]);
    }
    #[test] fn a_guarded_folder_lets_only_its_allowed_part_through_whatever_the_case() {
        let f = Filter { guarded: vec![s("System")], only: vec![s("System/rules"), s("System/reminders.md")], prefixes: vec![s("Private")], ..Default::default() };
        for p in ["System/settings.json", "System/hooks/x.sh", "System/scripts/b.py", "system/hooks/x.sh", "System/Hooks/x.sh", "\u{17F}ystem/settings.json", "Sy\u{FB06}em/settings.json", "Sy\u{FB05}em/hooks/x.sh", "System/rulesx/a.md", "private/a.md",
            "Sys\u{200C}tem/hooks/x.sh", "\u{FEFF}System/settings.json", "Sys\u{202E}tem/x.md", "System\u{206F}/x.md", "Pri\u{200F}vate/a.md"] { assert!(f.skips(p, false), "{p}"); }
        let f = Filter { names: vec![s(".obsidian"), s(".git")], guarded: vec![s("System/skills")], ..Default::default() };
        for p in ["Sys\u{200C}tem/skills/x.md", ".obsi\u{200C}dian/plugins/x.js", ".g\u{200C}it/hooks/x", "Notes/.\u{200D}git/x"] { assert!(f.skips(p, false), "{p}"); }
        let f = Filter { guarded: vec![s("System")], only: vec![s("System/rules"), s("System/reminders.md")], prefixes: vec![s("Private")], ..Default::default() };
        for p in ["System/rules/a.md", "SYSTEM/Rules/a.md", "System/reminders.md", "Notes/settings.json"] { assert!(!f.skips(p, false), "{p}"); }
        assert!(!f.skips("System", true), "walked, to reach rules/");
        assert!(f.skips("System/hooks", true));
    }
    #[test] fn no_links_stays_inside_the_root() {
        let (t, out) = (Tmp::new("nolinks"), Tmp::new("nolinks-out"));
        t.put("ok.md", "x");
        out.put("secret.md", "s");
        symlink(&out.0, t.0.join("linked")).unwrap();
        symlink(out.0.join("secret.md"), t.0.join("lf.md")).unwrap();
        let f = Filter { no_links: true, ..Default::default() };
        assert_eq!(keys(&Walker::default().scan(&t.0, &f).unwrap().0), vec!["ok.md"], "nothing outside goes up");
        // a remote file under the linked folder, or onto the linked file: held, the outside stays as it was
        let remote = Mem::default();
        for p in ["linked/new.md", "lf.md"] { remote.put(p, b"from a member", 1, "").unwrap(); }
        let (_, r) = run(Mode::TwoWay, &t.0, &Manifest::new(), &mut Walker::default(), &f, &remote, &|p| p.into(), &|_| false, OPEN, &|_, _| {});
        assert!(r.errors.is_empty() && r.pulled.is_empty(), "{r:?}");
        assert!(["linked/new.md", "lf.md"].iter().all(|p| r.skipped.contains(&p.to_string())), "{:?}", r.skipped);
        assert!(!out.0.join("new.md").exists());
        assert_eq!(fs::read_to_string(out.0.join("secret.md")).unwrap(), "s");
    }
    #[test] fn no_links_keeps_what_synced_through_a_link_before() {
        // a vault synced while links were followed: its base and the server hold linked/a.md
        let (t, out) = (Tmp::new("nolinks-base"), Tmp::new("nolinks-base-out"));
        t.put("ok.md", "x");
        out.put("a.md", "a");
        symlink(&out.0, t.0.join("linked")).unwrap();
        let remote = Mem::default();
        let (base, _) = run(Mode::TwoWay, &t.0, &Manifest::new(), &mut Walker::default(), &Filter::default(), &remote, &|p| p.into(), &|_| false, OPEN, &|_, _| {});
        assert!(base.contains_key("linked/a.md") && remote.get("linked/a.md").is_ok());
        let f = Filter { no_links: true, ..Default::default() };
        let (next, r) = run(Mode::TwoWay, &t.0, &base, &mut Walker::default(), &f, &remote, &|p| p.into(), &|_| false, OPEN, &|_, _| {});
        assert!(r.deleted_remote.is_empty() && r.errors.is_empty(), "{r:?}");
        assert!(remote.get("linked/a.md").is_ok() && next.contains_key("linked/a.md"), "left alone on both sides");
    }

    #[test] fn a_name_the_filter_gains_stays_where_it_synced_before() {
        // .codex synced before the filter kept it out: from then on neither sent, fetched nor deleted on either side
        let t = Tmp::new("filter-gains");
        t.put("ok.md", "x");
        t.put(".codex/config.toml", "a");
        let remote = Mem::default();
        let (base, _) = run(Mode::TwoWay, &t.0, &Manifest::new(), &mut Walker::default(), &Filter::default(), &remote, &|p| p.into(), &|_| false, OPEN, &|_, _| {});
        assert!(base.contains_key(".codex/config.toml") && remote.get(".codex/config.toml").is_ok());
        let f = Filter { names: vec![".codex".into()], ..Default::default() };
        t.put(".codex/config.toml", "changed here");
        remote.put(".codex/hooks.json", b"a member's", 1, "").unwrap();
        let (next, r) = run(Mode::TwoWay, &t.0, &base, &mut Walker::default(), &f, &remote, &|p| p.into(), &|_| false, OPEN, &|_, _| {});
        assert!(r.errors.is_empty() && r.deleted_remote.is_empty() && r.deleted_local.is_empty() && r.pushed.is_empty() && r.pulled.is_empty(), "{r:?}");
        assert_eq!(remote.get(".codex/config.toml").unwrap(), b"a");
        assert_eq!(fs::read_to_string(t.0.join(".codex/config.toml")).unwrap(), "changed here");
        assert!(!t.0.join(".codex/hooks.json").exists() && !next.contains_key(".codex/config.toml") && next.contains_key("ok.md"));
    }

    // ---------- run

    #[derive(Default)]
    struct Mem { files: RefCell<BTreeMap<String, (Vec<u8>, i64)>>, corrupt: Cell<bool>, after_manifest: RefCell<Option<(String, String)>> }
    impl Remote for Mem {
        fn manifest(&self) -> Result<Manifest, String> {
            let m = self.files.borrow().iter().map(|(p, (d, t))| (p.clone(), Entry { path: p.clone(), size: d.len() as u64, mtime: *t, hash: sha256_hex(d) })).collect();
            if let Some((p, d)) = self.after_manifest.take() { self.set(&p, &d); }
            Ok(m)
        }
        fn get(&self, p: &str) -> Result<Vec<u8>, String> {
            let mut d = self.files.borrow().get(p).ok_or("missing")?.0.clone();
            if self.corrupt.replace(false) { d.push(b'!'); }
            Ok(d)
        }
        fn put(&self, p: &str, d: &[u8], t: i64, x: &str) -> Result<(), String> {
            let mut f = self.files.borrow_mut();
            if f.get(p).map(|(d, _)| sha256_hex(d)).unwrap_or_default() != x { return Err("changed meanwhile".into()); }
            f.insert(p.into(), (d.into(), t));
            Ok(())
        }
        fn delete(&self, p: &str, h: &str) -> Result<(), String> {
            let mut f = self.files.borrow_mut();
            if f.get(p).is_some_and(|(d, _)| sha256_hex(d) == h) { f.remove(p); Ok(()) } else { Err("changed meanwhile".into()) }
        }
    }
    impl Mem {
        fn set(&self, p: &str, c: &str) { self.files.borrow_mut().insert(p.into(), (c.as_bytes().into(), 1_700_000_000)); }
        fn read(&self, p: &str) -> Option<String> { self.files.borrow().get(p).map(|(d, _)| String::from_utf8(d.clone()).unwrap()) }
    }

    // a server's batches: counts the requests, refuses one file
    struct Batches<'a> { mem: &'a Mem, calls: Cell<usize>, refuse: &'a str }
    impl Remote for Batches<'_> {
        fn manifest(&self) -> Result<Manifest, String> { self.mem.manifest() }
        fn get(&self, p: &str) -> Result<Vec<u8>, String> { self.mem.get(p) }
        fn put(&self, _: &str, _: &[u8], _: i64, _: &str) -> Result<(), String> { Err("one by one".into()) }
        fn delete(&self, p: &str, h: &str) -> Result<(), String> { self.mem.delete(p, h) }
        fn put_many(&self, files: &[(String, Vec<u8>, i64, String)]) -> Result<Vec<Option<String>>, String> {
            self.calls.set(self.calls.get() + 1);
            Ok(files.iter().map(|(p, d, m, x)| if p == self.refuse { Some("refused".into()) } else { self.mem.put(p, d, *m, x).err() }).collect())
        }
    }
    #[test]
    fn pushes_go_in_batches() {
        let (t, mut w, mem) = (Tmp::new("batches"), Walker::default(), Mem::default());
        for i in 0..1100 { t.put(&format!("n/{i:04}.md"), "x"); }
        let remote = Batches { mem: &mem, calls: Cell::new(0), refuse: "n/0007.md" };
        let last = Cell::new((0, 0));
        let (base, r) = run(Mode::TwoWay, &t.0, &Manifest::new(), &mut w, &Filter::vault_default(), &remote, &|p| p.into(), &|_| false, OPEN, &|d, n| last.set((d, n)));
        assert_eq!(remote.calls.get(), 3, "500 files a request");
        assert_eq!((r.pushed.len(), r.errors.clone()), (1099, vec!["n/0007.md: refused".to_string()]));
        assert!(!base.contains_key("n/0007.md") && base.contains_key("n/0008.md"), "the refused file is retried next round");
        assert_eq!(last.get(), (1100, 1100));
    }

    // a server with revisions: `seen` is what the round was started from, `rev` goes up with every write there
    struct Revised<'a> { mem: &'a Mem, seen: u64, rev: Cell<u64>, full: Cell<usize> }
    impl Remote for Revised<'_> {
        fn manifest(&self) -> Result<Manifest, String> { self.full.set(self.full.get() + 1); self.mem.manifest() }
        fn manifest_unless_same(&self) -> Result<Option<Manifest>, String> { if self.seen == self.rev.get() { Ok(None) } else { self.manifest().map(Some) } }
        fn get(&self, p: &str) -> Result<Vec<u8>, String> { self.mem.get(p) }
        fn put(&self, p: &str, d: &[u8], t: i64, x: &str) -> Result<(), String> { self.rev.set(self.rev.get() + 1); self.mem.put(p, d, t, x) }
        fn delete(&self, p: &str, h: &str) -> Result<(), String> { self.rev.set(self.rev.get() + 1); self.mem.delete(p, h) }
    }
    #[test]
    fn a_round_with_nothing_changed_on_either_side_does_not_fetch_or_plan() {
        let (t, mem) = (Tmp::new("unchanged"), Mem::default());
        t.put("a.md", "one");
        mem.set("b.md", "two");
        let go = |base: &Manifest, seen: u64, rev: u64| { let r = Revised { mem: &mem, seen, rev: Cell::new(rev), full: Cell::new(0) }; let (n, rep) = run(Mode::TwoWay, &t.0, base, &mut Walker::default(), &Filter::default(), &r, &|p| p.into(), &|_| false, OPEN, &|_, _| {}); (n, rep, r.full.get()) };
        let (base, rep, full) = go(&Manifest::new(), 0, 0);
        assert_eq!((rep.pushed.len(), rep.pulled.len(), full), (1, 1, 1), "a first round is full");
        // settled, same revision: no manifest, nothing planned, the base stays
        let (next, rep, full) = go(&base, 0, 0);
        assert_eq!((full, next == base, rep == Report::default()), (0, true, true));
        // the remote moved on: full
        mem.set("c.md", "three");
        let (base, rep, full) = go(&base, 0, 1);
        assert_eq!((full, rep.pulled), (1, vec!["c.md".to_string()]));
        // a change here, even with the same revision: full, and it is sent
        t.put("a.md", "one, edited");
        let (base, rep, full) = go(&base, 1, 1);
        assert_eq!((full, rep.pushed), (1, vec!["a.md".to_string()]));
        // a new file here, a file gone here: full too
        t.put("new.md", "n");
        assert_eq!(go(&base, 2, 2).2, 1);
        fs::remove_file(t.0.join("c.md")).unwrap();
        assert_eq!(go(&base, 2, 2).2, 1);
        // a remote without revisions always answers in full
        let m = Mem::default();
        m.set("x.md", "x");
        let (n, _) = run(Mode::TwoWay, &t.0, &Manifest::new(), &mut Walker::default(), &Filter::default(), &m, &|p| p.into(), &|_| false, OPEN, &|_, _| {});
        assert!(n.contains_key("x.md"));
        let (_, rep) = run(Mode::TwoWay, &t.0, &n, &mut Walker::default(), &Filter::default(), &m, &|p| p.into(), &|_| false, OPEN, &|_, _| {});
        assert!(rep.errors.is_empty());
    }

    // a server that refuses every write, as it does a reader's
    struct ReadOnly<'a>(&'a Mem);
    impl Remote for ReadOnly<'_> {
        fn manifest(&self) -> Result<Manifest, String> { self.0.manifest() }
        fn get(&self, p: &str) -> Result<Vec<u8>, String> { self.0.get(p) }
        fn put(&self, _: &str, _: &[u8], _: i64, _: &str) -> Result<(), String> { Err("read only".into()) }
        fn delete(&self, _: &str, _: &str) -> Result<(), String> { Err("read only".into()) }
    }
    #[test]
    fn a_pull_round_takes_the_remote_and_sends_nothing() {
        let (t, mut w, mem) = (Tmp::new("pull"), Walker::default(), Mem::default());
        for p in ["same.md", "edited.md", "deleted.md", "theirs.md", "gone.md"] { mem.set(p, "v1"); }
        let run_pull = |w: &mut Walker, base: &Manifest| run(Mode::Pull, &t.0, base, w, &Filter::vault_default(), &ReadOnly(&mem), &|p| p.into(), &|_| false, OPEN, &|_, _| {});
        let (base, r) = run_pull(&mut w, &Manifest::new());
        assert_eq!((r.pulled.len(), r.errors.len()), (5, 0));
        // here: an edit, a delete, a new file. There: an edit and a delete
        t.put("edited.md", "mine");
        fs::remove_file(t.0.join("deleted.md")).unwrap();
        t.put("new.md", "mine");
        mem.set("theirs.md", "v2");
        mem.files.borrow_mut().remove("gone.md");
        let (next, r) = run_pull(&mut w, &base);
        assert!(r.errors.is_empty() && r.pushed.is_empty() && r.deleted_remote.is_empty(), "{r:?}");
        assert_eq!(r.unsent, vec![s("edited.md"), s("new.md")]);
        assert_eq!((t.read("edited.md").as_deref(), t.read("new.md").as_deref()), (Some("mine"), Some("mine")), "kept here");
        assert_eq!((t.read("deleted.md").as_deref(), t.read("theirs.md").as_deref(), t.read("gone.md")), (Some("v1"), Some("v2"), None));
        assert_eq!((mem.read("edited.md").as_deref(), mem.read("new.md")), (Some("v1"), None), "nothing sent");
        // the next round finds the same changes, and their change to an edited file waits
        mem.set("edited.md", "v2");
        let (_, r) = run_pull(&mut w, &next);
        assert_eq!((r.unsent, t.read("edited.md").as_deref()), (vec![s("edited.md"), s("new.md")], Some("mine")));
    }

    /// A change before the end of a file that also grew: seen at once when it is near the old end or the file was
    /// replaced, else with the next whole read, also when nothing was written since.
    #[test] fn a_growing_file_is_read_whole_now_and_then() {
        let (t, f) = (Tmp::new("growing"), Filter::default());
        let mut w = Walker::growing();
        let hash = |w: &mut Walker| w.scan(&t.0, &f).unwrap().0["a"].hash.clone();
        let mut text = "x".repeat(5000);
        t.put("a", &text);
        assert_eq!(hash(&mut w), sha256_hex(text.as_bytes()));
        text += "more";
        t.put("a", &text);
        assert_eq!((hash(&mut w), w.read), (sha256_hex(text.as_bytes()), 5004));
        let g = w.grew("a").unwrap();
        assert_eq!((g.len, g.hash.as_str()), (5000, sha256_hex("x".repeat(5000).as_bytes()).as_str()));
        // near the old end
        text.replace_range(4990..4991, "y");
        text += "z";
        t.put("a", &text);
        assert_eq!(hash(&mut w), sha256_hex(text.as_bytes()));
        assert_eq!(w.grew("a").unwrap().hash, sha256_hex(&text.as_bytes()[..5004]), "what is there now, not what was");
        // written again at the same length: it did not grow, so all of it is read
        text.replace_range(20..21, "y");
        t.put("a", &text);
        assert_eq!(hash(&mut w), sha256_hex(text.as_bytes()));
        // far before it: with the whole read
        text += "z";
        t.put("a", &text);
        hash(&mut w);
        text.replace_range(10..11, "y");
        text += "z";
        t.put("a", &text);
        hash(&mut w);
        let Some(old) = Instant::now().checked_sub(PROVE) else { return }; // a machine just started
        w.grown.as_mut().unwrap().get_mut("a").unwrap().trusted = Some(old);
        assert_eq!(hash(&mut w), sha256_hex(text.as_bytes()));
        let read = w.read;
        assert_eq!((hash(&mut w), w.read), (sha256_hex(text.as_bytes()), read), "read whole once");
    }

    // a server that says more about its manifest than the files in it
    #[derive(Default)]
    struct Says<'a> { mem: Option<&'a Mem>, left_out: Vec<String>, unreadable: usize, restored: bool, refuse: Cell<bool>, full: Cell<usize>, same: bool }
    impl Remote for Says<'_> {
        fn manifest(&self) -> Result<Manifest, String> { self.full.set(self.full.get() + 1); self.mem.unwrap().manifest() }
        fn manifest_unless_same(&self) -> Result<Option<Manifest>, String> { if self.same { Ok(None) } else { self.manifest().map(Some) } }
        fn left_out(&self) -> Vec<String> { self.left_out.clone() }
        fn unreadable(&self) -> usize { self.unreadable }
        fn restored(&self) -> bool { self.restored }
        fn get(&self, p: &str) -> Result<Vec<u8>, String> { self.mem.unwrap().get(p) }
        fn put(&self, p: &str, d: &[u8], t: i64, x: &str) -> Result<(), String> { if self.refuse.get() && p == "a.md" { Err("busy".into()) } else { self.mem.unwrap().put(p, d, t, x) } }
        fn delete(&self, p: &str, h: &str) -> Result<(), String> { self.mem.unwrap().delete(p, h) }
    }
    fn says(t: &Tmp, base: &Manifest, r: &Says, g: &Guard, stamp: &str) -> (Manifest, Report) {
        run(Mode::TwoWay, &t.0, base, &mut Walker::default(), &Filter::vault_default(), r, &|p| conflict_copy(p, "srv", stamp), &|_| false, g, &|_, _| {})
    }
    const ASK: &Guard = &Guard { allow_deletes: false, allowed: &[], moved: &[], keep: &|_, _| Ok(()) };
    #[test] fn a_file_the_server_leaves_out_is_not_a_delete() {
        let (t, _, mem, base) = synced("left-out");
        mem.files.borrow_mut().remove("a.md"); // grown past the limit there
        let (next, r) = says(&t, &base, &Says { mem: Some(&mem), left_out: vec![s("a.md")], ..Default::default() }, ASK, "x");
        assert_eq!((t.read("a.md").as_deref(), r.deleted_local.len(), r.skipped), (Some("a"), 0, vec![s("a.md")]));
        assert_eq!(next, base);
        // gone there for real: a delete again
        let (_, r) = says(&t, &next, &Says { mem: Some(&mem), ..Default::default() }, ASK, "x");
        assert_eq!((t.read("a.md"), r.deleted_local), (None, vec![s("a.md")]));
    }
    #[test] fn a_file_missing_from_a_damaged_store_waits_for_the_user() {
        let (t, _, mem, base) = synced("damaged");
        for p in ["a.md", "c.md"] { mem.files.borrow_mut().remove(p); }
        let r = Says { mem: Some(&mem), unreadable: 1, ..Default::default() };
        let (next, rep) = says(&t, &base, &r, ASK, "x");
        assert_eq!((t.read("a.md").as_deref(), t.read("c.md").as_deref(), rep.held, next == base), (Some("a"), Some("c"), vec![s("a.md"), s("c.md")], true));
        assert!(rep.errors[0].contains("damaged"), "{:?}", rep.errors);
        // only what the user saw and let through goes
        let (_, rep) = says(&t, &base, &r, &Guard { allowed: &[s("c.md")], ..Guard { allow_deletes: false, allowed: &[], moved: &[], keep: &|_, _| Ok(()) } }, "x");
        assert_eq!((t.read("a.md").as_deref(), t.read("c.md"), rep.deleted_local), (Some("a"), None, vec![s("c.md")]));
    }
    #[test] fn a_restored_server_takes_nothing_back() {
        let (t, _, mem, base) = synced("restored");
        // the day since the backup: an edit, a new file and a delete, all synced; the server is then last night's
        t.put("a.md", "edited today");
        t.put("new.md", "made today");
        fs::remove_file(t.0.join("c.md")).unwrap();
        let mut today = base.clone();
        for (p, d) in [("a.md", "edited today"), ("new.md", "made today")] { today.insert(s(p), Entry { path: s(p), size: 0, mtime: 0, hash: sha256_hex(d.as_bytes()) }); }
        today.remove("c.md");
        let (next, r) = says(&t, &today, &Says { mem: Some(&mem), restored: true, ..Default::default() }, ASK, "x");
        assert!(r.restored && r.errors.is_empty() && r.deleted_local.is_empty() && r.deleted_remote.is_empty(), "{r:?}");
        assert_eq!((t.read("a.md").as_deref(), t.read("a (conflict srv x).md").as_deref(), t.read("new.md").as_deref(), t.read("c.md").as_deref()), (Some("edited today"), Some("a"), Some("made today"), Some("c")));
        assert_eq!((mem.read("a.md").as_deref(), mem.read("new.md").as_deref()), (Some("edited today"), Some("made today")));
        // settled on the new base: an ordinary round again
        let (_, r) = says(&t, &next, &Says { mem: Some(&mem), ..Default::default() }, ASK, "y");
        assert_eq!(r, Report::default());
        // a restored server that is empty gets everything; an empty folder here still stops the round
        let empty = Mem::default();
        let (_, r) = says(&t, &today, &Says { mem: Some(&empty), restored: true, ..Default::default() }, ASK, "x");
        assert!(r.errors.is_empty() && empty.read("a.md").is_some());
        let none = Tmp::new("restored-none");
        let (b, r) = says(&none, &today, &Says { mem: Some(&mem), restored: true, ..Default::default() }, ASK, "x");
        assert!(b == today && !r.restored && r.errors[0].contains("local side is empty"));
    }
    #[test] fn a_file_too_big_here_keeps_the_unchanged_shortcut() {
        let (t, _, mem, base) = synced("big");
        t.put("video.mov", "");
        File::options().write(true).open(t.0.join("video.mov")).unwrap().set_len(21 << 20).unwrap();
        let r = Says { mem: Some(&mem), same: true, ..Default::default() };
        let (next, rep) = says(&t, &base, &r, ASK, "x");
        assert_eq!((r.full.get(), rep.skipped, next == base), (0, vec![s("video.mov")], true));
        // a synced file that grew past the limit here is held, and nothing else asks for the whole list
        File::options().write(true).open(t.0.join("a.md")).unwrap().set_len(21 << 20).unwrap();
        assert_eq!(says(&t, &base, &r, ASK, "x").0, base);
        assert_eq!(r.full.get(), 0);
        t.put("c.md", "edited");
        says(&t, &base, &r, ASK, "x");
        assert_eq!((r.full.get(), mem.read("c.md").as_deref(), mem.read("a.md").as_deref()), (1, Some("edited"), Some("a")));
    }
    #[test] fn a_conflict_that_cannot_finish_makes_one_copy() {
        let (t, _, mem, base) = synced("one-copy");
        t.put("a.md", "mine");
        mem.set("a.md", "theirs");
        let r = Says { mem: Some(&mem), refuse: Cell::new(true), ..Default::default() };
        let mut b = base.clone();
        for stamp in ["10", "11", "12"] { b = says(&t, &b, &r, ASK, stamp).0; }
        let copies = |m: &Mem| m.files.borrow().keys().filter(|p| p.contains("(conflict")).cloned().collect::<Vec<_>>();
        assert_eq!(copies(&mem), vec![s("a (conflict srv 10).md")]);
        assert_eq!((t.read("a (conflict srv 10).md").as_deref(), t.read("a (conflict srv 11).md"), mem.read("a.md").as_deref()), (Some("theirs"), None, Some("theirs")));
        r.refuse.set(false);
        // another version there meanwhile is another copy: neither is lost
        mem.set("a.md", "theirs again");
        let (b, rep) = says(&t, &b, &r, ASK, "13");
        assert_eq!((rep.errors.len(), mem.read("a.md").as_deref(), t.read("a (conflict srv 13).md").as_deref()), (0, Some("mine"), Some("theirs again")));
        assert_eq!(says(&t, &b, &r, ASK, "14").1, Report::default());
    }
    #[test] fn a_replica_whose_last_file_went_is_emptied_there() {
        let (t, mem) = (Tmp::new("replica-empty"), Mem::default());
        t.put("plugin/x.md", "x");
        let go = |root: &Path, base: &Manifest| run(Mode::Replica, root, base, &mut Walker::default(), &Filter::default(), &mem, &|p| p.into(), &|_| false, ASK, &|_, _| {});
        let (base, _) = go(&t.0, &Manifest::new());
        // the folder itself gone is a missing disk, not a choice
        assert!(go(&t.0.join("gone"), &base).1.errors[0].contains("local side is empty") && mem.read("plugin/x.md").is_some());
        fs::remove_dir_all(t.0.join("plugin")).unwrap();
        let (next, r) = go(&t.0, &base);
        assert_eq!((r.errors.len(), mem.read("plugin/x.md"), next.len()), (0, None, 0));
    }

    const COPY: &str = "a (conflict srv 2026-10-02 1530).md";
    const OPEN: &Guard = &Guard { allow_deletes: true, allowed: &[], moved: &[], keep: &|_, _| Ok(()) };
    fn round_with(t: &Tmp, base: &Manifest, w: &mut Walker, mem: &Mem, g: &Guard) -> (Manifest, Report) {
        run(Mode::TwoWay, &t.0, base, w, &Filter::vault_default(), mem, &|p| conflict_copy(p, "srv", "2026-10-02 1530"), &|p| p.ends_with("MEMORY.md"), g, &|_, _| {})
    }
    fn round(t: &Tmp, base: &Manifest, w: &mut Walker, mem: &Mem) -> (Manifest, Report) { round_with(t, base, w, mem, OPEN) }
    // a second round plans nothing, keeps the base and reads no file again
    fn noop(t: &Tmp, base: &Manifest, w: &mut Walker, mem: &Mem) {
        let h = w.hashed;
        let (b, r) = round(t, base, w, mem);
        assert_eq!((r, &b, w.hashed), (Report::default(), base, h));
    }
    // four files, synced once
    fn synced(tag: &str) -> (Tmp, Walker, Mem, Manifest) {
        let (t, mut w, mem) = (Tmp::new(tag), Walker::default(), Mem::default());
        for (p, c) in [("a.md", "a"), ("Notes/b.md", "b"), ("c.md", "c"), ("MEMORY.md", "- a\n- b\n")] { t.put(p, c); }
        t.put(".obsidian/app.json", "{}");
        let (base, r) = round(&t, &Manifest::new(), &mut w, &mem);
        assert_eq!(r.pushed, vec!["MEMORY.md", "Notes/b.md", "a.md", "c.md"]);
        assert_eq!(mem.read("Notes/b.md").as_deref(), Some("b"));
        noop(&t, &base, &mut w, &mem);
        (t, w, mem, base)
    }

    #[test] fn first_sync_pushes_all() { synced("first"); }
    #[test] fn remote_edit_pulled() {
        let (t, mut w, mem, base) = synced("pull");
        mem.set("Notes/b.md", "remote b");
        let (base, r) = round(&t, &base, &mut w, &mem);
        assert_eq!((r.pulled, t.read("Notes/b.md").as_deref()), (vec![s("Notes/b.md")], Some("remote b")));
        noop(&t, &base, &mut w, &mem);
    }
    #[test] fn deletes_propagate_both_ways() {
        let (t, mut w, mem, base) = synced("delete");
        fs::remove_file(t.0.join("a.md")).unwrap();
        let (base, r) = round(&t, &base, &mut w, &mem);
        assert_eq!((r.deleted_remote, mem.read("a.md")), (vec![s("a.md")], None));
        noop(&t, &base, &mut w, &mem);
        mem.files.borrow_mut().remove("Notes/b.md");
        let (base, r) = round(&t, &base, &mut w, &mem);
        assert_eq!(r.deleted_local, vec![s("Notes/b.md")]);
        assert!(!t.0.join("Notes").exists()); // empty parent pruned
        noop(&t, &base, &mut w, &mem);
    }
    #[test] fn conflict_keeps_both_on_both_sides() {
        let (t, mut w, mem, base) = synced("conflict");
        t.put("a.md", "local a2");
        mem.set("a.md", "remote a2");
        let (base, r) = round(&t, &base, &mut w, &mem);
        assert_eq!(r.conflicts, vec![s(COPY)]);
        assert_eq!((t.read("a.md").as_deref(), t.read(COPY).as_deref()), (Some("local a2"), Some("remote a2")));
        assert_eq!((mem.read("a.md").as_deref(), mem.read(COPY).as_deref()), (Some("local a2"), Some("remote a2")));
        noop(&t, &base, &mut w, &mem);
    }
    #[test] fn index_merged_on_both_sides() {
        let (t, mut w, mem, base) = synced("merge");
        t.put("MEMORY.md", "- a\n- b\n- local\n");
        mem.set("MEMORY.md", "- a\n- remote\n- b\n");
        let (base, r) = round(&t, &base, &mut w, &mem);
        assert_eq!(r.merged, vec![s("MEMORY.md")]);
        let want = "- a\n- b\n- local\n- remote\n";
        assert_eq!((t.read("MEMORY.md").as_deref(), mem.read("MEMORY.md").as_deref()), (Some(want), Some(want)));
        noop(&t, &base, &mut w, &mem);
    }
    #[test] fn corrupt_get_is_an_error_and_retried() {
        let (t, mut w, mem, base) = synced("corrupt");
        mem.set("c.md", "remote c");
        mem.corrupt.set(true);
        let (b2, r) = round(&t, &base, &mut w, &mem);
        assert_eq!((r.errors.len(), r.pulled.len(), t.read("c.md").as_deref()), (1, 0, Some("c")));
        assert_eq!(b2["c.md"], base["c.md"]);
        let (base, r) = round(&t, &b2, &mut w, &mem);
        assert_eq!((r.pulled, t.read("c.md").as_deref()), (vec![s("c.md")], Some("remote c")));
        noop(&t, &base, &mut w, &mem);
    }
    #[test] fn stale_delete_fails_without_loss() {
        let (t, mut w, mem, base) = synced("stale");
        fs::remove_file(t.0.join("a.md")).unwrap();
        *mem.after_manifest.borrow_mut() = Some((s("a.md"), s("edited on the server meanwhile")));
        let (base, r) = round(&t, &base, &mut w, &mem);
        assert_eq!(r.errors.len(), 1);
        assert_eq!(mem.read("a.md").as_deref(), Some("edited on the server meanwhile"));
        let (base, r) = round(&t, &base, &mut w, &mem); // deleted here, modified there: the modification wins
        assert_eq!((r.pulled, t.read("a.md").as_deref()), (vec![s("a.md")], Some("edited on the server meanwhile")));
        noop(&t, &base, &mut w, &mem);
    }
    #[test] fn push_never_overwrites_an_edit_made_there_meanwhile() {
        let (t, mut w, mem, base) = synced("race");
        t.put("a.md", "edited here");
        *mem.after_manifest.borrow_mut() = Some((s("a.md"), s("the agent's edit"))); // between manifest and push
        let (base, r) = round(&t, &base, &mut w, &mem);
        assert_eq!((r.pushed.len(), r.errors.clone()), (0, vec![s("a.md: changed meanwhile")]));
        assert_eq!(mem.read("a.md").as_deref(), Some("the agent's edit"));
        let (base, r) = round(&t, &base, &mut w, &mem); // changed on both: both kept
        assert_eq!(r.conflicts, vec![s(COPY)]);
        assert_eq!((t.read("a.md").as_deref(), t.read(COPY).as_deref()), (Some("edited here"), Some("the agent's edit")));
        noop(&t, &base, &mut w, &mem);
        // a new file there with the same name, made meanwhile: not pushed over either
        t.put("new.md", "here");
        *mem.after_manifest.borrow_mut() = Some((s("new.md"), s("there")));
        let (_, r) = round(&t, &base, &mut w, &mem);
        assert_eq!((r.errors, mem.read("new.md").as_deref()), (vec![s("new.md: changed meanwhile")], Some("there")));
    }
    #[test] fn many_deletes_wait_for_the_user() {
        let (t, mut w, mem) = (Tmp::new("held"), Walker::default(), Mem::default());
        for i in 0..30 { t.put(&format!("n/{i:02}.md"), "x"); }
        let (base, _) = round(&t, &Manifest::new(), &mut w, &mem);
        let kept = RefCell::new(vec![]);
        let keep = |p: &str, d: &[u8]| { kept.borrow_mut().push((p.to_string(), d.to_vec())); Ok(()) };
        let shut = Guard { allow_deletes: false, allowed: &[], moved: &[], keep: &keep };
        // 6 of 30 gone there: a fifth, under the cap of 6, goes through, each kept first
        for i in 0..6 { mem.files.borrow_mut().remove(&format!("n/{i:02}.md")); }
        let (base, r) = round_with(&t, &base, &mut w, &mem, &shut);
        assert_eq!((r.deleted_local.len(), r.held.len(), kept.borrow().len()), (6, 0, 6));
        assert_eq!(kept.borrow()[0], (s("n/00.md"), b"x".to_vec()));
        // 7 of the 24 left: held, every round again, nothing deleted here
        for i in 6..13 { mem.files.borrow_mut().remove(&format!("n/{i:02}.md")); }
        let (base, r) = round_with(&t, &base, &mut w, &mem, &shut);
        assert_eq!((r.deleted_local.len(), r.held.len(), r.pulled.len()), (0, 7, 0));
        assert!(t.read("n/06.md").is_some());
        let (base, r) = round_with(&t, &base, &mut w, &mem, &shut);
        assert_eq!(r.held.len(), 7);
        let seen = r.held.clone();
        // the user lets those 7 through; meanwhile 7 more go there: only the ones the user saw pass, the rest stay held
        for i in 13..20 { mem.files.borrow_mut().remove(&format!("n/{i:02}.md")); }
        let (base, r) = round_with(&t, &base, &mut w, &mem, &Guard { allow_deletes: false, allowed: &seen, moved: &[], keep: &keep });
        assert_eq!((r.deleted_local.len(), r.held.len(), t.read("n/06.md"), t.read("n/13.md").is_some()), (7, 7, None, true));
        let (base, r) = round_with(&t, &base, &mut w, &mem, &Guard { allow_deletes: true, allowed: &[], moved: &[], keep: &keep });
        assert_eq!((r.deleted_local.len(), r.held.len()), (7, 0));
        noop(&t, &base, &mut w, &mem);
        // a Replica is not braked: its remote is only a copy
        for i in 20..30 { fs::remove_file(t.0.join(format!("n/{i:02}.md"))).unwrap(); }
        t.put("left.md", "x");
        let (_, r) = run(Mode::Replica, &t.0, &base, &mut w, &Filter::vault_default(), &mem, &|p| p.into(), &|_| false, &shut, &|_, _| {});
        assert_eq!((r.deleted_remote.len(), r.held.len()), (10, 0));
    }
    #[test] fn a_delete_whose_content_arrives_elsewhere_is_a_move() {
        let (t, mut w, mem) = (Tmp::new("renamed"), Walker::default(), Mem::default());
        for i in 0..30 { t.put(&format!("n/{i:02}.md"), &format!("note {i}")); }
        let (base, _) = round(&t, &Manifest::new(), &mut w, &mem);
        // 10 renamed there: over the cap of 6 as deletes, but each one's content comes back under its new name
        for i in 0..10 { let old = format!("n/{i:02}.md"); let text = mem.read(&old).unwrap(); mem.files.borrow_mut().remove(&old); mem.set(&format!("m/{i:02}.md"), &text); }
        let shut = Guard { allow_deletes: false, allowed: &[], moved: &[], keep: &|_, _| Ok(()) };
        let (_, r) = round_with(&t, &base, &mut w, &mem, &shut);
        assert_eq!((r.pulled.len(), r.deleted_local.len(), r.held.len()), (10, 10, 0), "{r:?}");
        // 10 deleted there with nothing arriving: held
        let (t2, mut w2, mem2) = (Tmp::new("deleted"), Walker::default(), Mem::default());
        for i in 0..30 { t2.put(&format!("n/{i:02}.md"), &format!("note {i}")); }
        let (base2, _) = round(&t2, &Manifest::new(), &mut w2, &mem2);
        for i in 0..10 { mem2.files.borrow_mut().remove(&format!("n/{i:02}.md")); }
        let (_, r) = round_with(&t2, &base2, &mut w2, &mem2, &shut);
        assert_eq!((r.deleted_local.len(), r.held.len()), (0, 10));
        // one arrival covers one delete: 3 identical deletes and 1 arrival leave 2 held; blank content is never a move
        let (t3, mut w3, mem3) = (Tmp::new("one-to-one"), Walker::default(), Mem::default());
        for i in 0..30 { let text = if i < 3 { "same".to_string() } else if i < 5 { "  \n".to_string() } else { format!("note {i}") }; t3.put(&format!("n/{i:02}.md"), &text); }
        let (base3, _) = round(&t3, &Manifest::new(), &mut w3, &mem3);
        // 8 deleted there (cap 6): the 3 identical, the 2 blank, 3 others; "same" arrives once, a blank once
        for i in 0..8 { mem3.files.borrow_mut().remove(&format!("n/{i:02}.md")); }
        mem3.set("m/a.md", "same");
        mem3.set("m/b.md", "  \n");
        let (_, r) = round_with(&t3, &base3, &mut w3, &mem3, &shut);
        // one of the 3 identical goes as the move, the other 2 and both blank ones are held with the 3 others
        assert_eq!((r.pulled.len(), r.deleted_local.len(), r.held.len()), (2, 1, 7), "{r:?}");
        assert!(r.held.contains(&"n/03.md".to_string()) && r.held.contains(&"n/04.md".to_string()), "blank content is never a move: {r:?}");
    }
    #[test] fn moved_files_pass_the_brake_only_as_remote_deletes_of_the_same_content() {
        let (t, mut w, mem) = (Tmp::new("moved"), Walker::default(), Mem::default());
        for i in 0..30 { t.put(&format!("n/{i:02}.md"), "x"); }
        let (base, _) = round(&t, &Manifest::new(), &mut w, &mem);
        let x = sha256_hex(b"x");
        // 10 moved here (over the cap of 6), one of them changed there since: that one is held, the 9 go
        for i in 0..10 { fs::remove_file(t.0.join(format!("n/{i:02}.md"))).unwrap(); }
        mem.set("n/09.md", "changed there");
        let moved: Vec<(String, String)> = (0..10).map(|i| (format!("n/{i:02}.md"), x.clone())).collect();
        let g = Guard { allow_deletes: false, allowed: &[], moved: &moved, keep: &|_, _| Ok(()) };
        let (base, r) = round_with(&t, &base, &mut w, &mem, &g);
        assert_eq!((r.deleted_remote.len(), r.held.is_empty()), (9, true));
        assert_eq!(mem.read("n/09.md").as_deref(), Some("changed there"));
        // the same list does not let deletes there through here
        for i in 10..20 { mem.files.borrow_mut().remove(&format!("n/{i:02}.md")); }
        let moved: Vec<(String, String)> = (10..20).map(|i| (format!("n/{i:02}.md"), x.clone())).collect();
        let g = Guard { allow_deletes: false, allowed: &[], moved: &moved, keep: &|_, _| Ok(()) };
        let (_, r) = round_with(&t, &base, &mut w, &mem, &g);
        assert_eq!((r.deleted_local.len(), r.held.len()), (0, 10));
    }
    #[test] fn restoring_held_deletes_is_dropping_them_from_the_base() {
        let (t, mut w, mem) = (Tmp::new("restore"), Walker::default(), Mem::default());
        for i in 0..10 { t.put(&format!("{i}.md"), "x"); }
        let (mut base, _) = round(&t, &Manifest::new(), &mut w, &mem);
        for i in 0..8 { mem.files.borrow_mut().remove(&format!("{i}.md")); }
        let shut = Guard { allow_deletes: false, allowed: &[], moved: &[], keep: &|_, _| Ok(()) };
        let (b2, r) = round_with(&t, &base, &mut w, &mem, &shut);
        assert_eq!(r.held.len(), 8);
        base = b2;
        for p in &r.held { base.remove(p); }
        let (base, r) = round_with(&t, &base, &mut w, &mem, &shut);
        assert_eq!((r.pushed.len(), r.held.len(), mem.files.borrow().len()), (8, 0, 10));
        noop(&t, &base, &mut w, &mem);
    }
    #[test] fn a_pull_that_empties_a_file_keeps_the_old_one_first() {
        let (t, mut w, mem, base) = synced("shrink");
        let long = "a line of a note that matters\n".repeat(10);
        t.put("c.md", &long);
        let (base, _) = round(&t, &base, &mut w, &mem);
        let kept = RefCell::new(vec![]);
        let keep = |p: &str, d: &[u8]| { kept.borrow_mut().push((p.to_string(), d.to_vec())); Ok(()) };
        mem.set("c.md", "short");
        let (base, r) = round_with(&t, &base, &mut w, &mem, &Guard { allow_deletes: false, allowed: &[], moved: &[], keep: &keep });
        assert_eq!((r.pulled, t.read("c.md").as_deref()), (vec![s("c.md")], Some("short")));
        assert_eq!(kept.borrow().as_slice(), [(s("c.md"), long.as_bytes().to_vec())]);
        // an ordinary edit there is no reason to keep anything
        mem.set("c.md", "short, and a bit longer");
        round_with(&t, &base, &mut w, &mem, &Guard { allow_deletes: false, allowed: &[], moved: &[], keep: &keep });
        assert_eq!(kept.borrow().len(), 1);
    }
    #[test] fn a_copy_that_cannot_be_kept_keeps_the_file() {
        let (t, mut w, mem, base) = synced("nokeep");
        mem.files.borrow_mut().remove("c.md");
        let (b2, r) = round_with(&t, &base, &mut w, &mem, &Guard { allow_deletes: false, allowed: &[], moved: &[], keep: &|_, _| Err(io::Error::other("disk full")) });
        assert_eq!((r.errors, t.read("c.md").as_deref()), (vec![s("c.md: keeping the old copy: disk full")], Some("c")));
        assert_eq!(b2["c.md"], base["c.md"], "retried next round");
    }
    #[test] fn empty_side_refused() {
        let (t, mut w, mem, base) = synced("empty");
        fs::remove_dir_all(&t.0).unwrap();
        let (b2, r) = round(&t, &base, &mut w, &mem);
        assert_eq!((r.errors.len(), &b2, mem.files.borrow().len()), (1, &base, 4));
    }

    // ---------- helpers

    #[test] fn windows_name_cases() {
        for ok in ["Notes/a.md", "System/rules/core/memory.md", "CONSOLE.md", "com10.md", "Nul cat.md", ".claude/x", "a b/c d.md", "Café.md", "LPT.md", "a~b.md", "x~"] {
            assert!(windows_name(ok), "{ok}");
        }
        for bad in ["a:b.md", "Notes/what?.md", "x*.md", "a<b", "a>b", "a|b", "say \"hi\".md", "tab\there", "trail.", "Notes /a.md", "dir./a.md",
            "CON", "con.md", "Notes/nul.txt", "AUX.tar.gz", "prn", "COM1.md", "lpt9", "com0", "COM\u{b9}.md", "NUL .md",
            "GIT~1/hooks/pre-commit", "System/SETTIN~1.JSO", "CLAUDE~1/settings.json", "draft~2.md"] {
            assert!(!windows_name(bad), "{bad}");
        }
    }
    #[test] fn safe_rel_cases() {
        for bad in ["../x", "/x", "a//b", "a\\b", "a/../b", "./a", "", "a/", "a\0b"] { assert!(!safe_rel(bad), "{bad}"); }
        assert!(safe_rel("Notes/A b.md"));
    }
    #[test] fn conflict_copy_cases() {
        assert_eq!(conflict_copy("Notes/A.md", "LServer", "2026-10-02 1530"), "Notes/A (conflict LServer 2026-10-02 1530).md");
        assert_eq!(conflict_copy("Makefile", "m", "s"), "Makefile (conflict m s)");
        assert_eq!(conflict_copy("x/.env", "m", "s"), "x/.env (conflict m s)");
        assert_eq!(conflict_copy("v1.2/notes", "m", "s"), "v1.2/notes (conflict m s)");
        assert_eq!(conflict_copy("a.tar.gz", "m", "s"), "a.tar (conflict m s).gz");
        assert_eq!(conflict_copy("Notes/A.md", "", "2026-10-02 1530"), "Notes/A (conflict 2026-10-02 1530).md", "without history");
    }
    #[test] fn merge_lines_cases() {
        assert_eq!(merge_lines("a\nb\n", "a\nc\n"), "a\nb\nc\n");
        assert_eq!(merge_lines("a\nb", "b\nc"), "a\nb\nc");
        assert_eq!(merge_lines("a\n", "a\n"), "a\n");
        assert_eq!(merge_lines("", "x\n"), "x\n");
        assert_eq!(merge_lines("", ""), "");
        assert_eq!(merge_lines("a\n\nb\n", "c\nc\n"), "a\n\nb\nc\n"); // local blank lines kept, a new line once
    }

    #[test]
    fn a_damaged_state_file_is_kept_aside() {
        let d = std::env::temp_dir().join(format!("relay-load-state-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = d.join("s.json");
        assert_eq!(load_state::<BTreeMap<String, String>>(&p), (BTreeMap::new(), None), "none yet");
        fs::write(&p, r#"{"key": "secret", "#).unwrap();
        let e = read_json_state::<BTreeMap<String, String>>(&p).unwrap_err();
        assert!(e.starts_with("s.json is damaged (line 1") && !e.contains("secret"), "{e}");
        let (v, aside) = load_state::<BTreeMap<String, String>>(&p);
        assert!(v.is_empty() && !p.exists());
        assert_eq!(fs::read_to_string(d.join(aside.unwrap())).unwrap(), r#"{"key": "secret", "#);
        fs::remove_dir_all(&d).ok();
    }
}
