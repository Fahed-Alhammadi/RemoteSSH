//! Application state behind the Tauri commands, ported from `electron/src/main/controller.ts`: sites and
//! settings, the browse connection, transfers, View/Edit, prompts and the message log.
//!
//! The controller knows nothing about Tauri itself: the window side (events, dialogs, theme, opening
//! files) comes in through `Ui`, and connections through `Connector`, so tests drive it directly.

use crate::edits::EditWatcher;
use crate::engine::ftp::FtpSession;
use crate::engine::local_fs::{self, local_child, mark_from_internet, opens_as_program, FileShell};
use crate::engine::session::{
    ask_chmod, ask_password, CancellationToken, LogSink, Prompter, RemoteSession, SessionContext,
    SessionError, SessionOptions,
};
use crate::engine::sftp::SftpSession;
use crate::log::LogBatcher;
use crate::prompts::PromptBroker;
use crate::site::{display_address, effective_port, effective_user, parse_quick_connect};
use crate::store::archive::{self, ARCHIVE_EXTENSION};
use crate::store::certificates::CertificateStore;
use crate::store::known_hosts::KnownHostsStore;
use crate::store::queue::QueueStore;
use crate::store::secrets::SecretStore;
use crate::store::settings::SettingsStore;
use crate::store::sites::SiteStore;
use crate::store::tls_hosts::TlsHostsStore;
use crate::terminal::{ShellHost, Terminals};
use crate::transfers::{chmod_entries, source_url, TransferHost, TransferManager};
use crate::types::{
    AppSettings, ConnectResult, ConnectionInfo, ConnectionState, FileEntry, FtpEncryption,
    LocalListing, LogKind, LogonType, OpenedSites, PromptRequest, QueueUpdate, RemoteListing,
    ServerProtocol, Site, SitesState, SitesUpdate, ThemeMode, TransferDirection, TransferItem,
};
use crate::util::{permissions, remote_path, Platform};
use async_trait::async_trait;
use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;
use tokio::runtime::Handle;

/// Event names, identical to `Events` in `shared/api.ts`.
pub mod events {
    pub const LOG: &str = "event:log";
    pub const QUEUE: &str = "event:queue";
    pub const PROMPT: &str = "event:prompt";
    pub const PROMPT_DISMISS: &str = "event:prompt-dismiss";
    pub const CONNECTION: &str = "event:connection";
    pub const MENU: &str = "event:menu";
    pub const SITES: &str = "event:sites";
    pub const REFRESH: &str = "event:refresh";
    pub const TERMINAL: &str = "event:terminal";
    pub const OPENED: &str = "event:opened";
}

/// The window side of the app.
#[async_trait]
pub trait Ui: Send + Sync {
    /// Sends an event to the main window (dropped when there is none).
    fn emit(&self, event: &str, payload: Value);
    /// Whether the main window is open; prompts are answered with their default without one.
    fn has_window(&self) -> bool;
    fn home_dir(&self) -> PathBuf;
    /// An open-file dialog; `filter` is (name, extensions).
    async fn open_file(
        &self,
        title: &str,
        dir: &Path,
        filter: Option<(&str, &[&str])>,
    ) -> Option<PathBuf>;
    async fn open_folder(&self, title: &str, dir: &Path) -> Option<PathBuf>;
    async fn save_file(
        &self,
        title: &str,
        default_path: &Path,
        filter: (&str, &[&str]),
    ) -> Option<PathBuf>;
    /// A question with three buttons; the index of the one pressed, `None` when closed.
    async fn choose(&self, message: &str, detail: &str, buttons: [&str; 3]) -> Option<usize>;
    fn set_theme(&self, theme: ThemeMode);
    /// Opens and reveals local files.
    fn shell(&self) -> Arc<dyn FileShell + Send + Sync>;
}

/// A new connection and a future that resolves when it closes.
pub struct Connected {
    pub session: Arc<dyn RemoteSession>,
    pub closed: BoxFuture<'static, ()>,
}

#[async_trait]
pub trait Connector: Send + Sync {
    async fn connect(&self, ctx: SessionContext) -> Result<Connected, SessionError>;

    /// The terminal's own SSH connection (SFTP sites only).
    async fn connect_shell(
        &self,
        _ctx: SessionContext,
    ) -> Result<Arc<dyn ShellHost>, SessionError> {
        Err(SessionError::Permanent(
            "The terminal needs an SFTP (SSH) site.".into(),
        ))
    }
}

/// Real SFTP and FTP connections.
pub struct NetConnector;

#[async_trait]
impl Connector for NetConnector {
    async fn connect(&self, ctx: SessionContext) -> Result<Connected, SessionError> {
        Ok(match ctx.site.server_protocol {
            ServerProtocol::Sftp => {
                let s = SftpSession::connect(ctx).await?;
                let closed = Box::pin(s.closed());
                Connected { session: s, closed }
            }
            ServerProtocol::Ftp => {
                let s = FtpSession::connect(ctx).await?;
                let closed = Box::pin(s.closed());
                Connected { session: s, closed }
            }
        })
    }

    async fn connect_shell(&self, ctx: SessionContext) -> Result<Arc<dyn ShellHost>, SessionError> {
        if ctx.site.server_protocol != ServerProtocol::Sftp {
            return Err(SessionError::Permanent(
                "The terminal needs an SFTP (SSH) site.".into(),
            ));
        }
        Ok(SftpSession::connect(ctx).await?)
    }
}

/// Command results: the error is the message the renderer shows (Electron's `Error.message`).
pub type CmdResult<T> = Result<T, String>;

fn cancelled() -> SessionError {
    SessionError::Cancelled("Connection cancelled.".into())
}

fn not_connected() -> String {
    "Not connected.".into()
}

fn same_session(a: &Arc<dyn RemoteSession>, b: &Arc<dyn RemoteSession>) -> bool {
    std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
}

fn to_value(v: impl Serialize) -> Value {
    serde_json::to_value(v).expect("event payload serializes")
}

/// Runs blocking file-system or keyring work off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> CmdResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())
}

/// Prompts reach the renderer through the broker; without a window they get their default answer at
/// once (`null`: no password, not confirmed, certificate or host key rejected), as in Electron.
struct WindowPrompter {
    ui: Arc<dyn Ui>,
    broker: Arc<PromptBroker>,
}

#[async_trait]
impl Prompter for WindowPrompter {
    async fn ask(&self, req: PromptRequest) -> Value {
        if !self.ui.has_window() {
            return Value::Null;
        }
        self.broker.ask(req).await
    }
}

#[derive(Default)]
struct State {
    session: Option<Arc<dyn RemoteSession>>,
    site: Option<Site>,
    /// Quickconnect sites (not in the site manager).
    transient: HashMap<String, Site>,
    /// Passwords that worked this run.
    passwords: HashMap<String, String>,
    /// Cancels the connect in progress (disconnect, or a newer connect).
    attempt: Option<CancellationToken>,
}

struct Core {
    ui: Arc<dyn Ui>,
    connector: Arc<dyn Connector>,
    runtime: Handle,
    sites: Arc<SiteStore>,
    settings: Arc<SettingsStore>,
    known_hosts: Arc<KnownHostsStore>,
    certificates: Arc<CertificateStore>,
    tls_hosts: Arc<TlsHostsStore>,
    broker: Arc<PromptBroker>,
    prompter: Arc<dyn Prompter>,
    transfers: TransferManager,
    terminals: Terminals,
    edits: EditWatcher,
    log: LogBatcher,
    state: Mutex<State>,
    /// Bumped by every connect and disconnect, so a superseded connect can tell it is stale.
    connect_generation: AtomicU64,
}

/// Cheap to clone; all clones are the same controller.
#[derive(Clone)]
pub struct Controller {
    core: Arc<Core>,
}

/// The transfer queue's view of the controller (weak, so the two do not keep each other alive).
struct Host(Weak<Core>);

#[async_trait]
impl TransferHost for Host {
    fn settings(&self) -> AppSettings {
        self.0
            .upgrade()
            .map(|c| c.settings.get())
            .unwrap_or_default()
    }

    fn site(&self, id: &str) -> Option<Site> {
        self.0.upgrade()?.find_site(id)
    }

    async fn connect_session(&self, site: &Site) -> Result<Arc<dyn RemoteSession>, SessionError> {
        let core = self.0.upgrade().ok_or_else(cancelled)?;
        let password = core.password_for(site).await?;
        let ctx = core.context(site.clone(), password.clone(), true);
        let connected = core.connector.connect(ctx).await?;
        core.connected(site, &password);
        Ok(connected.session)
    }

    fn browse_session(&self, site_id: &str) -> Option<Arc<dyn RemoteSession>> {
        let core = self.0.upgrade()?;
        let st = core.lock();
        match (&st.site, &st.session) {
            (Some(site), Some(s)) if site.id == site_id && !s.is_closed() => Some(s.clone()),
            _ => None,
        }
    }

    fn prompter(&self) -> Arc<dyn Prompter> {
        match self.0.upgrade() {
            Some(c) => c.prompter.clone(),
            None => Arc::new(Gone),
        }
    }

    fn status(&self, text: String) {
        if let Some(c) = self.0.upgrade() {
            c.log.status(text);
        }
    }

    fn error(&self, text: String) {
        if let Some(c) = self.0.upgrade() {
            c.log.error(text);
        }
    }

    fn publish(&self, update: QueueUpdate) {
        if let Some(c) = self.0.upgrade() {
            c.ui.emit(events::QUEUE, to_value(update));
        }
    }

    /// Mark-of-the-Web is already applied by the transfer manager; this refreshes the pane.
    fn transfer_finished(&self, item: &TransferItem) {
        let Some(c) = self.0.upgrade() else { return };
        let payload = match item.direction {
            TransferDirection::Download => {
                let dir = Path::new(&item.local_path)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                serde_json::json!(["local", dir])
            }
            TransferDirection::Upload => {
                serde_json::json!(["remote", remote_path::parent(&item.remote_path)])
            }
        };
        c.ui.emit(events::REFRESH, payload);
    }
}

/// Asks for one connection: once it is given up, its open question goes away and later ones are not asked.
/// (The SSH engine asks from its own task, which outlives a dropped connect.)
struct AttemptPrompter {
    inner: Arc<dyn Prompter>,
    token: CancellationToken,
}

#[async_trait]
impl Prompter for AttemptPrompter {
    async fn ask(&self, req: PromptRequest) -> Value {
        tokio::select! {
            biased;
            _ = self.token.cancelled() => Value::Null,
            answer = self.inner.ask(req) => answer,
        }
    }
}

/// Answers nothing (the controller is gone).
struct Gone;

#[async_trait]
impl Prompter for Gone {
    async fn ask(&self, _: PromptRequest) -> Value {
        Value::Null
    }
}

impl Core {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn find_site(&self, id: &str) -> Option<Site> {
        if let Some(s) = self.lock().transient.get(id) {
            return Some(s.clone());
        }
        self.sites.site(id)
    }

    fn connection_info(&self) -> ConnectionInfo {
        let st = self.lock();
        match (&st.session, &st.site) {
            (Some(s), Some(site)) => ConnectionInfo {
                state: if s.is_closed() {
                    ConnectionState::Disconnected
                } else {
                    ConnectionState::Connected
                },
                site: Some(site.clone()),
                secure: s.secure(),
            },
            _ => ConnectionInfo {
                state: ConnectionState::Disconnected,
                site: None,
                secure: false,
            },
        }
    }

    fn send_connection(&self, info: ConnectionInfo) {
        self.ui.emit(events::CONNECTION, to_value(info));
    }

    /// Electron's `trustCertificate`: the user chose to always trust a site's certificate.
    fn trust_certificate(self: &Arc<Self>, site: &Site) {
        let mut st = self.lock();
        if st.transient.contains_key(&site.id) {
            st.transient.insert(site.id.clone(), site.clone());
        } else {
            let core = self.clone();
            let updated = site.clone();
            self.runtime.spawn_blocking(move || {
                if let Err(e) = core.sites.update(updated) {
                    core.log.error(format!("Could not save the site: {e}"));
                }
                core.ui.emit(events::SITES, to_value(core.sites.state()));
            });
        }
        if st.site.as_ref().is_some_and(|s| s.id == site.id) {
            st.site = Some(site.clone());
        }
    }

    async fn password_for(&self, site: &Site) -> Result<String, SessionError> {
        if matches!(site.logon_type, LogonType::Anonymous | LogonType::KeyFile) {
            return Ok(String::new());
        }
        let transient = {
            let st = self.lock();
            if let Some(pw) = st.passwords.get(&site.id) {
                return Ok(pw.clone());
            }
            st.transient.contains_key(&site.id)
        };
        if site.logon_type == LogonType::Normal {
            let (sites, id) = (self.sites.clone(), site.id.clone());
            let (stored, can_store) = tokio::task::spawn_blocking(move || {
                (sites.password(&id), sites.state().can_store_passwords)
            })
            .await
            .map_err(|e| SessionError::Permanent(e.to_string()))?;
            if let Some(pw) = stored {
                return Ok(pw);
            }
            // Without an OS keyring nothing was saved, so ask instead of sending an empty password.
            if transient || can_store {
                return Ok(String::new());
            }
        }
        ask_password(
            self.prompter.as_ref(),
            PromptRequest::Password {
                title: "Enter password".into(),
                message: format!("Password for {}:", display_address(site)),
            },
        )
        .await
        .ok_or_else(cancelled)
    }

    /// After a successful login: the password is kept for this run (so a mistyped one is asked
    /// again). FTP's "TLS worked here" is remembered by the FTP session itself.
    fn connected(&self, site: &Site, password: &str) {
        if !matches!(site.logon_type, LogonType::Anonymous | LogonType::KeyFile) {
            self.lock()
                .passwords
                .insert(site.id.clone(), password.to_owned());
        }
    }

    /// A new SSH connection for a terminal, built like every other session (host-key checks,
    /// keyboard-interactive and key files behave the same); it logs only errors.
    async fn connect_shell(
        self: &Arc<Self>,
        site: Site,
    ) -> Result<Arc<dyn ShellHost>, SessionError> {
        let password = self.password_for(&site).await?;
        let ctx = self.context(site.clone(), password.clone(), true);
        let host = self.connector.connect_shell(ctx).await?;
        self.connected(&site, &password);
        Ok(host)
    }

    fn context(self: &Arc<Self>, site: Site, password: String, quiet: bool) -> SessionContext {
        let s = self.settings.get();
        let log = self.log.clone();
        // Transfer connections only report errors, so the log stays readable.
        let sink: LogSink = if quiet {
            Arc::new(move |kind, text| {
                if kind == LogKind::Error {
                    log.log(kind, text);
                }
            })
        } else {
            Arc::new(move |kind, text| log.log(kind, text))
        };
        let weak = Arc::downgrade(self);
        let require_tls = site.server_protocol == ServerProtocol::Ftp
            && self
                .tls_hosts
                .requires_tls(&site.host, effective_port(&site));
        SessionContext {
            site,
            password,
            options: SessionOptions {
                connect_timeout: Duration::from_secs(s.connect_timeout.into()),
                keep_alive: s.keep_alive,
                download_limit: u64::from(s.download_limit_kib) * 1024,
                upload_limit: u64::from(s.upload_limit_kib) * 1024,
                require_tls,
            },
            prompter: self.prompter.clone(),
            log: sink,
            host_keys: self.known_hosts.clone(),
            certificates: self.certificates.clone(),
            tls_hosts: self.tls_hosts.clone(),
            on_trust_certificate: Arc::new(move |site| {
                if let Some(core) = weak.upgrade() {
                    core.trust_certificate(site);
                }
            }),
        }
    }

    fn disconnect(&self) {
        self.disconnect_for(None);
    }

    /// Closes the browse connection and starts a new generation; `next` is the connect that follows
    /// (its site and cancel token are set in the same step). Returns the new generation. The
    /// generation changes only under the state lock, so a connect that checks it there either sees
    /// the change or has already stored its session for the disconnect to close.
    fn disconnect_for(&self, next: Option<(Site, CancellationToken)>) -> u64 {
        let (session, attempt, generation) = {
            let mut st = self.lock();
            let generation = self.connect_generation.fetch_add(1, Ordering::SeqCst) + 1;
            let taken = (st.session.take(), st.attempt.take());
            if let Some((site, token)) = next {
                st.site = Some(site);
                st.attempt = Some(token);
            }
            (taken.0, taken.1, generation)
        };
        self.transfers.close_idle();
        if let Some(t) = attempt {
            t.cancel();
        }
        if let Some(s) = session {
            self.runtime.spawn(async move { s.close().await });
            self.log.status("Disconnected from server");
        }
        self.send_connection(self.connection_info());
        generation
    }

    /// The browse session, or "Not connected."
    fn browse(&self) -> CmdResult<Arc<dyn RemoteSession>> {
        match &self.lock().session {
            Some(s) if !s.is_closed() => Ok(s.clone()),
            _ => Err(not_connected()),
        }
    }

    fn require_site(&self) -> CmdResult<Site> {
        let st = self.lock();
        match (&st.site, &st.session) {
            (Some(site), Some(s)) if !s.is_closed() => Ok(site.clone()),
            _ => Err(not_connected()),
        }
    }

    /// Electron's `remote()`: a failed server operation is logged and returned.
    fn fail(&self, e: SessionError) -> String {
        let text = e.to_string();
        self.log.error(text.clone());
        text
    }

    async fn open(
        self: &Arc<Self>,
        site: Site,
        password: Option<String>,
        initial_path: Option<String>,
    ) -> CmdResult<ConnectResult> {
        let token = CancellationToken::new();
        let generation = self.disconnect_for(Some((site.clone(), token.clone())));
        // False once another connect or a disconnect started; this attempt must then leave the state alone.
        let current = || self.connect_generation.load(Ordering::SeqCst) == generation;
        self.send_connection(ConnectionInfo {
            state: ConnectionState::Connecting,
            site: Some(site.clone()),
            secure: false,
        });
        let mut session: Option<Arc<dyn RemoteSession>> = None;
        let result = async {
            let pw = match password {
                Some(p) => p,
                None => tokio::select! {
                    pw = self.password_for(&site) => pw?,
                    _ = token.cancelled() => return Err(cancelled()),
                },
            };
            if !current() {
                return Err(cancelled());
            }
            let mut ctx = self.context(site.clone(), pw.clone(), false);
            ctx.prompter = Arc::new(AttemptPrompter {
                inner: self.prompter.clone(),
                token: token.clone(),
            });
            let connected = tokio::select! {
                r = self.connector.connect(ctx) => r?,
                _ = token.cancelled() => return Err(cancelled()),
            };
            let s = connected.session.clone();
            session = Some(s.clone());
            {
                let mut st = self.lock();
                if !current() {
                    return Err(cancelled());
                }
                st.session = Some(s.clone());
            }
            self.watch_close(s.clone(), connected.closed);
            self.connected(&site, &pw);
            let start = initial_path
                .filter(|p| !p.is_empty())
                .or_else(|| Some(site.default_remote_directory.clone()).filter(|p| !p.is_empty()));
            let remote = match start {
                Some(start) => match list_on(s.as_ref(), &start).await {
                    Ok(l) => l,
                    Err(e) => {
                        self.log.error(format!("{start}: {e}"));
                        let home = s.pwd().await?;
                        list_on(s.as_ref(), &home).await?
                    }
                },
                None => {
                    let home = s.pwd().await?;
                    list_on(s.as_ref(), &home).await?
                }
            };
            if !current() {
                return Err(cancelled());
            }
            Ok(remote)
        }
        .await;
        match result {
            Ok(remote) => {
                let dir = site.default_local_directory.clone();
                let local_path = blocking(move || {
                    (!dir.is_empty()
                        && local_fs::local_stat(Path::new(&dir)).is_some_and(|s| s.is_dir))
                    .then_some(dir)
                })
                .await?;
                let info = self.connection_info();
                self.send_connection(info.clone());
                Ok(ConnectResult {
                    connection: info,
                    remote: Some(remote),
                    local_path,
                })
            }
            Err(e) => {
                // Only this attempt's own session is closed; a newer connection is never touched.
                if current() {
                    self.log.error(e.to_string());
                    self.lock().session = None;
                }
                if let Some(s) = session {
                    s.close().await;
                }
                if current() {
                    self.send_connection(self.connection_info());
                }
                Err(e.to_string())
            }
        }
    }

    /// Reports a connection the server (or the network) closed, as Electron's `onClose`.
    fn watch_close(
        self: &Arc<Self>,
        session: Arc<dyn RemoteSession>,
        closed: BoxFuture<'static, ()>,
    ) {
        let weak = Arc::downgrade(self);
        let watched = Arc::downgrade(&session);
        drop(session);
        self.runtime.spawn(async move {
            closed.await;
            let (Some(core), Some(session)) = (weak.upgrade(), watched.upgrade()) else {
                return;
            };
            let current = core
                .lock()
                .session
                .as_ref()
                .is_some_and(|s| same_session(s, &session));
            if current {
                core.log.error("Connection closed by server");
                core.send_connection(core.connection_info());
            }
        });
    }
}

async fn list_on(s: &dyn RemoteSession, path: &str) -> Result<RemoteListing, SessionError> {
    let target = remote_path::normalize(path);
    let entries = s.list(&target).await?;
    Ok(RemoteListing {
        path: target,
        entries,
    })
}

fn remove_tree<'a>(
    s: &'a dyn RemoteSession,
    target: String,
) -> BoxFuture<'a, Result<(), SessionError>> {
    Box::pin(async move {
        for child in s.list(&target).await? {
            let p = remote_path::join(&target, &child.name);
            if child.is_directory && !child.is_link {
                remove_tree(s, p).await?;
            } else {
                s.delete_file(&p).await?;
            }
        }
        s.remove_directory(&target).await
    })
}

impl Controller {
    /// Opens the stores in `data_dir`. Needs a Tokio runtime (the current one, else Tauri's).
    pub fn new(
        data_dir: &Path,
        secrets: Box<dyn SecretStore>,
        ui: Arc<dyn Ui>,
        connector: Arc<dyn Connector>,
    ) -> Self {
        let runtime = Handle::try_current()
            .unwrap_or_else(|_| tauri::async_runtime::handle().inner().clone());
        let _guard = runtime.enter();
        let core = Arc::new_cyclic(|weak: &Weak<Core>| {
            let emit_ui = ui.clone();
            let dismiss_ui = ui.clone();
            let broker = Arc::new(PromptBroker::new(
                move |envelope| emit_ui.emit(events::PROMPT, to_value(envelope)),
                move |id| dismiss_ui.emit(events::PROMPT_DISMISS, to_value(id)),
            ));
            let prompter: Arc<dyn Prompter> = Arc::new(WindowPrompter {
                ui: ui.clone(),
                broker: broker.clone(),
            });
            let log_ui = ui.clone();
            let log = LogBatcher::new(move |lines| log_ui.emit(events::LOG, to_value(lines)));
            let edit_core = weak.clone();
            let edits = EditWatcher::new(
                prompter.clone(),
                Arc::new(move |local: PathBuf, remote: String, site_id: String| {
                    let Some(core) = edit_core.upgrade() else {
                        return;
                    };
                    if let Some(site) = core.find_site(&site_id) {
                        core.transfers.enqueue_edited_upload(&local, &remote, &site);
                    }
                }),
            );
            let shell_core = weak.clone();
            let terminal_ui = ui.clone();
            let terminal_log = log.clone();
            let terminals = Terminals::new(
                Arc::new(move |site| {
                    let core = shell_core.clone();
                    Box::pin(async move {
                        let core = core.upgrade().ok_or_else(cancelled)?;
                        core.connect_shell(site).await
                    })
                }),
                Arc::new(move |batch| terminal_ui.emit(events::TERMINAL, to_value(batch))),
                Arc::new(move |text| terminal_log.error(format!("Terminal: {text}"))),
            );
            Core {
                ui: ui.clone(),
                connector,
                runtime: runtime.clone(),
                sites: Arc::new(SiteStore::open(data_dir, secrets)),
                settings: Arc::new(SettingsStore::open(data_dir)),
                known_hosts: Arc::new(KnownHostsStore::open(data_dir)),
                certificates: Arc::new(CertificateStore::open(data_dir)),
                tls_hosts: Arc::new(TlsHostsStore::open(data_dir)),
                broker,
                prompter,
                transfers: TransferManager::new(
                    Arc::new(Host(weak.clone())),
                    QueueStore::open(data_dir),
                ),
                terminals,
                edits,
                log,
                state: Mutex::default(),
                connect_generation: AtomicU64::new(0),
            }
        });
        Self { core }
    }

    pub fn settings(&self) -> AppSettings {
        self.core.settings.get()
    }

    /// Sends an event to the window (menu actions).
    pub fn emit(&self, event: &str, payload: Value) {
        self.core.ui.emit(event, payload);
    }

    pub fn log(&self, kind: LogKind, text: impl Into<String>) {
        self.core.log.log(kind, text);
    }

    // MARK: Sites and settings

    pub fn home_dir(&self) -> CmdResult<String> {
        Ok(self.core.ui.home_dir().to_string_lossy().into_owned())
    }

    pub async fn get_sites(&self) -> CmdResult<SitesState> {
        let sites = self.core.sites.clone();
        blocking(move || sites.state()).await
    }

    /// Callers send the sites and their passwords together (passwords of ids not in the list are ignored).
    pub async fn save_sites(&self, update: SitesUpdate) -> CmdResult<SitesState> {
        let ids: Vec<String> = update.passwords.keys().cloned().collect();
        let sites = self.core.sites.clone();
        let state = blocking(move || sites.save(update))
            .await?
            .map_err(|e| e.to_string())?;
        {
            let mut st = self.core.lock();
            for id in ids {
                st.passwords.remove(&id);
                st.passwords.remove(&id.to_uppercase());
            }
        }
        self.core.transfers.close_idle();
        Ok(state)
    }

    pub async fn import_sites(&self) -> CmdResult<Option<SitesState>> {
        let home = self.core.ui.home_dir();
        let Some(file) = self
            .core
            .ui
            .open_file(
                "Import from RemoteSSH",
                &home,
                Some(("RemoteSSH sites", &[ARCHIVE_EXTENSION, "json"])),
            )
            .await
        else {
            return Ok(None);
        };
        self.import_file(file).await.map(Some)
    }

    /// What a `.remotessh` file holds, for the question before it is imported.
    pub async fn inspect_file(&self, file: PathBuf) -> CmdResult<OpenedSites> {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let read = blocking(move || std::fs::read_to_string(file)).await?;
        let (sites, passwords) = read
            .map_err(|e| e.to_string())
            .and_then(|text| archive::decode(&text).map_err(|e| e.to_string()))
            .map_err(|e| format!("{name}: {e}"))?;
        Ok(OpenedSites {
            file: name,
            sites: sites.len(),
            passwords: !passwords.is_empty(),
        })
    }

    /// Merges the sites of a `.remotessh` file into the site list.
    pub async fn import_file(&self, file: PathBuf) -> CmdResult<SitesState> {
        let text = blocking(move || std::fs::read_to_string(file))
            .await?
            .map_err(|e| e.to_string())?;
        let (sites, passwords) = archive::decode(&text).map_err(|e| e.to_string())?;
        let store = self.core.sites.clone();
        let (imported, before) = (sites.clone(), passwords.len());
        let state = blocking(move || {
            let current = store.state();
            let mut all = current.sites;
            all.extend(imported);
            let update = SitesUpdate {
                sites: all,
                passwords: passwords.into_iter().map(|(k, v)| (k, Some(v))).collect(),
            };
            store.save(update)
        })
        .await?
        .map_err(|e| e.to_string())?;
        let plain: Vec<&str> = sites
            .iter()
            .filter(|s| {
                s.server_protocol == ServerProtocol::Ftp && s.encryption == FtpEncryption::Plain
            })
            .map(|s| s.name.as_str())
            .collect();
        if !plain.is_empty() {
            self.core.log.error(format!(
                "Imported site{} using plain FTP (password sent unencrypted): {}. Check the encryption setting in the Site Manager.",
                if plain.len() == 1 { "" } else { "s" },
                plain.join(", ")
            ));
        }
        self.core.log.status(format!(
            "Imported {} site{}{}.",
            sites.len(),
            if sites.len() == 1 { "" } else { "s" },
            if before > 0 && !state.can_store_passwords {
                " (passwords not saved: no secure storage available)"
            } else {
                ""
            }
        ));
        Ok(state)
    }

    pub async fn export_sites(&self) -> CmdResult<()> {
        let state = self.get_sites().await?;
        if state.sites.is_empty() {
            return Err("There are no sites to export.".into());
        }
        let mut include_passwords = false;
        if !state.with_password.is_empty() {
            match self
                .core
                .ui
                .choose(
                    "Include saved passwords?",
                    "Passwords are stored in the export file as plain text. Anyone with the file can read them.",
                    ["Export Without Passwords", "Include Passwords", "Cancel"],
                )
                .await
            {
                Some(0) => {}
                Some(1) => include_passwords = true,
                _ => return Ok(()),
            }
        }
        let default = self
            .core
            .ui
            .home_dir()
            .join(format!("RemoteSSH Sites.{ARCHIVE_EXTENSION}"));
        let Some(file) = self
            .core
            .ui
            .save_file(
                "Export Sites",
                &default,
                ("RemoteSSH sites", &[ARCHIVE_EXTENSION]),
            )
            .await
        else {
            return Ok(());
        };
        self.export_file(file, include_passwords).await
    }

    /// Writes every site (and, if asked, their saved passwords) to `file`, readable only by the user.
    pub async fn export_file(&self, file: PathBuf, include_passwords: bool) -> CmdResult<()> {
        let store = self.core.sites.clone();
        let target = file.clone();
        let count = blocking(move || -> std::io::Result<usize> {
            let state = store.state();
            let passwords = include_passwords.then(|| {
                state
                    .with_password
                    .iter()
                    .filter_map(|id| store.password(id).map(|pw| (id.clone(), pw)))
                    .collect::<HashMap<_, _>>()
            });
            let text = archive::encode(&state.sites, passwords.as_ref());
            write_private(&target, text.as_bytes())?;
            Ok(state.sites.len())
        })
        .await?
        .map_err(|e| e.to_string())?;
        self.core.log.status(format!(
            "Exported {count} sites to {}",
            file.to_string_lossy()
        ));
        Ok(())
    }

    pub fn get_settings(&self) -> CmdResult<AppSettings> {
        Ok(self.core.settings.get())
    }

    pub async fn save_settings(&self, settings: AppSettings) -> CmdResult<()> {
        let store = self.core.settings.clone();
        let theme = settings.theme;
        blocking(move || store.save(settings))
            .await?
            .map_err(|e| e.to_string())?;
        self.core.ui.set_theme(theme);
        // Pooled connections keep the limits and timeouts they were opened with.
        self.core.transfers.close_idle();
        self.core.transfers.resume();
        Ok(())
    }

    pub async fn choose_key_file(&self) -> CmdResult<Option<String>> {
        let dir = self.core.ui.home_dir().join(".ssh");
        Ok(self
            .core
            .ui
            .open_file("Choose key file", &dir, None)
            .await
            .map(|p| p.to_string_lossy().into_owned()))
    }

    pub async fn choose_folder(&self) -> CmdResult<Option<String>> {
        let dir = self.core.ui.home_dir();
        Ok(self
            .core
            .ui
            .open_folder("Choose folder", &dir)
            .await
            .map(|p| p.to_string_lossy().into_owned()))
    }

    // MARK: Connection

    pub async fn connect(&self, site_id: String) -> CmdResult<ConnectResult> {
        let core = self.core.clone();
        let site = blocking({
            let core = core.clone();
            move || core.find_site(&site_id)
        })
        .await?
        .ok_or("Site not found.")?;
        if site.host.is_empty() {
            return Err("This site has no host name.".into());
        }
        core.log.status(format!(
            "Connecting to {}:{}...",
            site.host,
            effective_port(&site)
        ));
        core.open(site, None, None).await
    }

    pub async fn quick_connect(
        &self,
        host: String,
        user: String,
        password: String,
        port: String,
    ) -> CmdResult<ConnectResult> {
        let mut input =
            parse_quick_connect(&host, &user, &password, &port).map_err(|e| e.to_string())?;
        {
            let mut st = self.core.lock();
            // Reuse the id of an identical earlier quickconnect so queued transfers keep working. One with
            // another encryption is a different site: its transfers must keep the setting they were given.
            let address = display_address(&input.site);
            if let Some(existing) = st
                .transient
                .values()
                .find(|s| display_address(s) == address && s.encryption == input.site.encryption)
            {
                input.site.id = existing.id.clone();
            }
            st.transient
                .insert(input.site.id.clone(), input.site.clone());
        }
        self.core.log.status(format!(
            "Connecting to {}:{}...",
            input.site.host,
            effective_port(&input.site)
        ));
        let password = if input.site.logon_type == LogonType::Anonymous {
            String::new()
        } else {
            input.password
        };
        self.core
            .open(input.site, Some(password), input.initial_path)
            .await
    }

    pub async fn reconnect(&self) -> CmdResult<ConnectResult> {
        let previous = self
            .core
            .lock()
            .site
            .clone()
            .ok_or("There is no previous connection.")?;
        let core = self.core.clone();
        let id = previous.id.clone();
        let site = blocking(move || core.find_site(&id))
            .await?
            .unwrap_or(previous);
        let password = self.core.lock().passwords.get(&site.id).cloned();
        self.core.open(site, password, None).await
    }

    pub fn disconnect(&self) -> CmdResult<()> {
        self.core.disconnect();
        Ok(())
    }

    // MARK: Remote

    pub async fn list_remote(&self, path: String) -> CmdResult<RemoteListing> {
        let s = self.core.browse()?;
        list_on(s.as_ref(), &path)
            .await
            .map_err(|e| self.core.fail(e))
    }

    pub async fn remote_mkdir(&self, dir: String, name: String) -> CmdResult<()> {
        let s = self.core.browse()?;
        s.mkdir(&remote_path::join(&dir, &name))
            .await
            .map_err(|e| self.core.fail(e))
    }

    pub async fn remote_rename(&self, dir: String, from: String, to: String) -> CmdResult<()> {
        let s = self.core.browse()?;
        s.rename(
            &remote_path::join(&dir, &from),
            &remote_path::join(&dir, &to),
        )
        .await
        .map_err(|e| self.core.fail(e))
    }

    pub async fn remote_delete(&self, dir: String, entries: Vec<FileEntry>) -> CmdResult<()> {
        let s = self.core.browse()?;
        let result = async {
            for e in &entries {
                let p = remote_path::join(&dir, &e.name);
                if e.is_directory && !e.is_link {
                    remove_tree(s.as_ref(), p.clone()).await?;
                } else {
                    s.delete_file(&p).await?;
                }
                self.core.log.status(format!("Deleted {p}"));
            }
            Ok(())
        }
        .await;
        result.map_err(|e| self.core.fail(e))
    }

    pub async fn remote_chmod(&self, dir: String, entries: Vec<FileEntry>) -> CmdResult<()> {
        let Some(first) = entries.first() else {
            return Ok(());
        };
        let mode = if entries.len() == 1 {
            permissions::parse(&first.permissions)
        } else {
            None
        };
        let answer = ask_chmod(
            self.core.prompter.as_ref(),
            PromptRequest::Chmod {
                names: entries.iter().map(|e| e.name.clone()).collect(),
                mode,
            },
        )
        .await;
        let Some(answer) = answer else {
            return Ok(());
        };
        let s = self.core.browse()?;
        chmod_entries(s.as_ref(), &dir, &entries, answer.mode, answer.recursive)
            .await
            .map_err(|e| self.core.fail(e))
    }

    pub async fn raw_command(&self, command: String) -> CmdResult<String> {
        let s = self.core.browse()?;
        s.raw_command(&command).await.map_err(|e| self.core.fail(e))
    }

    /// Downloads the file into a private temporary folder and opens it; saved changes are offered
    /// for upload. Programs and scripts are shown in their folder instead of being run.
    pub async fn view_edit(&self, dir: String, entry: FileEntry) -> CmdResult<()> {
        let core = &self.core;
        let site = core.require_site()?;
        let remote = remote_path::join(&dir, &entry.name);
        let platform = Platform::current();
        if local_child(&std::env::temp_dir(), &entry.name, platform).is_none() {
            return Err(format!(
                "\"{}\" is not a valid local file name.",
                entry.name
            ));
        }
        let edits = core.edits.clone();
        let tmp = blocking(move || edits.temp_dir())
            .await?
            .map_err(|e| e.to_string())?;
        let local = tmp.join(&entry.name);
        // Through the queue, on its own connection: browsing goes on, and the download shows its progress
        // and can be stopped. The queue logs a failure.
        if let Err(e) = core
            .transfers
            .download_now(&site, &remote, &local, entry.size)
            .await
        {
            let edits = core.edits.clone();
            let _ = blocking(move || edits.discard(&tmp)).await;
            return Err(e);
        }
        let (file, url) = (local.clone(), source_url(&site));
        blocking(move || mark_from_internet(&file, &url)).await?;
        if let Err(e) = core.edits.watch(local.clone(), remote, site.id.clone()) {
            // An unwatched copy would never be offered for upload, nor cleaned up before quit.
            let (edits, dir) = (core.edits.clone(), local.parent().map(Path::to_path_buf));
            if let Some(dir) = dir {
                let _ = blocking(move || edits.discard(&dir)).await;
            }
            return Err(core.fail(SessionError::Permanent(e.to_string())));
        }
        let shell = core.ui.shell();
        if opens_as_program(&entry.name, platform) {
            let file = local.clone();
            blocking(move || shell.reveal(&file))
                .await?
                .map_err(|e| core.fail(SessionError::Permanent(e.to_string())))?;
            core.log.status(format!(
                "{} would run as a program, so it is shown in its folder instead. Open it in an editor; saved changes are offered for upload.",
                entry.name
            ));
            return Ok(());
        }
        blocking(move || shell.open(&local))
            .await?
            .map_err(|e| core.fail(SessionError::Permanent(e.to_string())))
    }

    // MARK: Local

    pub async fn list_local(&self, path: String) -> CmdResult<LocalListing> {
        // Hidden files are filtered in the renderer, as in Electron.
        blocking(move || local_fs::list_local(Path::new(&path), true))
            .await?
            .map_err(|e| e.to_string())
    }

    pub async fn local_mkdir(&self, dir: String, name: String) -> CmdResult<()> {
        blocking(move || local_fs::local_mkdir(Path::new(&dir), &name))
            .await?
            .map_err(|e| e.to_string())
    }

    pub async fn local_rename(&self, dir: String, from: String, to: String) -> CmdResult<()> {
        blocking(move || local_fs::local_rename(Path::new(&dir), &from, &to))
            .await?
            .map_err(|e| e.to_string())
    }

    pub async fn local_trash(&self, dir: String, names: Vec<String>) -> CmdResult<()> {
        blocking(move || local_fs::local_trash(Path::new(&dir), &names))
            .await?
            .map_err(|e| e.to_string())
    }

    pub async fn local_open(&self, dir: String, names: Vec<String>) -> CmdResult<()> {
        let shell = self.core.ui.shell();
        blocking(move || {
            local_fs::local_open(Path::new(&dir), &names, shell.as_ref(), Platform::current())
        })
        .await?
        .map_err(|e| e.to_string())
    }

    pub async fn local_reveal(&self, dir: String, names: Vec<String>) -> CmdResult<()> {
        let shell = self.core.ui.shell();
        blocking(move || local_fs::local_reveal(Path::new(&dir), &names, shell.as_ref()))
            .await?
            .map_err(|e| e.to_string())
    }

    // MARK: Transfers

    pub async fn download(
        &self,
        entries: Vec<FileEntry>,
        remote_dir: String,
        local_dir: String,
    ) -> CmdResult<()> {
        let site = self.core.require_site()?;
        self.core
            .transfers
            .enqueue_download(&entries, &remote_dir, Path::new(&local_dir), &site)
            .await;
        Ok(())
    }

    pub async fn upload(&self, local_paths: Vec<String>, remote_dir: String) -> CmdResult<()> {
        let site = self.core.require_site()?;
        let paths: Vec<PathBuf> = local_paths.into_iter().map(PathBuf::from).collect();
        self.core
            .transfers
            .enqueue_upload(&paths, &remote_dir, &site)
            .await;
        Ok(())
    }

    pub fn queue_snapshot(&self) -> CmdResult<QueueUpdate> {
        Ok(self.core.transfers.snapshot())
    }

    pub fn set_processing(&self, on: bool) -> CmdResult<()> {
        self.core.transfers.set_processing(on);
        Ok(())
    }

    pub fn stop_all(&self) -> CmdResult<()> {
        self.core.transfers.stop_all();
        Ok(())
    }

    pub fn remove_transfers(&self, ids: Vec<String>) -> CmdResult<()> {
        self.core.transfers.remove(&ids);
        Ok(())
    }

    pub fn retry_transfers(&self, ids: Vec<String>) -> CmdResult<()> {
        self.core.transfers.retry(&ids);
        Ok(())
    }

    pub fn clear_finished(&self) -> CmdResult<()> {
        self.core.transfers.clear_finished();
        Ok(())
    }

    // MARK: Terminal

    pub async fn terminal_open(&self, cols: u32, rows: u32, dir: Option<String>) -> CmdResult<u32> {
        let site = self.core.require_site()?;
        if site.server_protocol != ServerProtocol::Sftp {
            return Err("The terminal needs an SFTP (SSH) site.".into());
        }
        match self
            .core
            .terminals
            .open(site.clone(), cols, rows, dir)
            .await
        {
            Ok(id) => {
                self.core.log.status(format!(
                    "Terminal opened: {}@{}",
                    effective_user(&site),
                    site.host
                ));
                Ok(id)
            }
            Err(e) => {
                self.core.log.error(format!("Terminal: {e}"));
                Err(e.to_string())
            }
        }
    }

    pub fn terminal_input(&self, id: u32, data: String) -> CmdResult<()> {
        self.core.terminals.input(id, data);
        Ok(())
    }

    pub fn terminal_resize(&self, id: u32, cols: u32, rows: u32) -> CmdResult<()> {
        self.core.terminals.resize(id, cols, rows);
        Ok(())
    }

    pub fn terminal_close(&self, id: u32) -> CmdResult<()> {
        self.core.terminals.close(id);
        Ok(())
    }

    pub fn terminal_ack(&self, id: u32, chars: u64) -> CmdResult<()> {
        self.core.terminals.ack(id, chars);
        Ok(())
    }

    // MARK: Prompts and lifecycle

    pub fn answer_prompt(&self, id: u64, value: Value) -> CmdResult<()> {
        self.core.broker.answer(id, value);
        Ok(())
    }

    /// The main window closed: open questions get their default answer.
    pub fn window_closed(&self) {
        self.core.broker.cancel_all();
    }

    /// Quit: saves the queue, closes every connection and removes the View/Edit copies.
    pub async fn shutdown(&self) {
        let core = &self.core;
        core.broker.cancel_all();
        core.transfers.persist();
        core.transfers.close_idle();
        let session = core.lock().session.take();
        if let Some(s) = session {
            let _ = tokio::time::timeout(Duration::from_secs(2), s.close()).await;
        }
        core.terminals.close_all();
        core.edits.stop_all();
        core.log.flush();
    }
}

/// Writes `bytes` readable only by the user (an overwritten file loses its old, maybe wider, mode).
fn write_private(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.open(file)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    f.write_all(bytes)?;
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::session::RemoteStat;
    use crate::site::{make_site, SiteFields};
    use crate::store::secrets::MemorySecrets;
    use serde_json::json;
    use std::sync::atomic::AtomicBool;
    use tokio::sync::{watch, Notify};

    /// Records events; optionally has no window.
    struct TestUi {
        window: AtomicBool,
        events: Mutex<Vec<(String, Value)>>,
        home: PathBuf,
        shell: Arc<RecordingShell>,
    }

    /// Records what would have been opened or revealed.
    #[derive(Default)]
    struct RecordingShell {
        opened: Mutex<Vec<PathBuf>>,
        revealed: Mutex<Vec<PathBuf>>,
    }
    impl FileShell for RecordingShell {
        fn open(&self, p: &Path) -> Result<(), SessionError> {
            self.opened.lock().unwrap().push(p.to_path_buf());
            Ok(())
        }
        fn reveal(&self, p: &Path) -> Result<(), SessionError> {
            self.revealed.lock().unwrap().push(p.to_path_buf());
            Ok(())
        }
    }

    impl TestUi {
        fn new(home: &Path) -> Arc<Self> {
            Arc::new(Self {
                window: AtomicBool::new(true),
                events: Mutex::default(),
                home: home.to_path_buf(),
                shell: Arc::default(),
            })
        }

        fn of(&self, name: &str) -> Vec<Value> {
            self.events
                .lock()
                .unwrap()
                .iter()
                .filter(|(n, _)| n == name)
                .map(|(_, v)| v.clone())
                .collect()
        }

        fn logs(&self) -> Vec<String> {
            self.of(events::LOG)
                .into_iter()
                .flat_map(|v| v.as_array().cloned().unwrap_or_default())
                .map(|l| l["text"].as_str().unwrap_or_default().to_owned())
                .collect()
        }
    }

    #[async_trait]
    impl Ui for TestUi {
        fn emit(&self, event: &str, payload: Value) {
            self.events.lock().unwrap().push((event.into(), payload));
        }
        fn has_window(&self) -> bool {
            self.window.load(Ordering::SeqCst)
        }
        fn home_dir(&self) -> PathBuf {
            self.home.clone()
        }
        async fn open_file(
            &self,
            _: &str,
            _: &Path,
            _: Option<(&str, &[&str])>,
        ) -> Option<PathBuf> {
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
            self.shell.clone()
        }
    }

    type Downloads = Arc<Mutex<Vec<(String, PathBuf)>>>;

    struct FakeSession {
        site: Site,
        closed: watch::Sender<bool>,
        downloads: Downloads,
    }

    #[async_trait]
    impl RemoteSession for FakeSession {
        fn site(&self) -> &Site {
            &self.site
        }
        fn secure(&self) -> bool {
            true
        }
        fn is_closed(&self) -> bool {
            *self.closed.borrow()
        }
        async fn close(&self) {
            self.closed.send_replace(true);
        }
        async fn pwd(&self) -> Result<String, SessionError> {
            Ok("/home".into())
        }
        async fn list(&self, _: &str) -> Result<Vec<FileEntry>, SessionError> {
            Ok(Vec::new())
        }
        async fn stat(&self, _: &str) -> Result<Option<RemoteStat>, SessionError> {
            Ok(None)
        }
        async fn mkdir(&self, _: &str) -> Result<(), SessionError> {
            Ok(())
        }
        async fn rename(&self, _: &str, _: &str) -> Result<(), SessionError> {
            Ok(())
        }
        async fn delete_file(&self, _: &str) -> Result<(), SessionError> {
            Ok(())
        }
        async fn remove_directory(&self, _: &str) -> Result<(), SessionError> {
            Ok(())
        }
        async fn chmod(&self, _: &str, _: u32) -> Result<(), SessionError> {
            Ok(())
        }
        async fn raw_command(&self, _: &str) -> Result<String, SessionError> {
            Err(SessionError::Permanent("500 no".into()))
        }
        /// Writes the file; a remote path with "fail" fails, one with "vanish" removes the
        /// target's folder (so it can no longer be watched).
        async fn download(
            &self,
            remote: &str,
            local: &Path,
            _: u64,
            cancel: CancellationToken,
            _: &(dyn Fn(u64) + Send + Sync),
        ) -> Result<(), SessionError> {
            self.downloads
                .lock()
                .unwrap()
                .push((remote.to_owned(), local.to_path_buf()));
            if remote.contains("fail") {
                return Err(SessionError::Permanent("550 No such file".into()));
            }
            if remote.contains("hang") {
                cancel.cancelled().await;
                return Err(SessionError::cancelled());
            }
            std::fs::write(local, "content")?;
            if remote.contains("vanish") {
                std::fs::remove_dir_all(local.parent().unwrap())?;
            }
            Ok(())
        }
        async fn upload(
            &self,
            _: &Path,
            _: &str,
            _: u64,
            _: CancellationToken,
            _: &(dyn Fn(u64) + Send + Sync),
        ) -> Result<(), SessionError> {
            Ok(())
        }
    }

    /// Connects at once, except to hosts named "slow", which wait for `release`.
    #[derive(Default)]
    struct FakeConnector {
        hosts: Mutex<Vec<String>>,
        passwords: Mutex<Vec<String>>,
        sessions: Mutex<Vec<Arc<FakeSession>>>,
        downloads: Downloads,
        release: Notify,
    }

    #[async_trait]
    impl Connector for FakeConnector {
        async fn connect(&self, ctx: SessionContext) -> Result<Connected, SessionError> {
            self.hosts.lock().unwrap().push(ctx.site.host.clone());
            self.passwords.lock().unwrap().push(ctx.password.clone());
            if ctx.site.host == "asks" {
                // Like the SSH engine, whose own task asks: dropping the connect does not end it.
                let prompter = ctx.prompter.clone();
                let answer = tokio::spawn(async move {
                    prompter
                        .ask(PromptRequest::Password {
                            title: "t".into(),
                            message: "m".into(),
                        })
                        .await
                });
                let _ = answer.await;
            }
            if ctx.site.host == "slow" {
                self.release.notified().await;
            }
            let (tx, mut rx) = watch::channel(false);
            let s = Arc::new(FakeSession {
                site: ctx.site,
                closed: tx,
                downloads: self.downloads.clone(),
            });
            self.sessions.lock().unwrap().push(s.clone());
            Ok(Connected {
                session: s,
                closed: Box::pin(async move {
                    let _ = rx.wait_for(|c| *c).await;
                }),
            })
        }
    }

    struct Setup {
        c: Controller,
        ui: Arc<TestUi>,
        net: Arc<FakeConnector>,
        _dir: tempfile::TempDir,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let ui = TestUi::new(dir.path());
        let net = Arc::new(FakeConnector::default());
        let c = Controller::new(
            dir.path(),
            Box::new(MemorySecrets::new(true)),
            ui.clone(),
            net.clone(),
        );
        Setup {
            c,
            ui,
            net,
            _dir: dir,
        }
    }

    fn site(host: &str, logon: LogonType) -> Site {
        make_site(SiteFields {
            name: Some(host.into()),
            host: Some(host.into()),
            user: Some("demo".into()),
            logon_type: Some(logon),
            ..Default::default()
        })
    }

    async fn save(c: &Controller, sites: &[&Site], passwords: &[(&Site, &str)]) {
        c.save_sites(SitesUpdate {
            sites: sites.iter().map(|s| (*s).clone()).collect(),
            passwords: passwords
                .iter()
                .map(|(s, p)| (s.id.clone(), Some(p.to_string())))
                .collect(),
        })
        .await
        .unwrap();
    }

    async fn until(what: &str, mut ok: impl FnMut() -> bool) {
        for _ in 0..500 {
            if ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("timed out waiting for {what}");
    }

    #[tokio::test]
    async fn a_superseded_connect_drops_its_result() {
        let t = setup();
        let a = site("first.test", LogonType::AskForPassword);
        let b = site("second.test", LogonType::Normal);
        save(&t.c, &[&a, &b], &[(&b, "pw-b")]).await;

        let c = t.c.clone();
        let id = a.id.clone();
        let first = tokio::spawn(async move { c.connect(id).await });
        until("the password question", || {
            !t.ui.of(events::PROMPT).is_empty()
        })
        .await;

        let second = t.c.connect(b.id.clone()).await.unwrap();
        assert_eq!(second.connection.site.as_ref().unwrap().id, b.id);

        // The first connect gets its password only now; it must leave the newer connection alone.
        let prompt_id = t.ui.of(events::PROMPT)[0]["id"].as_u64().unwrap();
        t.c.answer_prompt(prompt_id, json!("pw-a")).unwrap();
        assert_eq!(first.await.unwrap().unwrap_err(), "Connection cancelled.");
        assert_eq!(*t.net.hosts.lock().unwrap(), ["second.test"]);
        let info = t.c.core.connection_info();
        assert_eq!(info.state, ConnectionState::Connected);
        assert_eq!(info.site.unwrap().id, b.id);
        let last = t.ui.of(events::CONNECTION).pop().unwrap();
        assert_eq!(last["site"]["id"], json!(b.id));
        assert_eq!(last["state"], json!("connected"));
        // The cancelled attempt's prompt password was not cached.
        assert!(!t.c.core.lock().passwords.contains_key(&a.id));
    }

    /// A question of a connect that was given up must not stay on screen, nor block the next site's.
    #[tokio::test]
    async fn leaving_a_connect_takes_its_question_away() {
        // Asked by the controller (password) and by the engine's own task (host key, certificate).
        for s in [
            site("first.test", LogonType::AskForPassword),
            site("asks", LogonType::KeyFile),
        ] {
            let t = setup();
            save(&t.c, &[&s], &[]).await;
            let (c, id) = (t.c.clone(), s.id.clone());
            let connecting = tokio::spawn(async move { c.connect(id).await });
            until("the question", || !t.ui.of(events::PROMPT).is_empty()).await;
            t.c.disconnect().unwrap();
            let given_up = tokio::time::timeout(Duration::from_secs(5), connecting).await;
            assert_eq!(
                given_up.expect("the connect ends").unwrap().unwrap_err(),
                "Connection cancelled."
            );
            until("the question to go", || {
                t.ui.of("event:prompt-dismiss") == [t.ui.of(events::PROMPT)[0]["id"].clone()]
            })
            .await;
        }
    }

    /// `ftp://` (TLS if available) and `ftpes://` (TLS required) to one server are two sites: the queue
    /// of the second must not fall back to the first one's weaker setting.
    #[tokio::test]
    async fn quickconnect_keeps_sites_with_different_encryption_apart() {
        let t = setup();
        let mut ids = Vec::new();
        for address in ["ftpes://h.test", "ftp://h.test", "ftpes://h.test"] {
            let r =
                t.c.quick_connect(address.into(), "u".into(), "p".into(), String::new())
                    .await
                    .unwrap();
            ids.push(r.connection.site.unwrap().id);
        }
        assert_ne!(ids[0], ids[1]);
        assert_eq!(ids[0], ids[2]);
        assert_eq!(
            t.c.core.find_site(&ids[0]).unwrap().encryption,
            crate::types::FtpEncryption::RequireExplicit
        );
    }

    #[tokio::test]
    async fn a_connect_in_progress_is_cancelled_by_a_newer_one() {
        let t = setup();
        let slow = site("slow", LogonType::Normal);
        let fast = site("fast.test", LogonType::Normal);
        save(&t.c, &[&slow, &fast], &[(&slow, "a"), (&fast, "b")]).await;
        let c = t.c.clone();
        let id = slow.id.clone();
        let first = tokio::spawn(async move { c.connect(id).await });
        until("the slow connect", || {
            t.net.hosts.lock().unwrap().len() == 1
        })
        .await;
        t.c.connect(fast.id.clone()).await.unwrap();
        assert_eq!(first.await.unwrap().unwrap_err(), "Connection cancelled.");
        assert_eq!(t.c.core.connection_info().site.unwrap().host, "fast.test");
        // A disconnect during a connect cancels it too.
        let c = t.c.clone();
        let id = slow.id.clone();
        let third = tokio::spawn(async move { c.connect(id).await });
        until("the second slow connect", || {
            t.net.hosts.lock().unwrap().len() == 3
        })
        .await;
        t.c.disconnect().unwrap();
        assert_eq!(third.await.unwrap().unwrap_err(), "Connection cancelled.");
        assert_eq!(
            t.c.core.connection_info().state,
            ConnectionState::Disconnected
        );
        // The fast session was closed by the connect that replaced it.
        until("the old session to close", || {
            t.net.sessions.lock().unwrap()[0].is_closed()
        })
        .await;
    }

    #[tokio::test]
    async fn quick_connect_reports_input_errors_like_electron() {
        let t = setup();
        let err = |h: &str, p: &str| {
            let c = t.c.clone();
            let (h, p) = (h.to_owned(), p.to_owned());
            async move {
                c.quick_connect(h, String::new(), String::new(), p)
                    .await
                    .unwrap_err()
            }
        };
        assert_eq!(err("  ", "").await, "You have to enter a hostname.");
        assert_eq!(
            err("gopher://host.test", "").await,
            "Invalid protocol specified. Valid protocols are: ftp://, ftps://, ftpes://, sftp://"
        );
        assert_eq!(err("host.test", "70000").await, "Invalid port given.");
        assert!(t.net.hosts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn quick_connect_reuses_the_site_of_the_same_address() {
        let t = setup();
        let one =
            t.c.quick_connect(
                "sftp://demo@host.test".into(),
                String::new(),
                "pw".into(),
                String::new(),
            )
            .await
            .unwrap();
        let two =
            t.c.quick_connect(
                "sftp://demo@host.test".into(),
                String::new(),
                "pw".into(),
                String::new(),
            )
            .await
            .unwrap();
        assert_eq!(
            one.connection.site.unwrap().id,
            two.connection.site.unwrap().id
        );
        assert_eq!(*t.net.passwords.lock().unwrap(), ["pw", "pw"]);
        until("the log", || {
            t.ui.logs()
                .iter()
                .any(|l| l == "Connecting to host.test:22...")
        })
        .await;
    }

    #[tokio::test]
    async fn remote_commands_need_a_connection() {
        let t = setup();
        assert_eq!(
            t.c.list_remote("/".into()).await.unwrap_err(),
            "Not connected."
        );
        assert_eq!(
            t.c.download(Vec::new(), "/".into(), "/tmp".into())
                .await
                .unwrap_err(),
            "Not connected."
        );
        assert_eq!(
            t.c.reconnect().await.unwrap_err(),
            "There is no previous connection."
        );
        assert_eq!(
            t.c.connect("nope".into()).await.unwrap_err(),
            "Site not found."
        );
        assert_eq!(
            t.c.terminal_open(80, 24, None).await.unwrap_err(),
            "Not connected."
        );
    }

    #[tokio::test]
    async fn a_server_side_close_is_reported_and_errors_are_logged() {
        let t = setup();
        let s = site("host.test", LogonType::Normal);
        save(&t.c, &[&s], &[(&s, "pw")]).await;
        let result = t.c.connect(s.id.clone()).await.unwrap();
        assert_eq!(result.remote.unwrap().path, "/home");
        assert_eq!(
            t.c.raw_command("SITE X".into()).await.unwrap_err(),
            "500 no"
        );
        t.net.sessions.lock().unwrap()[0].closed.send_replace(true);
        until("the close report", || {
            t.ui.logs()
                .iter()
                .any(|l| l == "Connection closed by server")
        })
        .await;
        until("the log", || t.ui.logs().iter().any(|l| l == "500 no")).await;
        let last = t.ui.of(events::CONNECTION).pop().unwrap();
        assert_eq!(last["state"], json!("disconnected"));
        // An own disconnect is not reported as a server close.
        t.c.reconnect().await.unwrap();
        t.c.disconnect().unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let closes =
            t.ui.logs()
                .iter()
                .filter(|l| *l == "Connection closed by server")
                .count();
        assert_eq!(closes, 1);
    }

    #[tokio::test]
    async fn without_a_window_prompts_get_their_default_answer() {
        let t = setup();
        t.ui.window.store(false, Ordering::SeqCst);
        let s = site("host.test", LogonType::AskForPassword);
        save(&t.c, &[&s], &[]).await;
        assert_eq!(
            t.c.connect(s.id.clone()).await.unwrap_err(),
            "Connection cancelled."
        );
        assert!(t.ui.of(events::PROMPT).is_empty());
        assert!(t.net.hosts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn closing_the_window_answers_open_prompts() {
        let t = setup();
        let s = site("host.test", LogonType::AskForPassword);
        save(&t.c, &[&s], &[]).await;
        let c = t.c.clone();
        let id = s.id.clone();
        let task = tokio::spawn(async move { c.connect(id).await });
        until("the prompt", || !t.ui.of(events::PROMPT).is_empty()).await;
        t.c.window_closed();
        assert_eq!(task.await.unwrap().unwrap_err(), "Connection cancelled.");
    }

    #[tokio::test]
    async fn exports_and_imports_sites_with_passwords() {
        let t = setup();
        let s = site("host.test", LogonType::Normal);
        save(&t.c, &[&s], &[(&s, "secret")]).await;
        let file = t._dir.path().join("out.remotessh");
        std::fs::write(&file, "old").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        t.c.export_file(file.clone(), true).await.unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"secret\""));

        let seen = t.c.inspect_file(file.clone()).await.unwrap();
        assert_eq!(
            to_value(seen),
            json!({"file": "out.remotessh", "sites": 1, "passwords": true})
        );
        assert_eq!(
            t.c.get_sites().await.unwrap().sites.len(),
            1,
            "only looked at"
        );
        let bad = t._dir.path().join("bad.remotessh");
        std::fs::write(&bad, "{}").unwrap();
        assert_eq!(
            t.c.inspect_file(bad).await.unwrap_err(),
            "bad.remotessh: This file is not a RemoteSSH site export."
        );

        let state = t.c.import_file(file).await.unwrap();
        assert_eq!(state.sites.len(), 2);
        assert_eq!(state.with_password.len(), 2);
        assert_ne!(state.sites[0].id, state.sites[1].id);
        until("the log", || {
            t.ui.logs().iter().any(|l| l == "Imported 1 site.")
        })
        .await;
        assert_eq!(
            t.c.export_sites().await,
            Ok(()),
            "a closed dialog exports nothing"
        );
    }

    #[tokio::test]
    async fn exporting_nothing_is_refused() {
        let t = setup();
        assert_eq!(
            t.c.export_sites().await.unwrap_err(),
            "There are no sites to export."
        );
    }

    fn file(name: &str) -> FileEntry {
        FileEntry {
            name: name.into(),
            is_directory: false,
            is_link: false,
            size: Some(7),
            modified: None,
            permissions: String::new(),
            owner: String::new(),
            group: String::new(),
        }
    }

    async fn connected() -> Setup {
        let t = setup();
        let s = site("host.test", LogonType::Normal);
        save(&t.c, &[&s], &[(&s, "pw")]).await;
        t.c.connect(s.id.clone()).await.unwrap();
        t
    }

    #[tokio::test]
    async fn view_edit_reveals_programs_and_opens_documents() {
        let t = connected().await;
        let platform = Platform::current();
        for name in [
            "notes.txt",
            "run.sh",
            "launcher.desktop",
            "setup.exe",
            "tool.bat",
        ] {
            t.c.view_edit("/srv".into(), file(name)).await.unwrap();
            let (remote, local) = t.net.downloads.lock().unwrap().last().unwrap().clone();
            assert_eq!(remote, format!("/srv/{name}"));
            assert_eq!(local.file_name().unwrap(), name);
            assert!(local
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("remotessh-edit-"));
            let opened = t.ui.shell.opened.lock().unwrap().contains(&local);
            let revealed = t.ui.shell.revealed.lock().unwrap().contains(&local);
            if opens_as_program(name, platform) {
                assert!(revealed && !opened, "{name} must only be revealed");
            } else {
                assert!(opened && !revealed, "{name} must be opened");
            }
        }
        // The platform's own program types are covered (.desktop on Unix, .exe/.bat on Windows).
        assert!(["launcher.desktop", "setup.exe", "tool.bat"]
            .iter()
            .any(|n| opens_as_program(n, platform)));
        until("the log", || {
            t.ui.logs()
                .iter()
                .any(|l| l.contains("would run as a program"))
        })
        .await;
        let (files, dirs) = t.c.core.edits.counts();
        assert_eq!((files, dirs), (5, 5));
        t.c.core.edits.stop_all();
    }

    #[tokio::test]
    async fn view_edit_refuses_names_that_would_leave_the_temp_folder() {
        let t = connected().await;
        for name in ["../x", "a/b", ".."] {
            assert_eq!(
                t.c.view_edit("/srv".into(), file(name)).await.unwrap_err(),
                format!("\"{name}\" is not a valid local file name.")
            );
        }
        assert!(t.net.downloads.lock().unwrap().is_empty());
        assert_eq!(t.c.core.edits.counts(), (0, 0));
    }

    #[tokio::test]
    async fn view_edit_cleans_up_when_the_download_or_the_watch_fails() {
        let t = connected().await;
        assert_eq!(
            t.c.view_edit("/srv".into(), file("fail.txt"))
                .await
                .unwrap_err(),
            "550 No such file"
        );
        let (_, local) = t.net.downloads.lock().unwrap()[0].clone();
        assert!(!local.parent().unwrap().exists());
        assert_eq!(t.c.core.edits.counts(), (0, 0));

        // The folder disappears before it can be watched: the error is returned and the folder forgotten.
        assert!(t
            .c
            .view_edit("/srv".into(), file("vanish.txt"))
            .await
            .is_err());
        assert_eq!(t.c.core.edits.counts(), (0, 0));
        assert!(t.ui.shell.opened.lock().unwrap().is_empty());
    }

    /// The download runs in the queue on its own connection, so browsing goes on and it can be stopped;
    /// it works while the queue is paused, and leaves no row and nothing in the saved queue.
    #[tokio::test]
    async fn view_edit_downloads_beside_the_browse_connection() {
        let t = connected().await;
        t.c.core.transfers.set_processing(false);
        t.c.view_edit("/srv".into(), file("a.txt")).await.unwrap();
        assert_eq!(t.net.sessions.lock().unwrap().len(), 2);
        assert!(t.c.core.transfers.all().is_empty());

        let c = t.c.clone();
        let opening = tokio::spawn(async move { c.view_edit("/srv".into(), file("hang")).await });
        until("the row in the queue", || {
            t.c.core.transfers.all().len() == 1 && t.net.downloads.lock().unwrap().len() == 2
        })
        .await;
        t.c.core.transfers.persist();
        let saved = std::fs::read_to_string(t._dir.path().join("queue.json")).unwrap();
        assert!(!saved.contains("hang"), "{saved}");
        t.c.core.transfers.stop_all();
        let stopped = tokio::time::timeout(Duration::from_secs(5), opening).await;
        assert!(stopped.expect("the download stops").unwrap().is_err());
        assert!(t.c.core.transfers.all().is_empty());
        t.c.core.edits.stop_all();
    }

    #[tokio::test]
    async fn view_edit_needs_a_connection() {
        let t = setup();
        assert_eq!(
            t.c.view_edit("/srv".into(), file("a.txt"))
                .await
                .unwrap_err(),
            "Not connected."
        );
    }
}
