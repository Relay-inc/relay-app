//! The phone's lock (src/application/mobile/lock.ts): its mode in the file `lock` in the app's data folder, no file when
//! it is off. Kotlin reads the same file (LockPlugin.kt): a notification has no Allow button while there is a lock, and
//! with the whole app locked the app switcher shows no picture of it. The prompt itself is tauri-plugin-biometric's.

use std::{fs, path::Path};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};
#[cfg(target_os = "android")]
use tauri::Manager;

#[cfg(target_os = "android")]
struct Handle<R: Runtime>(tauri::plugin::PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("lock")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _app.manage(Handle(_api.register_android_plugin("be.laurentmeersman.relay.mobile", "LockPlugin")?));
            Ok(())
        })
        .build()
}

// a file that is there but says nothing known is a lock, the strictest one
fn read(dir: &Path) -> Result<&'static str, String> {
    match fs::read_to_string(dir.join("lock")) {
        Ok(mode) if mode == "approve" => Ok("approve"),
        Ok(_) => Ok("app"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("off"),
        Err(e) => Err(e.to_string()),
    }
}

fn write(dir: &Path, mode: &str) -> Result<(), String> {
    match mode {
        "off" => match fs::remove_file(dir.join("lock")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        },
        "approve" | "app" => fs::create_dir_all(dir).and_then(|_| fs::write(dir.join("lock"), mode)).map_err(|e| e.to_string()),
        _ => Err(format!("no such lock: {mode}")),
    }
}

/// The app switcher's picture of the app, gone while the whole app is locked.
fn hide(_app: &AppHandle, _mode: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    _app.state::<Handle<tauri::Wry>>().0.run_mobile_plugin::<()>("hide", serde_json::json!({"on": _mode == "app"})).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command(async)]
pub fn lock_mode(app: AppHandle) -> Result<&'static str, String> {
    let mode = read(&crate::dir(&app)?)?;
    hide(&app, mode)?;
    Ok(mode)
}

#[tauri::command(async)]
pub fn lock_set(app: AppHandle, mode: String) -> Result<(), String> {
    write(&crate::dir(&app)?, &mode)?;
    hide(&app, &mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_is_kept_and_an_unknown_one_locks() {
        let dir = std::env::temp_dir().join(format!("relay-lock-{}", std::process::id()));
        assert_eq!(read(&dir), Ok("off"));
        for mode in ["approve", "app", "off", "off"] {
            write(&dir, mode).unwrap();
            assert_eq!(read(&dir), Ok(mode));
        }
        assert!(write(&dir, "open").is_err());
        fs::write(dir.join("lock"), "").unwrap();
        assert_eq!(read(&dir), Ok("app"));
        fs::remove_dir_all(dir).unwrap();
    }
}
