//! An item in a window of its own (docs/desktop.md, "Windows of their own"): a post, a conversation, a profile or a group, opened
//! from the main window with ⌘Enter, ⌘-click or a double-click on its row. The window shows the server's page at
//! that address, as the main one does, in the same web view data store: one cookie, one service worker, and one
//! sync worker for all of them (the leader's Web Lock and `BroadcastChannel` reach across web views), so one native
//! store is open whichever window leads.
//!
//! These windows get the reduced capability `item` (lib.rs, `grant`): the store's calls, to lead when the main
//! window's page reloads, and pop-up menus. Not removing a store (a sign-out's wipe), not opening windows, not
//! choosing a server. A page that loads in one stays on the server's pages and off its sign-in pages; anything else
//! goes to the system's browser. They close when the store they share is removed (a sign-out, another account) and
//! when another server is chosen.
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use url::Url;

use crate::Chosen;
use crate::server::Server;

/// Labels of the windows this opens: the `item` capability's windows (`item-*`).
pub const PREFIX: &str = "item-";
/// No more than this many open at once.
pub const MAX_WINDOWS: usize = 20;

/// An address that opens in a window of its own: an item's page (`/posts/12`), a conversation's (`/messages/7`), a
/// profile's (`/people/8`, or any profile type's segment), a group's (`/groups/3`); with a section after it and a
/// `#fragment` (a comment), no query. Short, and of a path's plain characters.
pub fn check_path(path: &str) -> Result<(), &'static str> {
    const REFUSED: &str = "not_an_item";
    if path.len() > 200 || !path.starts_with('/') || path.starts_with("//") || path.contains("..") {
        return Err(REFUSED);
    }
    let (path, fragment) = path.split_once('#').unwrap_or((path, ""));
    if !path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/-_".contains(&b))
        || !fragment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(REFUSED);
    }
    let parts: Vec<&str> = path.trim_end_matches('/').split('/').skip(1).collect();
    let id_ok =
        |id: &str| !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit());
    match parts.as_slice() {
        [base, id] | [base, id, _]
            if id_ok(id)
                && base.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
                && !base.is_empty() =>
        {
            // Not the app's own screens: settings, search, Studio and the sign-in pages are no item's.
            if [
                "settings",
                "search",
                "studio",
                "sign-in",
                "auth",
                "recover-account",
                "api",
                "ui",
            ]
            .contains(base)
            {
                Err(REFUSED)
            } else {
                Ok(())
            }
        }
        _ => Err(REFUSED),
    }
}

/// One window per address: the same one again brings its window forward. FNV-1a, stable across runs.
pub fn label_for(path: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{PREFIX}{hash:016x}")
}

/// Whether a page an item window loads stays in it: the server's, but not its sign-in pages.
pub fn stays(server: &Server, url: &Url) -> bool {
    if !server.owns(url) {
        return false;
    }
    let path = url.path();
    !["/sign-in", "/auth/", "/recover-account", "/studio"]
        .iter()
        .any(|p| path == p.trim_end_matches('/') || path.starts_with(p))
}

/// The item a link for a new window names (a `target="_blank"` link, ⌘-click in the main window), when it is one
/// of the server's that opens in a window of its own.
pub fn item_of<R: Runtime>(app: &AppHandle<R>, url: &Url) -> Option<String> {
    let server = app.state::<Chosen>().0.clone()?;
    if !server.owns(url) || url.query().is_some() {
        return None;
    }
    let path = match url.fragment() {
        Some(f) => format!("{}#{f}", url.path()),
        None => url.path().to_owned(),
    };
    check_path(&path).is_ok().then_some(path)
}

pub fn is_item(label: &str) -> bool {
    label.starts_with(PREFIX)
}

/// Opens `path` of the server in a window of its own, or brings forward the one that shows it. Async: a window made
/// in a synchronous command can deadlock on Windows.
#[tauri::command]
pub async fn open_window<R: Runtime>(app: AppHandle<R>, path: String) -> Result<(), String> {
    check_path(&path)?;
    let server = app.state::<Chosen>().0.clone().ok_or("no_server")?;
    let label = label_for(&path);
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.unminimize();
        let _ = window.show();
        return window.set_focus().map_err(|e| e.to_string());
    }
    if app.webview_windows().keys().filter(|l| is_item(l)).count() >= MAX_WINDOWS {
        return Err("too_many_windows".into());
    }
    let mut url = server.home();
    let (p, fragment) = path.split_once('#').unwrap_or((&path, ""));
    url.set_path(p);
    url.set_fragment((!fragment.is_empty()).then_some(fragment));
    if !server.owns(&url) {
        return Err("not_an_item".into());
    }
    let opener = app.clone();
    let leaving = app.clone();
    let mut builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::External(url))
        .title("una-rs")
        .inner_size(720.0, 820.0)
        .min_inner_size(380.0, 480.0)
        // Named after what it shows (the page's title), so the Window menu and the window switcher tell them apart.
        .on_document_title_changed(|window, title| {
            let _ = window.set_title(&title);
        })
        // A page it loads stays on the server's pages and off its sign-in pages: those open in the main window,
        // which signs in and out; another site's open in the browser.
        .on_navigation(move |url| {
            let Some(server) = leaving.state::<Chosen>().0.clone() else {
                return false;
            };
            if stays(&server, url) {
                return true;
            }
            if server.owns(url) {
                if let Some(main) = leaving.get_webview_window(crate::WINDOW) {
                    let _ = main.navigate(url.clone());
                    let _ = main.show();
                    let _ = main.set_focus();
                }
            } else if matches!(url.scheme(), "http" | "https") {
                let _ = leaving.opener().open_url(url.as_str(), None::<&str>);
            }
            false
        })
        // No window opens another: a link for a new one goes to the system's browser, the server's included.
        .on_new_window(move |url, _| {
            if matches!(url.scheme(), "http" | "https") {
                let _ = opener.opener().open_url(url.as_str(), None::<&str>);
            }
            NewWindowResponse::Deny
        });
    #[cfg(target_os = "macos")]
    {
        builder = builder.tabbing_identifier("una-rs");
        if let Some(id) = crate::drive::data_store() {
            builder = builder.data_store_identifier(id);
        }
    }
    builder.build().map(|_| ()).map_err(|e| e.to_string())
}

/// Closes every item window: what they show is a session's that ended, or another server's. Destroyed, not closed:
/// a close is a page's to answer.
pub fn close_all<R: Runtime>(app: &AppHandle<R>) {
    for (label, window) in app.webview_windows() {
        if is_item(&label) {
            let _ = window.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_conversations_profiles_and_groups_open_in_windows() {
        for path in [
            "/posts/12",
            "/feed-posts/12",
            "/discussions/15",
            "/photos/4",
            "/events/9",
            "/messages/7",
            "/people/8",
            "/people/8/about",
            "/organizations/3",
            "/groups/67",
            "/groups/67/members",
            "/posts/12#comment-99-in-55",
        ] {
            assert_eq!(check_path(path), Ok(()), "{path}");
        }
        for path in [
            "",
            "posts/12",
            "//evil.example/posts/1",
            "/posts",
            "/posts/x",
            "/posts/12?x=1",
            "/posts/../settings/1",
            "/settings/1",
            "/sign-in/1",
            "/studio/1",
            "/posts/12/a/b",
            "/posts/12#a b",
            "/Posts/12",
            "/posts/123456789012345678901",
            &format!("/posts/{}", "1".repeat(300)),
        ] {
            assert!(check_path(path).is_err(), "{path}");
        }
    }

    #[test]
    fn one_window_per_address() {
        assert_eq!(label_for("/posts/12"), label_for("/posts/12"));
        assert_ne!(label_for("/posts/12"), label_for("/posts/13"));
        let label = label_for("/messages/7");
        assert!(
            is_item(&label) && label.len() == PREFIX.len() + 16,
            "{label}"
        );
        assert!(!is_item(crate::WINDOW));
    }

    #[test]
    fn an_item_window_stays_on_the_servers_pages_and_off_its_sign_in() {
        let s = Server::parse("http://localhost:8880").expect("server");
        let ok = |u: &str| stays(&s, &Url::parse(u).expect("url"));
        assert!(ok("http://localhost:8880/posts/12"));
        assert!(ok("http://localhost:8880/"));
        assert!(
            ok("http://localhost:8880/signing-off"),
            "a path that only starts the same"
        );
        assert!(!ok("http://localhost:8880/sign-in"));
        assert!(!ok("http://localhost:8880/sign-in?next=/"));
        assert!(!ok("http://localhost:8880/auth/callback/x"));
        assert!(!ok("http://localhost:8880/studio/pages"));
        assert!(!ok("http://evil.example/posts/12"));
        assert!(!ok("https://localhost:8880/posts/12"));
    }
}
