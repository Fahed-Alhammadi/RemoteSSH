//! The controller end to end against the throwaway servers of `scripts/test-servers.sh`, without the
//! webview: connect (SFTP with a key, FTPES accepting the certificate), list, upload, download,
//! rename, chmod, delete, and export/import of a `.remotessh` file.
//!
//! Run from this folder: `../../scripts/test-servers.sh cargo test --test live_controller`.
//! Skips when `RSSH_FTP_HOST` / `RSSH_SFTP_HOST` are not set. SFTP works in a fresh temporary
//! folder (the test sshd serves this computer's file system); FTP in a fresh folder of its root.

use async_trait::async_trait;
use remotessh_lib::controller::{events, Controller, NetConnector, Ui};
use remotessh_lib::engine::local_fs::FileShell;
use remotessh_lib::engine::session::SessionError;
use remotessh_lib::site::{make_site, SiteFields};
use remotessh_lib::store::secrets::MemorySecrets;
use remotessh_lib::types::{
    FileEntry, FtpEncryption, LogonType, ServerProtocol, Site, SitesUpdate, ThemeMode,
    TransferStatus,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Answers every question the way a user accepting everything would.
struct AutoUi {
    controller: OnceLock<Controller>,
    asked: Mutex<Vec<String>>,
    /// Every `event:terminal` batch.
    terminal: Mutex<Vec<Value>>,
    home: PathBuf,
}

struct NoShell;
impl FileShell for NoShell {
    fn open(&self, _: &Path) -> Result<(), SessionError> {
        Ok(())
    }
    fn reveal(&self, _: &Path) -> Result<(), SessionError> {
        Ok(())
    }
}

#[async_trait]
impl Ui for AutoUi {
    fn emit(&self, event: &str, payload: Value) {
        if event == events::TERMINAL {
            self.terminal.lock().unwrap().push(payload);
            return;
        }
        if event != events::PROMPT {
            return;
        }
        let kind = payload["request"]["kind"].as_str().unwrap_or("").to_owned();
        self.asked.lock().unwrap().push(kind.clone());
        let answer = match kind.as_str() {
            "hostKey" | "certificate" => json!("once"),
            "chmod" => json!({"mode": 0o750, "recursive": false}),
            "confirm" => json!(true),
            _ => Value::Null,
        };
        let id = payload["id"].as_u64().unwrap();
        self.controller
            .get()
            .unwrap()
            .answer_prompt(id, answer)
            .unwrap();
    }
    fn has_window(&self) -> bool {
        true
    }
    fn home_dir(&self) -> PathBuf {
        self.home.clone()
    }
    async fn open_file(&self, _: &str, _: &Path, _: Option<(&str, &[&str])>) -> Option<PathBuf> {
        None
    }
    async fn open_folder(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
    async fn save_file(&self, _: &str, _: &Path, _: (&str, &[&str])) -> Option<PathBuf> {
        None
    }
    async fn choose(&self, _: &str, _: &str, _: [&str; 3]) -> Option<usize> {
        None
    }
    fn set_theme(&self, _: ThemeMode) {}
    fn shell(&self) -> Arc<dyn FileShell + Send + Sync> {
        Arc::new(NoShell)
    }
}

struct App {
    c: Controller,
    ui: Arc<AutoUi>,
    data: tempfile::TempDir,
}

fn app() -> App {
    let data = tempfile::tempdir().unwrap();
    let ui = Arc::new(AutoUi {
        controller: OnceLock::new(),
        asked: Mutex::default(),
        terminal: Mutex::default(),
        home: data.path().to_path_buf(),
    });
    let c = Controller::new(
        data.path(),
        Box::new(MemorySecrets::new(true)),
        ui.clone(),
        Arc::new(NetConnector),
    );
    let _ = ui.controller.set(c.clone());
    App { c, ui, data }
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

async fn wait_for_queue(c: &Controller) {
    for _ in 0..600 {
        let items = c.queue_snapshot().unwrap().upserts;
        if items
            .iter()
            .all(|i| matches!(i.status, TransferStatus::Finished | TransferStatus::Failed))
        {
            for i in &items {
                assert_eq!(i.status, TransferStatus::Finished, "{:?}", i.error);
            }
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("transfers did not finish");
}

fn entry<'a>(entries: &'a [FileEntry], name: &str) -> Option<&'a FileEntry> {
    entries.iter().find(|e| e.name == name)
}

/// The shared walk: work in a new folder inside `remote_base`, then remove it.
async fn exercise(app: &App, site: Site, password: Option<&str>, remote_base: &str) {
    let c = &app.c;
    let mut passwords = std::collections::HashMap::new();
    if let Some(pw) = password {
        passwords.insert(site.id.clone(), Some(pw.to_owned()));
    }
    c.save_sites(SitesUpdate {
        sites: vec![site.clone()],
        passwords,
    })
    .await
    .unwrap();
    let result = c.connect(site.id.clone()).await.unwrap();
    assert!(result.connection.secure);
    assert!(result.remote.is_some());

    let folder = format!("rssh-controller-{}", uuid::Uuid::new_v4().simple());
    c.remote_mkdir(remote_base.into(), folder.clone())
        .await
        .unwrap();
    let dir = format!("{}/{folder}", remote_base.trim_end_matches('/'));

    // Upload.
    let local = tempfile::tempdir().unwrap();
    let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let source = local.path().join("upload.bin");
    std::fs::write(&source, &data).unwrap();
    c.upload(vec![source.to_string_lossy().into()], dir.clone())
        .await
        .unwrap();
    wait_for_queue(c).await;
    let listing = c.list_remote(dir.clone()).await.unwrap();
    assert_eq!(
        entry(&listing.entries, "upload.bin").unwrap().size,
        Some(data.len() as u64)
    );

    // Rename.
    c.remote_rename(dir.clone(), "upload.bin".into(), "renamed.bin".into())
        .await
        .unwrap();
    let listing = c.list_remote(dir.clone()).await.unwrap();
    let renamed = entry(&listing.entries, "renamed.bin").unwrap().clone();
    assert!(entry(&listing.entries, "upload.bin").is_none());

    // View/Edit downloads a private copy (the test UI opens nothing).
    c.view_edit(dir.clone(), renamed.clone()).await.unwrap();

    // Chmod (answered 750 by the test UI).
    {
        c.remote_chmod(dir.clone(), vec![renamed.clone()])
            .await
            .unwrap();
        let listing = c.list_remote(dir.clone()).await.unwrap();
        let perms = &entry(&listing.entries, "renamed.bin").unwrap().permissions;
        // pyftpdlib's listing carries no permissions; the SITE CHMOD itself must succeed.
        assert!(perms.is_empty() || perms.ends_with("rwxr-x---"), "{perms}");
    }

    // Download.
    let target = tempfile::tempdir().unwrap();
    c.download(
        vec![renamed],
        dir.clone(),
        target.path().to_string_lossy().into(),
    )
    .await
    .unwrap();
    wait_for_queue(c).await;
    assert_eq!(
        std::fs::read(target.path().join("renamed.bin")).unwrap(),
        data
    );

    // Delete the folder with its file.
    let parent = c.list_remote(remote_base.into()).await.unwrap();
    let folder_entry = entry(&parent.entries, &folder).unwrap().clone();
    c.remote_delete(remote_base.into(), vec![folder_entry])
        .await
        .unwrap();
    let parent = c.list_remote(remote_base.into()).await.unwrap();
    assert!(entry(&parent.entries, &folder).is_none());

    c.disconnect().unwrap();
    c.clear_finished().unwrap();
    // Removes the View/Edit copy.
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sftp_end_to_end() {
    let (Some(host), Some(key)) = (env("RSSH_SFTP_HOST"), env("RSSH_SFTP_KEY")) else {
        eprintln!("skipped: RSSH_SFTP_HOST not set");
        return;
    };
    let app = app();
    let site = make_site(SiteFields {
        name: Some("Test SFTP".into()),
        server_protocol: Some(ServerProtocol::Sftp),
        host: Some(host),
        port: env("RSSH_SFTP_PORT").map(|p| p.parse().unwrap()),
        user: env("RSSH_SFTP_USER"),
        logon_type: Some(LogonType::KeyFile),
        key_file_path: Some(key),
        ..Default::default()
    });
    // The test sshd serves this computer's files: work in a fresh temporary folder.
    let base = tempfile::tempdir().unwrap();
    let base_path = base.path().canonicalize().unwrap();
    exercise(&app, site, None, &base_path.to_string_lossy()).await;
    assert!(app.ui.asked.lock().unwrap().contains(&"hostKey".to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn ftpes_end_to_end_with_import_and_export() {
    let Some(host) = env("RSSH_FTP_HOST") else {
        eprintln!("skipped: RSSH_FTP_HOST not set");
        return;
    };
    let app = app();
    let site = make_site(SiteFields {
        name: Some("Test FTPES".into()),
        server_protocol: Some(ServerProtocol::Ftp),
        encryption: Some(FtpEncryption::RequireExplicit),
        host: Some(host),
        port: env("RSSH_FTP_PORT").map(|p| p.parse().unwrap()),
        user: env("RSSH_FTP_USER"),
        logon_type: Some(LogonType::Normal),
        ..Default::default()
    });
    let password = env("RSSH_FTP_PASS").unwrap();
    exercise(&app, site.clone(), Some(&password), "/").await;
    assert!(app
        .ui
        .asked
        .lock()
        .unwrap()
        .contains(&"certificate".to_owned()));

    // Export with the saved password, import it again into a second app, and connect with it.
    let file = app.data.path().join("sites.remotessh");
    app.c.export_file(file.clone(), true).await.unwrap();
    let other = self::app();
    let state = other.c.import_file(file).await.unwrap();
    assert_eq!(state.sites.len(), 1);
    assert_eq!(state.with_password, [state.sites[0].id.clone()]);
    assert_ne!(state.sites[0].id, site.id);
    let result = other.c.connect(state.sites[0].id.clone()).await.unwrap();
    assert!(result.connection.secure);
    other.c.disconnect().unwrap();
}

/// Output and `ended` values of terminal `id` so far.
fn terminal_output(ui: &AutoUi, id: u32) -> (String, Vec<String>) {
    let mut output = String::new();
    let mut ended = Vec::new();
    for batch in ui.terminal.lock().unwrap().iter() {
        for e in batch.as_array().unwrap() {
            if e["id"] == json!(id) {
                output += e["data"].as_str().unwrap();
                if let Some(end) = e["ended"].as_str() {
                    ended.push(end.to_owned());
                }
            }
        }
    }
    (output, ended)
}

async fn wait_for_output(ui: &AutoUi, id: u32, done: impl Fn(&str, &[String]) -> bool) -> String {
    for _ in 0..200 {
        let (output, ended) = terminal_output(ui, id);
        if done(&output, &ended) {
            return output;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!(
        "terminal output never arrived: {:?}",
        terminal_output(ui, id)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sftp_terminal_opens_in_the_folder_and_outlives_the_browse_session() {
    let (Some(host), Some(key)) = (env("RSSH_SFTP_HOST"), env("RSSH_SFTP_KEY")) else {
        eprintln!("skipped: RSSH_SFTP_HOST not set");
        return;
    };
    let app = app();
    let c = &app.c;
    let site = make_site(SiteFields {
        name: Some("Test SFTP".into()),
        server_protocol: Some(ServerProtocol::Sftp),
        host: Some(host),
        port: env("RSSH_SFTP_PORT").map(|p| p.parse().unwrap()),
        user: env("RSSH_SFTP_USER"),
        logon_type: Some(LogonType::KeyFile),
        key_file_path: Some(key),
        ..Default::default()
    });
    c.save_sites(SitesUpdate {
        sites: vec![site.clone()],
        passwords: Default::default(),
    })
    .await
    .unwrap();
    c.connect(site.id.clone()).await.unwrap();

    // A fresh folder whose name needs quoting; removed when the test ends.
    let base = tempfile::tempdir().unwrap();
    let dir = base.path().canonicalize().unwrap().join("it's a shell");
    std::fs::create_dir(&dir).unwrap();
    let dir = dir.to_string_lossy().into_owned();

    let id = c.terminal_open(100, 30, Some(dir.clone())).await.unwrap();
    // The terminal has its own connection: disconnecting the browser leaves it running.
    c.disconnect().unwrap();
    c.terminal_resize(id, 120, 40).unwrap();
    c.terminal_input(id, "echo hi; pwd; echo \"cols=$(tput cols)\"\n".into())
        .unwrap();
    let pwd = format!("{dir}\r\n");
    let output = wait_for_output(&app.ui, id, |o, _| o.contains("cols=120")).await;
    assert!(output.contains("hi\r\n"), "{output:?}");
    assert!(output.contains(&pwd), "{output:?}");
    c.terminal_ack(id, output.encode_utf16().count() as u64)
        .unwrap();

    c.terminal_input(id, "exit\n".into()).unwrap();
    wait_for_output(&app.ui, id, |_, ended| !ended.is_empty()).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    // A clean exit reads "closed", as in Electron.
    assert_eq!(terminal_output(&app.ui, id).1, ["closed"]);
    c.shutdown().await;
}
