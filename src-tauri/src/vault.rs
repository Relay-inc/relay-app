// Where the app finds things in a vault. Vaults differ, so settings.json keeps a mapping per vault
// ("vaults": {"/abs/vault": {"workState": "rel/path.md", ...}}), prefilled by `detect` when a folder
// is picked and editable in Settings. Paths are relative to the vault; an absolute one is used as is.

use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

/// The mapping keys: (key, is a folder, required). Only workState is required: it makes a folder a
/// vault. The others switch a feature off when missing, except reminders: the first one creates the file.
pub const KEYS: [(&str, bool, bool); 3] = [
    ("workState", false, true),  // the project tables per context
    ("reminders", false, false), // the reminder table, REMINDERS in the vault root when none is found
    ("notes", true, false),      // folder searched for project notes (## Open, Stand van zaken)
];
pub const REMINDERS: &str = "reminders.md";
/// The brain folder of the known layouts: System/ in the new one, Resources/Meta/Claude/ in the old one.
const BRAINS: [&str; 2] = ["System", "Resources/Meta/Claude"];

/// The path with symlinks resolved, or as given (without a trailing slash) when it does not exist.
pub fn canon(p: &str) -> String {
    fs::canonicalize(p).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| p.trim_end_matches('/').to_string())
}

/// The path with symlinks resolved, or as given when it does not exist.
pub fn canon_path(p: &Path) -> PathBuf { fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()) }

/// `p` relative to `root`, or as given when it is not inside.
pub fn rel_to(root: &Path, p: &Path) -> String { p.strip_prefix(root).unwrap_or(p).to_string_lossy().into_owned() }

/// A mapped path as an absolute one.
pub fn resolve(vault: &str, rel: &str) -> PathBuf {
    if rel.starts_with('/') { PathBuf::from(rel) } else { Path::new(vault).join(rel) }
}

/// `p` relative to the (canonical) vault, symlinks resolved when the target stays inside the vault,
/// so Resources/Meta/Claude/reminders.md becomes the file it links to.
fn rel(root: &Path, p: &Path) -> String {
    let real = canon_path(p);
    let r = real.strip_prefix(root).or_else(|_| p.strip_prefix(root)).map(Path::to_path_buf).unwrap_or(real);
    r.to_string_lossy().into_owned()
}

/// Breadth-first walk over a workspace's files, shallowest first, until `f` returns true. Skips hidden folders,
/// archives and node_modules, does not follow symlinks (no loops).
fn walk(root: &Path, f: impl FnMut(&Path, &str) -> bool) -> Option<PathBuf> { walk_to(root, usize::MAX, usize::MAX, f) }
/// The same, at most `deep` folders down and `most` folders in all.
fn walk_to(root: &Path, deep: usize, most: usize, mut f: impl FnMut(&Path, &str) -> bool) -> Option<PathBuf> {
    let mut queue = std::collections::VecDeque::from([(root.to_path_buf(), 0)]);
    let mut seen = 0;
    while let Some((dir, depth)) = queue.pop_front() {
        seen += 1;
        if seen > most { return None; }
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        let mut subs = vec![];
        for e in rd.flatten() {
            let (n, Ok(ft)) = (e.file_name().to_string_lossy().into_owned(), e.file_type()) else { continue };
            if ft.is_file() && f(&e.path(), &n) { return Some(e.path()); }
            if ft.is_dir() && depth < deep && !n.starts_with('.') && !["node_modules", "_archive"].contains(&n.as_str()) { subs.push(e.path()); }
        }
        subs.sort();
        queue.extend(subs.into_iter().map(|p| (p, depth + 1)));
    }
    None
}
/// A file by its name in any folder the user picked, which may be a whole disk: hence the limits.
fn scan(root: &Path, name: &str) -> Option<PathBuf> { walk_to(root, 6, 5000, |_, n| n == name) }

/// Every note in the vault, relative to it, so a conversation only links what is there.
pub fn notes(vault: &str) -> (String, Vec<String>) {
    let root = PathBuf::from(canon(vault));
    let mut out = vec![];
    // the walk starts at the canonical root and follows no symlink, so a file's path is already its real one
    walk(&root, |p, n| { if n.ends_with(".md") { out.push(rel_to(&root, p)); } false });
    (root.to_string_lossy().into_owned(), out)
}

/// A note a conversation points at, as (path relative to the vault, its text). `target` is a path,
/// relative to the vault or absolute, with or without `.md`, or a bare wikilink name found by `walk`.
/// Only markdown files inside the vault (symlinks resolved) are read, so a link cannot reach ~/.ssh.
pub fn note(vault: &str, target: &str) -> Option<(String, String)> {
    let root = PathBuf::from(canon(vault));
    let t = target.trim();
    if t.is_empty() { return None; }
    let md = if t.ends_with(".md") { t.to_string() } else { format!("{t}.md") };
    let p = [t, md.as_str()].iter().map(|c| root.join(c)).find(|p| p.is_file())
        .or_else(|| if t.contains('/') { None } else { walk(&root, |_, n| n == md) })?;
    let real = fs::canonicalize(p).ok()?;
    if !real.starts_with(&root) || real.extension()? != "md" || fs::metadata(&real).ok()?.len() > 2_000_000 { return None; }
    Some((rel(&root, &real), fs::read_to_string(&real).ok()?))
}

/// A note's frontmatter lines (without the fences) and what follows the closing fence, None without frontmatter. A note
/// with Windows line endings has frontmatter too: its lines are read with `lines()`.
pub(crate) fn split(text: &str) -> Option<(&str, &str)> {
    let (fm, rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))?.split_once("\n---")?;
    Some((fm.strip_suffix('\r').unwrap_or(fm), rest))
}
/// The line ending of a text, by its first line.
pub(crate) fn eol(text: &str) -> &'static str { if text.lines().next().is_some_and(|l| text[l.len()..].starts_with("\r\n")) { "\r\n" } else { "\n" } }

/// The value of a frontmatter key (one-line scalar, quotes off), None without the key or with an empty value.
pub(crate) fn field(fm: &str, key: &str) -> Option<String> {
    fm.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':')).map(|v| unquote(v.trim())).filter(|v| !v.is_empty())
}

/// The meeting note of calendar event `event` (its id), as a path relative to the vault: the note whose frontmatter
/// `event:` is it, found among the notes named after the meeting's `day` (YYYY-MM-DD) only, so a rename of the event
/// still finds it and a poll stays cheap.
pub fn note_by_event(vault: &str, day: &str, event: &str) -> Option<String> {
    let root = PathBuf::from(canon(vault));
    if day.is_empty() || event.is_empty() { return None; }
    let hit = |p: &Path, n: &str| n.starts_with(day) && n.ends_with(".md") && fs::read_to_string(p).ok().is_some_and(|t| split(&t).and_then(|(h, _)| field(h, "event")).as_deref() == Some(event));
    // the meetings' own folder first; the whole vault for a note made before there was one, or moved elsewhere
    let home = crate::homes::year_of(day).map(|y| crate::homes::home(&root, "meeting", y));
    let mut entries = home.and_then(|h| fs::read_dir(h).ok()).into_iter().flatten().flatten();
    let found = entries.find_map(|e| { let p = e.path(); hit(&p, &e.file_name().to_string_lossy()).then_some(p) })
        .or_else(|| walk(&root, hit))?;
    Some(rel(&root, &found))
}

/// A note's text as Relay last read or wrote it: what `write_note` compares the file with before writing over it.
pub fn text_hash(text: &str) -> String { relay_remote::sync::sha256_hex(text.as_bytes()) }

/// `change` over the text of a file Relay keeps with others (the project table, a note's frontmatter): one at a time,
/// written whole through a temporary file, and `Err("changed")` when someone else wrote it meanwhile.
pub(crate) fn edit(file: &Path, change: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let read = || fs::read_to_string(file).map_err(|e| e.to_string());
    let was = read()?;
    let new = change(&was)?;
    if new == was { return Ok(()); }
    if read()? != was { return Err("changed".into()); }
    crate::util::write_file(file, new)
}

/// Writes a page's text over an existing note of one of `roots` (the main vault first, then the other workspace
/// folders): `target` relative to the main vault or absolute in another one, as `note` and `read_note` give it. Refused
/// when the file is not a `.md` inside one of the roots once links are resolved (a link out of the vault is never
/// written through), and, unless `force`, when the file is no longer the text with hash `expect` (changed on disk):
/// `Err("changed")`. Written to a temporary file next to it, then renamed over it. Returns the new text's hash.
pub fn write_note(roots: &[String], target: &str, text: &str, expect: &str, force: bool) -> Result<String, String> {
    let main = roots.first().map(|r| PathBuf::from(canon(r))).ok_or("no vault")?;
    let asked = if target.starts_with('/') { PathBuf::from(target) } else { main.join(target) };
    let real = fs::canonicalize(&asked).map_err(|_| format!("not found: {target}"))?;
    let inside = roots.iter().any(|r| real.starts_with(canon(r)));
    if !inside || real.extension().is_none_or(|e| e != "md") || !real.is_file() {
        return Err(format!("not a note of this workspace: {target}"));
    }
    if !force && text_hash(&fs::read_to_string(&real).map_err(|e| e.to_string())?) != expect {
        return Err("changed".into());
    }
    crate::util::write_file(&real, text)?;
    Ok(text_hash(text))
}

/// The values a frontmatter key has across a workspace's notes, most used first (at most 40): what a page's property
/// offers to pick from. Only one-line `key: value` scalars count; quotes are taken off.
pub fn property_values(root: &str, key: &str) -> Vec<String> {
    let root = PathBuf::from(canon(root));
    let mut count: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    walk(&root, |p, n| {
        if !n.ends_with(".md") { return false; }
        let Ok(text) = fs::read_to_string(p) else { return false };
        let Some((fm, _)) = split(&text) else { return false };
        for line in fm.lines() {
            let Some(v) = field(line, key) else { continue };
            if !v.starts_with('[') && !v.starts_with('<') { *count.entry(v).or_default() += 1; }
        }
        false
    });
    let mut values: Vec<(String, usize)> = count.into_iter().collect();
    values.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    values.into_iter().take(40).map(|(v, _)| v).collect()
}

/// Guess the mapping of a vault: the known layouts first, then a search for the files by name.
/// Returns the canonical vault path and the mapping ("" where nothing was found).
pub fn detect(vault: &str) -> (String, Value) {
    let v = canon(vault);
    let root = PathBuf::from(&v);
    let brains: Vec<PathBuf> = BRAINS.iter().map(|b| root.join(b)).filter(|b| b.is_dir()).collect();
    let in_brain = |sub: &str| brains.iter().map(|b| b.join(sub)).find(|p| p.exists());
    let work = in_brain("rules/core/work-state.md").or_else(|| scan(&root, "work-state.md"));
    let next_to_work = |name: &str| work.as_ref().and_then(|w| w.parent()).map(|d| d.join(name)).filter(|p| p.is_file());
    let reminders = in_brain("reminders.md").or_else(|| next_to_work("reminders.md")).or_else(|| scan(&root, "reminders.md"));
    let notes = Some(root.join("Contexts")).filter(|p| p.is_dir());
    let r = |p: Option<PathBuf>| json!(p.map(|p| rel(&root, &p)).unwrap_or_default());
    let reminders = json!(reminders.map_or(REMINDERS.into(), |p| rel(&root, &p)));
    (v, json!({"workState": r(work), "reminders": reminders, "notes": r(notes)}))
}

/// The detected mapping with the stored one on top, keeping only known keys with text values.
pub fn merge(detected: &Value, stored: &Value) -> Value {
    let mut m = Map::new();
    for (k, _, _) in KEYS {
        let s = stored[k].as_str().or(detected[k].as_str()).unwrap_or("").trim();
        m.insert(k.into(), json!(if s.is_empty() && k == "reminders" { REMINDERS } else { s }));
    }
    Value::Object(m)
}

/// Which mapped paths exist, and whether the vault is usable (its work-state is there).
pub fn status(vault: &str, map: &Value) -> Value {
    let mut found = Map::new();
    for (k, dir, _) in KEYS {
        let p = map[k].as_str().unwrap_or("");
        let f = !vault.is_empty() && !p.is_empty() && { let a = resolve(vault, p); if dir { a.is_dir() } else { a.is_file() } };
        found.insert(k.into(), json!(f));
    }
    let ok = KEYS.iter().all(|(k, _, req)| !req || found[*k] == true) && Path::new(vault).is_dir();
    json!({"vault": vault, "map": map, "found": found, "ok": ok})
}

/// Where the starter vault goes on a first start: in the home folder, not in ~/Documents, which macOS guards with
/// a permission prompt.
pub const DEFAULT_DIR: &str = "Relay";

/// Copies the starter vault (the app's resources/default-vault) to `dest` and makes it work: hooks and scripts
/// executable, `.claude` a link to `System`, where Claude Code reads the settings, hooks and skills. A `dest`
/// that already holds a vault stays as it is (a second first start), any other folder with visible files in it is
/// refused with the key err.vault_dest_used.
pub fn create_default(template: &Path, dest: &Path) -> Result<(), String> { create(template, None, dest) }
/// What the team starter leaves out of the starter vault: the parts about one person. A shared vault is the team's.
pub const TEAM_DROP: [&str; 3] = ["System/rules/core/user-profile.md", "System/rules/personal", "Contexts/Personal"];
/// The team starter, what a shared vault made in an empty folder starts as (docs/workspaces.md): the starter vault
/// without TEAM_DROP, with the team overlay (the app's resources/team-vault: CLAUDE.md, team.md, the team setup skill)
/// copied over it. Otherwise as `create_default`.
pub fn create_team(template: &Path, overlay: &Path, dest: &Path) -> Result<(), String> { create(template, Some(overlay), dest) }
/// What the team starter's session log asks of each entry, and what it asks in a workspace made without history
/// (docs/workspaces.md): no member's name.
const LOG_WITH_NAME: &str = "what the member came in to do (with their name)";
const LOG_WITHOUT_NAME: &str = "what the member came in to do (no names: this workspace keeps no record of who did what)";
/// The team starter in `dest`, made without history: its session protocol asks for no name in `Log.md`.
pub fn without_names(dest: &Path) -> Result<(), String> {
    let p = dest.join("System/rules/core/session-protocol.md");
    let s = fs::read_to_string(&p).map_err(|e| e.to_string())?;
    if !s.contains(LOG_WITH_NAME) { return Ok(()); }
    relay_remote::sync::write_atomic(&p, s.replace(LOG_WITH_NAME, LOG_WITHOUT_NAME).as_bytes(), None).map(|_| ()).map_err(|e| e.to_string())
}
fn create(template: &Path, overlay: Option<&Path>, dest: &Path) -> Result<(), String> {
    if dest.join("System/rules/core/work-state.md").is_file() { return Ok(()); }
    // hidden files (.DS_Store) do not count, someone else's notes do
    if fs::read_dir(dest).is_ok_and(|d| d.flatten().any(|e| !e.file_name().to_string_lossy().starts_with('.'))) { return Err("err.vault_dest_used".into()); }
    copy_dir(template, dest).map_err(|e| e.to_string())?;
    if let Some(o) = overlay {
        for d in TEAM_DROP {
            let p = dest.join(d);
            if p.is_dir() { fs::remove_dir_all(&p) } else if p.exists() { fs::remove_file(&p) } else { Ok(()) }.map_err(|e| e.to_string())?;
        }
        copy_dir(o, dest).map_err(|e| e.to_string())?;
    }
    for sub in ["System/hooks", "System/scripts"] {
        for e in fs::read_dir(dest.join(sub)).map_err(|e| e.to_string())?.flatten() {
            crate::platform::set_mode(&e.path(), 0o755).map_err(|e| e.to_string())?;
        }
    }
    let link = dest.join(".claude");
    if !crate::platform::dir_link_ok(&link) { crate::platform::dir_link("System", &link).map_err(|e| e.to_string())?; }
    Ok(())
}

/// Marks a skill folder in a shared vault as Relay's copy (`place_skills`), with a line for whoever opens it.
const SKILL_MARK: (&str, &str) = (".relay-skill", "Relay's copy of this skill, rewritten when Relay's changes. To change it, copy the folder under another name.\n");
/// Relay's own skills in a shared vault's System/skills. Skills never sync (a member's code may not run on another
/// Mac), so each Mac gets the team starter's skills from the app (the starter vault's, with the overlay's on top),
/// written only where a file differs. A folder of the same name is Relay's when it has SKILL_MARK, or is empty, or is a
/// bundled copy as it was made (the team starter's, or the personal starter's in a vault an older Relay started as one).
/// Any other folder is the user's own and stays as it is, as does a link (it leads out of the vault).
/// Writes files only, nothing here runs anything from the vault.
pub fn place_skills(template: &Path, overlay: &Path, vault: &Path) -> std::io::Result<()> {
    let (personal, team, skills) = (template.join("System/skills"), overlay.join("System/skills"), vault.join("System/skills"));
    // no link anywhere from the vault down to what is written: a conversation in the vault could aim one out of it
    let linked = |p: &Path| p.strip_prefix(vault).is_ok_and(|r| {
        let mut at = vault.to_path_buf();
        r.components().any(|c| { at.push(c); fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) })
    });
    let write = |p: &Path, d: &[u8]| -> std::io::Result<()> { if linked(p) { return Ok(()); } relay_remote::sync::write_atomic(p, d, None) };
    if linked(&skills) { return Ok(()); }
    let dirs = |d: &Path| fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name());
    let names: std::collections::BTreeSet<_> = dirs(&personal).chain(dirs(&team)).collect();
    for name in names {
        let base = files(&personal.join(&name));
        let mut want = base.clone();
        want.extend(files(&team.join(&name)));
        let dir = skills.join(&name);
        if linked(&dir) { continue; }
        let have = files(&dir);
        let marked = fs::symlink_metadata(dir.join(SKILL_MARK.0)).is_ok_and(|m| m.is_file());
        if !marked && !have.is_empty() && have != want && have != base { continue; }
        for (rel, data) in &want {
            if have.get(rel) == Some(data) { continue; }
            write(&dir.join(rel), data)?;
        }
        if !marked { write(&dir.join(SKILL_MARK.0), SKILL_MARK.1.as_bytes())?; }
    }
    Ok(())
}
/// The files under `dir` by their path in it, hidden ones (the mark, .DS_Store) and links left out.
fn files(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let (Ok(t), n) = (e.file_type(), e.file_name()) else { continue };
            if n.to_string_lossy().starts_with('.') { continue; }
            if t.is_dir() { todo.push(e.path()); } else if t.is_file() {
                if let (Ok(r), Ok(data)) = (e.path().strip_prefix(dir), fs::read(e.path())) { out.insert(r.to_string_lossy().into_owned(), data); }
            }
        }
    }
    out
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if e.file_type()?.is_dir() { copy_dir(&e.path(), &target)?; } else { fs::copy(e.path(), target)?; }
    }
    Ok(())
}


/// A frontmatter value without its YAML quotes.
pub(crate) fn unquote(v: &str) -> String {
    if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') { v[1..v.len() - 1].replace("''", "'") }
    else if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') { v[1..v.len() - 1].replace("\\\"", "\"") }
    else { v.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_in_a_deep_folder_is_listed_and_opened() {
        let d = tmp("deep");
        put(&d, "1/2/3/4/5/6/7/8/Deep.md", "deep");
        put(&d, "1/_archive/Old.md", "");
        put(&d, "node_modules/x/README.md", "");
        assert_eq!(notes(&d.to_string_lossy()).1, ["1/2/3/4/5/6/7/8/Deep.md"]);
        assert_eq!(note(&d.to_string_lossy(), "Deep").unwrap().1, "deep");
    }

    #[test]
    fn an_edit_never_writes_over_someone_elses() {
        let p = tmp("edit").join("a.md");
        fs::write(&p, "one\n").unwrap();
        edit(&p, |t| Ok(format!("{t}two\n"))).unwrap();
        assert_eq!(edit(&p, |t| { fs::write(&p, "theirs\n").unwrap(); Ok(format!("{t}three\n")) }), Err("changed".into()));
        assert_eq!(edit(&p, |_| Err("no".into())), Err("no".into()));
        assert_eq!(fs::read_to_string(&p).unwrap(), "theirs\n");
    }
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vault-detect-{name}-{}", std::process::id()));
        fs::remove_dir_all(&d).ok();
        fs::create_dir_all(&d).unwrap();
        fs::canonicalize(d).unwrap()
    }
    fn touch(root: &Path, rel: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "").unwrap();
    }
    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    #[test]
    fn a_meeting_note_is_found_by_its_event_in_the_days_notes_whatever_its_name() {
        let d = tmp("event");
        let v = d.to_str().unwrap();
        put(&d, "Calendar/2026-11-04 Renamed sync.md", "---\ntype: Meeting\nevent: \"abc@100\"\n---\n# x\n");
        put(&d, "Calendar/2026-11-04 Other.md", "---\nevent: abc@200\n---\n");
        put(&d, "Calendar/2026-11-05 Later.md", "---\nevent: \"abc@300\"\n---\n");
        assert_eq!(note_by_event(v, "2026-11-04", "abc@100").as_deref(), Some("Calendar/2026-11-04 Renamed sync.md"));
        assert_eq!(note_by_event(v, "2026-11-04", "abc@200").as_deref(), Some("Calendar/2026-11-04 Other.md"));
        // another day's note is not read, and an unknown id finds nothing
        assert_eq!(note_by_event(v, "2026-11-04", "abc@300"), None);
        assert_eq!(note_by_event(v, "2026-11-04", "nope"), None);
        // in the meetings' folder
        put(&d, "Calendar/Meetings/2026/2026-11-04 Beacon sync.md", "---\nevent: \"abc@400\"\n---\n");
        assert_eq!(note_by_event(v, "2026-11-04", "abc@400").as_deref(), Some("Calendar/Meetings/2026/2026-11-04 Beacon sync.md"));
    }

    fn det(root: &Path) -> Value { let (v, m) = detect(root.to_str().unwrap()); status(&v, &m) }

    #[test]
    fn new_system_layout() {
        let d = tmp("system");
        for f in ["System/rules/core/work-state.md", "System/reminders.md", "System/scripts/reminder-digest.py", "Contexts/Bluebird/Portfolio/X.md"] { touch(&d, f); }
        let s = det(&d);
        assert_eq!(s["map"], json!({"workState": "System/rules/core/work-state.md", "reminders": "System/reminders.md", "notes": "Contexts"}));
        assert_eq!(s["ok"], true);
    }

    #[test]
    fn old_resources_layout() {
        let d = tmp("old");
        for f in ["Resources/Meta/Claude/rules/core/work-state.md", "Resources/Meta/Claude/reminders.md"] { touch(&d, f); }
        let s = det(&d);
        assert_eq!(s["map"]["workState"], "Resources/Meta/Claude/rules/core/work-state.md");
        assert_eq!(s["map"]["reminders"], "Resources/Meta/Claude/reminders.md");
        assert_eq!(s["ok"], true);
    }

    #[cfg(unix)] // a symlink or a Unix file mode, which a Windows test cannot make or read
    #[test]
    fn scanned_layout_with_symlinks() {
        // work-state outside the brain, reminders.md in the brain a symlink to the real file
        let d = tmp("scan");
        for f in ["Contexts/Personal/State/work-state.md", "Contexts/Personal/State/reminders.md", "Resources/Meta/Claude/rules/core/hard-walls.md"] { touch(&d, f); }
        symlink(d.join("Contexts/Personal/State/reminders.md"), d.join("Resources/Meta/Claude/reminders.md")).unwrap();
        symlink("Resources/Meta/Claude", d.join(".claude")).unwrap();
        // the vault picked through a symlink resolves to the real folder
        let link = tmp("scan-link").join("v");
        symlink(&d, &link).unwrap();
        let (v, m) = detect(link.to_str().unwrap());
        assert_eq!(v, d.to_str().unwrap());
        assert_eq!(m["workState"], "Contexts/Personal/State/work-state.md");
        assert_eq!(m["reminders"], "Contexts/Personal/State/reminders.md");
        assert_eq!(status(&v, &m)["ok"], true);
    }

    #[test]
    fn reminders_default_to_the_vault_root() {
        let d = tmp("norem");
        touch(&d, "System/rules/core/work-state.md");
        let s = det(&d);
        assert_eq!(s["map"]["reminders"], REMINDERS); // created by the first reminder
        assert_eq!(s["found"]["reminders"], false);
        assert_eq!(merge(&json!({}), &json!({"reminders": ""}))["reminders"], REMINDERS); // older settings stored ""
        assert_eq!(s["ok"], true);
    }

    #[test]
    fn not_a_vault() {
        let d = tmp("empty");
        touch(&d, "notes/a.md");
        let s = det(&d);
        assert_eq!(s["ok"], false);
        assert_eq!(status("", &json!({}))["ok"], false);
    }

    #[test]
    fn stored_overrides_win() {
        let d = tmp("merge");
        touch(&d, "System/rules/core/work-state.md");
        touch(&d, "Elsewhere/reminders.md");
        let (v, m) = detect(d.to_str().unwrap());
        let m = merge(&m, &json!({"reminders": "Elsewhere/reminders.md", "bogus": "x"}));
        assert_eq!(m["reminders"], "Elsewhere/reminders.md");
        assert!(m.get("bogus").is_none());
        assert_eq!(status(&v, &m)["found"]["reminders"], true);
    }

    // Alex's real vault, read-only; skipped where it does not exist
    #[test]
    fn real_vault_of_maintainer() {
        let v = "/Users/alex/vault";
        if !Path::new(v).is_dir() { return; }
        let (v, m) = detect(v);
        println!("{v}: {m}");
        assert_eq!(m["workState"], "Contexts/Personal/State/work-state.md");
        assert_eq!(m["reminders"], "Contexts/Personal/State/reminders.md");
        assert_eq!(status(&v, &m)["ok"], true);
    }
    #[cfg(unix)] // a symlink or a Unix file mode, which a Windows test cannot make or read
    #[test]
    fn note_stays_in_the_vault() {
        let d = tmp("note");
        let v = d.to_str().unwrap();
        fs::create_dir_all(d.join("Contexts/A")).unwrap();
        fs::write(d.join("Contexts/A/Plan.md"), "# Plan").unwrap();
        fs::write(d.join("secret.txt"), "x").unwrap();
        let out = tmp("note-out");
        fs::write(out.join("Out.md"), "x").unwrap();
        symlink(out.join("Out.md"), d.join("Link.md")).unwrap();
        let ok = Some(("Contexts/A/Plan.md".to_string(), "# Plan".to_string()));
        assert_eq!(note(v, "Contexts/A/Plan.md"), ok);
        assert_eq!(note(v, "Contexts/A/Plan"), ok);
        assert_eq!(note(v, &format!("{v}/Contexts/A/Plan.md")), ok);
        assert_eq!(note(v, "Plan"), ok); // a wikilink name
        assert_eq!(notes(v).1, vec!["Contexts/A/Plan.md"]); // not the symlink, not secret.txt
        for bad in ["secret.txt", "../note-out/Out.md", "Link.md", out.join("Out.md").to_str().unwrap(), "Nope", "A/Nope", ""] {
            assert_eq!(note(v, bad), None, "{bad}");
        }
    }

    #[test]
    fn default_vault_is_copied_once_and_works() {
        let tpl = tmp("tpl");
        for f in ["System/rules/core/work-state.md", "System/hooks/check.sh", "System/scripts/index.py", ".relay/config.json"] { touch(&tpl, f); }
        let dest = tmp("dest").join("Relay");
        create_default(&tpl, &dest).unwrap();
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(dest.join("System/hooks/check.sh")).unwrap().permissions()) & 0o777, 0o755);
        assert_eq!(fs::read_link(dest.join(".claude")).unwrap(), PathBuf::from("System"));
        assert!(dest.join(".relay/config.json").is_file());
        assert_eq!(det(&dest)["ok"], true);
        // a second first start keeps the vault and what was written in it
        fs::write(dest.join("System/rules/core/work-state.md"), "mine").unwrap();
        create_default(&tpl, &dest).unwrap();
        assert_eq!(fs::read_to_string(dest.join("System/rules/core/work-state.md")).unwrap(), "mine");
        // a folder with other files in it is never overwritten
        let used = tmp("used");
        touch(&used, "notes.txt");
        assert_eq!(create_default(&tpl, &used), Err("err.vault_dest_used".into()));
        // a folder with only hidden files counts as empty
        let hidden = tmp("hidden");
        touch(&hidden, ".DS_Store");
        create_default(&tpl, &hidden).unwrap();
        assert!(hidden.join("System/rules/core/work-state.md").is_file());
    }

    #[test]
    fn shipped_template_is_a_vault() {
        let tpl = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/default-vault");
        let dest = tmp("shipped").join("Relay");
        create_default(&tpl, &dest).unwrap();
        let s = det(&dest);
        assert_eq!(s["ok"], true, "{s}");
        // Codex and OpenCode read AGENTS.md: it points at the shared rules, it does not copy them
        let agents = fs::read_to_string(dest.join("AGENTS.md")).unwrap();
        assert!(agents.contains("CLAUDE.md") && agents.contains("System/rules/core/"));
        assert_eq!(s["map"], json!({"workState": "System/rules/core/work-state.md", "reminders": "System/reminders.md", "notes": "Contexts"}));
    }

    fn shipped(name: &str) -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("resources").join(name) }

    #[test]
    fn a_shared_vault_starts_as_the_team_starter() {
        let dest = tmp("team").join("Team");
        create_team(&shipped("default-vault"), &shipped("team-vault"), &dest).unwrap();
        assert_eq!(det(&dest)["ok"], true);
        assert!(dest.join("AGENTS.md").is_file());
        assert!(dest.join("System/rules/core/team.md").is_file() && dest.join("System/rules/core/hard-walls.md").is_file());
        for d in TEAM_DROP { assert!(!dest.join(d).exists(), "{d}"); }
        assert!(fs::read_to_string(dest.join("System/skills/setup/SKILL.md")).unwrap().contains("team.md"));
        assert!(!fs::read_to_string(dest.join(".relay/config.json")).unwrap().contains("Personal"));
        assert_eq!(fs::read_link(dest.join(".claude")).unwrap(), PathBuf::from("System"));
        // made without history: the session log asks for no member's name
        let log = || fs::read_to_string(dest.join("System/rules/core/session-protocol.md")).unwrap();
        assert!(log().contains(LOG_WITH_NAME), "the starter's line, or without_names changes nothing");
        without_names(&dest).unwrap();
        assert!(!log().contains("with their name") && log().contains(LOG_WITHOUT_NAME));
        // the personal first start is as it was
        let own = tmp("own").join("Relay");
        create_default(&shipped("default-vault"), &own).unwrap();
        assert!(own.join("System/rules/core/user-profile.md").is_file() && !own.join("System/rules/core/team.md").exists());
    }

    #[cfg(unix)] // a symlink or a Unix file mode, which a Windows test cannot make or read
    #[test]
    fn relays_skills_go_into_a_shared_vault_and_the_users_stay() {
        let (tpl, team) = (shipped("default-vault"), shipped("team-vault"));
        let want = fs::read_to_string(team.join("System/skills/setup/SKILL.md")).unwrap();
        let v = tmp("skills");
        // a joined vault has no skills: Relay's come in, marked
        place_skills(&tpl, &team, &v).unwrap();
        assert_eq!(fs::read_to_string(v.join("System/skills/setup/SKILL.md")).unwrap(), want);
        assert!(v.join("System/skills/meeting-notes/SKILL.md").is_file() && v.join("System/skills/setup/.relay-skill").is_file());
        // a Relay copy that changed (an older Relay's) is brought up to date
        fs::write(v.join("System/skills/setup/SKILL.md"), "older").unwrap();
        place_skills(&tpl, &team, &v).unwrap();
        assert_eq!(fs::read_to_string(v.join("System/skills/setup/SKILL.md")).unwrap(), want);
        // a vault started as a personal one: its unmarked personal setup is Relay's too and becomes the team's
        let p = tmp("skills-personal");
        create_default(&tpl, &p).unwrap();
        place_skills(&tpl, &team, &p).unwrap();
        assert_eq!(fs::read_to_string(p.join("System/skills/setup/SKILL.md")).unwrap(), want);
        // the user's own skill of the same name, unmarked: left alone, and nothing marks it
        let u = tmp("skills-user");
        touch(&u, "System/skills/setup/SKILL.md");
        fs::write(u.join("System/skills/setup/SKILL.md"), "mine").unwrap();
        place_skills(&tpl, &team, &u).unwrap();
        assert_eq!(fs::read_to_string(u.join("System/skills/setup/SKILL.md")).unwrap(), "mine");
        assert!(!u.join("System/skills/setup/.relay-skill").exists() && u.join("System/skills/stress-test/SKILL.md").is_file());
        // a link a conversation put in the vault is never written through: not at the file, not at a folder above it
        let out = tmp("skills-outside");
        fs::write(out.join("target"), "untouched").unwrap();
        let l = tmp("skills-link");
        place_skills(&tpl, &team, &l).unwrap();
        fs::remove_file(l.join("System/skills/setup/SKILL.md")).unwrap();
        std::os::unix::fs::symlink(out.join("target"), l.join("System/skills/setup/SKILL.md")).unwrap();
        fs::remove_dir_all(l.join("System/skills/stress-test")).unwrap();
        std::os::unix::fs::symlink(&out, l.join("System/skills/stress-test")).unwrap();
        place_skills(&tpl, &team, &l).unwrap();
        assert_eq!(fs::read_to_string(out.join("target")).unwrap(), "untouched");
        assert!(!out.join("SKILL.md").exists() && !out.join(".relay-skill").exists());
    }

    #[test]
    fn property_values_counts_a_keys_scalar_values() {
        let d = tmp("propvalues");
        fs::create_dir_all(d.join("a")).unwrap();
        fs::write(d.join("a/one.md"), "---\nstatus: Active\n---\n").unwrap();
        fs::write(d.join("a/two.md"), "---\nstatus: \"Active\"\nproduct-status: Paused\n---\nstatus: Body\n").unwrap();
        fs::write(d.join("three.md"), "---\nstatus: Blocked\n---\n").unwrap();
        fs::write(d.join("four.md"), "---\nstatus:\n---\n").unwrap();
        assert_eq!(property_values(d.to_str().unwrap(), "status"), vec!["Active", "Blocked"]);
        fs::remove_dir_all(&d).ok();
    }

    #[cfg(unix)] // a symlink or a Unix file mode, which a Windows test cannot make or read
    #[test]
    fn write_note_writes_only_its_own_unchanged_notes() {
        let v = tmp("write");
        let other = tmp("write-other");
        let out = tmp("write-out");
        touch(&v, "A.md");
        fs::write(v.join("A.md"), "old").unwrap();
        fs::write(other.join("B.md"), "b").unwrap();
        fs::write(out.join("C.md"), "secret").unwrap();
        let roots = [v.to_string_lossy().into_owned(), other.to_string_lossy().into_owned()];
        // written when the file is still what was read, relative to the main vault or absolute in another root
        let h = write_note(&roots, "A.md", "new", &text_hash("old"), false).unwrap();
        assert_eq!((fs::read_to_string(v.join("A.md")).unwrap().as_str(), h.clone()), ("new", text_hash("new")));
        let b = other.join("B.md").to_string_lossy().into_owned();
        assert!(write_note(&roots, &b, "b2", &text_hash("b"), false).is_ok());
        // changed on disk since: refused, unless forced
        fs::write(v.join("A.md"), "theirs").unwrap();
        assert_eq!(write_note(&roots, "A.md", "mine", &h, false), Err("changed".into()));
        assert_eq!(fs::read_to_string(v.join("A.md")).unwrap(), "theirs");
        assert!(write_note(&roots, "A.md", "mine", &h, true).is_ok());
        // outside every root, through .., not a note, or a link out of the vault: refused, nothing written
        let c = out.join("C.md").to_string_lossy().into_owned();
        assert!(write_note(&roots, &c, "x", &text_hash("secret"), true).is_err());
        let up = format!("../{}/C.md", out.file_name().unwrap().to_string_lossy());
        assert!(write_note(&roots, &up, "x", &text_hash("secret"), true).is_err());
        fs::write(v.join("n.txt"), "t").unwrap();
        assert!(write_note(&roots, "n.txt", "x", &text_hash("t"), true).is_err());
        symlink(out.join("C.md"), v.join("Link.md")).unwrap();
        assert!(write_note(&roots, "Link.md", "x", &text_hash("secret"), true).is_err());
        assert_eq!(fs::read_to_string(out.join("C.md")).unwrap(), "secret");
        assert!(write_note(&roots, "Missing.md", "x", "", true).is_err());
    }
}
