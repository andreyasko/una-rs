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

struct App {
    _dir: tempfile::TempDir,
    _app: tauri::App<tauri::test::MockRuntime>,
    window: tauri::WebviewWindow<tauri::test::MockRuntime>,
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
            crate::open_in_browser,
            crate::server,
        ])
        .build(crate::context())
        .expect("app");
    app.manage(Desktop {
        stores: std::sync::Mutex::new(Stores::new(dir.path().join("sync"))),
        unread: std::sync::Mutex::new(Unread::default()),
        words: Words(Lang::En),
    });
    app.manage(crate::Chosen(Server::parse("http://localhost:8480")));
    let server = Server::parse("http://localhost:8480").expect("server");
    crate::grant(app.handle(), &server).expect("granted");
    let window =
        WebviewWindowBuilder::new(&app, crate::WINDOW, WebviewUrl::External(server.home()))
            .build()
            .expect("window");
    App {
        _dir: dir,
        _app: app,
        window,
    }
}

fn call(app: &App, from: &str, cmd: &str, args: Value) -> Result<Value, Value> {
    get_ipc_response(
        &app.window,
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
    // The server's pages get the store's commands and nothing else of the app's.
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
}
