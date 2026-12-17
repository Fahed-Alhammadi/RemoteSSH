//! The controller's window side on Tauri: events to the main window, the dialog plugin, the theme
//! and the system file shell.

use crate::controller::Ui;
use crate::engine::local_fs::{FileShell, SystemShell};
use crate::types::ThemeMode;
use async_trait::async_trait;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, Theme, WebviewWindow};
use tauri_plugin_dialog::{
    DialogExt, FilePath, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};
use tokio::sync::oneshot;

pub const MAIN: &str = "main";

pub fn theme(mode: ThemeMode) -> Option<Theme> {
    match mode {
        ThemeMode::System => None,
        ThemeMode::Light => Some(Theme::Light),
        ThemeMode::Dark => Some(Theme::Dark),
    }
}

pub struct TauriUi {
    app: AppHandle,
}

impl TauriUi {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }

    fn window(&self) -> Option<WebviewWindow> {
        self.app.get_webview_window(MAIN)
    }

    fn file_dialog(
        &self,
        title: &str,
        dir: &Path,
    ) -> tauri_plugin_dialog::FileDialogBuilder<tauri::Wry> {
        let mut b = self.app.dialog().file().set_title(title).set_directory(dir);
        if let Some(w) = self.window() {
            b = b.set_parent(&w);
        }
        b
    }
}

fn into_path(p: Option<FilePath>) -> Option<PathBuf> {
    p.and_then(|p| p.into_path().ok())
}

#[async_trait]
impl Ui for TauriUi {
    fn emit(&self, event: &str, payload: Value) {
        if self.window().is_some() {
            let _ = self.app.emit_to(MAIN, event, payload);
        }
    }

    fn has_window(&self) -> bool {
        self.window().is_some()
    }

    fn home_dir(&self) -> PathBuf {
        self.app.path().home_dir().unwrap_or_default()
    }

    async fn open_file(
        &self,
        title: &str,
        dir: &Path,
        filter: Option<(&str, &[&str])>,
    ) -> Option<PathBuf> {
        let (tx, rx) = oneshot::channel();
        let mut b = self.file_dialog(title, dir);
        if let Some((name, extensions)) = filter {
            b = b.add_filter(name, extensions);
        }
        b.pick_file(move |p| {
            let _ = tx.send(p);
        });
        into_path(rx.await.ok().flatten())
    }

    async fn open_folder(&self, title: &str, dir: &Path) -> Option<PathBuf> {
        let (tx, rx) = oneshot::channel();
        self.file_dialog(title, dir).pick_folder(move |p| {
            let _ = tx.send(p);
        });
        into_path(rx.await.ok().flatten())
    }

    async fn save_file(
        &self,
        title: &str,
        default_path: &Path,
        (name, extensions): (&str, &[&str]),
    ) -> Option<PathBuf> {
        let (tx, rx) = oneshot::channel();
        let dir = default_path.parent().unwrap_or(Path::new(""));
        let mut b = self.file_dialog(title, dir).add_filter(name, extensions);
        if let Some(file) = default_path.file_name() {
            b = b.set_file_name(file.to_string_lossy());
        }
        b.save_file(move |p| {
            let _ = tx.send(p);
        });
        into_path(rx.await.ok().flatten())
    }

    async fn choose(&self, message: &str, detail: &str, buttons: [&str; 3]) -> Option<usize> {
        let (tx, rx) = oneshot::channel();
        let mut b = self
            .app
            .dialog()
            .message(detail)
            .title(message)
            .kind(MessageDialogKind::Info)
            .buttons(MessageDialogButtons::YesNoCancelCustom(
                buttons[0].into(),
                buttons[1].into(),
                buttons[2].into(),
            ));
        if let Some(w) = self.window() {
            b = b.parent(&w);
        }
        b.show_with_result(move |r| {
            let _ = tx.send(r);
        });
        match rx.await.ok()? {
            MessageDialogResult::Yes => Some(0),
            MessageDialogResult::No => Some(1),
            MessageDialogResult::Custom(label) => buttons.iter().position(|b| *b == label),
            _ => None,
        }
        // The third button is Cancel.
        .filter(|i| *i < 2)
    }

    fn set_theme(&self, mode: ThemeMode) {
        if let Some(w) = self.window() {
            let _ = w.set_theme(theme(mode));
        }
    }

    fn shell(&self) -> Arc<dyn FileShell + Send + Sync> {
        Arc::new(SystemShell)
    }
}
