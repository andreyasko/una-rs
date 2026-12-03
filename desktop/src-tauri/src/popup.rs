//! Native pop-up menus (docs/desktop.md, "Pop-up menus"): the web app's row and card menus, and a row's context
//! menu, open as the system's own menu in the app (NSMenu on macOS). The page sends the items' words and flags and
//! where to open; Rust checks them, builds the menu and answers which item was chosen, or none. The page gets this
//! command and no `core:menu:*` permission, which would let it change the menu bar or the tray's.
//!
//! An item's id is made here: `popup␟<window label>␟<menu>␟<index>`, the label the window's own (from Tauri, never
//! from the page), so a choice reaches only the menu that window opened, and the page's answer is the index into
//! what it sent. Showing a menu holds the main thread until it closes (macOS); the choice comes as a menu event
//! after that, and is waited for a moment.
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use serde::Deserialize;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, LogicalPosition, Manager, Runtime, WebviewWindow};

const PREFIX: &str = "popup";
const SEP: char = '\u{1f}';
pub const MAX_ITEMS: usize = 40;
pub const MAX_TEXT: usize = 120;
/// How long a choice may take to come after the menu closed.
const CHOICE_MS: u64 = 400;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Entry {
    Item {
        text: String,
        #[serde(default = "yes")]
        enabled: bool,
        /// A check item, checked or not.
        checked: Option<bool>,
    },
    Separator,
}

fn yes() -> bool {
    true
}

/// The menus open now, by window: which one, and where its choice goes.
#[derive(Default)]
pub struct Popups {
    next: Mutex<u64>,
    open: Mutex<HashMap<String, (u64, Sender<usize>)>>,
}

pub fn item_id(label: &str, menu: u64, index: usize) -> String {
    format!("{PREFIX}{SEP}{label}{SEP}{menu}{SEP}{index}")
}

/// The window, menu and item a menu event names, when it is one of these menus' items.
pub fn parse_id(id: &str) -> Option<(&str, u64, usize)> {
    let mut parts = id.split(SEP);
    if parts.next()? != PREFIX {
        return None;
    }
    let label = parts.next().filter(|l| !l.is_empty())?;
    let menu = parts.next()?.parse().ok()?;
    let index = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((label, menu, index))
}

/// The items are fit to show: 1 to 40 of them, at least one an item, each item's words 1 to 120 characters with no
/// control characters.
pub fn check(entries: &[Entry]) -> Result<(), String> {
    if entries.is_empty() || entries.len() > MAX_ITEMS {
        return Err("a menu has 1 to 40 entries".into());
    }
    let mut items = 0;
    for e in entries {
        if let Entry::Item { text, .. } = e {
            items += 1;
            let n = text.chars().count();
            if n == 0 || n > MAX_TEXT || text.chars().any(char::is_control) {
                return Err("an item's words are 1 to 120 characters".into());
            }
        }
    }
    if items == 0 {
        return Err("a menu has an item".into());
    }
    Ok(())
}

/// Words as a native menu shows them: `&` marks a mnemonic to muda (`&&` is a plain one), and names have them.
pub fn menu_text(text: &str) -> String {
    text.replace('&', "&&")
}

/// Where to open: in the window's page, in CSS pixels from its top left, inside the window.
pub fn place(x: f64, y: f64, width: f64, height: f64) -> LogicalPosition<f64> {
    let fit = |v: f64, max: f64| {
        if v.is_finite() {
            v.clamp(0.0, max.max(0.0))
        } else {
            0.0
        }
    };
    LogicalPosition::new(fit(x, width), fit(y, height))
}

/// A menu event that is a pop-up's choice: handed to the menu that window has open. True when it was one.
pub fn chosen<R: Runtime>(app: &AppHandle<R>, id: &str) -> bool {
    let Some((label, menu, index)) = parse_id(id) else {
        return false;
    };
    if let Ok(open) = app.state::<Popups>().open.lock()
        && let Some((current, tx)) = open.get(label)
        && *current == menu
    {
        let _ = tx.send(index);
    }
    true
}

fn build<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    menu: u64,
    entries: &[Entry],
) -> tauri::Result<Menu<R>> {
    let mut items: Vec<Box<dyn IsMenuItem<R>>> = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let id = item_id(label, menu, index);
        items.push(match entry {
            Entry::Separator => Box::new(PredefinedMenuItem::separator(app)?),
            Entry::Item {
                text,
                enabled,
                checked: Some(checked),
            } => Box::new(CheckMenuItem::with_id(
                app,
                id,
                menu_text(text),
                *enabled,
                *checked,
                None::<&str>,
            )?),
            Entry::Item { text, enabled, .. } => Box::new(MenuItem::with_id(
                app,
                id,
                menu_text(text),
                *enabled,
                None::<&str>,
            )?),
        });
    }
    let refs: Vec<&dyn IsMenuItem<R>> = items.iter().map(AsRef::as_ref).collect();
    Menu::with_items(app, &refs)
}

/// Opens a menu of `entries` at (`x`, `y`) in the calling window's page; answers the index of the item chosen, or
/// none when it was closed without a choice.
#[tauri::command]
pub async fn popup_menu<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    entries: Vec<Entry>,
    x: f64,
    y: f64,
) -> Result<Option<usize>, String> {
    check(&entries)?;
    let label = window.label().to_owned();
    let popups = app.state::<Popups>();
    let menu = {
        let mut next = popups.next.lock().map_err(|e| e.to_string())?;
        *next += 1;
        *next
    };
    let (tx, rx) = channel();
    popups
        .open
        .lock()
        .map_err(|e| e.to_string())?
        .insert(label.clone(), (menu, tx));
    let built = build(&app, &label, menu, &entries).map_err(|e| e.to_string())?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let size = window
        .inner_size()
        .map(|s| s.to_logical::<f64>(scale))
        .unwrap_or_default();
    let at = place(x, y, size.width, size.height);
    let shown = if crate::drive::enabled() {
        // A driven run: the item its script picks is chosen through the same path a click takes (no menu shown:
        // the system's holds the main thread until a person closes it).
        if let Some(index) = crate::drive::take_pick() {
            chosen(&app, &item_id(&label, menu, index));
        }
        Ok(())
    } else {
        let window = window.clone();
        tauri::async_runtime::spawn_blocking(move || {
            window.popup_menu_at(&built, at).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())?
    };
    let answer = tauri::async_runtime::spawn_blocking(move || {
        rx.recv_timeout(Duration::from_millis(CHOICE_MS)).ok()
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Ok(mut open) = popups.open.lock()
        && open.get(&label).is_some_and(|(m, _)| *m == menu)
    {
        open.remove(&label);
    }
    shown?;
    Ok(answer.filter(|&i| matches!(entries.get(i), Some(Entry::Item { enabled: true, .. }))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_names_its_window_menu_and_item() {
        let id = item_id("item-00ab", 7, 3);
        assert_eq!(parse_id(&id), Some(("item-00ab", 7, 3)));
        assert_eq!(parse_id("cmd:go.home"), None, "the menu bar's");
        assert_eq!(parse_id("open"), None, "the tray's");
        assert_eq!(
            parse_id(&format!("popup{SEP}{SEP}1{SEP}2")),
            None,
            "no window"
        );
        assert_eq!(parse_id(&format!("popup{SEP}main{SEP}x{SEP}2")), None);
        assert_eq!(
            parse_id(&format!("{id}{SEP}9")),
            None,
            "nothing after the item"
        );
    }

    #[test]
    fn menus_stay_small_and_plain() {
        let item = |text: &str| Entry::Item {
            text: text.into(),
            enabled: true,
            checked: None,
        };
        assert!(check(&[]).is_err());
        assert!(check(&[Entry::Separator]).is_err(), "an item at least");
        assert!(check(&[item("")]).is_err());
        assert!(check(&[item(&"x".repeat(121))]).is_err());
        assert!(check(&[item("a\nb")]).is_err());
        assert!(
            check(&[item(&"я".repeat(120))]).is_ok(),
            "characters, not bytes"
        );
        assert!(check(&(0..41).map(|_| item("x")).collect::<Vec<_>>()).is_err());
        let entries: Vec<Entry> = serde_json::from_value(serde_json::json!([
            { "kind": "item", "text": "Reply" },
            { "kind": "separator" },
            { "kind": "item", "text": "Pinned", "checked": true },
            { "kind": "item", "text": "Later", "enabled": false }
        ]))
        .expect("entries");
        assert!(check(&entries).is_ok());
        assert!(
            serde_json::from_value::<Vec<Entry>>(
                serde_json::json!([{ "kind": "submenu", "text": "x" }])
            )
            .is_err(),
            "only items and separators"
        );
        assert_eq!(menu_text("Arts & Crafts"), "Arts && Crafts");
    }

    #[test]
    fn a_menu_opens_inside_its_window() {
        assert_eq!(
            place(10.0, 20.0, 800.0, 600.0),
            LogicalPosition::new(10.0, 20.0)
        );
        assert_eq!(
            place(-5.0, 9000.0, 800.0, 600.0),
            LogicalPosition::new(0.0, 600.0)
        );
        assert_eq!(
            place(f64::NAN, f64::INFINITY, 800.0, 600.0),
            LogicalPosition::new(0.0, 0.0)
        );
    }
}
