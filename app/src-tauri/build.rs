fn main() {
    // The app's own command permissions live in `permissions/app-commands.toml` (one permission,
    // "app-commands", listing every command in main.rs). Having an app manifest makes Tauri check
    // every app command against `capabilities/`: the main window gets them all, the overlay window
    // none (it only uses events).
    println!("cargo:rerun-if-changed=permissions");
    println!("cargo:rerun-if-changed=capabilities");
    let attrs = tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().permissions_path_pattern("permissions/*.toml"));
    tauri_build::try_build(attrs).expect("failed to run the Tauri build script");
}
