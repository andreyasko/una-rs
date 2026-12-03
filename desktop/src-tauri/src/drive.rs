//! A debug build's hook for driving the app from a script (desktop/drive.mjs, docs/desktop.md, "The automated
//! run"): with `UNA_DESKTOP_DRIVE=1`, each line on standard input is run as JavaScript in the window's page, and the
//! page reports back with `drive_report`, which prints `DRIVE <text>` on standard output; `#hide` and `#show` hide
//! and show the window, as closing it and the tray do. macOS's web view has no
//! DevTools protocol a script can attach to, and tauri-driver has no macOS backend, so this is how the run sees in.
//!
//! A driven run keeps its data apart from the app's own: `UNA_DESKTOP_DRIVE_STORE` (32 hex digits) names the web
//! view's data store (cookies, local storage, the service worker; macOS 14 and later), and `UNA_DESKTOP_DRIVE_DATA`
//! the directory its sync stores go in, and the server it chooses is saved there too.
//!
//! A release build has none of it: [`enabled`] is false, nothing reads standard input, the command is never
//! granted (a page calling it is refused), and the app's data is where it always is.
use std::io::BufRead;
use std::path::PathBuf;

use tauri::ipc::CapabilityBuilder;
use tauri::{AppHandle, Manager};

use crate::server::Server;

/// Whether this run is driven: a debug build, started with `UNA_DESKTOP_DRIVE=1`.
pub fn enabled() -> bool {
    cfg!(debug_assertions) && std::env::var("UNA_DESKTOP_DRIVE").is_ok_and(|v| v == "1")
}

/// The web view's own data store for a driven run.
pub fn data_store() -> Option<[u8; 16]> {
    let hex = std::env::var("UNA_DESKTOP_DRIVE_STORE")
        .ok()
        .filter(|_| enabled())?;
    let mut id = [0u8; 16];
    if hex.len() != 32 {
        return None;
    }
    for (i, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(id)
}

/// Where a driven run keeps its sync stores.
pub fn sync_root() -> Option<PathBuf> {
    std::env::var_os("UNA_DESKTOP_DRIVE_DATA")
        .filter(|_| enabled())
        .map(PathBuf::from)
}

/// Grants `drive_report` to the app's own page and the server's, and reads the lines of JavaScript to run, while
/// the app runs. Says `ready` with the process's id: a server chosen in the app starts another (lib.rs, `set_server`).
pub fn start(app: &AppHandle, server: Option<&Server>) -> tauri::Result<()> {
    if !enabled() {
        return Ok(());
    }
    let mut capability = CapabilityBuilder::new("drive")
        .window(crate::WINDOW)
        .permission("allow-drive-report");
    if let Some(server) = server {
        capability = capability.remote(server.pages());
    }
    app.add_capability(capability)?;
    let app = app.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let Some(window) = app.get_webview_window(crate::WINDOW) else {
                continue;
            };
            // The window as a person leaves it: closed (hidden, as the app hides it) or brought back.
            let _ = match line.as_str() {
                "#hide" => window.hide(),
                "#show" => window.show(),
                _ => window.eval(line),
            };
        }
    });
    println!("DRIVE ready {}", std::process::id());
    Ok(())
}

/// What a driven page reports.
#[tauri::command]
pub fn drive_report(text: String) {
    if enabled() {
        println!("DRIVE {}", text.replace('\n', " "));
    }
}
