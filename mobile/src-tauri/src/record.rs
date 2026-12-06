//! Recording a meeting on the phone: RecorderPlugin.kt (gen/android) records AAC in 5-minute chunks from a foreground
//! service, into `<files>/recordings/<id>/` as `chunk-NNN.aac` (`.part` while one is open). `record_sync` puts the closed
//! chunks in the mirrored vault on the server, then a manifest (relay_remote::recording) that the Mac picks up and
//! transcribes with its own pipeline. What cannot be sent (the Mac's vault is locked, no network) stays here and goes
//! with the next call. Elsewhere (a desktop run of this crate; iOS) there is nothing to record with.

use relay_remote::recording as rec;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};
#[cfg(target_os = "android")]
use tauri::Manager;

#[cfg(target_os = "android")]
struct Handle<R: Runtime>(tauri::plugin::PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("record")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _app.manage(Handle(_api.register_android_plugin("be.laurentmeersman.relay.mobile", "RecorderPlugin")?));
            Ok(())
        })
        .build()
}

#[cfg(target_os = "android")]
fn run<R: Runtime>(app: &AppHandle<R>, cmd: &str) -> Result<Value, String> {
    app.state::<Handle<R>>().0.run_mobile_plugin(cmd, json!({})).map_err(|e| e.to_string())
}
#[cfg(not(target_os = "android"))]
fn run<R: Runtime>(_app: &AppHandle<R>, cmd: &str) -> Result<Value, String> {
    if cmd == "start" { Err("unavailable".into()) } else { Ok(json!({"recording": false, "id": "", "started": 0, "level": 0, "root": "", "pending": 0})) }
}

/// Start recording: `{id, started}` (ms). Err "permission" when the microphone was not allowed yet (Android asks now).
#[tauri::command(async)]
pub fn record_start(app: AppHandle) -> Result<Value, String> { run(&app, "start") }

/// Stop: the open chunk is closed (and stays here until `record_sync` sent it).
#[tauri::command(async)]
pub fn record_stop(app: AppHandle) -> Result<(), String> { run(&app, "stop").map(|_| ()) }

/// `{recording, id, started, level}` (level 0 to 1), the `meta` of the recording that runs (for a webview that came back to
/// one that went on without it), and `pending`: the recordings that ended and are still here.
#[tauri::command(async)]
pub fn record_state(app: AppHandle) -> Result<Value, String> {
    let mut s = run(&app, "state")?;
    let active = if s["recording"] == true { s["id"].as_str().unwrap_or("").to_string() } else { String::new() };
    if !active.is_empty() { s["meta"] = read_meta(&dir_of(&s["root"], &s["id"])).unwrap_or(Value::Null); }
    s["pending"] = json!(recordings(Path::new(s["root"].as_str().unwrap_or(""))).iter().filter(|id| **id != active).count());
    Ok(s)
}

/// What the recording says about itself (title, meeting, marks, notes), kept beside its audio so a crash loses none of it.
#[tauri::command(async)]
pub fn record_meta(app: AppHandle, id: String, meta: Value) -> Result<(), String> {
    if !rec::valid_id(&id) { return Err("not a recording".into()); }
    let dir = dir_of(&run(&app, "state")?["root"], &json!(id));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("meta.json"), meta.to_string()).map_err(|e| e.to_string())
}

/// Send what is closed: every chunk, and for a recording that no longer runs its manifest, then it is gone from the
/// phone. `{left}`: recordings still to send (0 when all is on the server); Err why the server did not take one (the
/// Mac's vault is locked: "mirror locked"); `{busy}` while another call runs.
#[tauri::command(async)]
pub fn record_sync(app: AppHandle) -> Result<Value, String> {
    static BUSY: Mutex<()> = Mutex::new(());
    let Ok(_run) = BUSY.try_lock() else { return Ok(json!({"busy": true})) };
    let now = run(&app, "state")?;
    let root = PathBuf::from(now["root"].as_str().unwrap_or(""));
    let active = if now["recording"] == true { now["id"].as_str().unwrap_or("") } else { "" };
    let c = crate::server(&app)?;
    let put = |name: &str, data: &[u8]| c.attach_put(name, data).map(|_| ());
    let mut left = 0;
    for id in recordings(&root) {
        match send(&root.join(&id), &id, id == active, &put) {
            Ok(false) => left += 1,
            Ok(true) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(json!({ "left": left }))
}

fn dir_of(root: &Value, id: &Value) -> PathBuf { Path::new(root.as_str().unwrap_or("")).join(id.as_str().unwrap_or("")) }
fn read_meta(dir: &Path) -> Option<Value> { serde_json::from_slice(&std::fs::read(dir.join("meta.json")).ok()?).ok() }

/// The recordings kept here, oldest first: folders named by their id.
fn recordings(root: &Path) -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(root).into_iter().flatten().flatten()
        .filter_map(|e| e.file_name().into_string().ok()).filter(|n| rec::valid_id(n) && root.join(n).is_dir()).collect();
    ids.sort();
    ids
}

/// One recording's turn: its closed chunks are put and marked `.sent`; when it no longer runs the manifest follows and
/// the folder goes. A `.part` left by a crash is closed first (ADTS frames: the audio up to the cut plays). True when
/// nothing is left of it here.
fn send(dir: &Path, id: &str, active: bool, put: &dyn Fn(&str, &[u8]) -> Result<(), String>) -> Result<bool, String> {
    let list = |ext: &str| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == ext)).collect();
        v.sort();
        v
    };
    if !active { for p in list("part") { std::fs::rename(&p, p.with_extension("aac")).ok(); } }
    for p in list("aac") {
        let n: u32 = p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.strip_prefix("chunk-")).and_then(|s| s.parse().ok()).ok_or("a chunk without a number")?;
        put(&rec::chunk_name(id, n), &std::fs::read(&p).map_err(|e| e.to_string())?)?;
        std::fs::rename(&p, p.with_extension("sent")).map_err(|e| e.to_string())?;
    }
    if active { return Ok(false); }
    let chunks = list("sent").len();
    if chunks > 0 {
        let mut m = read_meta(dir).filter(Value::is_object).unwrap_or_else(|| json!({}));
        m["v"] = json!(1);
        m["id"] = json!(id);
        m["chunks"] = json!(chunks);
        put(&rec::manifest_name(id), m.to_string().as_bytes())?;
    }
    std::fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("relay-record-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn closed_chunks_go_while_it_runs_and_the_manifest_when_it_ended() {
        let root = folder("a");
        let id = "20261206143201";
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("chunk-000.aac"), b"one").unwrap();
        std::fs::write(dir.join("chunk-001.part"), b"open").unwrap();
        std::fs::write(dir.join("meta.json"), json!({"title": "Standup", "marks": [{"at": 5, "label": "x"}]}).to_string()).unwrap();
        let sent = RefCell::new(vec![]);
        let put = |name: &str, _: &[u8]| { sent.borrow_mut().push(name.to_string()); Ok(()) };
        // running: the closed chunk only, the open one stays
        assert_eq!(send(&dir, id, true, &put), Ok(false));
        assert_eq!(*sent.borrow(), [format!("rec-{id}-000.aac")]);
        // ended (the open chunk is closed first): the rest, then the manifest, and the folder is gone
        assert_eq!(send(&dir, id, false, &put), Ok(true));
        assert_eq!(*sent.borrow(), [format!("rec-{id}-000.aac"), format!("rec-{id}-001.aac"), format!("rec-{id}.json")]);
        assert!(!dir.exists());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn what_the_server_does_not_take_stays_and_is_not_sent_twice() {
        let root = folder("b");
        let id = "20261206143202";
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("chunk-000.aac"), b"one").unwrap();
        std::fs::write(dir.join("chunk-001.aac"), b"two").unwrap();
        let sent = RefCell::new(vec![]);
        let locked = Mutex::new(true);
        let put = |name: &str, _: &[u8]| {
            if *locked.lock().unwrap() && name.ends_with("001.aac") { return Err("mirror locked".to_string()); }
            sent.borrow_mut().push(name.to_string());
            Ok(())
        };
        assert_eq!(send(&dir, id, false, &put), Err("mirror locked".into()));
        // the second call (the Mac is back) sends the chunk that failed, not the first one again
        *locked.lock().unwrap() = false;
        assert_eq!(send(&dir, id, false, &put), Ok(true));
        assert_eq!(*sent.borrow(), [format!("rec-{id}-000.aac"), format!("rec-{id}-001.aac"), format!("rec-{id}.json")]);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_empty_recording_leaves_nothing_behind() {
        let root = folder("c");
        let id = "20261206143203";
        std::fs::create_dir_all(root.join(id)).unwrap();
        let put = |_: &str, _: &[u8]| -> Result<(), String> { panic!("nothing to send") };
        assert_eq!(send(&root.join(id), id, false, &put), Ok(true));
        assert!(recordings(&root).is_empty());
        std::fs::remove_dir_all(&root).ok();
    }
}
