//! Tauri commands, one per method of `shared/api.ts`. The bodies arrive in later tasks.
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

/// Placeholder body until a command is ported.
fn not_implemented(name: &str) -> Result<serde_json::Value, String> {
    eprintln!("{name}: not implemented");
    Err("not implemented".into())
}

#[tauri::command]
pub async fn homeDir() -> Result<serde_json::Value, String> {
    not_implemented("homeDir")
}

#[tauri::command]
pub async fn getSites() -> Result<serde_json::Value, String> {
    not_implemented("getSites")
}

#[tauri::command]
pub async fn saveSites() -> Result<serde_json::Value, String> {
    not_implemented("saveSites")
}

#[tauri::command]
pub async fn importSites() -> Result<serde_json::Value, String> {
    not_implemented("importSites")
}

#[tauri::command]
pub async fn exportSites() -> Result<serde_json::Value, String> {
    not_implemented("exportSites")
}

#[tauri::command]
pub async fn getSettings() -> Result<serde_json::Value, String> {
    not_implemented("getSettings")
}

#[tauri::command]
pub async fn saveSettings() -> Result<serde_json::Value, String> {
    not_implemented("saveSettings")
}

#[tauri::command]
pub async fn chooseKeyFile() -> Result<serde_json::Value, String> {
    not_implemented("chooseKeyFile")
}

#[tauri::command]
pub async fn chooseFolder() -> Result<serde_json::Value, String> {
    not_implemented("chooseFolder")
}

#[tauri::command]
pub async fn connect() -> Result<serde_json::Value, String> {
    not_implemented("connect")
}

#[tauri::command]
pub async fn quickConnect() -> Result<serde_json::Value, String> {
    not_implemented("quickConnect")
}

#[tauri::command]
pub async fn reconnect() -> Result<serde_json::Value, String> {
    not_implemented("reconnect")
}

#[tauri::command]
pub async fn disconnect() -> Result<serde_json::Value, String> {
    not_implemented("disconnect")
}

#[tauri::command]
pub async fn listRemote() -> Result<serde_json::Value, String> {
    not_implemented("listRemote")
}

#[tauri::command]
pub async fn remoteMkdir() -> Result<serde_json::Value, String> {
    not_implemented("remoteMkdir")
}

#[tauri::command]
pub async fn remoteRename() -> Result<serde_json::Value, String> {
    not_implemented("remoteRename")
}

#[tauri::command]
pub async fn remoteDelete() -> Result<serde_json::Value, String> {
    not_implemented("remoteDelete")
}

#[tauri::command]
pub async fn remoteChmod() -> Result<serde_json::Value, String> {
    not_implemented("remoteChmod")
}

#[tauri::command]
pub async fn rawCommand() -> Result<serde_json::Value, String> {
    not_implemented("rawCommand")
}

#[tauri::command]
pub async fn viewEdit() -> Result<serde_json::Value, String> {
    not_implemented("viewEdit")
}

#[tauri::command]
pub async fn listLocal() -> Result<serde_json::Value, String> {
    not_implemented("listLocal")
}

#[tauri::command]
pub async fn localMkdir() -> Result<serde_json::Value, String> {
    not_implemented("localMkdir")
}

#[tauri::command]
pub async fn localRename() -> Result<serde_json::Value, String> {
    not_implemented("localRename")
}

#[tauri::command]
pub async fn localTrash() -> Result<serde_json::Value, String> {
    not_implemented("localTrash")
}

#[tauri::command]
pub async fn localOpen() -> Result<serde_json::Value, String> {
    not_implemented("localOpen")
}

#[tauri::command]
pub async fn localReveal() -> Result<serde_json::Value, String> {
    not_implemented("localReveal")
}

#[tauri::command]
pub async fn download() -> Result<serde_json::Value, String> {
    not_implemented("download")
}

#[tauri::command]
pub async fn upload() -> Result<serde_json::Value, String> {
    not_implemented("upload")
}

#[tauri::command]
pub async fn queueSnapshot() -> Result<serde_json::Value, String> {
    not_implemented("queueSnapshot")
}

#[tauri::command]
pub async fn setProcessing() -> Result<serde_json::Value, String> {
    not_implemented("setProcessing")
}

#[tauri::command]
pub async fn stopAll() -> Result<serde_json::Value, String> {
    not_implemented("stopAll")
}

#[tauri::command]
pub async fn removeTransfers() -> Result<serde_json::Value, String> {
    not_implemented("removeTransfers")
}

#[tauri::command]
pub async fn retryTransfers() -> Result<serde_json::Value, String> {
    not_implemented("retryTransfers")
}

#[tauri::command]
pub async fn clearFinished() -> Result<serde_json::Value, String> {
    not_implemented("clearFinished")
}

#[tauri::command]
pub async fn terminalOpen() -> Result<serde_json::Value, String> {
    not_implemented("terminalOpen")
}

#[tauri::command]
pub async fn terminalInput() -> Result<serde_json::Value, String> {
    not_implemented("terminalInput")
}

#[tauri::command]
pub async fn terminalResize() -> Result<serde_json::Value, String> {
    not_implemented("terminalResize")
}

#[tauri::command]
pub async fn terminalClose() -> Result<serde_json::Value, String> {
    not_implemented("terminalClose")
}

#[tauri::command]
pub async fn terminalAck() -> Result<serde_json::Value, String> {
    not_implemented("terminalAck")
}

#[tauri::command]
pub async fn answerPrompt() -> Result<serde_json::Value, String> {
    not_implemented("answerPrompt")
}

list_commands! {
    homeDir,
    getSites,
    saveSites,
    importSites,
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
