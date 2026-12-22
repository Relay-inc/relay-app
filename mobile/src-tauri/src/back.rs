//! Whose Android's back gesture is (BackPlugin.kt in gen/android): the app's while something is open in it, else the
//! system's, which then shows the home screen under the swipe. Nothing to do elsewhere.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};
#[cfg(target_os = "android")]
use tauri::Manager;

#[cfg(target_os = "android")]
struct Handle<R: Runtime>(tauri::plugin::PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("back")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _app.manage(Handle(_api.register_android_plugin("be.laurentmeersman.relay.mobile", "BackPlugin")?));
            Ok(())
        })
        .build()
}

#[tauri::command(async)]
pub fn back_ours(_app: AppHandle, _ours: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    _app.state::<Handle<tauri::Wry>>().0.run_mobile_plugin::<()>("set", serde_json::json!({"ours": _ours})).map_err(|e| e.to_string())?;
    Ok(())
}
