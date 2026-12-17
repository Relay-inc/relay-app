//! Voice in the phone's composer: SpeechPlugin.kt (gen/android) runs Android's SpeechRecognizer, SpeechPlugin.swift
//! (ios/) Apple's Speech framework; these commands start and stop it and read what it heard. Elsewhere (a desktop run
//! of this crate) there is none: `start` says so. `speak` and `hush` read an answer out loud for voice mode (beta).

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
fn run<R: Runtime>(app: &AppHandle<R>, cmd: &str, args: Value) -> Result<Value, String> {
    app.state::<Handle<R>>().0.run_mobile_plugin(cmd, args).map_err(|e| e.to_string())
}
#[cfg(not(mobile))]
fn run<R: Runtime>(_app: &AppHandle<R>, cmd: &str, _args: Value) -> Result<Value, String> {
    if cmd == "start" || cmd == "speak" { Err("unavailable".into()) } else { Ok(json!({"text": "", "listening": false, "error": "", "speaking": false, "presses": []})) }
}

/// Start listening: Err "permission" when the microphone was not allowed yet (the phone asks now), "unavailable" when
/// the phone has no speech recognition.
#[tauri::command(async)]
pub fn speech_start(app: AppHandle) -> Result<(), String> { run(&app, "start", json!({})).map(|_| ()) }

/// Stop, keeping what was heard (the last words arrive a moment later: `speech_state` until listening is false).
#[tauri::command(async)]
pub fn speech_stop(app: AppHandle) -> Result<(), String> { run(&app, "stop", json!({})).map(|_| ()) }

/// Stop and drop what was heard.
#[tauri::command(async)]
pub fn speech_cancel(app: AppHandle) -> Result<(), String> { run(&app, "cancel", json!({})).map(|_| ()) }

/// What was heard so far: `{text, listening, error, speaking}`.
#[tauri::command(async)]
pub fn speech_state(app: AppHandle) -> Result<Value, String> { run(&app, "state", json!({})) }

/// Read `text` out loud with the phone's own voice (voice mode, beta); `speaking` in `speech_state` until it is said.
#[tauri::command(async)]
pub fn speech_speak(app: AppHandle, text: String) -> Result<(), String> { run(&app, "speak", json!({ "text": text })).map(|_| ()) }

/// Hold (on) or let go of the media buttons, so earbud taps and a remote's buttons reach voice mode (Android's media
/// session, iOS's remote commands; elsewhere an error the caller ignores). Presses come in `speech_state`'s `presses`.
#[tauri::command(async)]
pub fn speech_buttons(app: AppHandle, on: bool) -> Result<(), String> { run(&app, "buttons", json!({ "on": on })).map(|_| ()) }

/// Stop reading out loud.
#[tauri::command(async)]
pub fn speech_hush(app: AppHandle) -> Result<(), String> { run(&app, "hush", json!({})).map(|_| ()) }
