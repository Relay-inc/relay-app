// The automations in the app: packages/relay-orch does the work (automations.rs), this ticks it every 30 s while the app
// runs and answers the Automations view. Those of a work machine are fired there, by relay-server.

use serde_json::Value;
use tauri::AppHandle;

use super::orch;
use relay_orch::automations as core;

pub fn mode_of(app: &AppHandle, key: &str) -> Option<String> { core::mode_of(&orch::host(app), key) }

pub fn start(app: &AppHandle) {
    let host = orch::host(app);
    std::thread::spawn(move || loop {
        core::tick(&host);
        std::thread::sleep(std::time::Duration::from_secs(30));
    });
}

#[tauri::command]
pub fn automations(app: AppHandle) -> Vec<Value> { core::list(&orch::host(&app)) }
#[tauri::command]
pub async fn automation_run(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || core::run_now(&orch::host(&app), &id)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
pub fn automation_next(trigger: Value) -> Result<Vec<i64>, String> { core::next(&trigger) }
