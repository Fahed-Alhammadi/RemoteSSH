pub mod commands;
pub mod engine;
pub mod prompts;
pub mod site;
pub mod store;
pub mod transfers;
pub mod types;
pub mod util;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(commands::handler())
        .setup(|app| {
            // The window is built here (not in tauri.conf.json) so navigation can be blocked.
            let config = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .expect("window config");
            tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?
                .on_navigation(is_app_origin)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running RemoteSSH");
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
