//! Tauri commands, one per method of `shared/api.ts`. Each forwards to the `Controller` method of
//! the same name (snake_case); the error is the message the renderer shows.
//!
//! Naming: each command fn is named camelCase exactly as its IPC command (hence
//! `#![allow(non_snake_case)]`). Its parameters are snake_case; Tauri expects their camelCase
//! form as the IPC key (`remote_dir` is sent as `remoteDir`), and `src/api.ts` translates
//! renderer-facing names where they differ.
//!
//! Every command is written by hand below. The `list_commands!` list only produces `COMMANDS`
//! and `handler()`; a name without a fn fails to build, and `tests/api-parity.test.ts` checks the
//! list against `invokeMethods`.

#![allow(non_snake_case)]

macro_rules! list_commands {
    ($($name:ident),+ $(,)?) => {
        /// Every registered command name.
        pub const COMMANDS: &[&str] = &[$(stringify!($name)),+];

        /// The invoke handler for every command in `COMMANDS`.
        pub fn handler() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
            tauri::generate_handler![$($name),+]
        }
    };
}

use crate::controller::{CmdResult, Controller};
use crate::opened::Opened;
use crate::types::{
    AppSettings, ConnectResult, FileEntry, LocalListing, OpenedSites, QueueUpdate, RemoteListing,
    SitesState, SitesUpdate,
};
use serde_json::Value;
use tauri::State;

#[tauri::command]
pub async fn homeDir(c: State<'_, Controller>) -> CmdResult<String> {
    c.home_dir()
}

#[tauri::command]
pub async fn getSites(c: State<'_, Controller>) -> CmdResult<SitesState> {
    c.get_sites().await
}

#[tauri::command]
pub async fn saveSites(c: State<'_, Controller>, update: SitesUpdate) -> CmdResult<SitesState> {
    c.save_sites(update).await
}

#[tauri::command]
pub async fn importSites(c: State<'_, Controller>) -> CmdResult<Option<SitesState>> {
    c.import_sites().await
}

/// The next site list opened from the desktop; one that cannot be read is dropped with its error.
#[tauri::command]
pub async fn openedSites(
    c: State<'_, Controller>,
    opened: State<'_, Opened>,
) -> CmdResult<Option<OpenedSites>> {
    let Some(file) = opened.first() else {
        return Ok(None);
    };
    let seen = c.inspect_file(file).await;
    if seen.is_err() {
        opened.take();
    }
    seen.map(Some)
}

/// The answer to the question about `openedSites`.
#[tauri::command]
pub async fn importOpened(
    c: State<'_, Controller>,
    opened: State<'_, Opened>,
    accept: bool,
) -> CmdResult<Option<SitesState>> {
    match opened.take() {
        Some(file) if accept => c.import_file(file).await.map(Some),
        _ => Ok(None),
    }
}

#[tauri::command]
pub async fn exportSites(c: State<'_, Controller>) -> CmdResult<()> {
    c.export_sites().await
}

#[tauri::command]
pub async fn getSettings(c: State<'_, Controller>) -> CmdResult<AppSettings> {
    c.get_settings()
}

#[tauri::command]
pub async fn saveSettings(
    app: tauri::AppHandle,
    c: State<'_, Controller>,
    settings: AppSettings,
) -> CmdResult<()> {
    c.save_settings(settings).await?;
    // `checkForUpdates` applies without a restart.
    crate::updater::settings_changed(&app);
    Ok(())
}

#[tauri::command]
pub async fn chooseKeyFile(c: State<'_, Controller>) -> CmdResult<Option<String>> {
    c.choose_key_file().await
}

#[tauri::command]
pub async fn chooseFolder(c: State<'_, Controller>) -> CmdResult<Option<String>> {
    c.choose_folder().await
}

#[tauri::command]
pub async fn connect(c: State<'_, Controller>, site_id: String) -> CmdResult<ConnectResult> {
    c.connect(site_id).await
}

#[tauri::command]
pub async fn quickConnect(
    c: State<'_, Controller>,
    host: String,
    user: String,
    password: String,
    port: String,
) -> CmdResult<ConnectResult> {
    c.quick_connect(host, user, password, port).await
}

#[tauri::command]
pub async fn reconnect(c: State<'_, Controller>) -> CmdResult<ConnectResult> {
    c.reconnect().await
}

#[tauri::command]
pub async fn disconnect(c: State<'_, Controller>) -> CmdResult<()> {
    c.disconnect()
}

#[tauri::command]
pub async fn listRemote(c: State<'_, Controller>, path: String) -> CmdResult<RemoteListing> {
    c.list_remote(path).await
}

#[tauri::command]
pub async fn remoteMkdir(c: State<'_, Controller>, dir: String, name: String) -> CmdResult<()> {
    c.remote_mkdir(dir, name).await
}

#[tauri::command]
pub async fn remoteRename(
    c: State<'_, Controller>,
    dir: String,
    from: String,
    to: String,
) -> CmdResult<()> {
    c.remote_rename(dir, from, to).await
}

#[tauri::command]
pub async fn remoteDelete(
    c: State<'_, Controller>,
    dir: String,
    entries: Vec<FileEntry>,
) -> CmdResult<()> {
    c.remote_delete(dir, entries).await
}

#[tauri::command]
pub async fn remoteChmod(
    c: State<'_, Controller>,
    dir: String,
    entries: Vec<FileEntry>,
) -> CmdResult<()> {
    c.remote_chmod(dir, entries).await
}

#[tauri::command]
pub async fn rawCommand(c: State<'_, Controller>, command: String) -> CmdResult<String> {
    c.raw_command(command).await
}

#[tauri::command]
pub async fn viewEdit(c: State<'_, Controller>, dir: String, entry: FileEntry) -> CmdResult<()> {
    c.view_edit(dir, entry).await
}

#[tauri::command]
pub async fn listLocal(c: State<'_, Controller>, path: String) -> CmdResult<LocalListing> {
    c.list_local(path).await
}

#[tauri::command]
pub async fn localMkdir(c: State<'_, Controller>, dir: String, name: String) -> CmdResult<()> {
    c.local_mkdir(dir, name).await
}

#[tauri::command]
pub async fn localRename(
    c: State<'_, Controller>,
    dir: String,
    from: String,
    to: String,
) -> CmdResult<()> {
    c.local_rename(dir, from, to).await
}

#[tauri::command]
pub async fn localTrash(
    c: State<'_, Controller>,
    dir: String,
    names: Vec<String>,
) -> CmdResult<()> {
    c.local_trash(dir, names).await
}

#[tauri::command]
pub async fn localOpen(c: State<'_, Controller>, dir: String, names: Vec<String>) -> CmdResult<()> {
    c.local_open(dir, names).await
}

#[tauri::command]
pub async fn localReveal(
    c: State<'_, Controller>,
    dir: String,
    names: Vec<String>,
) -> CmdResult<()> {
    c.local_reveal(dir, names).await
}

#[tauri::command]
pub async fn download(
    c: State<'_, Controller>,
    entries: Vec<FileEntry>,
    remote_dir: String,
    local_dir: String,
) -> CmdResult<()> {
    c.download(entries, remote_dir, local_dir).await
}

#[tauri::command]
pub async fn upload(
    c: State<'_, Controller>,
    local_paths: Vec<String>,
    remote_dir: String,
) -> CmdResult<()> {
    c.upload(local_paths, remote_dir).await
}

#[tauri::command]
pub async fn queueSnapshot(c: State<'_, Controller>) -> CmdResult<QueueUpdate> {
    c.queue_snapshot()
}

#[tauri::command]
pub async fn setProcessing(c: State<'_, Controller>, on: bool) -> CmdResult<()> {
    c.set_processing(on)
}

#[tauri::command]
pub async fn stopAll(c: State<'_, Controller>) -> CmdResult<()> {
    c.stop_all()
}

#[tauri::command]
pub async fn removeTransfers(c: State<'_, Controller>, ids: Vec<String>) -> CmdResult<()> {
    c.remove_transfers(ids)
}

#[tauri::command]
pub async fn retryTransfers(c: State<'_, Controller>, ids: Vec<String>) -> CmdResult<()> {
    c.retry_transfers(ids)
}

#[tauri::command]
pub async fn clearFinished(c: State<'_, Controller>) -> CmdResult<()> {
    c.clear_finished()
}

#[tauri::command]
pub async fn terminalOpen(
    c: State<'_, Controller>,
    cols: u32,
    rows: u32,
    dir: Option<String>,
) -> CmdResult<u32> {
    c.terminal_open(cols, rows, dir).await
}

#[tauri::command]
pub async fn terminalInput(c: State<'_, Controller>, id: u32, data: String) -> CmdResult<()> {
    c.terminal_input(id, data)
}

#[tauri::command]
pub async fn terminalResize(
    c: State<'_, Controller>,
    id: u32,
    cols: u32,
    rows: u32,
) -> CmdResult<()> {
    c.terminal_resize(id, cols, rows)
}

#[tauri::command]
pub async fn terminalClose(c: State<'_, Controller>, id: u32) -> CmdResult<()> {
    c.terminal_close(id)
}

#[tauri::command]
pub async fn terminalAck(c: State<'_, Controller>, id: u32, chars: u64) -> CmdResult<()> {
    c.terminal_ack(id, chars)
}

#[tauri::command]
pub async fn answerPrompt(c: State<'_, Controller>, id: u64, value: Value) -> CmdResult<()> {
    c.answer_prompt(id, value)
}

list_commands! {
    homeDir,
    getSites,
    saveSites,
    importSites,
    openedSites,
    importOpened,
    exportSites,
    getSettings,
    saveSettings,
    chooseKeyFile,
    chooseFolder,
    connect,
    quickConnect,
    reconnect,
    disconnect,
    listRemote,
    remoteMkdir,
    remoteRename,
    remoteDelete,
    remoteChmod,
    rawCommand,
    viewEdit,
    listLocal,
    localMkdir,
    localRename,
    localTrash,
    localOpen,
    localReveal,
    download,
    upload,
    queueSnapshot,
    setProcessing,
    stopAll,
    removeTransfers,
    retryTransfers,
    clearFinished,
    terminalOpen,
    terminalInput,
    terminalResize,
    terminalClose,
    terminalAck,
    answerPrompt,
}
