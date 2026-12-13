//! What another app shares to Relay: ShareIntake.kt and SharePlugin.kt (gen/android) read the intent and copy the
//! streams into the app's cache; these commands give the webview the last share and send its files to the server.
//! Elsewhere (a desktop run of this crate; iOS) nothing is ever shared.

use serde_json::{json, Value};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};
#[cfg(target_os = "android")]
use tauri::Manager;

#[cfg(target_os = "android")]
struct Handle<R: Runtime>(tauri::plugin::PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("share")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _app.manage(Handle(_api.register_android_plugin("be.laurentmeersman.relay.mobile", "SharePlugin")?));
            Ok(())
        })
        .build()
}

#[cfg(target_os = "android")]
fn run<R: Runtime>(app: &AppHandle<R>, cmd: &str, args: Value) -> Result<Value, String> {
    app.state::<Handle<R>>().0.run_mobile_plugin(cmd, args).map_err(|e| e.to_string())
}
#[cfg(not(target_os = "android"))]
fn run<R: Runtime>(_app: &AppHandle<R>, _cmd: &str, _args: Value) -> Result<Value, String> { Ok(json!({})) }

/// The share that came in since the last call, `{subject, text, where, files: [{name, mime, size, path, error?}]}`, or null.
#[tauri::command(async)]
pub fn share_pending(app: AppHandle) -> Result<Value, String> { Ok(run(&app, "pending", json!({}))?["share"].clone()) }

/// A file in the app's cache in the app the user picks (SharePlugin `open`); nothing elsewhere.
pub fn open_cached(app: &AppHandle, path: &str) -> Result<(), String> { run(app, "open", json!({ "path": path })).map(|_| ()) }

/// The share sheet's direct targets (ShortcutManagerCompat): `ids[i]` is what comes back as the share's `where`,
/// `labels[i]` what the sheet shows.
#[tauri::command(async)]
pub fn share_targets(app: AppHandle, ids: Vec<String>, labels: Vec<String>) -> Result<(), String> {
    run(&app, "targets", json!({ "ids": ids, "labels": labels }))?;
    Ok(())
}

/// Done with a share: its copies in the cache go, and Relay steps back to the app that shared (`back`: the user
/// cancelled; after a send the conversation shows instead).
#[tauri::command(async)]
pub fn share_finish(app: AppHandle, paths: Vec<String>, back: bool) -> Result<(), String> {
    for p in paths.iter().filter_map(|p| shared_file(p).ok()) { std::fs::remove_file(p).ok(); }
    if back { run(&app, "finish", json!({}))?; }
    Ok(())
}

/// A file ShareIntake copied: under a `relay-share` folder (the cache), after links and `..` are resolved. The webview
/// names the file, so nothing else of the app's folders may be read or deleted through it.
pub fn shared_file(path: &str) -> Result<std::path::PathBuf, String> {
    let p = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    if p.is_file() && p.ancestors().skip(1).any(|a| a.file_name().is_some_and(|n| n == "relay-share")) { Ok(p) } else { Err("not a shared file".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_file_in_relay_share_counts() {
        let root = std::env::temp_dir().join(format!("relay-share-test-{}", std::process::id()));
        let dir = root.join("relay-share/1700");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("0-a.txt"), "hi").unwrap();
        std::fs::write(root.join("secret.txt"), "no").unwrap();
        assert!(shared_file(dir.join("0-a.txt").to_str().unwrap()).is_ok());
        // outside it, through `..`, a folder, a file that is not there
        assert!(shared_file(root.join("secret.txt").to_str().unwrap()).is_err());
        assert!(shared_file(dir.join("../../secret.txt").to_str().unwrap()).is_err());
        assert!(shared_file(dir.to_str().unwrap()).is_err());
        assert!(shared_file(dir.join("gone").to_str().unwrap()).is_err());
        std::fs::remove_dir_all(&root).ok();
    }
}
