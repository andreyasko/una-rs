//! A debug build's hook for driving the app from a script (desktop/drive.mjs, docs/desktop.md, "The automated
//! run"): with `UNA_DESKTOP_DRIVE=1`, each line on standard input is run as JavaScript in the main window's page (or,
//! as `@<label> <script>`, in that window's), and a page reports back with `drive_report`, which prints
//! `DRIVE <text>` on standard output. A few lines are the app's own:
//!
//! - `#hide`, `#show`: the main window hidden and shown, as closing it and the tray do;
//! - `#close <label>`: a window closed as its close button does;
//! - `#menu <id>`: a menu bar command chosen, through the path a click takes (menu.rs);
//! - `#pick <n>`: the next pop-up menu answers its `n`th item through the path a click takes, without showing it
//!   (popup.rs: the system's menu holds the main thread until a person closes it);
//! - `#state`: prints `DRIVE {"state": …}`, the windows open and the stores open with the window each is for.
//!
//! macOS's web view has no DevTools protocol a script can attach to, and tauri-driver has no macOS backend, so this
//! is how the run sees in.
//!
//! A driven run keeps its data apart from the app's own: `UNA_DESKTOP_DRIVE_STORE` (32 hex digits) names the web
//! view's data store (cookies, local storage, the service worker; macOS 14 and later), every window's, and
//! `UNA_DESKTOP_DRIVE_DATA` the directory its sync stores go in, and the server it chooses is saved there too.
//!
//! A release build has none of it: [`enabled`] is false, nothing reads standard input, the command is never
//! granted (a page calling it is refused), and the app's data is where it always is.
use std::io::BufRead;
use std::path::PathBuf;
use std::sync::Mutex;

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

/// The item the next pop-up menu answers with (`#pick`).
static PICK: Mutex<Option<usize>> = Mutex::new(None);

pub fn take_pick() -> Option<usize> {
    PICK.lock().ok()?.take()
}

/// Grants `drive_report` to the app's own page and the server's, in every window, and reads the lines to run while
/// the app runs. Says `ready` with the process's id: a server chosen in the app starts another (lib.rs, `set_server`).
pub fn start(app: &AppHandle, server: Option<&Server>) -> tauri::Result<()> {
    if !enabled() {
        return Ok(());
    }
    let mut capability = CapabilityBuilder::new("drive")
        .window(crate::WINDOW)
        .window(format!("{}*", crate::windows::PREFIX))
        .permission("allow-drive-report");
    if let Some(server) = server {
        capability = capability.remote(server.pages());
    }
    app.add_capability(capability)?;
    let app = app.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            line_in(&app, &line);
        }
    });
    println!("DRIVE ready {}", std::process::id());
    Ok(())
}

fn line_in(app: &AppHandle, line: &str) {
    let main = || app.get_webview_window(crate::WINDOW);
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    match word {
        // The window as a person leaves it: closed (hidden, as the app hides it) or brought back.
        "#hide" => drop(main().map(|w| w.hide())),
        "#show" => drop(main().map(|w| w.show())),
        "#close" => drop(app.get_webview_window(rest).map(|w| w.close())),
        "#menu" => {
            if let Some(command) = crate::menu::command(rest) {
                crate::menu::run(app, command);
            }
        }
        "#pick" => {
            if let (Ok(mut pick), Ok(n)) = (PICK.lock(), rest.parse()) {
                *pick = Some(n);
            }
        }
        "#state" => state(app),
        _ if word.starts_with('@') => {
            drop(app.get_webview_window(&word[1..]).map(|w| w.eval(rest)))
        }
        _ => drop(main().map(|w| w.eval(line))),
    }
}

/// The windows open and the stores open, each with the window it was opened for.
fn state(app: &AppHandle) {
    let mut windows: Vec<String> = app.webview_windows().into_keys().collect();
    windows.sort();
    let open = app
        .state::<crate::sync::Desktop>()
        .stores()
        .map(|s| s.opened())
        .unwrap_or_default();
    let state = serde_json::json!({ "state": { "windows": windows, "open": open } });
    println!("DRIVE {state}");
}

/// What a driven page reports.
#[tauri::command]
pub fn drive_report(text: String) {
    if enabled() {
        println!("DRIVE {}", text.replace('\n', " "));
    }
}
