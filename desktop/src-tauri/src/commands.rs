//! Tauri commands, one per method of `shared/api.ts`. The bodies arrive in later tasks.
//!
//! Argument rule: Rust parameters are snake_case; Tauri expects their camelCase form as the
//! IPC key (`remote_dir` is sent as `remoteDir`). `src/api.ts` translates the renderer-facing
//! parameter names where they differ.
//!
//! The name list below is the only list: it produces `COMMANDS`, the command functions and
//! `handler()`, so they cannot drift. `tests/api-parity.test.ts` checks it against `invokeMethods`.

#![allow(non_snake_case)]

macro_rules! define_commands {
    ($($name:ident),+ $(,)?) => {
        pub const COMMANDS: &[&str] = &[$(stringify!($name)),+];

        $(
            #[tauri::command]
            pub async fn $name() -> Result<serde_json::Value, String> {
                eprintln!("{}: not implemented", stringify!($name));
                Err("not implemented".into())
            }
        )+

        /// The invoke handler for every command in `COMMANDS`.
        pub fn handler() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
            tauri::generate_handler![$($name),+]
        }
    };
}

define_commands! {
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
