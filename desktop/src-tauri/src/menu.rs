//! Native desktop menu bar: app actions (Change server, Reload, Quit) plus standard
//! Edit and Window menus so platform keyboard shortcuts (Copy, Paste, Undo, Select All)
//! work inside WebKit inputs on macOS and desktop platforms.
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager};

use crate::words::Words;

pub fn build(app: &AppHandle, words: &Words) -> tauri::Result<()> {
    let change_server = MenuItem::with_id(
        app,
        "menu.change_server",
        words.change_server(),
        true,
        Some("CmdOrCtrl+,"),
    )?;
    let reload = MenuItem::with_id(
        app,
        "menu.reload",
        words.reload(),
        true,
        Some("CmdOrCtrl+R"),
    )?;
    let quit = MenuItem::with_id(app, "menu.quit", words.quit(), true, Some("CmdOrCtrl+Q"))?;

    let app_menu = Submenu::with_items(
        app,
        "una-rs",
        true,
        &[
            &PredefinedMenuItem::about(app, None, None)?,
            &PredefinedMenuItem::separator(app)?,
            &change_server,
            &reload,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;

    let edit_menu = Submenu::with_items(
        app,
        words.edit(),
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;

    let window_menu = Submenu::with_items(
        app,
        words.window(),
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::close_window(app, None)?,
        ],
    )?;

    let menu = Menu::with_items(app, &[&app_menu, &edit_menu, &window_menu])?;
    app.set_menu(menu)?;
    app.on_menu_event(|app, event| match event.id().as_ref() {
        "menu.change_server" => crate::choose_server(app),
        "menu.reload" => {
            if let Some(window) = app.get_webview_window(crate::WINDOW) {
                let _ = window.reload();
            }
        }
        "menu.quit" => app.exit(0),
        _ => {}
    });
    Ok(())
}
