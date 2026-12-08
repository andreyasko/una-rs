//! The una-rs desktop app (docs/desktop.md): one window that shows a una-rs server's own web app, with the sync
//! core running natively behind it, a tray with the unread count, system notifications and `una-rs:` links.
//!
//! - **The server's pages, not a copy.** The window loads the chosen server (server.rs), so the app is always the
//!   server's build, its session is the server's cookie in the system web view's own store, and the server's
//!   service worker opens it offline as in a browser (docs/web-offline.md, "Opening offline").
//! - **The store is native.** The web app's sync worker runs as in a browser, but its store is the core over a
//!   SQLite file per account in the app's data directory (sync.rs), not the wasm core on OPFS: the page hands the
//!   worker's calls to the app. Only the server's origin is granted those commands ([`grant`]).
//! - **Closing the window hides it**: the stream, the tray's count and the notifications go on. Quit is the tray's
//!   (or the app menu's).
//! - **Items in windows of their own** (windows.rs), with less granted than the main one; **a menu bar** from the
//!   command table the page's keys read (menu.rs); **native pop-up menus** for the page's row and card menus
//!   (popup.rs).
use tauri::ipc::CapabilityBuilder;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, RunEvent, Runtime, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use una_sync_host::Stores;

pub mod drive;
pub mod menu;
pub mod popup;
pub mod server;
pub mod sync;
pub mod tray;
pub mod windows;
pub mod words;

use server::Server;
use sync::Desktop;
use words::{Lang, Words};

/// The one window's label.
pub const WINDOW: &str = "main";

/// What the server's pages may call in the main window: the store's commands (sync.rs), a window of its own for an
/// item (windows.rs), pop-up menus (popup.rs) and sign-in in the system browser.
pub const SERVER_COMMANDS: &[&str] = &[
    "allow-sync-open",
    "allow-sync-call",
    "allow-sync-close",
    "allow-sync-stores",
    "allow-sync-has",
    "allow-sync-remove",
    "allow-open-window",
    "allow-popup-menu",
    "allow-open-in-browser",
];

/// What they may call in an item's window (windows.rs): the store's calls, so its page can lead when the main
/// window's reloads, and pop-up menus. Not removing a store (a sign-out's wipe), opening windows or choosing a server.
pub const ITEM_COMMANDS: &[&str] = &[
    "allow-sync-open",
    "allow-sync-call",
    "allow-sync-close",
    "allow-sync-stores",
    "allow-sync-has",
    "allow-popup-menu",
];

/// Grants the server's pages, and only its origin's, their commands: the main window's, and the item windows'.
/// Any other page a window shows (a provider's sign-in page, a link followed) can call nothing.
pub fn grant<R: Runtime>(app: &AppHandle<R>, server: &Server) -> tauri::Result<()> {
    // A capability is a local page's too unless it says not (the app's own page has no business with the store).
    let capability = |id: &str, window: &str, permissions: &[&str]| {
        let mut capability = CapabilityBuilder::new(id)
            .remote(server.pages())
            .local(false)
            .window(window);
        for permission in permissions {
            capability = capability.permission(*permission);
        }
        capability
    };
    app.add_capability(capability("server", WINDOW, SERVER_COMMANDS))?;
    app.add_capability(capability(
        "item",
        &format!("{}*", windows::PREFIX),
        ITEM_COMMANDS,
    ))
}

/// Opens a same-origin `/auth/...` flow in the user's system browser (e.g. OAuth or
/// passkey sign-in) so the user can authenticate with their browser session and return
/// via an `una-rs://auth/...` deep link.
#[tauri::command]
fn open_in_browser<R: Runtime>(
    app: AppHandle<R>,
    chosen: tauri::State<'_, Chosen>,
    path: String,
) -> Result<(), String> {
    let server = chosen.0.as_ref().ok_or("no_server")?;
    let target = server
        .external_sign_in_url(&path)
        .ok_or("invalid_auth_path")?;
    app.opener()
        .open_url(target.as_str(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// The server's origin, or none while one is to be chosen (the app's own page asks).
#[tauri::command]
fn server(chosen: tauri::State<'_, Chosen>) -> Option<String> {
    chosen.0.as_ref().map(Server::origin)
}

/// Saves the server chosen on the app's own page and starts the app again with it (`--server`, in place of any
/// it was started with), so only its pages are granted the store; `not_a_server` for what isn't an http(s) address.
#[tauri::command]
fn set_server<R: Runtime>(app: AppHandle<R>, url: String) -> Result<(), String> {
    let server = Server::parse(&url).ok_or("not_a_server")?;
    server::save(&config_dir(&app).map_err(|e| e.to_string())?, &server)
        .map_err(|e| e.to_string())?;
    let mut env = app.env();
    env.args_os = server::restart_args(&env.args_os, &server);
    let handle = app.clone();
    app.run_on_main_thread(move || {
        handle.cleanup_before_exit();
        tauri::process::restart(&env);
    })
    .map_err(|e| e.to_string())
}

/// Where the server chosen is saved: the app's configuration directory (a driven run's own, drive.rs).
fn config_dir<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<std::path::PathBuf> {
    match drive::sync_root() {
        Some(dir) => Ok(dir),
        None => app.path().app_config_dir(),
    }
}

/// The server chosen at start.
pub struct Chosen(pub Option<Server>);

/// Shows the window and brings it to the front.
pub fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Opens the app's own page, where another server is chosen; the item windows, the last server's, close.
pub fn choose_server(app: &AppHandle) {
    windows::close_all(app);
    show(app);
    if let Some(window) = app.get_webview_window(WINDOW)
        && let Ok(url) = "tauri://localhost/index.html".parse()
    {
        let _ = window.navigate(url);
    }
}

/// Opens an `una-rs:` link's page of the server in the window.
fn open_link(app: &AppHandle, link: &url::Url) {
    let Some(server) = app.state::<Chosen>().0.clone() else {
        return;
    };
    let Some(target) = server.link(link) else {
        return;
    };
    show(app);
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.navigate(target);
    }
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let config = config_dir(&handle)?;
    let args: Vec<String> = std::env::args().collect();
    let server = server::chosen(&args, std::env::var("UNA_SERVER_URL").ok(), &config);
    let words = Words(Lang::system());
    // Account ids are a server's own: each server's stores are in a directory of its own.
    let root = match drive::sync_root() {
        Some(root) => root,
        None => app.path().app_data_dir()?.join("sync"),
    }
    .join(
        server
            .as_ref()
            .map_or_else(|| "none".to_owned(), Server::key),
    );
    app.manage(Desktop {
        stores: std::sync::Mutex::new(Stores::new(root)),
        unread: std::sync::Mutex::new(tray::Unread::default()),
        words: Words(words.0),
    });
    app.manage(Chosen(server.clone()));
    app.manage(popup::Popups::default());
    #[cfg(target_os = "macos")]
    app.set_menu(menu::build(&handle, &words)?)?;

    let url = match &server {
        Some(server) => {
            grant(&handle, server)?;
            WebviewUrl::External(server.home())
        }
        None => WebviewUrl::App("index.html".into()),
    };
    let opener = handle.clone();
    let mut window = WebviewWindowBuilder::new(app, WINDOW, url);
    #[cfg(target_os = "macos")]
    if let Some(id) = drive::data_store() {
        window = window.data_store_identifier(id);
    }
    window
        .title("una-rs")
        .inner_size(1400.0, 860.0)
        .min_inner_size(380.0, 520.0)
        // A link the page opens in a new window (`target="_blank"`, ⌘-click) goes to the system's browser, or, for
        // one of the server's items, to a window of the app's own.
        .on_new_window(move |url, _| {
            if let Some(path) = windows::item_of(&opener, &url) {
                tauri::async_runtime::spawn(windows::open_window(opener.clone(), path));
            } else if matches!(url.scheme(), "http" | "https") {
                let _ = opener.opener().open_url(url.as_str(), None::<&str>);
            }
            NewWindowResponse::Deny
        })
        .build()?;
    tray::build(&handle, &words)?;
    links(&handle);
    drive::start(&handle, server.as_ref())?;
    Ok(())
}

/// `una-rs:` links: the one the app was started with, those that come while it runs, and a second start's (which
/// the single-instance plugin hands this one).
#[cfg(desktop)]
fn links(app: &AppHandle) {
    use tauri_plugin_deep_link::DeepLinkExt;
    if let Ok(Some(urls)) = app.deep_link().get_current() {
        for url in urls {
            open_link(app, &url);
        }
    }
    let handle = app.clone();
    app.deep_link().on_open_url(move |event| {
        for url in event.urls() {
            open_link(&handle, &url);
        }
    });
}

/// The app's configuration, icons and access control, as built (once: it embeds the app's Info.plist).
pub(crate) fn context<R: Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

pub fn run() {
    let builder = tauri::Builder::default();
    // A driven run is a copy beside any the person runs: it doesn't hand its start over to theirs.
    #[cfg(desktop)]
    let builder = if drive::enabled() {
        builder
    } else {
        builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show(app)
        }))
    }
    .plugin(tauri_plugin_deep_link::init());
    let app = builder
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            sync::sync_open,
            sync::sync_call,
            sync::sync_close,
            sync::sync_stores,
            sync::sync_has,
            sync::sync_remove,
            windows::open_window,
            popup::popup_menu,
            open_in_browser,
            server,
            set_server,
            drive::drive_report,
        ])
        .setup(setup)
        // A page that loads anew ends its worker without a word: what it had open closes.
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Started
                && let Ok(mut stores) = webview.state::<Desktop>().stores()
            {
                stores.close_tagged(webview.label());
            }
        })
        // The menu bar's commands, and the pop-up menus' choices (each to the menu its own window opened).
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if popup::chosen(app, id) {
                return;
            }
            if id == menu::CHANGE_SERVER {
                return choose_server(app);
            }
            if let Some(command) = menu::parse_id(id) {
                menu::run(app, command);
            }
        })
        .on_window_event(|window, event| match event {
            // The main window hides; an item's closes.
            WindowEvent::CloseRequested { api, .. } if window.label() == WINDOW => {
                api.prevent_close();
                let _ = window.hide();
            }
            // A window gone ends its page's worker without a word, as a load does.
            WindowEvent::Destroyed => {
                if let Ok(mut stores) = window.state::<Desktop>().stores() {
                    stores.close_tagged(window.label());
                }
            }
            _ => {}
        })
        .build(context());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            eprintln!("una-rs: {e}");
            std::process::exit(1);
        }
    };
    app.run(|app, event| {
        // The dock's icon clicked with the window hidden (macOS).
        if let RunEvent::Reopen { .. } = event {
            show(app);
        }
    });
}

#[cfg(test)]
mod tests;
