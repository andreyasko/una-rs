//! The menu bar (docs/desktop.md, "The menu bar and keys"), built from the one command table the page's keys read
//! too (web/src/desktop/commands.json, compiled in). On macOS only: there the menu bar is the app's, and Windows and
//! Linux would put it inside every window, above the web app's own header, so the page takes the same keys there.
//!
//! A command chosen (a click or its key) goes to the window the table names: `main` (brought forward) or the one in
//! front. The page hears it as an `una-command` event and says it took it; one that didn't (a guest's page, a page
//! of a build that doesn't know the id) gets what the table says it does done plainly: its page loaded, or Back,
//! Forward, Reload. Only a window showing the server's pages is told anything.
//!
//! Edit keeps the system's own items, or ⌘C, ⌘V and ⌘A would stop working in the web view. The app menu also has
//! Change server…, which is the app's and not the page's, so it is not in the table and has no key (⌘, is Settings).
use serde::Deserialize;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use crate::Chosen;
use crate::words::{Lang, Words};

/// The table, as the page's build has it.
const TABLE: &str = include_str!("../../../web/src/desktop/commands.json");
/// A menu bar item's id: the command's, namespaced, so neither the tray's nor a pop-up's is taken for one.
const PREFIX: &str = "cmd:";
/// The app menu's own item, not the page's: the app's page, where another server is chosen (lib.rs).
pub const CHANGE_SERVER: &str = "menu.change_server";

#[derive(Debug, Deserialize)]
pub struct Table {
    pub commands: Vec<Command>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Command {
    pub id: String,
    pub menu: String,
    pub accel: Option<String>,
    pub path: Option<String>,
    pub action: Option<String>,
    pub target: Target,
    pub en: String,
    pub ru: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Main,
    Focused,
}

impl Command {
    pub fn label(&self, lang: Lang) -> &str {
        match lang {
            Lang::En => &self.en,
            Lang::Ru => &self.ru,
        }
    }

    /// What is done when the page didn't take it: its page loaded, or the window's history moved. A path is the
    /// table's, checked to be one of the server's own (`/` and no second `/` or `\`).
    pub fn plainly(&self) -> Option<String> {
        if let Some(path) = &self.path {
            let quoted = serde_json::to_string(path).ok()?;
            return plain_path(path).then(|| format!("location.assign({quoted})"));
        }
        match self.action.as_deref()? {
            "back" => Some("history.back()".into()),
            "forward" => Some("history.forward()".into()),
            "reload" => Some("location.reload()".into()),
            _ => None,
        }
    }

    /// The script that tells the page: its event, and if no listener took it, what is done plainly.
    pub fn script(&self) -> Option<String> {
        let id = serde_json::to_string(&self.id).ok()?;
        let fallback = self.plainly().unwrap_or_default();
        Some(format!(
            "if (dispatchEvent(new CustomEvent('una-command', {{ detail: {id}, cancelable: true }}))) {{ {fallback} }}"
        ))
    }
}

fn plain_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-_.".contains(&b))
}

/// The table, read once. A table that doesn't parse fails the app's own tests; at run time it is an empty menu.
pub fn table() -> &'static Table {
    static TABLE_READ: std::sync::OnceLock<Table> = std::sync::OnceLock::new();
    TABLE_READ.get_or_init(|| {
        serde_json::from_str(TABLE).unwrap_or(Table {
            commands: Vec::new(),
        })
    })
}

pub fn command(id: &str) -> Option<&'static Command> {
    table().commands.iter().find(|c| c.id == id)
}

/// The command a menu event names, when it is one of the menu bar's.
pub fn parse_id(id: &str) -> Option<&'static Command> {
    command(id.strip_prefix(PREFIX)?)
}

/// The menu bar: the app's menu, File, Edit, View, Go and Window, the table's items in each.
pub fn build<R: Runtime>(app: &AppHandle<R>, words: &Words) -> tauri::Result<Menu<R>> {
    let lang = words.0;
    let items = |menu: &str| -> tauri::Result<Vec<MenuItem<R>>> {
        table()
            .commands
            .iter()
            .filter(|c| c.menu == menu)
            .map(|c| {
                MenuItem::with_id(
                    app,
                    format!("{PREFIX}{}", c.id),
                    c.label(lang),
                    true,
                    c.accel.as_deref(),
                )
            })
            .collect()
    };
    fn refs<R: Runtime>(v: &[MenuItem<R>]) -> Vec<&dyn tauri::menu::IsMenuItem<R>> {
        v.iter()
            .map(|i| i as &dyn tauri::menu::IsMenuItem<R>)
            .collect()
    }
    let sep = || PredefinedMenuItem::separator(app);

    let app_items = items("app")?;
    let change_server = MenuItem::with_id(
        app,
        CHANGE_SERVER,
        words.change_server(),
        true,
        None::<&str>,
    )?;
    let mut app_menu: Vec<&dyn tauri::menu::IsMenuItem<R>> = Vec::new();
    let about = PredefinedMenuItem::about(app, None, None)?;
    let (s1, s2, s3, s4) = (sep()?, sep()?, sep()?, sep()?);
    let services = PredefinedMenuItem::services(app, None)?;
    let hide = PredefinedMenuItem::hide(app, None)?;
    let hide_others = PredefinedMenuItem::hide_others(app, None)?;
    let show_all = PredefinedMenuItem::show_all(app, None)?;
    let quit = PredefinedMenuItem::quit(app, None)?;
    app_menu.push(&about);
    app_menu.push(&s1);
    app_menu.extend(refs(&app_items));
    app_menu.push(&change_server);
    app_menu.push(&s2);
    app_menu.push(&services);
    app_menu.push(&s3);
    app_menu.extend([
        &hide as &dyn tauri::menu::IsMenuItem<R>,
        &hide_others,
        &show_all,
    ]);
    app_menu.push(&s4);
    app_menu.push(&quit);
    let app_menu = Submenu::with_items(app, "una-rs", true, &app_menu)?;

    let file_items = items("file")?;
    let close = PredefinedMenuItem::close_window(app, None)?;
    let s5 = sep()?;
    let mut file: Vec<&dyn tauri::menu::IsMenuItem<R>> = refs(&file_items);
    file.push(&s5);
    file.push(&close);
    let file = Submenu::with_items(app, words.menu("file"), true, &file)?;

    let edit = Submenu::with_items(
        app,
        words.menu("edit"),
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &sep()?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;

    let view_items = items("view")?;
    let full = PredefinedMenuItem::fullscreen(app, None)?;
    let s6 = sep()?;
    let mut view: Vec<&dyn tauri::menu::IsMenuItem<R>> = refs(&view_items);
    view.push(&s6);
    view.push(&full);
    let view = Submenu::with_items(app, words.menu("view"), true, &view)?;

    let go_items = items("go")?;
    let go = Submenu::with_items(app, words.menu("go"), true, &refs(&go_items))?;

    let window = Submenu::with_items(
        app,
        words.menu("window"),
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, None)?,
        ],
    )?;
    let menu = Menu::with_items(app, &[&app_menu, &file, &edit, &view, &go, &window])?;
    #[cfg(target_os = "macos")]
    let _ = window.set_as_windows_menu_for_nsapp();
    Ok(menu)
}

/// The window a command goes to, when it shows the server's pages: the main one, or the one in front.
fn target<R: Runtime>(app: &AppHandle<R>, command: &Command) -> Option<WebviewWindow<R>> {
    let main = app.get_webview_window(crate::WINDOW);
    let window = match command.target {
        Target::Main => main,
        Target::Focused => app
            .webview_windows()
            .into_values()
            .find(|w| w.is_focused().unwrap_or(false))
            .or(main),
    }?;
    let server = app.state::<Chosen>().0.clone()?;
    window
        .url()
        .is_ok_and(|url| server.owns(&url))
        .then_some(window)
}

/// Runs a menu bar command: the page is told, and the main window brought forward for one that goes there.
pub fn run<R: Runtime>(app: &AppHandle<R>, command: &Command) {
    let Some(window) = target(app, command) else {
        return;
    };
    if command.target == Target::Main {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    if let Some(script) = command.script() {
        let _ = window.eval(script);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_read_and_every_command_does_something() {
        let table: Table = serde_json::from_str(TABLE).expect("commands.json parses");
        assert!(!table.commands.is_empty());
        let mut ids = std::collections::HashSet::new();
        for c in &table.commands {
            assert!(ids.insert(c.id.clone()), "{} twice", c.id);
            assert!(
                ["app", "file", "view", "go"].contains(&c.menu.as_str()),
                "{}: menu {}",
                c.id,
                c.menu
            );
            assert!(
                c.path.is_some() != c.action.is_some(),
                "{}: a path or an action",
                c.id
            );
            if let Some(path) = &c.path {
                assert!(plain_path(path), "{}: {path}", c.id);
            }
            assert!(!c.en.is_empty() && !c.ru.is_empty(), "{}: words", c.id);
            // A modifier and one key, as muda's accelerators read them (a menu item with one it can't read isn't built).
            if let Some(accel) = &c.accel {
                let parts: Vec<&str> = accel.split('+').collect();
                let (key, mods) = parts.split_last().expect("a key");
                assert!(!mods.is_empty(), "{}: {accel} has no modifier", c.id);
                assert!(
                    mods.iter()
                        .all(|m| ["CmdOrCtrl", "Shift", "Alt"].contains(m)),
                    "{}: {accel}",
                    c.id
                );
                assert!(key.len() == 1, "{}: {accel}", c.id);
            }
        }
    }

    #[test]
    fn a_command_tells_the_page_and_falls_back_plainly() {
        let home = command("go.home").expect("go.home");
        let script = home.script().expect("script");
        assert!(script.contains(r#"detail: "go.home""#), "{script}");
        assert!(script.contains(r#"location.assign("/")"#), "{script}");
        let back = command("go.back").expect("go.back");
        assert!(back.script().expect("script").contains("history.back()"));
        let pane = command("view.close_pane").expect("close pane");
        assert_eq!(pane.plainly(), None, "the page's own, or nothing");
        assert!(parse_id("cmd:go.home").is_some());
        assert!(parse_id("go.home").is_none(), "not namespaced: the tray's");
        assert!(parse_id("cmd:nothing").is_none());
        assert!(!plain_path("//evil.example"));
        assert!(!plain_path("/x\"),alert(1)//"));
    }
}
