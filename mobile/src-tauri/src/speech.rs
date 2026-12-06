//! Voice in the phone's composer: SpeechPlugin.kt (gen/android) runs Android's SpeechRecognizer; these commands start
//! and stop it and read what it heard. Elsewhere (a desktop run of this crate; iOS) there is none: `start` says so.

use serde_json::{json, Value};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};
#[cfg(target_os = "android")]
use tauri::Manager;

#[cfg(target_os = "android")]
struct Handle<R: Runtime>(tauri::plugin::PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("speech")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _app.manage(Handle(_api.register_android_plugin("be.laurentmeersman.relay.mobile", "SpeechPlugin")?));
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
    if cmd == "start" { Err("unavailable".into()) } else { Ok(json!({"text": "", "listening": false, "error": ""})) }
}

/// Start listening: Err "permission" when the microphone was not allowed yet (Android asks now), "unavailable" when
/// the phone has no speech recognition.
#[tauri::command(async)]
pub fn speech_start(app: AppHandle) -> Result<(), String> { run(&app, "start").map(|_| ()) }

/// Stop, keeping what was heard (the last words arrive a moment later: `speech_state` until listening is false).
#[tauri::command(async)]
pub fn speech_stop(app: AppHandle) -> Result<(), String> { run(&app, "stop").map(|_| ()) }

/// Stop and drop what was heard.
#[tauri::command(async)]
pub fn speech_cancel(app: AppHandle) -> Result<(), String> { run(&app, "cancel").map(|_| ()) }

/// What was heard so far: `{text, listening, error}`.
#[tauri::command(async)]
pub fn speech_state(app: AppHandle) -> Result<Value, String> { run(&app, "state") }
