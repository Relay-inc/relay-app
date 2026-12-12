fn main() {
    // iOS: build the Swift package in ios/ and link it, as tauri-plugin's builder does for a plugin crate's ios_path
    // (that builder wants a plugin crate). The package finds Tauri's Swift API through ios/.tauri/tauri-api.
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        let dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("ios");
        let api = std::path::PathBuf::from(std::env::var("DEP_TAURI_IOS_LIBRARY_PATH").unwrap());
        let link = dir.join(".tauri/tauri-api");
        // only when it changed: a new link touches ios/, which swift-rs watches
        if std::fs::read_link(&link).ok().as_ref() != Some(&api) {
            let _ = std::fs::remove_file(&link);
            std::fs::create_dir_all(link.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&api, &link).unwrap();
        }
        tauri_utils::build::link_apple_library("relay-mobile-ios", &dir);
    }
    tauri_build::build()
}
