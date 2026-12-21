//! The native menu, with the items of Electron's `main.ts` (Windows/Linux). Most items send
//! `event:menu` with a `MenuAction`; the renderer runs it.
//!
//! Shortcuts: a native accelerator on Windows and Linux takes the key before the page sees it, so
//! Ctrl+D, Ctrl+R, Ctrl+P, Ctrl+S, Ctrl+Shift+C and Ctrl+` would never reach the terminal (EOF,
//! history search...). The renderer handles every menu shortcut itself instead, after the terminal
//! had its chance (`src/shortcuts.ts`), as Electron did. The menu only shows them: Windows draws the
//! text after a tab right-aligned like an accelerator. On macOS the accelerators are registered
//! natively, as Cmd never reaches the terminal. Zoom and full screen have no renderer command, so
//! they keep native accelerators everywhere.
//!
//! macOS gets the menu a Mac app has: the app menu (About, Check for Updates, Settings ⌘,, Hide,
//! Quit ⌘Q), the standard Edit menu (without it ⌘C/⌘V/⌘A do nothing in a web view's text fields)
//! and a Window menu. File has no Settings or Exit there, and Help is not needed.

use crate::controller::{events, Controller};
use crate::types::MenuAction;
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::{AppHandle, Manager, Runtime};

/// Items that send a `MenuAction`: (id, label, shortcut).
const FILE: &[(&str, &str, &str)] = &[
    ("siteManager", "Site Manager…", "CmdOrCtrl+S"),
    ("-", "", ""),
    ("importSites", "Import from RemoteSSH…", "CmdOrCtrl+Shift+I"),
    ("exportSites", "Export Sites…", "CmdOrCtrl+Shift+E"),
    ("-", "", ""),
    ("settings", "Settings…", "CmdOrCtrl+,"),
];

const SERVER: &[(&str, &str, &str)] = &[
    ("reconnect", "Reconnect", "CmdOrCtrl+R"),
    ("disconnect", "Disconnect", "CmdOrCtrl+D"),
    ("refresh", "Refresh", "F5"),
    ("-", "", ""),
    ("customCommand", "Enter Custom Command…", ""),
];

const TRANSFER: &[(&str, &str, &str)] = &[
    ("toggleQueue", "Pause / Resume Queue", "CmdOrCtrl+P"),
    ("stopAll", "Stop All Transfers", "CmdOrCtrl+."),
    ("clearFinished", "Clear Completed", ""),
];

const VIEW: &[(&str, &str, &str)] = &[
    ("toggleHidden", "Show Hidden Files", "CmdOrCtrl+Shift+H"),
    ("toggleCompare", "Directory Comparison", "CmdOrCtrl+Shift+C"),
    ("toggleSync", "Synchronized Browsing", "CmdOrCtrl+Shift+Y"),
    ("toggleLog", "Message Log", "CmdOrCtrl+Shift+L"),
    ("toggleTerminal", "Terminal", "Ctrl+`"),
];

const ZOOM_STEP: f64 = 0.1;

/// The current page zoom (set by the View menu).
pub struct Zoom(pub std::sync::Mutex<f64>);

/// Sent with the new zoom when it changes. The renderer needs it to place files dropped from the
/// system on WebKit (macOS, Linux), whose drop positions are taken before the page zoom (`drag.ts`).
/// Tauri only: not part of the Electron event contract.
pub const ZOOM_EVENT: &str = "event:zoom";

/// `MenuAction` for a menu item id, when the item is one.
pub fn action(id: &str) -> Option<MenuAction> {
    serde_json::from_value(serde_json::Value::String(id.into())).ok()
}

/// The File menu's items: on macOS the last two (a separator and Settings) go to the app menu.
fn file_items(mac: bool) -> &'static [(&'static str, &'static str, &'static str)] {
    if mac {
        &FILE[..FILE.len() - 2]
    } else {
        FILE
    }
}

/// Full screen: ⌃⌘F on macOS, F11 elsewhere.
fn fullscreen_accel(mac: bool) -> &'static str {
    if mac {
        "Ctrl+Cmd+F"
    } else {
        "F11"
    }
}

/// How a shortcut is shown on Windows and Linux ("Ctrl+Shift+I").
fn shortcut_text(accel: &str) -> String {
    accel.replace("CmdOrCtrl", "Ctrl")
}

fn item<R: Runtime>(
    app: &AppHandle<R>,
    (id, label, accel): (&str, &str, &str),
) -> tauri::Result<tauri::menu::MenuItem<R>> {
    let native = cfg!(target_os = "macos");
    let mut text = label.to_owned();
    if !native && cfg!(windows) && !accel.is_empty() {
        text = format!("{label}\t{}", shortcut_text(accel));
    }
    let mut b = MenuItemBuilder::with_id(id, text);
    if native && !accel.is_empty() {
        b = b.accelerator(accel);
    }
    b.build(app)
}

fn add<'a, R: Runtime>(
    app: &'a AppHandle<R>,
    mut b: SubmenuBuilder<'a, R, AppHandle<R>>,
    items: &[(&str, &str, &str)],
) -> tauri::Result<SubmenuBuilder<'a, R, AppHandle<R>>> {
    for &(id, label, accel) in items {
        b = if id == "-" {
            b.separator()
        } else {
            b.item(&item(app, (id, label, accel))?)
        };
    }
    Ok(b)
}

pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let mac = cfg!(target_os = "macos");
    let file = add(app, SubmenuBuilder::new(app, "&File"), file_items(mac))?;
    let file = if mac {
        file.build()?
    } else {
        file.separator()
            .item(&MenuItemBuilder::with_id("quit", "E&xit").build(app)?)
            .build()?
    };
    let server = add(app, SubmenuBuilder::new(app, "&Server"), SERVER)?.build()?;
    let transfer = add(app, SubmenuBuilder::new(app, "&Transfer"), TRANSFER)?.build()?;
    let mut view = add(app, SubmenuBuilder::new(app, "&View"), VIEW)?
        .separator()
        .item(
            &MenuItemBuilder::with_id("resetZoom", "Actual Size")
                .accelerator("CmdOrCtrl+0")
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("zoomIn", "Zoom In")
                .accelerator("CmdOrCtrl+=")
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("zoomOut", "Zoom Out")
                .accelerator("CmdOrCtrl+-")
                .build(app)?,
        )
        .separator()
        .item(
            &MenuItemBuilder::with_id("fullscreen", "Toggle Full Screen")
                .accelerator(fullscreen_accel(mac))
                .build(app)?,
        );
    if cfg!(debug_assertions) {
        view =
            view.item(&MenuItemBuilder::with_id("devtools", "Toggle Developer Tools").build(app)?);
    }
    let view = view.build()?;
    let about = MenuItemBuilder::with_id("about", "About RemoteSSH").build(app)?;
    let updates = MenuItemBuilder::with_id("checkForUpdates", "Check for Updates…").build(app)?;
    if mac {
        let (settings_id, settings_label, settings_accel) = FILE[FILE.len() - 1];
        let app_menu = SubmenuBuilder::new(app, "RemoteSSH")
            .item(&about)
            .item(&updates)
            .separator()
            .item(&item(app, (settings_id, settings_label, settings_accel))?)
            .separator()
            .item(&PredefinedMenuItem::services(app, None)?)
            .separator()
            .item(&PredefinedMenuItem::hide(app, None)?)
            .item(&PredefinedMenuItem::hide_others(app, None)?)
            .item(&PredefinedMenuItem::show_all(app, None)?)
            .separator()
            .item(
                &MenuItemBuilder::with_id("quit", "Quit RemoteSSH")
                    .accelerator("Cmd+Q")
                    .build(app)?,
            )
            .build()?;
        let edit = SubmenuBuilder::new(app, "Edit")
            .item(&PredefinedMenuItem::undo(app, None)?)
            .item(&PredefinedMenuItem::redo(app, None)?)
            .separator()
            .item(&PredefinedMenuItem::cut(app, None)?)
            .item(&PredefinedMenuItem::copy(app, None)?)
            .item(&PredefinedMenuItem::paste(app, None)?)
            .item(&PredefinedMenuItem::select_all(app, None)?)
            .build()?;
        let window = SubmenuBuilder::new(app, "Window")
            .item(&PredefinedMenuItem::minimize(app, None)?)
            .item(&PredefinedMenuItem::maximize(app, None)?)
            .separator()
            .item(&PredefinedMenuItem::close_window(app, None)?)
            .build()?;
        return MenuBuilder::new(app)
            .items(&[&app_menu, &file, &edit, &server, &transfer, &view, &window])
            .build();
    }
    let help = SubmenuBuilder::new(app, "&Help")
        .item(&updates)
        .item(&PredefinedMenuItem::separator(app)?)
        .item(&about)
        .build()?;
    MenuBuilder::new(app)
        .items(&[&file, &server, &transfer, &view, &help])
        .build()
}

/// Runs a menu item.
pub fn handle<R: Runtime>(app: &AppHandle<R>, id: &str) {
    if let Some(a) = action(id) {
        if let Some(c) = app.try_state::<Controller>() {
            c.emit(
                events::MENU,
                serde_json::to_value(a).expect("action serializes"),
            );
        }
        return;
    }
    let window = app.get_webview_window("main");
    match id {
        "quit" => app.exit(0),
        "checkForUpdates" => crate::updater::check_now(app),
        "resetZoom" | "zoomIn" | "zoomOut" => {
            let (Some(w), Some(zoom)) = (window, app.try_state::<Zoom>()) else {
                return;
            };
            let mut z = zoom.0.lock().unwrap();
            *z = match id {
                "zoomIn" => (*z + ZOOM_STEP).min(3.0),
                "zoomOut" => (*z - ZOOM_STEP).max(0.5),
                _ => 1.0,
            };
            let _ = w.set_zoom(*z);
            if let Some(c) = app.try_state::<Controller>() {
                c.emit(ZOOM_EVENT, serde_json::json!(*z));
            }
        }
        "fullscreen" => {
            if let Some(w) = window {
                let on = w.is_fullscreen().unwrap_or(false);
                let _ = w.set_fullscreen(!on);
            }
        }
        #[cfg(debug_assertions)]
        "devtools" => {
            if let Some(w) = window {
                if w.is_devtools_open() {
                    w.close_devtools();
                } else {
                    w.open_devtools();
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_sends_a_known_action() {
        let ids: Vec<&str> = [FILE, SERVER, TRANSFER, VIEW]
            .concat()
            .into_iter()
            .map(|(id, _, _)| id)
            .filter(|id| *id != "-")
            .chain(["about"])
            .collect();
        assert_eq!(ids.len(), 17);
        for id in ids {
            assert!(action(id).is_some(), "{id}");
        }
        for id in ["quit", "zoomIn", "fullscreen", "checkForUpdates", "-"] {
            assert!(action(id).is_none(), "{id}");
        }
    }

    #[test]
    fn shortcuts_match_electron() {
        let all = [FILE, SERVER, TRANSFER, VIEW].concat();
        let accel = |id: &str| all.iter().find(|(i, _, _)| *i == id).unwrap().2;
        assert_eq!(accel("siteManager"), "CmdOrCtrl+S");
        assert_eq!(accel("toggleTerminal"), "Ctrl+`");
        assert_eq!(accel("refresh"), "F5");
        assert_eq!(shortcut_text("CmdOrCtrl+Shift+I"), "Ctrl+Shift+I");
    }

    #[test]
    fn mac_moves_settings_to_the_app_menu() {
        let ids = |mac| -> Vec<&str> { file_items(mac).iter().map(|(id, _, _)| *id).collect() };
        assert_eq!(
            ids(false),
            [
                "siteManager",
                "-",
                "importSites",
                "exportSites",
                "-",
                "settings"
            ]
        );
        assert_eq!(
            ids(true),
            ["siteManager", "-", "importSites", "exportSites"]
        );
        assert_eq!(fullscreen_accel(true), "Ctrl+Cmd+F");
        assert_eq!(fullscreen_accel(false), "F11");
    }
}
