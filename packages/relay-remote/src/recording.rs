//! A meeting the phone recorded, as it lies in the mirrored vault until the Mac picks it up (docs/relay-server.md ›
//! Recording on the phone). The phone puts the audio there in chunks with `attach_put` (which prefixes each name with
//! the time in ms and keeps `[A-Za-z0-9._-]`), then a manifest last: `rec-<id>.json`, which says how many chunks there
//! are. The Mac takes a recording only when the manifest and all its chunks are there. Both sides name files here.

/// Where `attach_put` puts them, under the vault.
pub const DIR: &str = "Attachments/Shared";

/// A recording's id: its start as `YYYYMMDDHHMMSS`, 14 digits, so it is also safe as part of a file name.
pub fn valid_id(id: &str) -> bool { id.len() == 14 && id.bytes().all(|b| b.is_ascii_digit()) }
/// The name a chunk is put under (the Mac finds it by this, behind the server's `<ms>-`): AAC in ADTS frames, so the
/// chunks join by concatenating bytes.
pub fn chunk_name(id: &str, n: u32) -> String { format!("rec-{id}-{n:03}.aac") }
pub fn manifest_name(id: &str) -> String { format!("rec-{id}.json") }

/// A file in `DIR` as `attach_put` named it: (ms, the name the phone gave).
fn split(file: &str) -> Option<(u64, &str)> {
    let (ms, name) = file.split_once('-')?;
    Some((ms.parse().ok()?, name))
}

/// The ids of the manifests among the files in `DIR`.
pub fn manifests(files: &[String]) -> Vec<String> {
    let mut ids: Vec<String> = files.iter().filter_map(|f| {
        let id = split(f)?.1.strip_prefix("rec-")?.strip_suffix(".json")?;
        valid_id(id).then(|| id.to_string())
    }).collect();
    ids.sort();
    ids.dedup();
    ids
}

/// The files of manifest `id`'s chunks, in order: one per number below `count`, the newest copy where a put was done
/// twice (it was not sure to have arrived). None while one is missing, or for a count that is no recording.
pub fn chunks(files: &[String], id: &str, count: u32) -> Option<Vec<String>> {
    if !valid_id(id) || count == 0 || count > 999 { return None; }
    (0..count).map(|n| {
        let want = chunk_name(id, n);
        files.iter().filter(|f| split(f).is_some_and(|(_, name)| name == want)).max_by_key(|f| split(f).map_or(0, |s| s.0)).cloned()
    }).collect()
}

/// Every file of recording `id` in `DIR`: the manifest's copies and all chunks, whatever their number.
pub fn files_of(files: &[String], id: &str) -> Vec<String> {
    let (manifest, chunk) = (manifest_name(id), format!("rec-{id}-"));
    files.iter().filter(|f| split(f).is_some_and(|(_, n)| n == manifest || (n.starts_with(&chunk) && n.ends_with(".aac")))).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> { v.iter().map(|s| s.to_string()).collect() }

    #[test]
    fn names_survive_the_servers_sanitising() {
        // attach_name keeps letters, digits and ._- and at most 80 characters: the names must come through unchanged
        for name in [chunk_name("20261206143201", 7), manifest_name("20261206143201")] {
            assert!(name.len() <= 80 && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)), "{name}");
        }
        assert_eq!(chunk_name("20261206143201", 7), "rec-20261206143201-007.aac");
    }

    #[test]
    fn a_recording_is_found_by_its_manifest_and_needs_every_chunk() {
        let files = names(&["5-rec-20261206143201.json", "1-rec-20261206143201-000.aac", "2-rec-20261206143201-001.aac", "9-notes.pdf", "7-rec-bad.json"]);
        assert_eq!(manifests(&files), ["20261206143201"]);
        assert_eq!(chunks(&files, "20261206143201", 2).unwrap(), ["1-rec-20261206143201-000.aac", "2-rec-20261206143201-001.aac"]);
        // a chunk that did not arrive yet, a count of nothing, an id that is no id
        assert!(chunks(&files, "20261206143201", 3).is_none());
        assert!(chunks(&files, "20261206143201", 0).is_none());
        assert!(chunks(&files, "../etc", 1).is_none());
    }

    #[test]
    fn a_chunk_put_twice_counts_once_the_newest() {
        let files = names(&["1-rec-20261206143201-000.aac", "4-rec-20261206143201-000.aac", "5-rec-20261206143201-001.aac"]);
        assert_eq!(chunks(&files, "20261206143201", 2).unwrap(), ["4-rec-20261206143201-000.aac", "5-rec-20261206143201-001.aac"]);
        // another recording's chunks are not this one's
        assert_eq!(files_of(&names(&["1-rec-20261206143201-000.aac", "2-rec-20261206143202-000.aac", "3-rec-20261206143201.json"]), "20261206143201").len(), 2);
    }
}
