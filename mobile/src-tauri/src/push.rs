//! UnifiedPush on the phone: Relay registers with the distributor app (ntfy) and gets an endpoint URL, which goes to
//! relay-server (`push_put`) so it can notify this phone itself. PushPlugin.kt (gen/android) does the registering and
//! keeps the endpoint; PushServiceImpl.kt receives the pushes and makes the notification (the app may be closed).
//! Elsewhere (a desktop run of this crate; iOS) there is no distributor.

use serde_json::{json, Value};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};
#[cfg(target_os = "android")]
use tauri::Manager;

#[cfg(target_os = "android")]
struct Handle<R: Runtime>(tauri::plugin::PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("push")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _app.manage(Handle(_api.register_android_plugin("be.laurentmeersman.relay.mobile", "PushPlugin")?));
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
    Ok(if cmd == "register" { json!({"distributor": false}) } else { json!({"endpoint": null}) })
}

/// The endpoint the distributor gave, null before one did.
fn endpoint<R: Runtime>(app: &AppHandle<R>) -> Result<Option<String>, String> {
    Ok(run(app, "endpoint")?["endpoint"].as_str().filter(|u| !u.is_empty()).map(String::from))
}

/// Register with the distributor; `distributor` is false when none is installed. The endpoint arrives a moment later
/// (`push_endpoint`), so it is whatever is stored now.
#[tauri::command(async)]
pub fn push_register(app: AppHandle) -> Result<Value, String> {
    let distributor = run(&app, "register")?["distributor"].as_bool().unwrap_or(false);
    Ok(json!({"distributor": distributor, "endpoint": endpoint(&app)?}))
}

#[tauri::command]
pub fn push_endpoint(app: AppHandle) -> Result<Option<String>, String> { endpoint(&app) }

/// Tell the paired server where to push this phone's notifications ("" removes it).
#[tauri::command(async)]
pub fn push_send(app: AppHandle, url: String) -> Result<(), String> {
    // the keys the distributor's connector made with this endpoint: the server seals the push for this phone alone
    let ep = run(&app, "endpoint")?;
    let keys = (ep["p256dh"].as_str().unwrap_or(""), ep["auth"].as_str().unwrap_or(""));
    let keys = Some(keys).filter(|(p, a)| !url.is_empty() && !p.is_empty() && !a.is_empty());
    super::server(&app)?.push_put(&url, keys)
}
