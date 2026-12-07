// ui-state.log in Relay's data folder: what happens to the UI state file (a write that failed or was skipped, the
// active window changing, a boot that had to rebuild conversations), one line `<ISO time> <window> <text>`. The file
// is the only evidence when the saved conversation list stops being written, so it never fails and never grows
// past `MAX`: the older half goes to ui-state.log.1.
use std::io::Write;
use std::path::Path;
use tauri::AppHandle;

const MAX: u64 = 1_000_000;

pub fn append(file: &Path, window: &str, text: &str, max: u64) {
    if file.metadata().is_ok_and(|m| m.len() > max) { std::fs::rename(file, file.with_extension("log.1")).ok(); }
    let line = format!("{} {window} {}\n", chrono::Local::now().to_rfc3339(), text.replace('\n', " "));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) { f.write_all(line.as_bytes()).ok(); }
}

pub fn log(app: &AppHandle, window: &str, text: &str) { append(&crate::data_dir(app).join("ui-state.log"), window, text, MAX); }

/// The webview's own lines (storage.ts): a write it skipped or that failed, a boot that rebuilt conversations.
#[tauri::command]
pub fn ui_state_log(app: AppHandle, window: tauri::WebviewWindow, text: String) { log(&app, window.label(), &text); }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lines_are_kept_and_the_file_rotates_past_its_cap() {
        let dir = std::env::temp_dir().join(format!("relay-uilog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ui-state.log");
        append(&file, "main", "one\ntwo", 100);
        let first = std::fs::read_to_string(&file).unwrap();
        assert!(first.contains(" main one two\n") && first.lines().count() == 1);
        for _ in 0..5 { append(&file, "main-2", "more text to fill the file", 100); }
        assert!(file.with_extension("log.1").is_file());
        assert!(file.metadata().unwrap().len() <= 200);
        std::fs::remove_dir_all(dir).ok();
    }
}
