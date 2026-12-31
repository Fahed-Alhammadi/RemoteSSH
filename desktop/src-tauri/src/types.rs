//! Serde mirrors of `shared/types.ts` and the event payloads of `shared/api.ts`.
//!
//! Field names are camelCase on the wire and enum values are the exact TypeScript strings, so the
//! renderer and `.remotessh` files see the same JSON as before. Optional TypeScript fields (`error?`)
//! are skipped when `None`; `T | null` fields are always written (`null`).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServerProtocol {
    Ftp,
    Sftp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FtpEncryption {
    ExplicitIfAvailable,
    RequireExplicit,
    RequireImplicit,
    Plain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogonType {
    Anonymous,
    Normal,
    AskForPassword,
    KeyFile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferMode {
    Passive,
    Active,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Site {
    pub id: String,
    pub name: String,
    /// Slash-separated folder in the site manager tree ("" = top level).
    pub folder: String,
    pub host: String,
    pub port: u16,
    pub server_protocol: ServerProtocol,
    pub encryption: FtpEncryption,
    pub logon_type: LogonType,
    pub user: String,
    pub key_file_path: String,
    pub transfer_mode: TransferMode,
    pub default_local_directory: String,
    pub default_remote_directory: String,
    pub comments: String,
    /// Trust the TLS certificate the user accepted for this site (pinned by fingerprint).
    pub trust_invalid_certificate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    pub is_directory: bool,
    pub is_link: bool,
    pub size: Option<u64>,
    /// Milliseconds since the epoch.
    pub modified: Option<i64>,
    /// Symbolic ("drwxr-xr-x") or octal ("0755") permissions; "" when unknown.
    pub permissions: String,
    pub owner: String,
    pub group: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OverwriteAction {
    Ask,
    Overwrite,
    OverwriteIfNewer,
    OverwriteIfDifferentSize,
    Resume,
    Rename,
    Skip,
}

/// `OverwriteAction` without `ask`: what the user can answer an overwrite question with
/// (TypeScript: `Exclude<OverwriteAction, 'ask'>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OverwriteChoice {
    Overwrite,
    OverwriteIfNewer,
    OverwriteIfDifferentSize,
    Resume,
    Rename,
    Skip,
}

/// Light, dark, or follow the operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

/// Missing keys take their defaults (an older settings file still loads).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub max_concurrent_transfers: u32,
    pub default_overwrite_download: OverwriteAction,
    pub default_overwrite_upload: OverwriteAction,
    pub show_hidden_files: bool,
    /// KiB/s, 0 = unlimited.
    #[serde(rename = "downloadLimitKiB")]
    pub download_limit_kib: u32,
    #[serde(rename = "uploadLimitKiB")]
    pub upload_limit_kib: u32,
    pub connect_timeout: u32,
    pub keep_alive: bool,
    pub retry_count: u32,
    pub show_directory_comparison: bool,
    pub check_for_updates: bool,
    pub theme: ThemeMode,
    /// The sites sidebar is shrunk to a strip of initials.
    pub sidebar_collapsed: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            max_concurrent_transfers: 2,
            default_overwrite_download: OverwriteAction::Ask,
            default_overwrite_upload: OverwriteAction::Ask,
            show_hidden_files: true,
            download_limit_kib: 0,
            upload_limit_kib: 0,
            connect_timeout: 20,
            keep_alive: true,
            retry_count: 2,
            show_directory_comparison: true,
            check_for_updates: true,
            theme: ThemeMode::System,
            sidebar_collapsed: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferDirection {
    Download,
    Upload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferStatus {
    Queued,
    Transferring,
    Finished,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferItem {
    pub id: String,
    #[serde(rename = "siteID")]
    pub site_id: String,
    pub direction: TransferDirection,
    pub local_path: String,
    pub remote_path: String,
    pub size: Option<u64>,
    pub status: TransferStatus,
    pub transferred: u64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub finished_at: Option<i64>,
    /// Bytes per second while transferring (whole bytes).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub speed: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogKind {
    Status,
    Command,
    Response,
    Error,
    Listing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub id: u64,
    pub time: i64,
    pub kind: LogKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionState {
    Disconnected,
    Connecting,
    Connected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionInfo {
    pub state: ConnectionState,
    pub site: Option<Site>,
    /// True when the control connection is encrypted (SFTP, or FTP with TLS).
    pub secure: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalListing {
    pub path: String,
    /// `None` at the file-system root (or the drive list on Windows).
    pub parent: Option<String>,
    pub entries: Vec<FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteListing {
    pub path: String,
    pub entries: Vec<FileEntry>,
}

/// Site manager save payload: a password of `null` clears it, a missing key leaves it unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SitesUpdate {
    pub sites: Vec<Site>,
    pub passwords: HashMap<String, Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SitesState {
    pub sites: Vec<Site>,
    /// Site ids that have a stored password.
    #[serde(rename = "withPassword")]
    pub with_password: Vec<String>,
    /// False when the OS offers no secure storage; passwords are then never saved.
    #[serde(rename = "canStorePasswords")]
    pub can_store_passwords: bool,
}

/// A `.remotessh` file opened from the desktop, for the question before it is imported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedSites {
    /// Its name, without the folder.
    pub file: String,
    pub sites: usize,
    /// Whether it also holds saved passwords.
    pub passwords: bool,
}

/// Questions the backend asks the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PromptRequest {
    Text {
        title: String,
        message: String,
        initial: String,
    },
    Password {
        title: String,
        message: String,
    },
    Confirm {
        title: String,
        message: String,
        confirm: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        destructive: Option<bool>,
    },
    HostKey {
        host: String,
        port: u16,
        key_type: String,
        fingerprint: String,
        changed: bool,
    },
    Certificate {
        host: String,
        port: u16,
        subject: String,
        issuer: String,
        valid_from: String,
        valid_to: String,
        fingerprint: String,
        reason: String,
        /// A different certificate than the one accepted before.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        changed: Option<bool>,
    },
    Overwrite {
        direction: TransferDirection,
        source: String,
        target: String,
        source_size: Option<u64>,
        target_size: Option<u64>,
        source_modified: Option<i64>,
        target_modified: Option<i64>,
    },
    Chmod {
        names: Vec<String>,
        mode: Option<u32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrustAnswer {
    Once,
    Always,
    Reject,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverwriteAnswer {
    pub action: OverwriteChoice,
    pub apply_to_all: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub new_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChmodAnswer {
    pub mode: u32,
    pub recursive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptEnvelope {
    pub id: u64,
    pub request: PromptRequest,
}

/// Menu and shortcut actions forwarded from the backend to the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MenuAction {
    SiteManager,
    ImportSites,
    ExportSites,
    Settings,
    Reconnect,
    Disconnect,
    Refresh,
    CustomCommand,
    ToggleQueue,
    ClearFinished,
    StopAll,
    ToggleHidden,
    ToggleCompare,
    ToggleSync,
    ToggleLog,
    ToggleTerminal,
    About,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectResult {
    pub connection: ConnectionInfo,
    pub remote: Option<RemoteListing>,
    /// Site's default local directory, when set and present.
    pub local_path: Option<String>,
}

/// Terminal output; `ended` is set once, when the shell has exited ("exit 1", "closed").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalEvent {
    pub id: u64,
    pub data: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub ended: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueUpdate {
    pub upserts: Vec<TransferItem>,
    pub removed: Vec<String>,
    pub processing: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;
    use serde_json::Value;

    /// The literal JSON must deserialize and serialize back to the same value.
    fn round_trip<T: Serialize + DeserializeOwned>(json: &str) {
        let expected: Value = serde_json::from_str(json).unwrap();
        let value: T = serde_json::from_str(json).unwrap_or_else(|e| panic!("{json}: {e}"));
        assert_eq!(serde_json::to_value(&value).unwrap(), expected, "{json}");
    }

    const SITE: &str = r#"{"id":"A","name":"N","folder":"f/g","host":"h","port":22,"serverProtocol":"sftp","encryption":"explicitIfAvailable","logonType":"keyFile","user":"u","keyFilePath":"/k","transferMode":"passive","defaultLocalDirectory":"","defaultRemoteDirectory":"/","comments":"","trustInvalidCertificate":false}"#;
    const ENTRY: &str = r#"{"name":"a","isDirectory":false,"isLink":true,"size":5,"modified":1700000000000,"permissions":"-rw-r--r--","owner":"o","group":"g"}"#;

    #[test]
    fn site_and_entry() {
        round_trip::<Site>(SITE);
        round_trip::<FileEntry>(ENTRY);
        round_trip::<FileEntry>(
            r#"{"name":"d","isDirectory":true,"isLink":false,"size":null,"modified":null,"permissions":"","owner":"","group":""}"#,
        );
    }

    #[test]
    fn settings_default_matches_typescript() {
        round_trip::<AppSettings>(
            r#"{"maxConcurrentTransfers":2,"defaultOverwriteDownload":"ask","defaultOverwriteUpload":"ask","showHiddenFiles":true,"downloadLimitKiB":0,"uploadLimitKiB":0,"connectTimeout":20,"keepAlive":true,"retryCount":2,"showDirectoryComparison":true,"checkForUpdates":true,"theme":"system","sidebarCollapsed":false}"#,
        );
        let defaults = serde_json::to_value(AppSettings::default()).unwrap();
        let from_empty: AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(serde_json::to_value(from_empty).unwrap(), defaults);
        let partial: AppSettings =
            serde_json::from_str(r#"{"theme":"dark","retryCount":5}"#).unwrap();
        assert_eq!(partial.theme, ThemeMode::Dark);
        assert_eq!(partial.retry_count, 5);
        assert!(partial.keep_alive);
        for v in [
            "ask",
            "overwrite",
            "overwriteIfNewer",
            "overwriteIfDifferentSize",
            "resume",
            "rename",
            "skip",
        ] {
            round_trip::<OverwriteAction>(&format!("\"{v}\""));
        }
        assert!(serde_json::from_str::<OverwriteChoice>("\"ask\"").is_err());
    }

    #[test]
    fn transfers_and_log() {
        round_trip::<TransferItem>(
            r#"{"id":"i","siteID":"S","direction":"download","localPath":"/l","remotePath":"/r","size":null,"status":"queued","transferred":0}"#,
        );
        round_trip::<TransferItem>(
            r#"{"id":"i","siteID":"S","direction":"upload","localPath":"/l","remotePath":"/r","size":10,"status":"failed","transferred":4,"error":"x","finishedAt":1700000000000,"speed":100}"#,
        );
        round_trip::<LogLine>(r#"{"id":3,"time":1700000000000,"kind":"listing","text":"t"}"#);
        for k in ["status", "command", "response", "error", "listing"] {
            round_trip::<LogKind>(&format!("\"{k}\""));
        }
    }

    #[test]
    fn connection_and_listings() {
        round_trip::<ConnectionInfo>(r#"{"state":"disconnected","site":null,"secure":false}"#);
        round_trip::<ConnectionInfo>(&format!(
            r#"{{"state":"connected","site":{SITE},"secure":true}}"#
        ));
        round_trip::<LocalListing>(&format!(
            r#"{{"path":"/p","parent":null,"entries":[{ENTRY}]}}"#
        ));
        round_trip::<RemoteListing>(&format!(r#"{{"path":"/p","entries":[{ENTRY}]}}"#));
        round_trip::<ConnectResult>(
            r#"{"connection":{"state":"connecting","site":null,"secure":false},"remote":null,"localPath":null}"#,
        );
        round_trip::<TerminalEvent>(r#"{"id":1,"data":"x"}"#);
        round_trip::<TerminalEvent>(r#"{"id":1,"data":"","ended":"exit 1"}"#);
        round_trip::<QueueUpdate>(r#"{"upserts":[],"removed":["a"],"processing":true}"#);
    }

    #[test]
    fn sites_update_and_state() {
        let update: SitesUpdate = serde_json::from_str(&format!(
            r#"{{"sites":[{SITE}],"passwords":{{"A":"pw","B":null}}}}"#
        ))
        .unwrap();
        assert_eq!(update.passwords["A"].as_deref(), Some("pw"));
        assert_eq!(update.passwords["B"], None);
        assert!(!update.passwords.contains_key("C"));
        round_trip::<SitesState>(&format!(
            r#"{{"sites":[{SITE}],"withPassword":["A"],"canStorePasswords":true}}"#
        ));
    }

    #[test]
    fn prompts() {
        round_trip::<PromptRequest>(r#"{"kind":"text","title":"t","message":"m","initial":"i"}"#);
        round_trip::<PromptRequest>(r#"{"kind":"password","title":"t","message":"m"}"#);
        round_trip::<PromptRequest>(
            r#"{"kind":"confirm","title":"t","message":"m","confirm":"Delete"}"#,
        );
        round_trip::<PromptRequest>(
            r#"{"kind":"confirm","title":"t","message":"m","confirm":"Delete","destructive":true}"#,
        );
        round_trip::<PromptRequest>(
            r#"{"kind":"hostKey","host":"h","port":22,"keyType":"ssh-ed25519","fingerprint":"SHA256:x","changed":false}"#,
        );
        round_trip::<PromptRequest>(
            r#"{"kind":"certificate","host":"h","port":21,"subject":"s","issuer":"i","validFrom":"a","validTo":"b","fingerprint":"f","reason":"r"}"#,
        );
        round_trip::<PromptRequest>(
            r#"{"kind":"certificate","host":"h","port":21,"subject":"s","issuer":"i","validFrom":"a","validTo":"b","fingerprint":"f","reason":"r","changed":true}"#,
        );
        round_trip::<PromptRequest>(
            r#"{"kind":"overwrite","direction":"upload","source":"s","target":"t","sourceSize":1,"targetSize":null,"sourceModified":5,"targetModified":null}"#,
        );
        round_trip::<PromptRequest>(r#"{"kind":"chmod","names":["a","b"],"mode":null}"#);
        round_trip::<PromptRequest>(r#"{"kind":"chmod","names":["a"],"mode":420}"#);
        round_trip::<PromptEnvelope>(
            r#"{"id":7,"request":{"kind":"password","title":"t","message":"m"}}"#,
        );
    }

    #[test]
    fn answers_and_menu() {
        round_trip::<TrustAnswer>("\"always\"");
        round_trip::<OverwriteAnswer>(r#"{"action":"rename","applyToAll":false,"newName":"x"}"#);
        round_trip::<OverwriteAnswer>(r#"{"action":"skip","applyToAll":true}"#);
        round_trip::<ChmodAnswer>(r#"{"mode":493,"recursive":true}"#);
        for a in [
            "siteManager",
            "importSites",
            "exportSites",
            "settings",
            "reconnect",
            "disconnect",
            "refresh",
            "customCommand",
            "toggleQueue",
            "clearFinished",
            "stopAll",
            "toggleHidden",
            "toggleCompare",
            "toggleSync",
            "toggleLog",
            "toggleTerminal",
            "about",
        ] {
            round_trip::<MenuAction>(&format!("\"{a}\""));
        }
    }

    #[test]
    fn site_enums_use_typescript_strings() {
        for v in [
            "explicitIfAvailable",
            "requireExplicit",
            "requireImplicit",
            "plain",
        ] {
            round_trip::<FtpEncryption>(&format!("\"{v}\""));
        }
        for v in ["anonymous", "normal", "askForPassword", "keyFile"] {
            round_trip::<LogonType>(&format!("\"{v}\""));
        }
        round_trip::<TransferMode>("\"active\"");
        round_trip::<ServerProtocol>("\"ftp\"");
    }
}
