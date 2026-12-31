pub mod commands;
pub mod controller;
pub mod edits;
pub mod engine;
pub mod log;
pub mod menu;
pub mod opened;
pub mod prompts;
#[cfg(target_os = "macos")]
mod restart;
pub mod shell;
pub mod site;
pub mod store;
pub mod terminal;
pub mod transfers;
pub mod types;
pub mod updater;
pub mod util;
pub mod window;

use controller::{Controller, NetConnector};
use std::sync::Arc;
use store::secrets::KeyringStore;
use tauri::{Manager, RunEvent, WindowEvent};

pub fn run() {
    let app = tauri::Builder::default()
        // First: a second instance would rewrite sites.json, the queue and the trust stores,
        // and run its own updater. The lock is keyed on the identifier, so a development run
        // (its own identifier) and the installed app do not share it.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            window::raise(app.get_webview_window(window::MAIN).as_ref());
            opened::from_second_launch(app, args, &cwd);
        }))
        // macOS may send a file before `setup` has run.
        .manage(opened::Opened::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(commands::handler())
        .setup(|app| {
            // Development runs use their own identifier, so their data folder and keyring entries
            // are not the installed app's.
            let data_dir = app.path().app_data_dir()?;
            let secrets = KeyringStore::new(&app.config().identifier);
            let ui = Arc::new(window::TauriUi::new(app.handle().clone()));
            let controller =
                Controller::new(&data_dir, Box::new(secrets), ui, Arc::new(NetConnector));
            let theme = window::theme(controller.settings().theme);
            app.manage(controller);
            app.manage(menu::Zoom(std::sync::Mutex::new(1.0)));

            opened::from_launch(app.handle(), &data_dir);
            #[cfg(target_os = "linux")]
            if let Ok(data) = app.path().data_dir() {
                let identifier = app.config().identifier.clone();
                std::thread::spawn(move || shell::register_appimage(&data, &identifier));
            }

            updater::start(app.handle());

            app.set_menu(menu::build(app.handle())?)?;
            app.on_menu_event(|app, event| menu::handle(app, event.id().as_ref()));

            // The window is built here (not in tauri.conf.json) so navigation can be blocked and
            // the theme applies before it shows.
            let config = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .expect("window config");
            tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?
                .theme(theme)
                // Paste in the terminal reads the clipboard. Without this, WebView2 (Windows) asks
                // "http://tauri.localhost wants to see text and images copied to the clipboard".
                .enable_clipboard_access()
                .on_navigation(is_app_origin)
                .on_new_window(|url, _| {
                    // External links (About) open in the browser; the app never opens a window.
                    if url.scheme() == "https" {
                        shell::open_browser(url.as_str());
                    }
                    tauri::webview::NewWindowResponse::Deny
                })
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == window::MAIN
                && matches!(
                    event,
                    WindowEvent::Destroyed | WindowEvent::CloseRequested { .. }
                )
            {
                if let Some(c) = window.app_handle().try_state::<Controller>() {
                    c.window_closed();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building RemoteSSH");
    app.run(|app, event| match event {
        RunEvent::Exit => {
            shutdown(app);
            // An update put off with Later is installed now (after the queue was saved).
            updater::on_exit(app);
        }
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => opened::from_urls(app, urls),
        _ => {}
    });
}

/// Saves the queue and closes connections, once: at exit, or before the Windows update installer
/// ends the app (`updater`). Runs on its own thread, so it also works from inside the async runtime.
pub fn shutdown(app: &tauri::AppHandle) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if DONE.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    if let Some(c) = app.try_state::<Controller>() {
        let c = c.inner().clone();
        let _ = std::thread::spawn(move || tauri::async_runtime::block_on(c.shutdown())).join();
    }
}

/// Only the app's own pages may load in the window; everything else is refused.
fn is_app_origin(url: &tauri::Url) -> bool {
    match (url.scheme(), url.host_str()) {
        ("tauri", Some("localhost")) => true,
        ("http" | "https", Some("tauri.localhost")) => true,
        // The Vite dev server, development builds only.
        ("http", Some("localhost")) => cfg!(debug_assertions) && url.port() == Some(1420),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_window_gets_only_the_permissions_and_packages_it_uses() {
        // The renderer calls the app's own commands and reads the platform (plugin-os); updates,
        // dialogs and restarts run on the Rust side, so the window needs no other plugin.
        let capabilities: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        assert_eq!(
            capabilities["permissions"],
            serde_json::json!(["core:default", "os:default"])
        );
        let package: serde_json::Value =
            serde_json::from_str(include_str!("../../package.json")).unwrap();
        let mut plugins: Vec<&str> = package["dependencies"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .filter(|name| name.starts_with("@tauri-apps/plugin-"))
            .collect();
        plugins.sort_unstable();
        assert_eq!(plugins, ["@tauri-apps/plugin-os"]);
    }
}
