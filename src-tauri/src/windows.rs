// Relay's windows: the main one from tauri.conf.json and the ones Cmd-N opens next to it (main-2, main-3, …), each
// the whole app. The one the user worked in last is the active one: the menu, a banner's click, dictation and the
// Artifact drawer's live page go there, and only it writes the UI state (src/infrastructure/storage.ts).

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{atomic::{AtomicU64, Ordering}, mpsc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, Window, WindowEvent};

static ACTIVE: Mutex<String> = Mutex::new(String::new());

/// The main window or one Cmd-N opened (not settings, the viewer, the dictation pill).
pub fn is_relay(label: &str) -> bool { label == "main" || label.starts_with("main-") }

/// The label of the Relay window used last, "main" before any had the focus.
pub fn active() -> String {
    let a = ACTIVE.lock().unwrap();
    if a.is_empty() { "main".into() } else { a.clone() }
}
#[tauri::command]
pub fn active_window() -> String { active() }

fn set_active(app: &AppHandle, label: &str, why: &str) {
    let old = std::mem::replace(&mut *ACTIVE.lock().unwrap(), label.to_string());
    if old != label { crate::uilog::log(app, label, &format!("active window {} -> {label} ({why})", if old.is_empty() { "main" } else { &old })); }
    app.emit("active-window", label).ok();
}

/// A Relay window that gets the focus becomes the active one; when the active one closes, the main window is.
pub fn track(w: &Window, e: &WindowEvent) {
    if !is_relay(w.label()) { return; }
    match e {
        WindowEvent::Focused(true) => set_active(w.app_handle(), w.label(), "focus"),
        WindowEvent::Destroyed if active() == w.label() => set_active(w.app_handle(), "main", "destroyed"),
        _ => {}
    }
}

/// Cmd-N: a new window with the main window's configuration, a little down and right of the active one.
pub fn open_new(app: &AppHandle) -> tauri::Result<()> {
    let mut conf = app.config().app.windows.first().cloned().unwrap_or_default();
    conf.label = (2..).map(|n| format!("main-{n}")).find(|l| app.get_webview_window(l).is_none()).unwrap();
    let from = app.get_webview_window(&active()).and_then(|w| Some((w.outer_position().ok()?, w.scale_factor().ok()?)));
    let w = tauri::WebviewWindowBuilder::from_config(app, &conf)?.build()?;
    if let Some((at, scale)) = from {
        let step = (28.0 * scale) as i32;
        w.set_position(PhysicalPosition::new(at.x + step, at.y + step)).ok();
    }
    w.set_focus().ok();
    Ok(())
}

/// The main window, from tauri.conf.json (`create: false` there, so it is made here). For a `--screenshot` run
/// ([`crate::screenshot`]) it never takes the focus, keeps its storage in memory (so it never reads or writes the
/// person's Relay's), and on Windows sits behind the other windows, where a covered window still draws.
pub fn open_main(app: &AppHandle, picture: bool) -> tauri::Result<()> {
    let conf = app.config().app.windows.first().cloned().unwrap_or_default();
    let mut w = tauri::WebviewWindowBuilder::from_config(app, &conf)?;
    if picture {
        w = w.focused(false).incognito(true);
        #[cfg(windows)]
        { w = w.always_on_bottom(true); }
    }
    w.build()?;
    Ok(())
}

/// Ctrl-N on Windows, where the webview takes the key (macOS has it in the menu bar).
#[tauri::command]
pub fn new_window(app: AppHandle) -> Result<(), String> { open_new(&app).map_err(|e| e.to_string()) }

static ASKED: AtomicU64 = AtomicU64::new(1);
/// Calls waiting for a window's answer, by id.
static WAITING: Mutex<Option<HashMap<u64, mpsc::Sender<Result<String, String>>>>> = Mutex::new(None);
/// Have a window do something (`event`, with an `id` added to `payload`) and wait for its answer (`window_answer`): a
/// pipeline conversation's tool (orch.rs), an agent's `relay` command (actions.rs). Not on the main thread.
pub fn ask(app: &AppHandle, label: &str, event: &str, mut payload: Value, timeout: Duration) -> Result<String, String> {
    let (tx, rx) = mpsc::channel();
    let id = ASKED.fetch_add(1, Ordering::Relaxed);
    payload["id"] = json!(id);
    WAITING.lock().unwrap().get_or_insert_with(HashMap::new).insert(id, tx);
    let answer = match app.emit_to(label, event, payload) {
        Ok(()) => rx.recv_timeout(timeout).unwrap_or_else(|_| Err("Relay's window did not answer: is it open?".into())),
        Err(e) => Err(e.to_string()),
    };
    if let Some(m) = WAITING.lock().unwrap().as_mut() { m.remove(&id); }
    answer
}
/// The window's answer to `ask`.
#[tauri::command]
pub fn window_answer(id: u64, ok: bool, text: String) {
    if let Some(tx) = WAITING.lock().unwrap().as_mut().and_then(|m| m.remove(&id)) { tx.send(if ok { Ok(text) } else { Err(text) }).ok(); }
}

/// Bring the active window up (the main one may be hidden), its label.
pub fn show_active(app: &AppHandle) -> String {
    let label = active();
    if let Some(w) = app.get_webview_window(&label) { w.show().ok(); w.unminimize().ok(); w.set_focus().ok(); }
    label
}
