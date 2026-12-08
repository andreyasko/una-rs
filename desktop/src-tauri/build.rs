// The app's commands, each its own permission (`allow-<command>`): the server's pages are granted the store's
// at start (lib.rs, `grant`), the app's own server picker `set_server` (capabilities/picker.json). An app manifest
// also makes Tauri check every command against them, the app's own pages' too.
fn main() {
    let commands = &[
        "sync_open",
        "sync_call",
        "sync_close",
        "sync_stores",
        "sync_has",
        "sync_remove",
        "open_window",
        "popup_menu",
        "open_in_browser",
        "server",
        "set_server",
        "drive_report",
    ];
    if let Err(e) = tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(commands)),
    ) {
        eprintln!("{e:#}");
        std::process::exit(1);
    }
}
