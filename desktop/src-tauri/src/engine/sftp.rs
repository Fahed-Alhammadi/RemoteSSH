//! SFTP over russh: password, keyboard-interactive or key-file login (OpenSSH and PuTTY keys),
//! host-key verification against `KnownHostsStore`, and the file operations of `RemoteSession`.
//!
//! Behaviour follows Electron's `sftpSession.ts` (ssh2):
//! - The connect timeout is our own timer, paused while a host-key or login question is open
//!   and restarted in full after each answer.
//! - Keyboard-interactive: the saved password answers one hidden prompt that is exactly a
//!   password prompt (`is_password_prompt`); every other prompt goes to the user.
//! - Algorithms: exactly ssh2 1.17's defaults (`SSH2_DEFAULT_*`), nothing weaker.
//! - Downloads and uploads without resume or bandwidth limit keep 64 requests of 64 KiB in
//!   flight (like fastGet/fastPut); otherwise one request at a time from `offset`.

use super::ppk;
use super::session::{
    ask_password, ask_text, ask_trust, extend_capped, CancellationToken, RemoteSession, RemoteStat,
    Result, SessionContext, SessionError, Throttle, MAX_LIST_ENTRIES,
};
use crate::site::{effective_port, effective_user};
use crate::store::known_hosts::{describe_host_key, HostKeyStatus};
use crate::types::{FileEntry, LogKind, LogonType, PromptRequest, Site, TrustAnswer};
use crate::util::{permissions, remote_path};
use async_trait::async_trait;
use futures_util::stream::{FuturesOrdered, FuturesUnordered, StreamExt};
use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse};
use russh::keys::ssh_encoding::Encode;
use russh::keys::{decode_secret_key, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{MethodKind, MethodSet};
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::RawSftpSession;
use russh_sftp::protocol::{FileAttributes, OpenFlags, SftpHandle, StatusCode};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufWriter};
use tokio::sync::watch;
use tokio::time::Instant;

/// ssh2 1.17.0 defaults, copied from `node_modules/ssh2/lib/protocol/constants.js`
/// (`DEFAULT_KEX`, `DEFAULT_SERVER_HOST_KEY`, `DEFAULT_CIPHER`, `DEFAULT_MAC`,
/// `DEFAULT_COMPRESSION`) as they resolve in Electron's Node (curve25519 and Ed25519 supported,
/// no native binding, so chacha20-poly1305 is last). Nothing outside these lists is offered.
pub const SSH2_DEFAULT_KEX: &[&str] = &[
    "curve25519-sha256",
    "curve25519-sha256@libssh.org",
    "ecdh-sha2-nistp256",
    "ecdh-sha2-nistp384",
    "ecdh-sha2-nistp521",
    "diffie-hellman-group-exchange-sha256",
    "diffie-hellman-group14-sha256",
    "diffie-hellman-group15-sha512",
    "diffie-hellman-group16-sha512",
    "diffie-hellman-group17-sha512",
    "diffie-hellman-group18-sha512",
];
pub const SSH2_DEFAULT_SERVER_HOST_KEY: &[&str] = &[
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "rsa-sha2-512",
    "rsa-sha2-256",
    "ssh-rsa",
];
pub const SSH2_DEFAULT_CIPHER: &[&str] = &[
    "aes128-gcm@openssh.com",
    "aes256-gcm@openssh.com",
    "aes128-ctr",
    "aes192-ctr",
    "aes256-ctr",
    "chacha20-poly1305@openssh.com",
];
pub const SSH2_DEFAULT_MAC: &[&str] = &[
    "hmac-sha2-256-etm@openssh.com",
    "hmac-sha2-512-etm@openssh.com",
    "hmac-sha1-etm@openssh.com",
    "hmac-sha2-256",
    "hmac-sha2-512",
    "hmac-sha1",
];
pub const SSH2_DEFAULT_COMPRESSION: &[&str] = &["none", "zlib@openssh.com", "zlib"];

/// Protocol extensions announced in the key exchange list (ssh2 sends both too): RFC 8308
/// extension negotiation and OpenSSH strict key exchange (the Terrapin fix).
const KEX_EXTENSIONS: &[russh::kex::Name] = &[
    russh::kex::EXTENSION_SUPPORT_AS_CLIENT,
    russh::kex::EXTENSION_OPENSSH_STRICT_KEX_AS_CLIENT,
];

/// The ssh2 lists as russh names, in the same order. A name russh does not know is left out
/// (the unit test `every_ssh2_default_is_supported` checks there is none).
pub fn preferred_algorithms() -> russh::Preferred {
    fn names<T>(list: &[&'static str], parse: impl Fn(&'static str) -> Option<T>) -> Vec<T> {
        list.iter().filter_map(|n| parse(n)).collect()
    }
    let mut kex = names(SSH2_DEFAULT_KEX, |n| russh::kex::Name::try_from(n).ok());
    kex.extend_from_slice(KEX_EXTENSIONS);
    russh::Preferred {
        kex: Cow::Owned(kex),
        key: Cow::Owned(names(SSH2_DEFAULT_SERVER_HOST_KEY, |n| n.parse().ok())),
        host_key_certificates: Cow::Borrowed(&[]),
        cipher: Cow::Owned(names(SSH2_DEFAULT_CIPHER, |n| {
            russh::cipher::Name::try_from(n).ok()
        })),
        mac: Cow::Owned(names(SSH2_DEFAULT_MAC, |n| {
            russh::mac::Name::try_from(n).ok()
        })),
        compression: Cow::Owned(names(SSH2_DEFAULT_COMPRESSION, |n| {
            russh::compression::Name::try_from(n).ok()
        })),
    }
}

/// A keyboard-interactive prompt that asks for the account password ("Password:",
/// "user@host's password:"), not a one-time password or verification code; only those get the
/// saved password. Same rule as Electron's `/^\s*(?:\S+'s\s+)?password\s*:?\s*$/i`.
pub fn is_password_prompt(prompt: &str) -> bool {
    let text = prompt.trim().to_lowercase();
    let rest = match text.split_once(char::is_whitespace) {
        // "user@host's password:": one word ending in 's, then whitespace.
        Some((owner, rest)) if owner.len() > 2 && owner.ends_with("'s") => rest.trim_start(),
        _ => text.as_str(),
    };
    match rest.strip_prefix("password") {
        Some(tail) => {
            let tail = tail.trim_start();
            tail.is_empty() || tail == ":"
        }
        None => false,
    }
}

/// An interactive shell channel (Task 10 drives it: data, resize, exit status).
pub type ShellChannel = russh::Channel<client::Msg>;

/// 64 KiB per request; 64 in flight on the fast path.
const CHUNK: u32 = 64 * 1024;
const FAST_WINDOW: usize = 64;
/// An upload that resumes writes this much of the end of the partial file again. A server may write the
/// blocks it was sent out of order, so an upload that was cut off can leave gaps there; `write_from` never
/// writes further than this past the oldest block the server has not confirmed.
const RESUME_OVERLAP: u64 = FAST_WINDOW as u64 * CHUNK as u64;
/// SFTP requests have their own reply timeout, so a stalled server cannot hold a call forever.
const REQUEST_TIMEOUT_SECS: u64 = 60;
const KEEPALIVE: Duration = Duration::from_secs(30);

const S_IFMT: u32 = 0o170000;
const S_IFDIR: u32 = 0o040000;
const S_IFLNK: u32 = 0o120000;

// ---------------------------------------------------------------------------------------------
// The connect timer: paused while any question is open.

#[derive(Clone, Copy)]
struct TimerState {
    open_prompts: usize,
    deadline: Option<Instant>,
}

#[derive(Clone)]
struct ConnectTimer {
    timeout: Duration,
    state: Arc<watch::Sender<TimerState>>,
}

/// Re-arms the timer (in full) when the last open question is answered.
struct PromptOpen(ConnectTimer);

impl Drop for PromptOpen {
    fn drop(&mut self) {
        let timeout = self.0.timeout;
        self.0.state.send_modify(|s| {
            s.open_prompts -= 1;
            if s.open_prompts == 0 {
                s.deadline = Some(Instant::now() + timeout);
            }
        });
    }
}

impl ConnectTimer {
    fn start(timeout: Duration) -> Self {
        let (state, _) = watch::channel(TimerState {
            open_prompts: 0,
            deadline: Some(Instant::now() + timeout),
        });
        Self {
            timeout,
            state: Arc::new(state),
        }
    }

    fn pause(&self) -> PromptOpen {
        self.state.send_modify(|s| {
            s.open_prompts += 1;
            s.deadline = None;
        });
        PromptOpen(self.clone())
    }

    /// Resolves when the deadline passes with no question open; never for a zero timeout.
    async fn expired(&self) {
        if self.timeout.is_zero() {
            return std::future::pending().await;
        }
        let mut rx = self.state.subscribe();
        loop {
            let state = *rx.borrow_and_update();
            match state.deadline {
                Some(deadline) if state.open_prompts == 0 => {
                    tokio::select! {
                        _ = tokio::time::sleep_until(deadline) => return,
                        _ = rx.changed() => {}
                    }
                }
                _ => {
                    if rx.changed().await.is_err() {
                        return std::future::pending().await;
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// russh client handler: host key check and close notification.

#[derive(Debug)]
enum HandlerError {
    Ssh(russh::Error),
    HostKeyRejected,
}

impl From<russh::Error> for HandlerError {
    fn from(e: russh::Error) -> Self {
        Self::Ssh(e)
    }
}

struct Handler {
    ctx: SessionContext,
    timer: ConnectTimer,
    closed: Arc<watch::Sender<bool>>,
}

impl Drop for Handler {
    /// The handler lives as long as russh's session task: dropping it means the connection
    /// is gone, whatever the reason (server closed it, network error, `close()`).
    fn drop(&mut self) {
        self.closed.send_replace(true);
    }
}

impl client::Handler for Handler {
    type Error = HandlerError;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        // Certificates are never requested (`host_key_certificates` is empty).
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return Ok(false);
        };
        let blob = key
            .key_data()
            .encode_vec()
            .map_err(|e| russh::Error::from(russh::keys::Error::from(e)))?;
        let site = &self.ctx.site;
        let port = effective_port(site);
        let status = self.ctx.host_keys.check(&site.host, port, &blob);
        if status == HostKeyStatus::Trusted {
            return Ok(true);
        }
        let info = describe_host_key(&blob);
        let answer = {
            let _open = self.timer.pause();
            ask_trust(
                &*self.ctx.prompter,
                PromptRequest::HostKey {
                    host: site.host.clone(),
                    port,
                    key_type: info.key_type.clone(),
                    fingerprint: info.fingerprint.clone(),
                    changed: status == HostKeyStatus::Changed,
                },
            )
            .await
        };
        match answer {
            TrustAnswer::Reject => {
                (self.ctx.log)(
                    LogKind::Error,
                    format!("Host key {} rejected", info.fingerprint),
                );
                Err(HandlerError::HostKeyRejected)
            }
            TrustAnswer::Always => {
                if let Err(e) = self.ctx.host_keys.trust(&site.host, port, &blob) {
                    (self.ctx.log)(LogKind::Error, format!("Could not save the host key: {e}"));
                }
                Ok(true)
            }
            TrustAnswer::Once => Ok(true),
        }
    }
}

// ---------------------------------------------------------------------------------------------

pub struct SftpSession {
    ctx: SessionContext,
    handle: client::Handle<Handler>,
    sftp: Arc<RawSftpSession>,
    read_chunk: u32,
    write_chunk: u32,
    closing: AtomicBool,
    closed: watch::Receiver<bool>,
}

fn rejected_host_key() -> SessionError {
    SessionError::Cancelled("The server's host key was rejected.".into())
}

fn ssh_error(e: russh::Error) -> SessionError {
    match e {
        russh::Error::IO(io) => io.into(),
        other => SessionError::Transient(other.to_string()),
    }
}

fn handler_error(e: HandlerError) -> SessionError {
    match e {
        HandlerError::HostKeyRejected => rejected_host_key(),
        HandlerError::Ssh(e) => ssh_error(e),
    }
}

/// SFTP status replies keep their code (2, 3, 4, 5, 8 are permanent); everything else is a
/// connection problem.
fn sftp_error(e: SftpError) -> SessionError {
    match e {
        SftpError::Status(status) => {
            let message = if status.error_message.is_empty() {
                status.status_code.to_string()
            } else {
                status.error_message
            };
            SessionError::from_sftp_status(status.status_code as u32, message)
        }
        other => SessionError::Transient(other.to_string()),
    }
}

fn is_status(e: &SftpError, code: StatusCode) -> bool {
    matches!(e, SftpError::Status(s) if s.status_code == code)
}

/// `~` and `~/…` (or `~\…`) are relative to the home folder.
fn expand_home(path: &str, home: Option<PathBuf>) -> PathBuf {
    match (path, home) {
        ("~", Some(home)) => home,
        (p, Some(home)) if p.starts_with("~/") || p.starts_with("~\\") => home.join(&p[2..]),
        (p, _) => PathBuf::from(p),
    }
}

impl SftpSession {
    /// Connects, verifies the host key, logs in and opens the SFTP subsystem.
    pub async fn connect(ctx: SessionContext) -> Result<Arc<SftpSession>> {
        // The key (and its passphrase) is read before connecting, as Electron does, so the
        // passphrase question never runs against the connect timeout.
        let key = if ctx.site.logon_type == LogonType::KeyFile {
            Some(load_key(&ctx).await?)
        } else {
            None
        };
        let timer = ConnectTimer::start(ctx.options.connect_timeout);
        let session = tokio::select! {
            result = Self::establish(ctx.clone(), key, timer.clone()) => result?,
            _ = timer.expired() => {
                return Err(SessionError::Transient("Timed out while connecting.".into()));
            }
        };
        (ctx.log)(LogKind::Status, format!("Connected to {}", ctx.site.host));
        Ok(Arc::new(session))
    }

    async fn establish(
        ctx: SessionContext,
        key: Option<PrivateKey>,
        timer: ConnectTimer,
    ) -> Result<SftpSession> {
        let site = &ctx.site;
        let mut config = client::Config::default();
        config.preferred = preferred_algorithms();
        config.keepalive_interval = ctx.options.keep_alive.then_some(KEEPALIVE);
        config.keepalive_max = 3;
        config.nodelay = true;
        // ssh2 accepts group-exchange primes from 2048 bits (RFC 8270); russh's default
        // minimum is 3072, which would refuse servers ssh2 connected to.
        config.gex = client::GexParams::new(2048, 8192, 8192).unwrap_or_default();
        let config = Arc::new(config);
        let (closed_tx, closed) = watch::channel(false);
        let handler = Handler {
            ctx: ctx.clone(),
            timer: timer.clone(),
            closed: Arc::new(closed_tx),
        };
        let mut handle =
            client::connect(config, (site.host.as_str(), effective_port(site)), handler)
                .await
                .map_err(handler_error)?;
        // Without this, a failure would leave the session task (and the socket) running.
        let result = async {
            authenticate(&mut handle, &ctx, key, &timer).await?;
            open_sftp(&handle).await
        }
        .await;
        let (sftp, read_chunk, write_chunk) = match result {
            Ok(v) => v,
            Err(e) => {
                let _ = handle
                    .disconnect(russh::Disconnect::ByApplication, "", "en")
                    .await;
                return Err(e);
            }
        };
        Ok(SftpSession {
            ctx,
            handle,
            sftp: Arc::new(sftp),
            read_chunk,
            write_chunk,
            closing: AtomicBool::new(false),
            closed,
        })
    }

    /// Resolves once the connection is gone: closed by us, by the server or by a network error.
    /// The controller watches it to report a disconnect, as Electron's `onClose` did.
    pub fn closed(&self) -> impl Future<Output = ()> + Send + 'static {
        let mut rx = self.closed.clone();
        async move {
            let _ = rx.wait_for(|closed| *closed).await;
        }
    }

    /// An interactive login shell on a PTY (xterm-256color), on this connection, within the
    /// connect timeout.
    pub async fn open_shell(&self, cols: u32, rows: u32) -> Result<ShellChannel> {
        let start = async {
            let channel = self.handle.channel_open_session().await?;
            channel
                .request_pty(true, "xterm-256color", cols, rows, 0, 0, &[])
                .await?;
            channel.request_shell(true).await?;
            Ok::<_, russh::Error>(channel)
        };
        // A server that never answers must not hold the terminal forever (zero: no limit).
        let timeout = self.ctx.options.connect_timeout;
        let started = if timeout.is_zero() {
            start.await
        } else {
            tokio::time::timeout(timeout, start).await.map_err(|_| {
                SessionError::Transient("Timed out while starting the shell.".into())
            })?
        };
        started.map_err(|e| SessionError::Transient(format!("Could not start a shell: {e}")))
    }

    fn sftp(&self) -> Result<&RawSftpSession> {
        if self.is_closed() {
            return Err(SessionError::Transient("Not connected.".into()));
        }
        Ok(&self.sftp)
    }

    async fn entry(&self, dir: &str, file: russh_sftp::protocol::File) -> FileEntry {
        let mode = file.attrs.permissions.unwrap_or(0);
        let is_link = mode & S_IFMT == S_IFLNK;
        let mut is_directory = mode & S_IFMT == S_IFDIR;
        if is_link {
            // Follow the link one step so linked folders can be opened; a dangling link is shown
            // as a file. Nothing below it is read.
            if let Ok(target) = self.sftp.stat(remote_path::join(dir, &file.filename)).await {
                is_directory = target.attrs.is_dir();
            }
        }
        let tokens: Vec<&str> = file.longname.split_whitespace().collect();
        let (owner, group) = if tokens.len() > 3 {
            (tokens[2].to_owned(), tokens[3].to_owned())
        } else {
            (
                file.attrs.uid.map(|u| u.to_string()).unwrap_or_default(),
                file.attrs.gid.map(|g| g.to_string()).unwrap_or_default(),
            )
        };
        FileEntry {
            name: file.filename,
            is_directory,
            is_link,
            size: if is_directory { None } else { file.attrs.size },
            modified: file
                .attrs
                .mtime
                .filter(|&t| t > 0)
                .map(|t| i64::from(t) * 1000),
            permissions: if mode != 0 {
                permissions::symbolic(mode)
            } else {
                String::new()
            },
            owner,
            group,
        }
    }

    async fn read_into(
        &self,
        handle: &SftpHandle,
        local: &Path,
        offset: u64,
        cancel: &CancellationToken,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<()> {
        let limit = self.ctx.options.download_limit;
        let window = if offset == 0 && limit == 0 {
            FAST_WINDOW
        } else {
            1
        };
        let file = if offset > 0 {
            let mut f = tokio::fs::OpenOptions::new()
                .write(true)
                .open(local)
                .await?;
            f.seek(std::io::SeekFrom::Start(offset)).await?;
            f
        } else {
            tokio::fs::File::create(local).await?
        };
        let mut out = BufWriter::with_capacity(1 << 20, file);
        let mut throttle = Throttle::new(limit);
        let chunk = self.read_chunk;
        let sftp = &*self.sftp;
        let read = |at: u64| async move { (at, sftp.read(handle, at, chunk).await) };
        let mut in_flight = FuturesOrdered::new();
        let (mut next, mut done, mut eof) = (offset, offset, false);
        loop {
            while !eof && in_flight.len() < window {
                in_flight.push_back(read(next));
                next += u64::from(chunk);
            }
            let item = tokio::select! {
                _ = cancel.cancelled() => return Err(SessionError::cancelled()),
                item = in_flight.next() => item,
            };
            let Some((at, reply)) = item else { break };
            match reply {
                Ok(data) if !data.data.is_empty() => {
                    debug_assert_eq!(at, done);
                    out.write_all(&data.data).await?;
                    let n = data.data.len();
                    done += n as u64;
                    progress(done);
                    pace(&mut throttle, n, cancel).await?;
                    if n < chunk as usize {
                        // A short read: the requests after it start at the wrong offset.
                        in_flight = FuturesOrdered::new();
                        next = done;
                    }
                }
                Ok(_) => eof = true,
                Err(e) if is_status(&e, StatusCode::Eof) => eof = true,
                Err(e) => return Err(sftp_error(e)),
            }
            if eof {
                in_flight = FuturesOrdered::new();
            }
        }
        out.flush().await?;
        Ok(())
    }

    async fn write_from(
        &self,
        handle: &SftpHandle,
        source: &mut tokio::fs::File,
        offset: u64,
        cancel: &CancellationToken,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<()> {
        let limit = self.ctx.options.upload_limit;
        let window = if offset == 0 && limit == 0 {
            FAST_WINDOW
        } else {
            1
        };
        let mut throttle = Throttle::new(limit);
        let sftp = &*self.sftp;
        let write = |at: u64, data: Vec<u8>| async move {
            let n = data.len() as u64;
            sftp.write(handle, at, data).await.map(|_| (at, n))
        };
        let mut in_flight = FuturesUnordered::new();
        // Where the blocks in flight start: the lowest is the end of what is surely written.
        let mut open = BTreeSet::new();
        let (mut next, mut done, mut eof) = (offset, offset, false);
        loop {
            while !eof
                && in_flight.len() < window
                && next + u64::from(self.write_chunk)
                    <= open.first().copied().unwrap_or(next) + RESUME_OVERLAP
            {
                let data = read_chunk(source, self.write_chunk as usize).await?;
                if data.is_empty() {
                    eof = true;
                    break;
                }
                let n = data.len();
                in_flight.push(write(next, data));
                open.insert(next);
                next += n as u64;
                pace(&mut throttle, n, cancel).await?;
            }
            let acked = tokio::select! {
                _ = cancel.cancelled() => return Err(SessionError::cancelled()),
                acked = in_flight.next() => acked,
            };
            match acked {
                Some(Ok((at, n))) => {
                    open.remove(&at);
                    done += n;
                    progress(done);
                }
                Some(Err(e)) => return Err(sftp_error(e)),
                None => break,
            }
        }
        Ok(())
    }

    /// Closes a file handle; after a failure or cancel without waiting for the reply.
    async fn close_handle(&self, handle: SftpHandle, wait: bool) -> Result<()> {
        if wait {
            self.sftp.close(handle).await.map_err(sftp_error)?;
        } else {
            let sftp = self.sftp.clone();
            tokio::spawn(async move {
                let _ = sftp.close(handle).await;
            });
        }
        Ok(())
    }
}

/// The bandwidth limit's pause, cut short by a cancel (at low limits one chunk can wait a
/// minute, and Stop must answer at once).
pub(super) async fn pace(
    throttle: &mut Throttle,
    n: usize,
    cancel: &CancellationToken,
) -> Result<()> {
    tokio::select! {
        _ = cancel.cancelled() => Err(SessionError::cancelled()),
        _ = throttle.consume(n) => Ok(()),
    }
}

/// Fills a buffer from the file (short only at the end).
async fn read_chunk(source: &mut tokio::fs::File, size: usize) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; size];
    let mut filled = 0;
    while filled < size {
        let n = source.read(&mut buf[filled..]).await?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    buf.truncate(filled);
    Ok(buf)
}

/// Reads the key file; asks for a passphrase (up to three times) only when the key is
/// encrypted. OpenSSH, PEM and PuTTY (.ppk v2/v3) keys are accepted.
async fn load_key(ctx: &SessionContext) -> Result<PrivateKey> {
    let path = expand_home(ctx.site.key_file_path.trim(), std::env::home_dir());
    if path.as_os_str().is_empty() {
        return Err(SessionError::Permanent(
            "No key file is set for this site.".into(),
        ));
    }
    let text = tokio::fs::read_to_string(&path)
        .await
        .map_err(|e| SessionError::Permanent(format!("Could not read key file: {e}")))?;
    let parse = |passphrase: Option<&str>| -> std::result::Result<PrivateKey, (bool, String)> {
        if ppk::is_ppk(&text) {
            ppk::parse(&text, passphrase)
                .map_err(|e| (e == ppk::PpkError::Encrypted, e.to_string()))
        } else {
            decode_secret_key(&text, passphrase).map_err(|e| {
                (
                    matches!(e, russh::keys::Error::KeyIsEncrypted),
                    format!("Unsupported key file: {e}"),
                )
            })
        }
    };
    match parse(None) {
        Ok(key) => return Ok(key),
        Err((false, message)) => return Err(SessionError::Permanent(message)),
        Err((true, _)) => {}
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    for _ in 0..3 {
        let passphrase = ask_password(
            &*ctx.prompter,
            PromptRequest::Password {
                title: "Key passphrase".into(),
                message: format!("Enter the passphrase for {name}:"),
            },
        )
        .await
        .ok_or_else(SessionError::cancelled)?;
        if let Ok(key) = parse(Some(&passphrase)) {
            return Ok(key);
        }
        (ctx.log)(LogKind::Error, "Wrong passphrase.".into());
    }
    Err(SessionError::Permanent("Wrong passphrase.".into()))
}

fn auth_failed() -> SessionError {
    SessionError::Permanent(
        "Authentication failed: All configured authentication methods failed".into(),
    )
}

/// none → public key (key-file sites) → password → keyboard-interactive (not for key-file
/// sites), each only while the server still offers it.
async fn authenticate(
    handle: &mut client::Handle<Handler>,
    ctx: &SessionContext,
    key: Option<PrivateKey>,
    timer: &ConnectTimer,
) -> Result<()> {
    let user = effective_user(&ctx.site);
    let mut offered: MethodSet = match handle.authenticate_none(&user).await.map_err(ssh_error)? {
        AuthResult::Success => return Ok(()),
        AuthResult::Failure {
            remaining_methods, ..
        } => remaining_methods,
    };
    let allows = |set: &MethodSet, kind: MethodKind| set.contains(&kind);

    if let Some(key) = key {
        if allows(&offered, MethodKind::PublicKey) {
            let key = Arc::new(key);
            // RSA: the best SHA-2 signature the server lists; without server-sig-algs try
            // SHA-256 first, then ssh-rsa (what ssh2 sends to such servers).
            let hashes = if key.algorithm().is_rsa() {
                match handle.best_supported_rsa_hash().await.map_err(ssh_error)? {
                    Some(hash) => vec![hash],
                    None => vec![Some(russh::keys::HashAlg::Sha256), None],
                }
            } else {
                vec![None]
            };
            for hash in hashes {
                match handle
                    .authenticate_publickey(&user, PrivateKeyWithHashAlg::new(key.clone(), hash))
                    .await
                    .map_err(ssh_error)?
                {
                    AuthResult::Success => return Ok(()),
                    AuthResult::Failure {
                        remaining_methods, ..
                    } => offered = remaining_methods,
                }
            }
        }
    }

    if !ctx.password.is_empty() && allows(&offered, MethodKind::Password) {
        match handle
            .authenticate_password(&user, &ctx.password)
            .await
            .map_err(ssh_error)?
        {
            AuthResult::Success => return Ok(()),
            AuthResult::Failure {
                remaining_methods, ..
            } => offered = remaining_methods,
        }
    }

    if ctx.site.logon_type != LogonType::KeyFile
        && allows(&offered, MethodKind::KeyboardInteractive)
        && keyboard_interactive(handle, ctx, &user, timer).await?
    {
        return Ok(());
    }
    // russh reports a connection lost during login as a failure with no methods left: that is
    // a connection problem (worth a retry), not a rejected login.
    if handle.is_closed() {
        return Err(SessionError::Transient("Connection closed.".into()));
    }
    Err(auth_failed())
}

/// The saved password answers one hidden "Password" prompt; anything else (one-time codes, a
/// second factor, a repeated password prompt after a wrong one) is asked of the user.
async fn keyboard_interactive(
    handle: &mut client::Handle<Handler>,
    ctx: &SessionContext,
    user: &str,
    timer: &ConnectTimer,
) -> Result<bool> {
    let mut password_used = false;
    let mut reply = handle
        .authenticate_keyboard_interactive_start(user, None)
        .await
        .map_err(ssh_error)?;
    loop {
        match reply {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest {
                instructions,
                prompts,
                ..
            } => {
                let mut answers = Vec::with_capacity(prompts.len());
                for prompt in prompts {
                    if !prompt.echo
                        && !password_used
                        && !ctx.password.is_empty()
                        && is_password_prompt(&prompt.prompt)
                    {
                        password_used = true;
                        answers.push(ctx.password.clone());
                        continue;
                    }
                    let title = format!("{user}@{}", ctx.site.host);
                    let message = [instructions.as_str(), prompt.prompt.as_str()]
                        .iter()
                        .filter(|s| !s.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join("\n");
                    let answer = {
                        let _open = timer.pause();
                        if prompt.echo {
                            let req = PromptRequest::Text {
                                title,
                                message,
                                initial: String::new(),
                            };
                            ask_text(&*ctx.prompter, req).await
                        } else {
                            let req = PromptRequest::Password { title, message };
                            ask_password(&*ctx.prompter, req).await
                        }
                    };
                    match answer {
                        Some(a) => answers.push(a),
                        None => return Err(SessionError::Cancelled("Login cancelled.".into())),
                    }
                }
                reply = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(ssh_error)?;
            }
        }
    }
}

/// Opens the SFTP subsystem; returns it with the read and write sizes the server allows.
async fn open_sftp(handle: &client::Handle<Handler>) -> Result<(RawSftpSession, u32, u32)> {
    let failed = |e: String| SessionError::Transient(format!("Could not start SFTP: {e}"));
    let channel = handle
        .channel_open_session()
        .await
        .map_err(|e| failed(e.to_string()))?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| failed(e.to_string()))?;
    let mut sftp = RawSftpSession::new(channel.into_stream());
    sftp.set_timeout(REQUEST_TIMEOUT_SECS);
    let version = sftp.init().await.map_err(|e| failed(e.to_string()))?;
    let (mut read, mut write) = (CHUNK, CHUNK);
    if version
        .extensions
        .get(russh_sftp::extensions::LIMITS)
        .is_some_and(|v| v == "1")
    {
        let limits = russh_sftp::client::rawsession::Limits::from(
            sftp.limits().await.map_err(|e| failed(e.to_string()))?,
        );
        let cap = |n: u32, limit: Option<u64>| {
            limit.map_or(n, |l| n.min(u32::try_from(l).unwrap_or(u32::MAX)))
        };
        read = cap(read, limits.read_len);
        write = cap(write, limits.write_len);
        sftp.set_limits(limits);
    }
    Ok((sftp, read.max(1), write.max(1)))
}

#[async_trait]
impl RemoteSession for SftpSession {
    fn site(&self) -> &Site {
        &self.ctx.site
    }

    fn secure(&self) -> bool {
        true
    }

    fn is_closed(&self) -> bool {
        self.closing.load(Ordering::SeqCst) || *self.closed.borrow() || self.handle.is_closed()
    }

    async fn close(&self) {
        if self.closing.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = self.sftp.close_session();
        let _ = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
    }

    async fn pwd(&self) -> Result<String> {
        let name = self.sftp()?.realpath(".").await.map_err(sftp_error)?;
        name.files
            .into_iter()
            .next()
            .map(|f| f.filename)
            .ok_or_else(|| SessionError::Transient("The server sent no path.".into()))
    }

    async fn list(&self, path: &str) -> Result<Vec<FileEntry>> {
        let sftp = self.sftp()?;
        let handle = sftp.opendir(path).await.map_err(sftp_error)?.handle;
        let mut files = Vec::new();
        let result = loop {
            match sftp.readdir(&handle).await {
                Ok(name) => {
                    if let Err(e) = extend_capped(&mut files, name.files, MAX_LIST_ENTRIES) {
                        break Err(e);
                    }
                }
                Err(e) if is_status(&e, StatusCode::Eof) => break Ok(()),
                Err(e) => break Err(sftp_error(e)),
            }
        };
        self.close_handle(handle, result.is_ok()).await?;
        result?;
        let entries: Vec<FileEntry> = futures_util::stream::iter(
            files
                .into_iter()
                .filter(|f| f.filename != "." && f.filename != ".."),
        )
        .map(|f| self.entry(path, f))
        .buffered(32)
        .collect()
        .await;
        (self.ctx.log)(
            LogKind::Status,
            format!("Directory listing of \"{path}\" successful"),
        );
        Ok(entries)
    }

    async fn stat(&self, path: &str) -> Result<Option<RemoteStat>> {
        match self.sftp()?.stat(path).await {
            Ok(attrs) => Ok(Some(RemoteStat {
                size: attrs.attrs.size,
                modified: attrs.attrs.mtime.map(|t| i64::from(t) * 1000),
            })),
            Err(e) if is_status(&e, StatusCode::NoSuchFile) => Ok(None),
            Err(e) => Err(sftp_error(e)),
        }
    }

    async fn mkdir(&self, path: &str) -> Result<()> {
        self.sftp()?
            .mkdir(path, FileAttributes::default())
            .await
            .map(drop)
            .map_err(sftp_error)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.sftp()?
            .rename(from, to)
            .await
            .map(drop)
            .map_err(sftp_error)
    }

    async fn delete_file(&self, path: &str) -> Result<()> {
        self.sftp()?
            .remove(path)
            .await
            .map(drop)
            .map_err(sftp_error)
    }

    async fn remove_directory(&self, path: &str) -> Result<()> {
        self.sftp()?.rmdir(path).await.map(drop).map_err(sftp_error)
    }

    async fn chmod(&self, path: &str, mode: u32) -> Result<()> {
        let attrs = FileAttributes {
            permissions: Some(mode),
            ..Default::default()
        };
        self.sftp()?
            .setstat(path, attrs)
            .await
            .map(drop)
            .map_err(sftp_error)
    }

    async fn raw_command(&self, _cmd: &str) -> Result<String> {
        Err(SessionError::Permanent(
            "Custom commands are only supported with FTP.".into(),
        ))
    }

    async fn download(
        &self,
        remote: &str,
        local: &Path,
        offset: u64,
        cancel: CancellationToken,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<()> {
        if cancel.is_cancelled() {
            return Err(SessionError::cancelled());
        }
        // The remote file is opened first, so a missing one leaves the local file alone.
        let handle = self
            .sftp()?
            .open(remote, OpenFlags::READ, FileAttributes::default())
            .await
            .map_err(sftp_error)?
            .handle;
        let result = self
            .read_into(&handle, local, offset, &cancel, progress)
            .await;
        self.close_handle(handle, false).await?;
        result
    }

    async fn upload(
        &self,
        local: &Path,
        remote: &str,
        offset: u64,
        cancel: CancellationToken,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<()> {
        if cancel.is_cancelled() {
            return Err(SessionError::cancelled());
        }
        let offset = offset.saturating_sub(RESUME_OVERLAP);
        // The local file is opened first, so a missing one never truncates the remote file.
        let mut source = tokio::fs::File::open(local).await?;
        source.seek(std::io::SeekFrom::Start(offset)).await?;
        let flags = if offset > 0 {
            OpenFlags::WRITE
        } else {
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE
        };
        let handle = self
            .sftp()?
            .open(remote, flags, FileAttributes::default())
            .await
            .map_err(sftp_error)?
            .handle;
        let result = self
            .write_from(&handle, &mut source, offset, &cancel, progress)
            .await;
        // A clean upload waits for the close: the server may report a write error only there.
        let closed = self.close_handle(handle, result.is_ok()).await;
        result.and(closed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_prompts_are_told_from_one_time_codes() {
        for p in [
            "Password:",
            "password: ",
            "deploy@example.com's password:",
            "Password",
            "  PASSWORD :",
        ] {
            assert!(is_password_prompt(p), "{p}");
        }
        for p in [
            "One-time password:",
            "Verification code (not your password):",
            "OTP:",
            "New password:",
            "'s password:",
            "Password: please",
            "Passwords:",
        ] {
            assert!(!is_password_prompt(p), "{p}");
        }
    }

    #[test]
    fn every_ssh2_default_is_supported() {
        let p = preferred_algorithms();
        assert_eq!(p.kex.len(), SSH2_DEFAULT_KEX.len() + KEX_EXTENSIONS.len());
        assert_eq!(p.key.len(), SSH2_DEFAULT_SERVER_HOST_KEY.len());
        assert_eq!(p.cipher.len(), SSH2_DEFAULT_CIPHER.len());
        assert_eq!(p.mac.len(), SSH2_DEFAULT_MAC.len());
        assert_eq!(p.compression.len(), SSH2_DEFAULT_COMPRESSION.len());
        // Same names, same order.
        let keys: Vec<String> = p.key.iter().map(|k| k.to_string()).collect();
        assert_eq!(keys, SSH2_DEFAULT_SERVER_HOST_KEY);
        let ciphers: Vec<&str> = p.cipher.iter().map(|c| c.as_ref()).collect();
        assert_eq!(ciphers, SSH2_DEFAULT_CIPHER);
        let macs: Vec<&str> = p.mac.iter().map(|m| m.as_ref()).collect();
        assert_eq!(macs, SSH2_DEFAULT_MAC);
        let kex: Vec<&str> = p.kex.iter().map(|k| k.as_ref()).collect();
        assert_eq!(&kex[..SSH2_DEFAULT_KEX.len()], SSH2_DEFAULT_KEX);
        // Nothing weaker: no SHA-1 key exchange, no CBC, no plain group1/group14-sha1.
        assert!(!kex.iter().any(|k| k.ends_with("sha1")));
        assert!(!ciphers.iter().any(|c| c.ends_with("cbc")));
    }

    #[test]
    fn home_is_expanded() {
        let home = Some(PathBuf::from("/home/someone"));
        assert_eq!(
            expand_home("~/.ssh/id", home.clone()),
            PathBuf::from("/home/someone/.ssh/id")
        );
        assert_eq!(
            expand_home("~", home.clone()),
            PathBuf::from("/home/someone")
        );
        assert_eq!(expand_home("/k", home.clone()), PathBuf::from("/k"));
        assert_eq!(expand_home("~other/k", home), PathBuf::from("~other/k"));
        assert_eq!(expand_home("~/k", None), PathBuf::from("~/k"));
    }

    #[tokio::test(start_paused = true)]
    async fn connect_timer_pauses_while_a_question_is_open() {
        let timer = ConnectTimer::start(Duration::from_secs(10));
        let expired = timer.clone();
        let task = tokio::spawn(async move { expired.expired().await });
        tokio::time::sleep(Duration::from_secs(5)).await;
        let open = timer.pause();
        let second = timer.pause();
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert!(!task.is_finished());
        drop(open);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert!(!task.is_finished(), "still one question open");
        drop(second);
        // Restarted in full after the answer.
        tokio::time::sleep(Duration::from_secs(9)).await;
        assert!(!task.is_finished());
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(task.is_finished());
    }

    #[tokio::test(start_paused = true)]
    async fn a_zero_timeout_never_expires() {
        let timer = ConnectTimer::start(Duration::ZERO);
        let t = timer.clone();
        let task = tokio::spawn(async move { t.expired().await });
        tokio::time::sleep(Duration::from_secs(3600)).await;
        assert!(!task.is_finished());
    }

    #[test]
    fn sftp_statuses_keep_their_meaning() {
        let status = |code: StatusCode, msg: &str| {
            SftpError::Status(russh_sftp::protocol::Status {
                id: 1,
                status_code: code,
                error_message: msg.into(),
                language_tag: String::new(),
            })
        };
        assert_eq!(
            sftp_error(status(StatusCode::NoSuchFile, "")),
            SessionError::Permanent("No such file".into())
        );
        assert!(sftp_error(status(StatusCode::PermissionDenied, "denied")).is_permanent());
        assert!(!sftp_error(status(StatusCode::ConnectionLost, "x")).is_permanent());
        assert!(!sftp_error(SftpError::Timeout).is_permanent());
    }
}
