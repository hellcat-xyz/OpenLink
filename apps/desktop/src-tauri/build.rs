//! Build script: Tauri context and the application-command manifest.
fn main() {
    // Application commands are only callable from windows whose capability grants them
    // (capabilities/main.json), instead of Tauri's default of allowing every command.
    let attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "get_app_info",
            "get_settings",
            "set_settings",
            "quit_app",
        ]));
    if let Err(error) = tauri_build::try_build(attributes) {
        println!("cargo::error={error}");
    }
}
