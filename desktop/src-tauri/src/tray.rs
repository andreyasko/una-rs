//! The tray, the dock's badge and system notifications (docs/desktop.md, "Native features"). The counts are the
//! stream's own badges (`notifications`, `messages`), as the store applies them (sync.rs): nothing here asks the
//! server. A notification says how many came, never what they say: the words of a notification are the web app's,
//! from the server's catalog, and the app's own words are few (words.rs).
use serde_json::{Map, Value};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_notification::NotificationExt;

use crate::words::Words;

pub const TRAY: &str = "main";

/// The badges last heard, to tell what rose.
#[derive(Debug, Default)]
pub struct Unread {
    notifications: Option<i64>,
    messages: Option<i64>,
}

/// What rose since the last answer: new notifications, and conversations with new messages.
#[derive(Debug, PartialEq, Eq)]
pub struct Notice {
    pub notifications: u64,
    pub messages: u64,
}

impl Unread {
    /// Takes the badges an answer carried (only those it names; the others stay as they were). The first heard of
    /// each is where the count stands, not news: a notification is for a rise after it.
    pub fn observe(&mut self, badges: &Map<String, Value>) -> Option<Notice> {
        let rose = |kept: &mut Option<i64>, name: &str| -> u64 {
            let Some(now) = badges.get(name).and_then(Value::as_i64) else {
                return 0;
            };
            let before = kept.replace(now);
            before.map_or(0, |b| u64::try_from(now - b).unwrap_or(0))
        };
        let notice = Notice {
            notifications: rose(&mut self.notifications, "notifications"),
            messages: rose(&mut self.messages, "messages"),
        };
        (notice.notifications > 0 || notice.messages > 0).then_some(notice)
    }

    /// Everything unread, for the tray and the dock.
    pub fn total(&self) -> i64 {
        self.notifications.unwrap_or(0).max(0) + self.messages.unwrap_or(0).max(0)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// The tray's icon and menu: open the window, choose another server, quit.
pub fn build(app: &AppHandle, words: &Words) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", words.open(), true, None::<&str>)?;
    let server = MenuItem::with_id(app, "server", words.change_server(), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", words.quit(), true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &server, &quit])?;
    TrayIconBuilder::with_id(TRAY)
        .icon(Image::from_bytes(include_bytes!("../icons/tray.png"))?)
        .icon_as_template(true)
        .tooltip(words.unread(0))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => crate::show(app),
            "server" => crate::choose_server(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                crate::show(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

/// The count on the tray (beside its icon, on macOS) and the dock.
pub fn show_unread<R: Runtime>(app: &AppHandle<R>, total: i64, words: &Words) {
    let n = u64::try_from(total).unwrap_or(0);
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_tooltip(Some(words.unread(n)));
        let _ = tray.set_title((n > 0).then(|| n.to_string()));
    }
    if let Some(window) = app.get_webview_window(crate::WINDOW) {
        let _ = window.set_badge_count((n > 0).then_some(total));
    }
}

/// A system notification for what rose, unless the window is in front: there the page shows it.
pub fn notify<R: Runtime>(app: &AppHandle<R>, notice: Notice, words: &Words) {
    let in_front = app
        .get_webview_window(crate::WINDOW)
        .is_some_and(|w| w.is_focused().unwrap_or(false) && w.is_visible().unwrap_or(false));
    if in_front {
        return;
    }
    let title = if notice.notifications > 0 {
        words.new_notifications(notice.notifications)
    } else {
        words.new_messages(notice.messages)
    };
    let _ = app
        .notification()
        .builder()
        .title(title)
        .body(words.open_to_read())
        .show();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn badges(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn a_rise_is_news_and_the_first_count_is_not() {
        let mut u = Unread::default();
        assert_eq!(
            u.observe(&badges(json!({"notifications": 3, "messages": 1}))),
            None,
            "where it stands"
        );
        assert_eq!(u.total(), 4);
        assert_eq!(
            u.observe(&badges(json!({"notifications": 5}))),
            Some(Notice {
                notifications: 2,
                messages: 0
            })
        );
        assert_eq!(u.total(), 6, "messages as they were");
        assert_eq!(
            u.observe(&badges(json!({"notifications": 0, "messages": 1}))),
            None,
            "read: no news"
        );
        assert_eq!(
            u.observe(&badges(json!({"messages": 2}))),
            Some(Notice {
                notifications: 0,
                messages: 1
            })
        );
        assert_eq!(u.observe(&badges(json!({}))), None);
        u.clear();
        assert_eq!(u.total(), 0);
        assert_eq!(
            u.observe(&badges(json!({"notifications": 9}))),
            None,
            "after a sign-out, a fresh start"
        );
    }
}
