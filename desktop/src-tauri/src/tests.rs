//! The app's commands through Tauri's own IPC and access control, on its mock runtime: who may call the store's
//! commands, and that they answer as the worker expects. The store's own behaviour is crates/una-sync-host's tests;
//! the app driven for real is desktop/drive.mjs.
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
use una_sync_host::Stores;

use crate::server::Server;
use crate::sync::Desktop;
use crate::tray::Unread;
use crate::words::{Lang, Words};

type Window = tauri::WebviewWindow<tauri::test::MockRuntime>;

struct App {
    _dir: tempfile::TempDir,
    app: tauri::App<tauri::test::MockRuntime>,
    window: Window,
    /// An item's window of its own (windows.rs), with its reduced capability.
    item: Window,
}

fn app() -> App {
    let dir = tempfile::tempdir().expect("dir");
    let app = mock_builder()
        .invoke_handler(tauri::generate_handler![
            crate::sync::sync_open,
            crate::sync::sync_call,
            crate::sync::sync_close,
            crate::sync::sync_stores,
            crate::sync::sync_has,
            crate::sync::sync_remove,
            crate::windows::open_window,
            crate::popup::popup_menu,
            crate::open_in_browser,
            crate::server,
            crate::set_server,
        ])
        .build(crate::context())
        .expect("app");
    app.manage(Desktop {
        stores: std::sync::Mutex::new(Stores::new(dir.path().join("sync"))),
        unread: std::sync::Mutex::new(Unread::default()),
        words: Words(Lang::En),
    });
    app.manage(crate::Chosen(Server::parse("http://localhost:8480")));
    app.manage(crate::popup::Popups::default());
    let server = Server::parse("http://localhost:8480").expect("server");
    crate::grant(app.handle(), &server).expect("granted");
    let window =
        WebviewWindowBuilder::new(&app, crate::WINDOW, WebviewUrl::External(server.home()))
            .build()
            .expect("window");
    let item = WebviewWindowBuilder::new(
        &app,
        crate::windows::label_for("/posts/1"),
        WebviewUrl::External(server.home()),
    )
    .build()
    .expect("item window");
    App {
        _dir: dir,
        app,
        window,
        item,
    }
}

fn call(app: &App, from: &str, cmd: &str, args: Value) -> Result<Value, Value> {
    call_in(&app.window, from, cmd, args)
}

fn call_in(window: &Window, from: &str, cmd: &str, args: Value) -> Result<Value, Value> {
    get_ipc_response(
        window,
        InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: from.parse().expect("url"),
            body: InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        },
    )
    .map(|body| body.deserialize::<Value>().expect("json"))
}

const PAGE: &str = "http://localhost:8480/messages";

#[test]
fn the_servers_pages_open_call_and_remove_a_store() {
    let app = app();
    let id = call(
        &app,
        PAGE,
        "sync_open",
        json!({"account": "11", "profile": "21", "maxList": 60}),
    )
    .expect("opened");
    let cursor = call(
        &app,
        PAGE,
        "sync_call",
        json!({"id": id, "name": "cursor", "args": []}),
    )
    .expect("cursor");
    assert_eq!(
        cursor,
        Value::Null,
        "nothing yet: the worker reads it as undefined"
    );
    let frame = json!({"type": "sync", "protocol": 1, "data": {"cursor": "c1", "badges": {"notifications": 1}}}).to_string();
    let applied = call(
        &app,
        PAGE,
        "sync_call",
        json!({"id": id, "name": "applyFrameWith", "args": [frame, "{}", true]}),
    )
    .expect("applied");
    assert!(
        applied
            .as_str()
            .is_some_and(|a| a.contains("\"notifications\":1")),
        "{applied}"
    );
    assert_eq!(
        call(&app, PAGE, "sync_has", json!({"account": "11"})),
        Ok(json!(true))
    );
    assert_eq!(
        call(&app, PAGE, "sync_stores", json!({})),
        Ok(json!(["11"]))
    );
    assert_eq!(
        call(&app, PAGE, "sync_remove", json!({"account": "11"})),
        Ok(json!(false)),
        "open: tried again"
    );
    assert_eq!(
        call(
            &app,
            PAGE,
            "sync_call",
            json!({"id": id, "name": "free", "args": []})
        ),
        Ok(Value::Null)
    );
    assert_eq!(
        call(&app, PAGE, "sync_remove", json!({"account": "11"})),
        Ok(json!(true))
    );
    assert_eq!(call(&app, PAGE, "sync_stores", json!({})), Ok(json!([])));
    let refused = call(
        &app,
        PAGE,
        "sync_open",
        json!({"account": "../11", "profile": "21"}),
    );
    assert!(refused.is_err(), "not an account id: {refused:?}");
}

#[test]
fn no_other_page_may_use_the_store() {
    let app = app();
    for from in [
        "http://evil.example/",
        "https://localhost:8480/",
        "http://localhost:8481/",
        "http://127.0.0.1:8480/",
        "tauri://localhost/index.html",
    ] {
        for cmd in ["sync_open", "sync_stores", "sync_remove"] {
            let answer = call(&app, from, cmd, json!({"account": "11", "profile": "21"}));
            assert!(answer.is_err(), "{cmd} from {from}: {answer:?}");
        }
    }
    // The app's own page may ask which server it is (and choose another, which starts the app again: not called).
    assert_eq!(
        call(&app, "tauri://localhost/index.html", "server", json!({})),
        Ok(json!("http://localhost:8480"))
    );
    // The server's pages get the store's commands, windows and pop-up menus, and nothing else of the app's.
    for cmd in ["set_server", "server", "drive_report"] {
        let answer = call(
            &app,
            PAGE,
            cmd,
            json!({"url": "http://evil.example", "text": "x"}),
        );
        assert!(answer.is_err(), "{cmd}: {answer:?}");
    }
    // System-browser auth rejects non-auth or cross-origin paths, and never works from other origins.
    assert_eq!(
        call(
            &app,
            PAGE,
            "open_in_browser",
            json!({"path": "https://evil.example/auth/login"})
        ),
        Err(json!("invalid_auth_path"))
    );
    assert_eq!(
        call(&app, PAGE, "open_in_browser", json!({"path": "/messages"})),
        Err(json!("invalid_auth_path"))
    );
    assert!(
        call(
            &app,
            "http://evil.example/",
            "open_in_browser",
            json!({"path": "/auth/external/apple/start"})
        )
        .is_err()
    );
    // Nor does another origin get a window or a menu.
    for (cmd, args) in [
        ("open_window", json!({"path": "/posts/1"})),
        (
            "popup_menu",
            json!({"entries": [{"kind": "item", "text": "x"}], "x": 0, "y": 0}),
        ),
    ] {
        let answer = call(&app, "http://evil.example/", cmd, args);
        assert!(answer.is_err(), "{cmd}: {answer:?}");
    }
}

#[test]
fn the_main_window_opens_an_item_in_a_window_of_its_own() {
    let app = app();
    let refused = call(&app, PAGE, "open_window", json!({"path": "/settings/1"}));
    assert_eq!(refused, Err(json!("not_an_item")));
    assert!(
        call(
            &app,
            PAGE,
            "open_window",
            json!({"path": "//evil.example/posts/1"})
        )
        .is_err()
    );
    call(
        &app,
        PAGE,
        "open_window",
        json!({"path": "/posts/7#comment-3"}),
    )
    .expect("opened");
    let label = crate::windows::label_for("/posts/7#comment-3");
    let window = app.app.get_webview_window(&label).expect("its window");
    assert_eq!(
        window.url().expect("url").as_str(),
        "http://localhost:8480/posts/7#comment-3",
        "the server's page, its comment in view"
    );
    // The same address again: the same window, brought forward.
    call(
        &app,
        PAGE,
        "open_window",
        json!({"path": "/posts/7#comment-3"}),
    )
    .expect("again");
    let items = app
        .app
        .webview_windows()
        .into_keys()
        .filter(|l| crate::windows::is_item(l))
        .count();
    assert_eq!(items, 2, "this one and the fixture's");
    // That a sign-out (its store removed) closes them is the driven run's: the mock runtime keeps a destroyed window.
}

#[test]
fn an_item_window_reads_and_replies_and_no_more() {
    let app = app();
    // Its page may lead the sync worker when the main window's reloads: the store's calls.
    let id = call_in(
        &app.item,
        PAGE,
        "sync_open",
        json!({"account": "11", "profile": "21"}),
    )
    .expect("opened");
    assert_eq!(
        call_in(
            &app.item,
            PAGE,
            "sync_call",
            json!({"id": id, "name": "cursor", "args": []})
        ),
        Ok(Value::Null)
    );
    assert_eq!(
        call_in(&app.item, PAGE, "sync_stores", json!({})),
        Ok(json!(["11"]))
    );
    // Not a sign-out's wipe, a window, the server, or another server.
    for (cmd, args) in [
        ("sync_remove", json!({"account": "11"})),
        ("open_window", json!({"path": "/posts/2"})),
        ("server", json!({})),
        ("set_server", json!({"url": "http://evil.example"})),
    ] {
        let answer = call_in(&app.item, PAGE, cmd, args);
        assert!(answer.is_err(), "{cmd} from an item's window: {answer:?}");
    }
    assert!(
        call_in(
            &app.item,
            "http://evil.example/",
            "sync_open",
            json!({"account": "11", "profile": "21"})
        )
        .is_err()
    );
    // A pop-up menu's items are checked before anything is shown.
    let refused = call_in(
        &app.item,
        PAGE,
        "popup_menu",
        json!({"entries": [], "x": 0, "y": 0}),
    );
    assert_eq!(refused, Err(json!("a menu has 1 to 40 entries")));
    let refused = call_in(
        &app.item,
        PAGE,
        "popup_menu",
        json!({"entries": [{"kind": "submenu"}], "x": 0, "y": 0}),
    );
    assert!(refused.is_err(), "{refused:?}");
}
