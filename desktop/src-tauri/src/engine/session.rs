//! The contract between the controller and the SFTP/FTP engines: errors, the session trait,
//! the context a session is built from, prompts and the bandwidth limiter.

use crate::store::certificates::CertificateStore;
use crate::store::known_hosts::KnownHostsStore;
use crate::store::tls_hosts::TlsHostsStore;
use crate::types::{
    ChmodAnswer, FileEntry, LogKind, OverwriteAnswer, PromptRequest, Site, TrustAnswer,
};
use async_trait::async_trait;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;
pub use tokio_util::sync::CancellationToken;

pub type Result<T> = std::result::Result<T, SessionError>;

/// `Cancelled`: the user stopped it (never retried). `Permanent`: the server or disk refused
/// (permission, missing file, quota, login), a retry cannot fix it. `Transient`: connection
/// problems (timeouts, resets), worth a retry.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionError {
    #[error("{0}")]
    Cancelled(String),
    #[error("{0}")]
    Permanent(String),
    #[error("{0}")]
    Transient(String),
}

impl SessionError {
    pub fn cancelled() -> Self {
        Self::Cancelled("Interrupted by user".into())
    }

    /// True for errors a retry cannot fix (cancellations included, they are never retried).
    pub fn is_permanent(&self) -> bool {
        !matches!(self, Self::Transient(_))
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled(_))
    }

    /// SFTP status codes 2 (no such file), 3 (permission denied), 4 (failure), 5 (bad message)
    /// and 8 (operation unsupported) are permanent.
    pub fn from_sftp_status(code: u32, message: impl Into<String>) -> Self {
        if matches!(code, 2..=5 | 8) {
            Self::Permanent(message.into())
        } else {
            Self::Transient(message.into())
        }
    }
}

impl From<io::Error> for SessionError {
    fn from(e: io::Error) -> Self {
        use io::ErrorKind::*;
        let message = e.to_string();
        match e.kind() {
            NotFound | PermissionDenied | StorageFull | QuotaExceeded | IsADirectory
            | NotADirectory | ReadOnlyFilesystem | InvalidFilename | AlreadyExists => {
                Self::Permanent(message)
            }
            _ => Self::Transient(message),
        }
    }
}

pub type LogSink = Arc<dyn Fn(LogKind, String) + Send + Sync>;

/// Most entries one folder listing may hold: a hostile or broken server cannot make the app
/// collect names until memory runs out.
pub const MAX_LIST_ENTRIES: usize = 1_000_000;

pub fn too_many_entries() -> SessionError {
    SessionError::Permanent(
        "The folder has more than 1,000,000 entries; it is too large to list.".into(),
    )
}

/// Adds `more` to `items`, refusing to go past `max`.
pub fn extend_capped<T>(items: &mut Vec<T>, more: Vec<T>, max: usize) -> Result<()> {
    if items.len().saturating_add(more.len()) > max {
        return Err(too_many_entries());
    }
    items.extend(more);
    Ok(())
}

/// Interactive questions an engine may need answered (the UI bridge implements this).
#[async_trait]
pub trait Prompter: Send + Sync {
    /// Resolves with the answer for the request kind, `null` when dismissed.
    async fn ask(&self, req: PromptRequest) -> serde_json::Value;
}

/// Anything that is not a valid answer counts as a refusal.
pub async fn ask_trust(p: &dyn Prompter, req: PromptRequest) -> TrustAnswer {
    serde_json::from_value(p.ask(req).await).unwrap_or(TrustAnswer::Reject)
}

pub async fn ask_text(p: &dyn Prompter, req: PromptRequest) -> Option<String> {
    p.ask(req).await.as_str().map(str::to_owned)
}

pub async fn ask_password(p: &dyn Prompter, req: PromptRequest) -> Option<String> {
    ask_text(p, req).await
}

pub async fn ask_confirm(p: &dyn Prompter, req: PromptRequest) -> bool {
    p.ask(req).await.as_bool().unwrap_or(false)
}

pub async fn ask_overwrite(p: &dyn Prompter, req: PromptRequest) -> Option<OverwriteAnswer> {
    serde_json::from_value(p.ask(req).await).ok()
}

pub async fn ask_chmod(p: &dyn Prompter, req: PromptRequest) -> Option<ChmodAnswer> {
    serde_json::from_value(p.ask(req).await).ok()
}

#[derive(Debug, Clone)]
pub struct SessionOptions {
    pub connect_timeout: Duration,
    pub keep_alive: bool,
    /// Bytes per second, 0 = unlimited.
    pub download_limit: u64,
    pub upload_limit: u64,
    /// "Explicit TLS if available" may not fall back to plain FTP (TLS already worked here).
    pub require_tls: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteStat {
    pub size: Option<u64>,
    pub modified: Option<i64>,
}

/// Called when the user chose to always trust a site's invalid TLS certificate.
pub type TrustCertificateHook = Arc<dyn Fn(&Site) + Send + Sync>;

/// Everything a session is built from. The stores guard their own state with an internal
/// mutex, so they are shared as plain `Arc`s.
#[derive(Clone)]
pub struct SessionContext {
    pub site: Site,
    pub password: String,
    pub options: SessionOptions,
    pub prompter: Arc<dyn Prompter>,
    pub log: LogSink,
    pub host_keys: Arc<KnownHostsStore>,
    pub certificates: Arc<CertificateStore>,
    pub tls_hosts: Arc<TlsHostsStore>,
    pub on_trust_certificate: TrustCertificateHook,
}

/// One connection to one server.
#[async_trait]
pub trait RemoteSession: Send + Sync {
    fn site(&self) -> &Site;
    fn secure(&self) -> bool;
    fn is_closed(&self) -> bool;
    async fn close(&self);
    async fn pwd(&self) -> Result<String>;
    async fn list(&self, path: &str) -> Result<Vec<FileEntry>>;
    async fn stat(&self, path: &str) -> Result<Option<RemoteStat>>;
    async fn mkdir(&self, path: &str) -> Result<()>;
    async fn rename(&self, from: &str, to: &str) -> Result<()>;
    async fn delete_file(&self, path: &str) -> Result<()>;
    async fn remove_directory(&self, path: &str) -> Result<()>;
    async fn chmod(&self, path: &str, mode: u32) -> Result<()>;
    async fn raw_command(&self, cmd: &str) -> Result<String>;
    async fn download(
        &self,
        remote: &str,
        local: &Path,
        offset: u64,
        cancel: CancellationToken,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<()>;
    async fn upload(
        &self,
        local: &Path,
        remote: &str,
        offset: u64,
        cancel: CancellationToken,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<()>;
}

/// Delays chunks so the average rate stays under `bytes_per_second` (0 = unlimited).
pub struct Throttle {
    bytes_per_second: u64,
    started: Instant,
    total: u64,
}

impl Throttle {
    pub fn new(bytes_per_second: u64) -> Self {
        Self {
            bytes_per_second,
            started: Instant::now(),
            total: 0,
        }
    }

    pub async fn consume(&mut self, n: usize) {
        if self.bytes_per_second == 0 {
            return;
        }
        self.total += n as u64;
        let due = self.total as f64 / self.bytes_per_second as f64 * 1000.0;
        let wait = due - self.started.elapsed().as_secs_f64() * 1000.0;
        if wait > 5.0 {
            tokio::time::sleep(Duration::from_secs_f64(wait / 1000.0)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listings_stop_at_the_entry_cap() {
        let mut items = vec![1, 2];
        extend_capped(&mut items, vec![3, 4], 4).unwrap();
        assert_eq!(items.len(), 4);
        let err = extend_capped(&mut items, vec![5], 4).unwrap_err();
        assert!(err.is_permanent());
        assert!(err.to_string().contains("too large to list"), "{err}");
        assert_eq!(items.len(), 4);
    }
    use io::ErrorKind;

    #[test]
    fn io_errors_are_classified() {
        for kind in [
            ErrorKind::NotFound,
            ErrorKind::PermissionDenied,
            ErrorKind::StorageFull,
            ErrorKind::QuotaExceeded,
            ErrorKind::IsADirectory,
            ErrorKind::NotADirectory,
            ErrorKind::ReadOnlyFilesystem,
            ErrorKind::InvalidFilename,
            ErrorKind::AlreadyExists,
        ] {
            assert!(
                SessionError::from(io::Error::from(kind)).is_permanent(),
                "{kind:?}"
            );
        }
        for kind in [
            ErrorKind::TimedOut,
            ErrorKind::ConnectionReset,
            ErrorKind::BrokenPipe,
            ErrorKind::UnexpectedEof,
            ErrorKind::Other,
        ] {
            assert!(
                !SessionError::from(io::Error::from(kind)).is_permanent(),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn sftp_status_codes_are_classified() {
        for code in [2, 3, 4, 5, 8] {
            assert!(
                SessionError::from_sftp_status(code, "x").is_permanent(),
                "{code}"
            );
        }
        for code in [1, 6, 7] {
            assert!(
                !SessionError::from_sftp_status(code, "x").is_permanent(),
                "{code}"
            );
        }
    }

    #[test]
    fn cancelled_is_never_retried() {
        let e = SessionError::cancelled();
        assert!(e.is_cancelled() && e.is_permanent());
        assert_eq!(e.to_string(), "Interrupted by user");
        assert!(!SessionError::Transient("x".into()).is_cancelled());
    }

    #[tokio::test(start_paused = true)]
    async fn throttle_holds_the_average_rate() {
        let mut t = Throttle::new(512 * 1024);
        let start = Instant::now();
        for _ in 0..16 {
            t.consume(64 * 1024).await;
        }
        let secs = start.elapsed().as_secs_f64();
        assert!((1.9..=2.2).contains(&secs), "{secs}");
    }

    #[tokio::test(start_paused = true)]
    async fn unlimited_throttle_does_not_wait() {
        let mut t = Throttle::new(0);
        let start = Instant::now();
        t.consume(100 << 20).await;
        assert_eq!(start.elapsed(), Duration::ZERO);
    }

    struct Fixed(serde_json::Value);
    #[async_trait]
    impl Prompter for Fixed {
        async fn ask(&self, _: PromptRequest) -> serde_json::Value {
            self.0.clone()
        }
    }
    fn pw() -> PromptRequest {
        PromptRequest::Password {
            title: "t".into(),
            message: "m".into(),
        }
    }

    #[tokio::test]
    async fn typed_helpers_decode_and_default_safely() {
        use serde_json::{json, Value};
        assert_eq!(
            ask_trust(&Fixed(json!("always")), pw()).await,
            TrustAnswer::Always
        );
        assert_eq!(
            ask_trust(&Fixed(Value::Null), pw()).await,
            TrustAnswer::Reject
        );
        assert_eq!(
            ask_trust(&Fixed(json!("bogus")), pw()).await,
            TrustAnswer::Reject
        );
        assert_eq!(
            ask_text(&Fixed(json!("abc")), pw()).await.as_deref(),
            Some("abc")
        );
        assert_eq!(ask_password(&Fixed(Value::Null), pw()).await, None);
        assert!(ask_confirm(&Fixed(json!(true)), pw()).await);
        assert!(!ask_confirm(&Fixed(Value::Null), pw()).await);
        let c = ask_chmod(&Fixed(json!({"mode":493,"recursive":true})), pw()).await;
        assert_eq!(
            c,
            Some(ChmodAnswer {
                mode: 493,
                recursive: true
            })
        );
        assert_eq!(ask_chmod(&Fixed(Value::Null), pw()).await, None);
        assert!(
            ask_overwrite(&Fixed(json!({"action":"skip","applyToAll":true})), pw())
                .await
                .is_some()
        );
        assert!(ask_overwrite(&Fixed(Value::Null), pw()).await.is_none());
    }
}
