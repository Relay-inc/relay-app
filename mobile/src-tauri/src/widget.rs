//! The home-screen widgets (WidgetPlugin.kt, Widgets.kt in gen/android): the app hands them its counts when its list
//! refreshes (`widget_set`), and without the UI (a push, the periodic update) Kotlin asks the server itself through
//! JNI (`Counts.run`, the same connection as headless.rs). Elsewhere (a desktop run of this crate; iOS) there are none.

use agent_core::pending::Request;
use serde_json::{json, Value};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};
#[cfg(target_os = "android")]
use tauri::Manager;

#[cfg(target_os = "android")]
struct Handle<R: Runtime>(tauri::plugin::PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("widget")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _app.manage(Handle(_api.register_android_plugin("be.laurentmeersman.relay.mobile", "WidgetPlugin")?));
            Ok(())
        })
        .build()
}

/// What the widgets show: `needs` cards waiting on the user, `working` conversations that run without one waiting, and
/// `key` of the conversation when exactly one card waits (a tap opens it).
pub fn counts(cards: &[Request], busy: &[String]) -> Value {
    let waits = |k: &String| cards.iter().any(|c| &c.project == k);
    let key = if let [only] = cards { json!(only.project) } else { Value::Null };
    json!({"needs": cards.len(), "working": busy.iter().filter(|k| !waits(k)).count(), "key": key})
}

/// The meeting the "Next meeting" widget shows (epoch milliseconds, `None`: none within a day) and when the Mac last
/// published it.
#[derive(serde::Deserialize, serde::Serialize)]
pub struct WidgetMeeting { id: String, title: String, start: i64, end: i64 }

#[tauri::command(async)]
pub fn widget_meeting(_app: AppHandle, _meeting: Option<WidgetMeeting>, _updated: i64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    _app.state::<Handle<tauri::Wry>>().0.run_mobile_plugin::<()>("meeting", json!({"meeting": _meeting, "updated": _updated})).map_err(|e| e.to_string())?;
    Ok(())
}

/// The app's own numbers (what its Now screen shows) to the widgets.
#[tauri::command(async)]
pub fn widget_set(_app: AppHandle, _needs: u32, _working: u32, _key: Option<String>) -> Result<(), String> {
    #[cfg(target_os = "android")]
    _app.state::<Handle<tauri::Wry>>().0.run_mobile_plugin::<()>("set", json!({"needs": _needs, "working": _working, "key": _key})).map_err(|e| e.to_string())?;
    Ok(())
}

/// The JNI side: `Counts.run(dataDir, secrets)` in Kotlin, the counts as JSON or "error: why".
#[cfg(target_os = "android")]
mod jni_entry {
    use super::*;
    use jni::objects::{JObject, JString};
    use jni::sys::jstring;
    use jni::JNIEnv;

    fn run(env: &mut JNIEnv, dir: &JString, secrets: &JString) -> Result<Value, String> {
        let dir: String = env.get_string(dir).map_err(|e| e.to_string())?.into();
        let secrets: String = env.get_string(secrets).map_err(|e| e.to_string())?.into();
        let server = std::fs::read_to_string(std::path::Path::new(&dir).join("server.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).ok_or("not paired")?;
        let (cards, busy) = crate::client_of(&server, crate::sealed::parse(secrets.as_bytes())?).pending_state()?;
        // only the cards the app answers through the pipe (headless.rs `find`), as the Now screen counts them
        let cards: Vec<Request> = cards.into_iter().filter_map(|v| serde_json::from_value::<Request>(v).ok()).filter(|r| r.relay).collect();
        Ok(counts(&cards, &busy))
    }

    #[no_mangle]
    pub extern "system" fn Java_be_laurentmeersman_relay_mobile_Counts_run<'a>(mut env: JNIEnv<'a>, _this: JObject<'a>, dir: JString<'a>, secrets: JString<'a>) -> jstring {
        let out = match run(&mut env, &dir, &secrets) { Ok(v) => v.to_string(), Err(e) => format!("error: {e}") };
        env.new_string(out).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(project: &str) -> Request {
        let mut r = Request::new("tool", "Bash", json!({}));
        r.project = project.into();
        r
    }

    #[test]
    fn a_conversation_that_waits_is_not_also_working() {
        let c = counts(&[card("c:1"), card("c:2")], &["c:1".into(), "c:3".into(), "c:4".into()]);
        assert_eq!(c, json!({"needs": 2, "working": 2, "key": null}));
    }

    #[test]
    fn one_waiting_card_names_its_conversation() {
        assert_eq!(counts(&[card("c:1")], &[])["key"], "c:1");
        assert_eq!(counts(&[], &["c:1".into()]), json!({"needs": 0, "working": 1, "key": null}));
    }
}
