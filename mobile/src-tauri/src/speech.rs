//! Voice in the phone's composer: SpeechPlugin.kt (gen/android) runs Android's SpeechRecognizer, SpeechPlugin.swift
//! (ios/) Apple's Speech framework; these commands start and stop it and read what it heard. Elsewhere (a desktop run
//! of this crate) there is none: `start` says so.

use serde_json::{json, Value};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};
#[cfg(mobile)]
use tauri::Manager;

#[cfg(mobile)]
struct Handle<R: Runtime>(tauri::plugin::PluginHandle<R>);

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_speech);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("speech")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _app.manage(Handle(_api.register_android_plugin("be.laurentmeersman.relay.mobile", "SpeechPlugin")?));
            #[cfg(target_os = "ios")]
            _app.manage(Handle(_api.register_ios_plugin(init_plugin_speech)?));
            Ok(())
        })
        .build()
}

#[cfg(mobile)]
fn run<R: Runtime>(app: &AppHandle<R>, cmd: &str) -> Result<Value, String> {
    app.state::<Handle<R>>().0.run_mobile_plugin(cmd, json!({})).map_err(|e| e.to_string())
}
#[cfg(not(mobile))]
fn run<R: Runtime>(_app: &AppHandle<R>, cmd: &str) -> Result<Value, String> {
    if cmd == "start" { Err("unavailable".into()) } else { Ok(json!({"text": "", "listening": false, "error": ""})) }
}

/// Start listening: Err "permission" when the microphone was not allowed yet (the phone asks now), "unavailable" when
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
