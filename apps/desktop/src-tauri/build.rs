fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS");
    if target_os.as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Frameworks");
    }

    if !matches!(target_os.as_deref(), Ok("android" | "ios")) {
        tauri_build::build();
    }
}
