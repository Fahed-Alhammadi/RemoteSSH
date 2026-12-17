//! Tauri commands. Every command of `shared/api.ts` is registered; the bodies arrive in later tasks.

#![allow(non_snake_case)]

pub const COMMANDS: &[&str] = &[
    "homeDir",
    "getSites",
    "saveSites",
    "importSites",
    "exportSites",
    "getSettings",
    "saveSettings",
    "chooseKeyFile",
    "chooseFolder",
    "connect",
    "quickConnect",
    "reconnect",
    "disconnect",
    "listRemote",
    "remoteMkdir",
    "remoteRename",
    "remoteDelete",
    "remoteChmod",
    "rawCommand",
    "viewEdit",
    "listLocal",
    "localMkdir",
    "localRename",
    "localTrash",
    "localOpen",
    "localReveal",
    "download",
    "upload",
    "queueSnapshot",
    "setProcessing",
    "stopAll",
    "removeTransfers",
    "retryTransfers",
    "clearFinished",
    "terminalOpen",
    "terminalInput",
    "terminalResize",
    "terminalClose",
    "terminalAck",
    "answerPrompt",
];

/// Placeholder body shared by every command until its module is ported.
fn not_implemented<T>(name: &str) -> Result<T, String> {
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

/// Builds the invoke handler. The list must match `COMMANDS` (checked by `tests/api-parity.test.ts`).
#[macro_export]
macro_rules! command_handler {
    () => {
        tauri::generate_handler![
            $crate::commands::homeDir,
            $crate::commands::getSites,
            $crate::commands::saveSites,
            $crate::commands::importSites,
            $crate::commands::exportSites,
            $crate::commands::getSettings,
            $crate::commands::saveSettings,
            $crate::commands::chooseKeyFile,
            $crate::commands::chooseFolder,
            $crate::commands::connect,
            $crate::commands::quickConnect,
            $crate::commands::reconnect,
            $crate::commands::disconnect,
            $crate::commands::listRemote,
            $crate::commands::remoteMkdir,
            $crate::commands::remoteRename,
            $crate::commands::remoteDelete,
            $crate::commands::remoteChmod,
            $crate::commands::rawCommand,
            $crate::commands::viewEdit,
            $crate::commands::listLocal,
            $crate::commands::localMkdir,
            $crate::commands::localRename,
            $crate::commands::localTrash,
            $crate::commands::localOpen,
            $crate::commands::localReveal,
            $crate::commands::download,
            $crate::commands::upload,
            $crate::commands::queueSnapshot,
            $crate::commands::setProcessing,
            $crate::commands::stopAll,
            $crate::commands::removeTransfers,
            $crate::commands::retryTransfers,
            $crate::commands::clearFinished,
            $crate::commands::terminalOpen,
            $crate::commands::terminalInput,
            $crate::commands::terminalResize,
            $crate::commands::terminalClose,
            $crate::commands::terminalAck,
            $crate::commands::answerPrompt,
        ]
    };
}
