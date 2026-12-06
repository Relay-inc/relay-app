//! A meeting recorded on the phone (mobile/src-tauri/src/record.rs): its chunks and manifest reach this Mac through the
//! vault's mirror, in `Attachments/Shared` (relay_remote::recording). These commands list the recordings that are
//! complete, join one into a single audio file for `meeting_import`, and remove one once it is written out.

use relay_remote::recording as rec;
use serde_json::{json, Value};
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

fn shared(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(PathBuf::from(crate::need_vault(&app.state::<crate::App>())?).join(rec::DIR))
}
fn files(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect()
}
/// The manifest of `id` (the newest copy) and its chunks' files, None until the recording is all here.
fn complete(dir: &std::path::Path, id: &str) -> Option<(Value, Vec<String>)> {
    let all = files(dir);
    let manifest = all.iter().filter(|f| f.split_once('-').is_some_and(|(_, n)| n == rec::manifest_name(id))).max_by_key(|f| f.split_once('-').and_then(|s| s.0.parse::<u64>().ok()))?;
    let m: Value = serde_json::from_slice(&std::fs::read(dir.join(manifest)).ok()?).ok()?;
    let chunks = rec::chunks(&all, id, m["chunks"].as_u64()? as u32)?;
    Some((m, chunks))
}

/// The recordings from the phone that are all here: their manifests (`id`, `title`, `meeting`, `started`, `marks`, `notes`).
#[tauri::command]
pub fn phone_recordings(app: AppHandle) -> Result<Vec<Value>, String> {
    let dir = shared(&app)?;
    Ok(rec::manifests(&files(&dir)).iter().filter_map(|id| complete(&dir, id).map(|(m, _)| m)).collect())
}

/// One recording's chunks as a single `.aac` in the app's data (ADTS frames: the chunks join by bytes), the path to give
/// `meeting_import`, which afconvert reads. Err "taken" while another window of this app has it.
#[tauri::command(async)]
pub fn phone_recording_join(app: AppHandle, id: String) -> Result<String, String> {
    let dir = shared(&app)?;
    let (_, chunks) = complete(&dir, &id).ok_or("the recording is not all here yet")?;
    let out = app.path().app_data_dir().map_err(|e| e.to_string())?.join("phone-recordings");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let to = out.join(format!("{id}.aac"));
    // another window of this app is on it (its file is the claim); one a failure left is taken over after half an hour
    let fresh = std::fs::metadata(&to).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age < std::time::Duration::from_secs(1800));
    if fresh { return Err("taken".into()); }
    let mut file = std::fs::File::create(&to).map_err(|e| e.to_string())?;
    for c in chunks { std::io::copy(&mut std::fs::File::open(dir.join(c)).map_err(|e| e.to_string())?, &mut file).map_err(|e| e.to_string())?; }
    Ok(to.to_string_lossy().into_owned())
}

/// Done with a recording (written out, or thrown away): its files leave the vault, and the joined copy goes.
#[tauri::command]
pub fn phone_recording_done(app: AppHandle, id: String) -> Result<Value, String> {
    if !rec::valid_id(&id) { return Err("not a recording".into()); }
    let dir = shared(&app)?;
    for f in rec::files_of(&files(&dir), &id) { std::fs::remove_file(dir.join(f)).ok(); }
    if let Ok(d) = app.path().app_data_dir() { std::fs::remove_file(d.join("phone-recordings").join(format!("{id}.aac"))).ok(); }
    Ok(json!(null))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_is_complete_with_its_manifest_and_every_chunk() {
        let dir = std::env::temp_dir().join(format!("relay-phone-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let id = "20261206143201";
        std::fs::write(dir.join(format!("5-rec-{id}.json")), json!({"chunks": 2, "title": "Standup"}).to_string()).unwrap();
        std::fs::write(dir.join(format!("1-rec-{id}-000.aac")), b"aa").unwrap();
        // one chunk still on its way
        assert!(complete(&dir, id).is_none());
        std::fs::write(dir.join(format!("2-rec-{id}-001.aac")), b"bb").unwrap();
        let (m, chunks) = complete(&dir, id).unwrap();
        assert_eq!(m["title"], "Standup");
        assert_eq!(chunks.len(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }
}
