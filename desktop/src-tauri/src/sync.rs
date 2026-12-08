//! The store's commands (docs/desktop.md, "What runs natively"): the web app's sync worker, running in the server's
//! page, hands its store's calls to that page, which hands them here (web/src/app/shared.ts, `nativeRelay`); they
//! are answered by the core over a SQLite file per account (crates/una-sync-host). Wiping and the offline page's
//! check (web/src/app/local.ts) list, check and remove the stores the same way.
//!
//! Only the server's pages may call these (lib.rs grants them to its origin alone). What an answer the stream
//! brought says of the badges goes to the tray, the dock and, when they rise, a system notification.
use std::sync::{Mutex, MutexGuard};

use serde_json::Value;
use tauri::{AppHandle, Manager, Runtime, State, Webview};
use una_sync_host::Stores;

use crate::tray::{self, Unread};
use crate::words::Words;

/// What the app keeps while it runs.
pub struct Desktop {
    pub stores: Mutex<Stores>,
    pub unread: Mutex<Unread>,
    pub words: Words,
}

impl Desktop {
    pub fn stores(&self) -> Result<MutexGuard<'_, Stores>, String> {
        self.stores
            .lock()
            .map_err(|_| "the stores' lock was poisoned".to_owned())
    }
}

/// Opens the account's store for the profile the session acts as, for the page that asks: its id.
#[tauri::command]
pub async fn sync_open<R: Runtime>(
    webview: Webview<R>,
    desktop: State<'_, Desktop>,
    account: String,
    profile: String,
    max_list: Option<u32>,
) -> Result<u64, String> {
    desktop
        .stores()?
        .open(
            &account,
            &profile,
            max_list.map(|n| n as usize),
            webview.label(),
        )
        .map_err(|e| e.to_string())
}

/// One of the worker's calls of its store, answered as the wasm store answers it.
#[tauri::command]
pub async fn sync_call<R: Runtime>(
    app: AppHandle<R>,
    desktop: State<'_, Desktop>,
    id: u64,
    name: String,
    args: Vec<Value>,
) -> Result<Value, String> {
    let answer = desktop
        .stores()?
        .call(id, &name, &args)
        .map_err(|e| e.to_string())?;
    if name == "applyFrameWith" || name == "applyWith" {
        // Off the answer's path: the page sends the next call only once this one is answered, and a notification
        // or the tray may take their time.
        let app = app.clone();
        let applied = answer.clone();
        tauri::async_runtime::spawn(async move {
            heard(&app, &app.state::<Desktop>(), &applied);
        });
    }
    Ok(answer)
}

#[tauri::command]
pub async fn sync_close(desktop: State<'_, Desktop>, id: u64) -> Result<bool, String> {
    Ok(desktop.stores()?.close(id))
}

/// The accounts whose stores are kept for this server.
#[tauri::command]
pub async fn sync_stores(desktop: State<'_, Desktop>) -> Result<Vec<String>, String> {
    Ok(desktop.stores()?.accounts())
}

#[tauri::command]
pub async fn sync_has(desktop: State<'_, Desktop>, account: String) -> Result<bool, String> {
    Ok(desktop.stores()?.has(&account))
}

/// Removes an account's store; false while its worker still has it open (the page tries again).
#[tauri::command]
pub async fn sync_remove<R: Runtime>(
    app: AppHandle<R>,
    desktop: State<'_, Desktop>,
    account: String,
) -> Result<bool, String> {
    let removed = desktop
        .stores()?
        .remove(&account)
        .map_err(|e| e.to_string())?;
    if removed {
        // Signed out, or another account's: nothing of theirs stays on the tray or the dock, or in a window of its own.
        if let Ok(mut unread) = desktop.unread.lock() {
            unread.clear();
            tray::show_unread(&app, 0, &desktop.words);
        }
        crate::windows::close_all(&app);
    }
    Ok(removed)
}

/// An answer the stream brought (`Applied`, as JSON): its badges, for the tray, the dock and a notification.
fn heard<R: Runtime>(app: &AppHandle<R>, desktop: &Desktop, answer: &Value) {
    let Some(applied) = answer
        .as_str()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
    else {
        return;
    };
    let Some(badges) = applied.get("badges").and_then(Value::as_object) else {
        return;
    };
    let Ok(mut unread) = desktop.unread.lock() else {
        return;
    };
    let notice = unread.observe(badges);
    let total = unread.total();
    drop(unread);
    tray::show_unread(app, total, &desktop.words);
    if let Some(notice) = notice {
        tray::notify(app, notice, &desktop.words);
    }
}
