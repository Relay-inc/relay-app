fn main() {
    // transcribe.cpp's Metal code (ggml) checks the macOS version with @available. Built for the app's deployment
    // target (tauri.conf.json minimumSystemVersion, 11.0, which `tauri build` passes as MACOSX_DEPLOYMENT_TARGET) that
    // calls ___isPlatformVersionAtLeast from clang's runtime, which rustc does not link: link it here.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        if let Ok(out) = std::process::Command::new("clang").arg("--print-resource-dir").output() {
            let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
            println!("cargo:rustc-link-search=native={dir}/lib/darwin");
            println!("cargo:rustc-link-lib=static=clang_rt.osx");
        }
    }
    tauri_build::build()
}
