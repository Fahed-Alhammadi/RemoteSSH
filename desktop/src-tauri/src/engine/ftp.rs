//! FTP and FTPS (explicit `AUTH TLS` or implicit TLS) on tokio + rustls. Passive mode only.
//!
//! A small FTP client of its own instead of a library, because two security rules need full
//! control over the connection (see `CLAUDE.md` Conventions → Security):
//! - **The password is never sent before the server certificate is verified or accepted.** The
//!   control connection's TLS handshake records the certificate and its verification result
//!   (`PinningVerifier::control`) without failing; nothing else is sent until
//!   `verify_certificate` has passed (or the user accepted the certificate). `USER`/`PASS` come
//!   after it in `connect`.
//! - **Every TLS data connection is pinned to the control connection's certificate.** Data
//!   connections use their own rustls config whose verifier (`PinningVerifier::data`) accepts
//!   only the control connection's leaf certificate (SHA-256 equality). A data connection that
//!   resumes the control connection's TLS session (same session cache) is accepted too, as in
//!   Electron (`pinDataCertificate`): only the server that holds the session keys can resume.
//!
//! Behaviour follows Electron's `ftpSession.ts` (basic-ftp): encryption modes, the "TLS if
//! available" fallback and its lock, the certificate prompt and pins, MLSD when offered (else
//! `LIST -a`, then `LIST`), SIZE/MDTM for stat, REST + RETR and APPE for resume, a keep-alive NOOP
//! after 30 s idle (checked every 10 s), one command at a time (one `tokio::sync::Mutex`), and 5xx
//! replies as permanent errors. Timeouts: each step (TCP connect, TLS handshake, every reply,
//! every data read) waits at most the connect timeout, like basic-ftp's socket timeout; nothing
//! is timed while a certificate question is open.
//!
//! Passive data connections always go to the control connection's address (the address in a
//! PASV reply is ignored), so a server cannot point the client at another host.

use super::ftp_list::{parse_mlsd, parse_mlsd_time, parse_unix_list};
use super::session::{
    ask_trust, too_many_entries, CancellationToken, RemoteSession, RemoteStat, Result,
    SessionContext, SessionError, Throttle, MAX_LIST_ENTRIES,
};
use super::sftp::pace;
use crate::site::{effective_port, effective_user};
use crate::store::certificates::CertificateStatus;
use crate::types::{
    FileEntry, FtpEncryption, LogKind, LogonType, PromptRequest, Site, TransferMode, TrustAnswer,
};
use crate::util::permissions;
use async_trait::async_trait;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{ClientSessionMemoryCache, Resumption, WebPkiServerVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use std::future::Future;
use std::io;
use std::net::IpAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::Duration;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite,
    AsyncWriteExt, BufReader, BufWriter, WriteHalf,
};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;
use tokio::time::Instant;
use tokio_rustls::TlsConnector;

const KEEPALIVE_IDLE: Duration = Duration::from_secs(30);
const KEEPALIVE_CHECK: Duration = Duration::from_secs(10);
/// Longest reply line accepted (a hostile server cannot make us buffer without limit).
const MAX_LINE: usize = 64 * 1024;
const MAX_REPLY_LINES: usize = 10_000;
/// Most bytes in one (multi-line) reply: real replies (FEAT, HELP, STAT) are a few KiB.
const MAX_REPLY_BYTES: usize = 1024 * 1024;
/// Replies waiting for a command; when full the reader stops reading, so TCP backpressure
/// stops a server that streams replies nobody asked for.
const REPLY_QUEUE: usize = 32;
const CHUNK: usize = 64 * 1024;
/// Most bytes read of one LIST/MLSD data stream, so that one that never ends stops. They are not kept.
const MAX_LIST_BYTES: usize = 512 * 1024 * 1024;
/// Most text (names, owners, groups) kept of one listing: a million entries with 128 bytes each.
const MAX_LIST_TEXT: usize = 128 * 1024 * 1024;

// ---------------------------------------------------------------------------------------------
// Certificates

/// The control connection's certificate as seen during the handshake.
#[derive(Debug, Clone)]
pub struct SeenCertificate {
    pub der: Vec<u8>,
    /// SHA-256 as colon-separated uppercase hex (Node's `fingerprint256`).
    pub fingerprint: String,
    pub sha256: [u8; 32],
    /// Why normal verification (system roots, name, dates) failed, as a plain sentence for the
    /// prompt; `None` when it passed.
    pub error: Option<String>,
}

enum Mode {
    /// Verifies normally but never fails the handshake: the result is recorded and decided on
    /// (and asked about) before any credential is sent.
    Control {
        webpki: Arc<WebPkiServerVerifier>,
        seen: StdMutex<Option<SeenCertificate>>,
    },
    /// Accepts only the control connection's certificate.
    Data { pin: [u8; 32], mismatch: AtomicBool },
}

/// rustls certificate verifier for FTPS: see the module comment.
pub struct PinningVerifier {
    mode: Mode,
    provider: Arc<CryptoProvider>,
}

impl std::fmt::Debug for PinningVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.mode {
            Mode::Control { .. } => "PinningVerifier::Control",
            Mode::Data { .. } => "PinningVerifier::Data",
        })
    }
}

pub fn fingerprint(der: &[u8]) -> ([u8; 32], String) {
    let sha: [u8; 32] = Sha256::digest(der).into();
    let text = sha
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":");
    (sha, text)
}

/// Mozilla's root store (the same list Node bundles, which Electron's FTPS used).
fn root_store() -> rustls::RootCertStore {
    rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    }
}

pub fn crypto_provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

impl PinningVerifier {
    pub fn control(provider: Arc<CryptoProvider>) -> Arc<Self> {
        let webpki =
            WebPkiServerVerifier::builder_with_provider(Arc::new(root_store()), provider.clone())
                .build()
                .expect("the bundled root store is valid");
        Arc::new(Self {
            mode: Mode::Control {
                webpki,
                seen: StdMutex::new(None),
            },
            provider,
        })
    }

    pub fn data(pin: [u8; 32], provider: Arc<CryptoProvider>) -> Arc<Self> {
        Arc::new(Self {
            mode: Mode::Data {
                pin,
                mismatch: AtomicBool::new(false),
            },
            provider,
        })
    }

    /// The control connection's certificate, once its handshake has run.
    pub fn seen(&self) -> Option<SeenCertificate> {
        match &self.mode {
            Mode::Control { seen, .. } => seen.lock().unwrap().clone(),
            Mode::Data { .. } => None,
        }
    }

    /// A data connection presented a certificate other than the control connection's.
    pub fn mismatched(&self) -> bool {
        matches!(&self.mode, Mode::Data { mismatch, .. } if mismatch.load(Ordering::SeqCst))
    }
}

fn describe_verify_error(e: &rustls::Error, host: &str) -> String {
    use rustls::CertificateError as C;
    match e {
        rustls::Error::InvalidCertificate(c) => match c {
            C::UnknownIssuer => {
                "The certificate is self-signed or not issued by a trusted authority.".into()
            }
            C::Expired | C::ExpiredContext { .. } => "The certificate has expired.".into(),
            C::NotValidYet | C::NotValidYetContext { .. } => {
                "The certificate is not valid yet.".into()
            }
            C::NotValidForName | C::NotValidForNameContext { .. } => {
                format!("The certificate is not valid for {host}.")
            }
            C::Revoked => "The certificate has been revoked.".into(),
            C::BadSignature
            | C::UnsupportedSignatureAlgorithmContext { .. }
            | C::UnsupportedSignatureAlgorithmForPublicKeyContext { .. } => {
                "The certificate's signature could not be checked.".into()
            }
            C::InvalidPurpose | C::InvalidPurposeContext { .. } => {
                "The certificate is not meant for a server.".into()
            }
            C::BadEncoding => "The certificate is malformed.".into(),
            other => describe_other(&format!("{other:?}")),
        },
        other => describe_other(&format!("{other:?}")),
    }
}

/// A plain sentence for verifier errors rustls passes through without a variant of its own
/// (webpki's, inside `CertificateError::Other`), matched by their name.
fn describe_other(debug: &str) -> String {
    const PLAIN: &[(&str, &str)] = &[
        (
            "CaUsedAsEndEntity",
            "The certificate is issued to a certificate authority, not to a server. Self-signed certificates often look like this.",
        ),
        (
            "UnsupportedCertVersion",
            "The certificate uses an old format (X.509 version 1) that cannot be checked.",
        ),
        ("SelfSigned", "The certificate is self-signed."),
        ("UnknownIssuer", "The certificate is self-signed or not issued by a trusted authority."),
        ("CertExpired", "The certificate has expired."),
        ("CertNotValidYet", "The certificate is not valid yet."),
        ("NotValidForName", "The certificate is not valid for this server's name."),
        ("RequiredEku", "The certificate is not meant for a server."),
        ("InvalidPurpose", "The certificate is not meant for a server."),
        ("UnsupportedSignatureAlgorithm", "The certificate is signed with an algorithm that is not supported."),
        ("InvalidSignature", "The certificate's signature is not valid."),
        ("BadDer", "The certificate is malformed."),
        ("PathLenConstraintViolated", "The certificate chain is not valid."),
        ("NameConstraintViolation", "The certificate chain is not valid."),
        ("EndEntityUsedAsCa", "The certificate chain is not valid."),
        ("MaximumPathDepthExceeded", "The certificate chain is too long."),
    ];
    PLAIN
        .iter()
        .find(|(name, _)| debug.contains(name))
        .map_or_else(
            || "The certificate could not be verified.".into(),
            |(_, text)| (*text).into(),
        )
}

/// The handshake signature checked against the certificate's public key alone. webpki refuses
/// to parse some certificates FTP servers still use (X.509 v1, made by `openssl req -x509` on
/// macOS), which Electron accepted after the user's OK. Whether the certificate is trusted is
/// decided separately (verification result, pin, prompt); this only proves the server holds
/// the key of the certificate it presented.
fn spki_signature(
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
    algorithms: &rustls::crypto::WebPkiSupportedAlgorithms,
    tls13: bool,
) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
    use x509_parser::prelude::*;
    let bad = || rustls::Error::InvalidCertificate(rustls::CertificateError::BadSignature);
    let (_, parsed) = X509Certificate::from_der(cert).map_err(|_| bad())?;
    let spki = rustls::pki_types::SubjectPublicKeyInfoDer::from(parsed.public_key().raw);
    if tls13 {
        return rustls::crypto::verify_tls13_signature_with_raw_key(
            message, &spki, dss, algorithms,
        );
    }
    let key = webpki::RawPublicKeyEntity::try_from(&spki).map_err(|_| bad())?;
    let candidates = algorithms
        .mapping
        .iter()
        .filter(|(scheme, _)| *scheme == dss.scheme)
        .flat_map(|(_, algs)| algs.iter());
    for alg in candidates {
        if key.verify_signature(*alg, message, dss.signature()).is_ok() {
            return Ok(HandshakeSignatureValid::assertion());
        }
    }
    Err(bad())
}

impl ServerCertVerifier for PinningVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let (sha256, text) = fingerprint(end_entity);
        match &self.mode {
            Mode::Control { webpki, seen } => {
                let result = webpki.verify_server_cert(
                    end_entity,
                    intermediates,
                    server_name,
                    ocsp_response,
                    now,
                );
                let host = server_name.to_str();
                *seen.lock().unwrap() = Some(SeenCertificate {
                    der: end_entity.to_vec(),
                    fingerprint: text,
                    sha256,
                    error: result
                        .as_ref()
                        .err()
                        .map(|e| describe_verify_error(e, &host)),
                });
                Ok(ServerCertVerified::assertion())
            }
            Mode::Data { pin, mismatch } => {
                if sha256 == *pin {
                    Ok(ServerCertVerified::assertion())
                } else {
                    mismatch.store(true, Ordering::SeqCst);
                    Err(rustls::Error::InvalidCertificate(
                        rustls::CertificateError::ApplicationVerificationFailure,
                    ))
                }
            }
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(message, cert, dss, algorithms)
            .or_else(|e| spki_signature(message, cert, dss, algorithms, false).map_err(|_| e))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, cert, dss, algorithms)
            .or_else(|e| spki_signature(message, cert, dss, algorithms, true).map_err(|_| e))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// What to do with the control connection's certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateDecision {
    Trusted,
    Ask { changed: bool },
}

/// Verified certificates pass. Others pass only when pinned ("always", while the site's trust
/// setting is on) or accepted "once" in this run; a different one is asked about as `changed`.
/// A legacy `trustInvalidCertificate` site without a pin gets the current certificate pinned.
pub fn decide_certificate(ctx: &SessionContext, seen: &SeenCertificate) -> CertificateDecision {
    if seen.error.is_none() {
        return CertificateDecision::Trusted;
    }
    let site = &ctx.site;
    let port = effective_port(site);
    let store = &ctx.certificates;
    let mut status = store.check(
        &site.host,
        port,
        &seen.fingerprint,
        site.trust_invalid_certificate,
    );
    if status == CertificateStatus::Unknown
        && site.trust_invalid_certificate
        && !store.has_pin(&site.host, port)
    {
        // Older versions trusted any certificate for such a site; from now on only this one is.
        if let Err(e) = store.trust(&site.host, port, &seen.fingerprint, true) {
            (ctx.log)(
                LogKind::Error,
                format!("Could not save the certificate: {e}"),
            );
        }
        (ctx.log)(
            LogKind::Status,
            format!(
                "Pinned the trusted certificate for {}:{port} ({}).",
                site.host, seen.fingerprint
            ),
        );
        status = CertificateStatus::Trusted;
    }
    match status {
        CertificateStatus::Trusted => CertificateDecision::Trusted,
        CertificateStatus::Changed => CertificateDecision::Ask { changed: true },
        CertificateStatus::Unknown => CertificateDecision::Ask { changed: false },
    }
}

/// Subject, issuer and validity for the prompt (Node's formats: "CN=x, O=y",
/// "Dec 17 10:00:00 2026 GMT").
fn describe_certificate(der: &[u8]) -> (String, String, String, String) {
    use x509_parser::prelude::*;
    let Ok((_, cert)) = X509Certificate::from_der(der) else {
        return Default::default();
    };
    let time = |t: ASN1Time| {
        chrono::DateTime::from_timestamp(t.timestamp(), 0)
            .map(|d| d.format("%b %e %H:%M:%S %Y GMT").to_string())
            .unwrap_or_default()
    };
    (
        cert.subject().to_string(),
        cert.issuer().to_string(),
        time(cert.validity().not_before),
        time(cert.validity().not_after),
    )
}

// ---------------------------------------------------------------------------------------------
// Wire helpers

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
type BoxIo = Box<dyn Io>;

/// One FTP reply; `text` holds every line (the first starts with the code).
#[derive(Debug, Clone)]
struct Reply {
    code: u16,
    text: String,
}

impl Reply {
    /// One line for errors and `raw_command`.
    fn one_line(&self) -> String {
        self.text.replace('\n', " ")
    }
}

fn closed_error() -> SessionError {
    SessionError::Transient("Connection closed.".into())
}

fn timeout_error() -> SessionError {
    SessionError::Transient("Timed out waiting for the server.".into())
}

/// 5xx replies are permanent (550 permission denied, 553 bad name, 530 login incorrect); 4xx
/// and anything unexpected are temporary.
fn reply_error(reply: &Reply) -> SessionError {
    if (500..600).contains(&reply.code) {
        SessionError::Permanent(reply.one_line())
    } else {
        SessionError::Transient(reply.one_line())
    }
}

/// TLS failures in plain words: rustls' own text ("received fatal alert: HandshakeFailure") says little to a user.
fn describe_tls_error(e: &rustls::Error) -> &'static str {
    use rustls::{AlertDescription as A, Error as E};
    const NOTHING_IN_COMMON: &str =
        "The server and RemoteSSH have no secure encryption method in common. RemoteSSH needs TLS 1.2 or newer.";
    match e {
        E::PeerIncompatible(_)
        | E::AlertReceived(A::HandshakeFailure | A::ProtocolVersion | A::InsufficientSecurity) => {
            NOTHING_IN_COMMON
        }
        E::AlertReceived(A::CertificateRequired) => {
            "The server asks for a client certificate, which RemoteSSH does not support."
        }
        E::AlertReceived(_) => "The server ended the encrypted connection.",
        E::InvalidCertificate(_) => "The server's certificate could not be checked.",
        E::InvalidMessage(_)
        | E::InappropriateMessage { .. }
        | E::InappropriateHandshakeMessage { .. } => {
            "The server did not answer with valid TLS. Check the port and the encryption setting of the site."
        }
        E::DecryptError => "The encrypted connection was damaged on the way.",
        _ => "The encrypted connection (TLS) failed.",
    }
}

fn io_error(e: io::Error) -> SessionError {
    if let Some(tls) = e
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    {
        return SessionError::Transient(describe_tls_error(tls).into());
    }
    match e.kind() {
        io::ErrorKind::UnexpectedEof
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe => closed_error(),
        _ => SessionError::Transient(e.to_string()),
    }
}

/// Runs `fut` with `limit` (none when zero).
async fn timed<T>(limit: Duration, fut: impl Future<Output = io::Result<T>>) -> Result<T> {
    if limit.is_zero() {
        return fut.await.map_err(io_error);
    }
    match tokio::time::timeout(limit, fut).await {
        Ok(r) => r.map_err(io_error),
        Err(_) => Err(timeout_error()),
    }
}

/// Paths and commands go on one line: a line break would start another command.
fn check_arg(text: &str) -> Result<&str> {
    if text.contains(['\r', '\n', '\0']) {
        return Err(SessionError::Permanent(
            "Names with line breaks cannot be used over FTP.".into(),
        ));
    }
    Ok(text)
}

async fn read_line<R: AsyncBufRead + Unpin>(r: &mut R) -> io::Result<String> {
    let mut buf = Vec::new();
    let n = (&mut *r)
        .take(MAX_LINE as u64)
        .read_until(b'\n', &mut buf)
        .await?;
    if n == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Connection closed.",
        ));
    }
    if !buf.ends_with(b"\n") && n >= MAX_LINE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "The server sent a reply line that is too long.",
        ));
    }
    while buf.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
        buf.pop();
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

async fn read_reply<R: AsyncBufRead + Unpin>(r: &mut R) -> io::Result<Reply> {
    let first = read_line(r).await?;
    let code = first
        .get(..3)
        .filter(|c| c.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Invalid reply from the server: {first}"),
            )
        })?;
    let mut lines = vec![first.clone()];
    let mut bytes = first.len();
    if first.as_bytes().get(3) == Some(&b'-') {
        let end = format!("{code:03} ");
        loop {
            let line = read_line(r).await?;
            let done = line.starts_with(&end) || line == end.trim_end();
            bytes += line.len() + 1;
            lines.push(line);
            if done {
                break;
            }
            if lines.len() > MAX_REPLY_LINES || bytes > MAX_REPLY_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "The server sent a reply that is too long.",
                ));
            }
        }
    }
    Ok(Reply {
        code,
        text: lines.join("\n"),
    })
}

/// Reads a listing line by line while it arrives, so only its entries are kept in memory ("." and ".."
/// left out). A server cannot make it grow without limit: the length of a line, the number of entries,
/// their text and the bytes received are capped.
struct ListingReader {
    mlsd: bool,
    now: i64,
    max_entries: usize,
    max_text: usize,
    line: Vec<u8>,
    entries: Vec<FileEntry>,
    text: usize,
    received: usize,
}

impl ListingReader {
    fn new(mlsd: bool, now: i64) -> Self {
        Self {
            mlsd,
            now,
            max_entries: MAX_LIST_ENTRIES,
            max_text: MAX_LIST_TEXT,
            line: Vec::new(),
            entries: Vec::new(),
            text: 0,
            received: 0,
        }
    }

    fn push(&mut self, chunk: &[u8]) -> Result<()> {
        self.received = self.received.saturating_add(chunk.len());
        if self.received > MAX_LIST_BYTES {
            return Err(listing_too_large());
        }
        let mut rest = chunk;
        while let Some(end) = rest.iter().position(|b| *b == b'\n') {
            self.extend_line(&rest[..end])?;
            self.end_line()?;
            rest = &rest[end + 1..];
        }
        self.extend_line(rest)
    }

    /// The entries, with a last line that had no line break.
    fn finish(mut self) -> Result<Vec<FileEntry>> {
        self.end_line()?;
        Ok(self.entries)
    }

    fn extend_line(&mut self, part: &[u8]) -> Result<()> {
        if self.line.len() + part.len() > MAX_LINE {
            return Err(SessionError::Permanent(
                "The server sent a line that is too long in the folder listing.".into(),
            ));
        }
        self.line.extend_from_slice(part);
        Ok(())
    }

    fn end_line(&mut self) -> Result<()> {
        let line = self.line.strip_suffix(b"\r").unwrap_or(&self.line);
        let line = String::from_utf8_lossy(line);
        let entry = if self.mlsd {
            parse_mlsd(&line)
        } else {
            parse_unix_list(&line, self.now)
        };
        if let Some(e) = entry.filter(|e| e.name != "." && e.name != "..") {
            if self.entries.len() >= self.max_entries {
                return Err(too_many_entries());
            }
            self.text += e.name.len() + e.owner.len() + e.group.len();
            if self.text > self.max_text {
                return Err(listing_too_large());
            }
            self.entries.push(e);
        }
        self.line.clear();
        Ok(())
    }
}

fn listing_too_large() -> SessionError {
    SessionError::Permanent("The folder listing is too large; it cannot be shown.".into())
}

/// "229 Entering Extended Passive Mode (|||6446|)" → 6446.
fn parse_epsv(text: &str) -> Option<u16> {
    let start = text.find('(')?;
    let end = text[start..].find(')')? + start;
    let inner = &text[start + 1..end];
    let delim = inner.chars().next()?;
    let parts: Vec<&str> = inner.split(delim).collect();
    if parts.len() != 5 {
        return None;
    }
    parts[3].parse().ok().filter(|p| *p != 0)
}

/// "227 Entering Passive Mode (h1,h2,h3,h4,p1,p2)" → the port (the address is ignored).
fn parse_pasv(text: &str) -> Option<u16> {
    // Skip the reply code; `get` because a byte index can fall inside a multi-byte character.
    let rest = text.get(3..).unwrap_or("");
    let start = rest.find(|c: char| c.is_ascii_digit())?;
    let nums: Vec<u16> = rest[start..]
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .take(6)
        .map(|s| s.parse::<u16>().ok())
        .collect::<Option<Vec<_>>>()?;
    if nums.len() != 6 || nums.iter().any(|n| *n > 255) {
        return None;
    }
    let port = nums[4] * 256 + nums[5];
    (port != 0).then_some(port)
}

/// `257 "/a ""quoted"" dir" is current directory` → `/a "quoted" dir`.
fn parse_pwd(text: &str) -> Option<String> {
    let start = text.find('"')? + 1;
    let mut out = String::new();
    let mut chars = text[start..].chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if chars.peek() == Some(&'"') {
                chars.next();
                out.push('"');
            } else {
                return Some(out);
            }
        } else {
            out.push(c);
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Connection setup (before login, unsplit)

struct Setup<'a> {
    ctx: &'a SessionContext,
    io: BufReader<BoxIo>,
    timeout: Duration,
}

impl Setup<'_> {
    async fn send(&mut self, command: &str) -> Result<Reply> {
        let shown = if command.starts_with("PASS ") {
            "PASS ****"
        } else {
            command
        };
        (self.ctx.log)(LogKind::Command, shown.to_owned());
        let line = format!("{command}\r\n");
        timed(self.timeout, async {
            self.io.get_mut().write_all(line.as_bytes()).await?;
            self.io.get_mut().flush().await
        })
        .await?;
        self.reply().await
    }

    async fn reply(&mut self) -> Result<Reply> {
        let reply = timed(self.timeout, read_reply(&mut self.io)).await?;
        (self.ctx.log)(LogKind::Response, reply.text.clone());
        Ok(reply)
    }

    async fn expect(&mut self, command: &str, ok: impl Fn(u16) -> bool) -> Result<Reply> {
        let reply = self.send(command).await?;
        if ok(reply.code) {
            Ok(reply)
        } else {
            Err(reply_error(&reply))
        }
    }

    async fn greeting(&mut self) -> Result<()> {
        loop {
            let reply = self.reply().await?;
            match reply.code {
                120 => continue,
                220 => return Ok(()),
                _ => return Err(reply_error(&reply)),
            }
        }
    }
}

struct Tls {
    connector: TlsConnector,
    control_verifier: Arc<PinningVerifier>,
    provider: Arc<CryptoProvider>,
    cache: Arc<ClientSessionMemoryCache>,
    name: ServerName<'static>,
}

impl Tls {
    fn new(host: &str) -> Result<Self> {
        let provider = crypto_provider();
        let verifier = PinningVerifier::control(provider.clone());
        let cache = Arc::new(ClientSessionMemoryCache::new(64));
        let config = client_config(provider.clone(), verifier.clone(), cache.clone())?;
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        let name = ServerName::try_from(bare.to_owned())
            .map_err(|_| SessionError::Permanent(format!("Invalid host name: {host}")))?;
        Ok(Self {
            connector: TlsConnector::from(Arc::new(config)),
            control_verifier: verifier,
            provider,
            cache,
            name,
        })
    }

    async fn handshake(&self, tcp: BoxIo, timeout: Duration) -> Result<BoxIo> {
        let tls = timed(timeout, self.connector.connect(self.name.clone(), tcp)).await?;
        Ok(Box::new(tls))
    }

    /// The connector for data connections: pinned to `pin`, sharing the control connection's
    /// session cache so data connections can resume its TLS session.
    fn data(&self, pin: [u8; 32]) -> Result<DataTls> {
        let verifier = PinningVerifier::data(pin, self.provider.clone());
        let config = client_config(self.provider.clone(), verifier.clone(), self.cache.clone())?;
        Ok(DataTls {
            connector: TlsConnector::from(Arc::new(config)),
            verifier,
            name: self.name.clone(),
        })
    }
}

/// TLS 1.2 minimum (rustls has nothing older).
fn client_config(
    provider: Arc<CryptoProvider>,
    verifier: Arc<PinningVerifier>,
    cache: Arc<ClientSessionMemoryCache>,
) -> Result<ClientConfig> {
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|e| SessionError::Permanent(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    config.resumption = Resumption::store(cache);
    Ok(config)
}

struct DataTls {
    connector: TlsConnector,
    verifier: Arc<PinningVerifier>,
    name: ServerName<'static>,
}

fn pin_error() -> SessionError {
    SessionError::Permanent(
        "The data connection presented a different certificate than the server; transfer stopped."
            .into(),
    )
}

/// Checks the control connection's certificate (asking the user if needed) and returns the
/// leaf's SHA-256 for pinning data connections. Runs before any credential is sent.
async fn verify_certificate(ctx: &SessionContext, tls: &Tls) -> Result<[u8; 32]> {
    let seen = tls
        .control_verifier
        .seen()
        .ok_or_else(|| SessionError::Transient("The server sent no certificate.".into()))?;
    let changed = match decide_certificate(ctx, &seen) {
        CertificateDecision::Trusted => return Ok(seen.sha256),
        CertificateDecision::Ask { changed } => changed,
    };
    let site = &ctx.site;
    let port = effective_port(site);
    if let Some(detail) = &seen.error {
        (ctx.log)(
            LogKind::Status,
            format!("Certificate check for {}:{port}: {detail}", site.host),
        );
    }
    let (subject, issuer, valid_from, valid_to) = describe_certificate(&seen.der);
    let answer = ask_trust(
        &*ctx.prompter,
        PromptRequest::Certificate {
            host: site.host.clone(),
            port,
            subject,
            issuer,
            valid_from,
            valid_to,
            fingerprint: seen.fingerprint.clone(),
            reason: seen
                .error
                .clone()
                .unwrap_or_else(|| "The certificate could not be verified.".into()),
            changed: Some(changed),
        },
    )
    .await;
    if answer == TrustAnswer::Reject {
        return Err(SessionError::Cancelled(
            "The server certificate was not trusted.".into(),
        ));
    }
    let always = answer == TrustAnswer::Always;
    if let Err(e) = ctx
        .certificates
        .trust(&site.host, port, &seen.fingerprint, always)
    {
        (ctx.log)(
            LogKind::Error,
            format!("Could not save the certificate: {e}"),
        );
    }
    if always && !site.trust_invalid_certificate {
        let trusted = Site {
            trust_invalid_certificate: true,
            ..site.clone()
        };
        (ctx.on_trust_certificate)(&trusted);
    }
    Ok(seen.sha256)
}

// ---------------------------------------------------------------------------------------------
// The session

/// The control connection after login: commands are written here, replies arrive from the
/// reader task (which also notices a connection the server closed).
struct Control {
    writer: WriteHalf<BufReader<BoxIo>>,
    replies: ReplyReceiver,
}

const LIST_UNKNOWN: u8 = 0;
const LIST_A: u8 = 1;
const LIST_PLAIN: u8 = 2;

pub struct FtpSession {
    ctx: SessionContext,
    secure: bool,
    mlsd: bool,
    timeout: Duration,
    peer: IpAddr,
    data_tls: Option<DataTls>,
    control: tokio::sync::Mutex<Option<Control>>,
    closed_tx: Arc<watch::Sender<bool>>,
    closed: watch::Receiver<bool>,
    shutdown: CancellationToken,
    reader: AbortHandle,
    /// Why the reader stopped, when the server sent something that is not a valid reply.
    failure: Arc<StdMutex<Option<String>>>,
    last_activity: StdMutex<Instant>,
    use_pasv: AtomicBool,
    list_mode: AtomicU8,
}

impl Drop for FtpSession {
    fn drop(&mut self) {
        self.shut();
    }
}

impl FtpSession {
    /// Connects, sets up TLS as the site asks, verifies the certificate (asking the user when
    /// needed) and only then logs in.
    pub async fn connect(ctx: SessionContext) -> Result<Arc<FtpSession>> {
        let site = ctx.site.clone();
        let host = site.host.clone();
        let port = effective_port(&site);
        let timeout = ctx.options.connect_timeout;
        if site.transfer_mode == TransferMode::Active {
            (ctx.log)(
                LogKind::Status,
                "Active mode is not available in this version; using passive mode.".into(),
            );
        }
        let bare = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let tcp = timed(timeout, TcpStream::connect((bare.as_str(), port))).await?;
        let _ = tcp.set_nodelay(true);
        let peer = tcp.peer_addr().map_err(io_error)?.ip();
        (ctx.log)(LogKind::Status, format!("Connected to {host}:{port}"));

        let tls = if site.encryption == FtpEncryption::Plain {
            None
        } else {
            Some(Tls::new(&host)?)
        };
        let mut pin = None;
        let mut setup = if site.encryption == FtpEncryption::RequireImplicit {
            let tls = tls.as_ref().expect("TLS is set up for implicit TLS");
            let stream = tls.handshake(Box::new(tcp), timeout).await?;
            pin = Some(verify_certificate(&ctx, tls).await?);
            let mut setup = Setup {
                ctx: &ctx,
                io: BufReader::new(stream),
                timeout,
            };
            setup.greeting().await?;
            setup
        } else {
            let mut setup = Setup {
                ctx: &ctx,
                io: BufReader::new(Box::new(tcp) as BoxIo),
                timeout,
            };
            setup.greeting().await?;
            if let Some(tls) = &tls {
                let reply = setup.send("AUTH TLS").await?;
                if reply.code == 234 {
                    // Anything the server sent after its 234 would be read as if it came over
                    // TLS (STARTTLS injection): refuse it.
                    if !setup.io.buffer().is_empty() {
                        return Err(SessionError::Transient(
                            "The server sent data before the TLS handshake.".into(),
                        ));
                    }
                    let stream = tls.handshake(setup.io.into_inner(), timeout).await?;
                    pin = Some(verify_certificate(&ctx, tls).await?);
                    setup = Setup {
                        ctx: &ctx,
                        io: BufReader::new(stream),
                        timeout,
                    };
                } else if site.encryption == FtpEncryption::RequireExplicit || reply.code < 400 {
                    return Err(reply_error(&reply));
                } else if ctx.options.require_tls || ctx.tls_hosts.requires_tls(&host, port) {
                    return Err(SessionError::Transient(
                        "The server refused TLS although it used TLS before; not continuing unencrypted. Someone may be intercepting the connection.".into(),
                    ));
                } else {
                    (ctx.log)(
                        LogKind::Error,
                        "Server does not support FTP over TLS; continuing unencrypted. Your password is sent in plain text.".into(),
                    );
                }
            }
            setup
        };
        let secure = pin.is_some();

        // Login: only now, after the certificate was accepted.
        let user = match effective_user(&site) {
            u if u.is_empty() => "anonymous".to_owned(),
            u => u,
        };
        let password = if site.logon_type == LogonType::Anonymous {
            "anonymous@".to_owned()
        } else {
            ctx.password.clone()
        };
        let reply = check_arg(&user)?;
        let reply = setup.send(&format!("USER {reply}")).await?;
        match reply.code {
            230 => {}
            331 | 332 => {
                check_arg(&password)?;
                let reply = setup.send(&format!("PASS {password}")).await?;
                if !matches!(reply.code, 202 | 230) {
                    return Err(reply_error(&reply));
                }
            }
            _ => return Err(reply_error(&reply)),
        }

        // basic-ftp's useDefaultSettings.
        let features = match setup.send("FEAT").await {
            Ok(r) if r.code == 211 => r.text.to_ascii_uppercase(),
            _ => String::new(),
        };
        let has = |name: &str| {
            features
                .lines()
                .skip(1)
                .any(|l| l.split_whitespace().next() == Some(name))
        };
        let mlsd = has("MLST");
        if has("UTF8") {
            let _ = setup.send("OPTS UTF8 ON").await?;
        }
        setup.expect("TYPE I", |c| c == 200).await?;
        let _ = setup.send("STRU F").await?;
        if mlsd {
            let _ = setup
                .send("OPTS MLST type;size;modify;unique;unix.mode;unix.owner;unix.group;unix.ownername;unix.groupname;")
                .await?;
        }
        if secure {
            setup.expect("PBSZ 0", |c| (200..300).contains(&c)).await?;
            setup.expect("PROT P", |c| (200..300).contains(&c)).await?;
            if let Err(e) = ctx.tls_hosts.remember(&host, port) {
                (ctx.log)(
                    LogKind::Error,
                    format!("Could not save the TLS setting: {e}"),
                );
            }
        }
        let data_tls = match (&tls, pin) {
            (Some(tls), Some(pin)) => Some(tls.data(pin)?),
            _ => None,
        };

        // From here on a reader task owns the read side.
        let (read, writer) = tokio::io::split(setup.io);
        let (closed_tx, closed) = watch::channel(false);
        let closed_tx = Arc::new(closed_tx);
        let (tx, replies) = reply_channel();
        let failure = Arc::new(StdMutex::new(None));
        let reader = tokio::spawn(read_replies(
            read,
            tx,
            closed_tx.clone(),
            ctx.log.clone(),
            failure.clone(),
        ))
        .abort_handle();
        let session = Arc::new(FtpSession {
            ctx: ctx.clone(),
            secure,
            mlsd,
            timeout,
            peer,
            data_tls,
            control: tokio::sync::Mutex::new(Some(Control { writer, replies })),
            closed_tx,
            closed,
            shutdown: CancellationToken::new(),
            reader,
            failure,
            last_activity: StdMutex::new(Instant::now()),
            use_pasv: AtomicBool::new(false),
            list_mode: AtomicU8::new(LIST_UNKNOWN),
        });
        if ctx.options.keep_alive {
            tokio::spawn(keep_alive(Arc::downgrade(&session)));
        }
        Ok(session)
    }

    /// Resolves once the connection is gone: closed by us, by the server or by a network error.
    pub fn closed(&self) -> impl Future<Output = ()> + Send + 'static {
        let mut rx = self.closed.clone();
        async move {
            let _ = rx.wait_for(|closed| *closed).await;
        }
    }

    /// Marks the session closed without waiting for the command lock.
    fn shut(&self) {
        self.shutdown.cancel();
        self.reader.abort();
        self.closed_tx.send_replace(true);
    }

    fn touch(&self) {
        *self.last_activity.lock().unwrap() = Instant::now();
    }

    /// True once a data connection presented a certificate other than the control connection's.
    fn pin_mismatched(&self) -> bool {
        self.data_tls
            .as_ref()
            .is_some_and(|tls| tls.verifier.mismatched())
    }

    /// Takes the command lock (one command at a time) for one operation.
    async fn begin(&self) -> Result<tokio::sync::MutexGuard<'_, Option<Control>>> {
        let mut guard = self.control.lock().await;
        if self.is_closed() || guard.is_none() {
            *guard = None;
            return Err(SessionError::Transient("Not connected.".into()));
        }
        Ok(guard)
    }

    /// Ends an operation: a cancel or a connection error closes the session (the replies could
    /// no longer be matched to the commands); the sockets close with the guard's `Control`.
    fn end<T>(&self, guard: &mut Option<Control>, result: Result<T>) -> Result<T> {
        self.touch();
        if matches!(result, Err(SessionError::Cancelled(_))) {
            self.shut();
        }
        if self.is_closed() {
            *guard = None;
        }
        result
    }

    async fn send(&self, control: &mut Control, command: &str, quiet: bool) -> Result<Reply> {
        // Replies nobody asked for (e.g. "421 Timeout") would be taken as this command's reply.
        while let Ok(stale) = control.replies.try_recv() {
            if stale.code == 421 {
                self.shut();
                return Err(reply_error(&stale));
            }
        }
        if !quiet {
            (self.ctx.log)(LogKind::Command, command.to_owned());
        }
        let line = format!("{command}\r\n");
        let write = timed(self.timeout, async {
            control.writer.write_all(line.as_bytes()).await?;
            control.writer.flush().await
        });
        let written = tokio::select! {
            r = write => r,
            _ = self.shutdown.cancelled() => Err(closed_error()),
        };
        if let Err(e) = written {
            self.shut();
            return Err(e);
        }
        self.reply(control, quiet).await
    }

    async fn reply(&self, control: &mut Control, quiet: bool) -> Result<Reply> {
        let wait = async {
            if self.timeout.is_zero() {
                Ok(control.replies.recv().await)
            } else {
                tokio::time::timeout(self.timeout, control.replies.recv()).await
            }
        };
        let reply = tokio::select! {
            r = wait => r,
            _ = self.shutdown.cancelled() => Ok(None),
        };
        match reply {
            Ok(Some(reply)) => {
                if !quiet {
                    (self.ctx.log)(LogKind::Response, reply.text.clone());
                }
                if reply.code == 421 {
                    self.shut();
                }
                Ok(reply)
            }
            Ok(None) => {
                self.shut();
                match self.failure.lock().unwrap().clone() {
                    // A protocol violation (a reply too long, not FTP): retrying cannot help.
                    Some(why) => Err(SessionError::Permanent(why)),
                    None => Err(closed_error()),
                }
            }
            Err(_) => {
                self.shut();
                Err(timeout_error())
            }
        }
    }

    async fn expect(
        &self,
        control: &mut Control,
        command: &str,
        ok: impl Fn(u16) -> bool,
    ) -> Result<Reply> {
        let reply = self.send(control, command, false).await?;
        if ok(reply.code) {
            Ok(reply)
        } else {
            Err(reply_error(&reply))
        }
    }

    /// EPSV, or PASV once EPSV failed; connects to the control connection's address.
    async fn passive(&self, control: &mut Control) -> Result<TcpStream> {
        let mut port = None;
        if !self.use_pasv.load(Ordering::SeqCst) {
            let reply = self.send(control, "EPSV", false).await?;
            if reply.code == 229 {
                port = parse_epsv(&reply.text);
            }
            if port.is_none() {
                self.use_pasv.store(true, Ordering::SeqCst);
            }
        }
        let port = match port {
            Some(p) => p,
            None => {
                let reply = self.expect(control, "PASV", |c| c == 227).await?;
                parse_pasv(&reply.text).ok_or_else(|| {
                    SessionError::Transient(format!(
                        "Invalid passive mode reply: {}",
                        reply.one_line()
                    ))
                })?
            }
        };
        let connect = timed(self.timeout, TcpStream::connect((self.peer, port)));
        let tcp = tokio::select! {
            r = connect => r?,
            _ = self.shutdown.cancelled() => return Err(closed_error()),
        };
        let _ = tcp.set_nodelay(true);
        Ok(tcp)
    }

    /// Sends a transfer command on an open passive connection and returns the data stream once
    /// the server accepted it (1xx) and, for FTPS, the pinned TLS handshake passed. The
    /// handshake runs alongside the wait for the reply: some servers start TLS only after the
    /// command, others before they answer.
    async fn start_transfer(
        &self,
        control: &mut Control,
        tcp: TcpStream,
        command: &str,
    ) -> Result<BoxIo> {
        let Some(tls) = &self.data_tls else {
            let reply = self.send(control, command, false).await?;
            return match reply.code {
                100..=199 => Ok(Box::new(tcp)),
                _ => Err(reply_error(&reply)),
            };
        };
        let handshake = async {
            timed(self.timeout, tls.connector.connect(tls.name.clone(), tcp))
                .await
                .map_err(|e| {
                    if tls.verifier.mismatched() {
                        pin_error()
                    } else {
                        e
                    }
                })
        };
        let mut handshake = std::pin::pin!(handshake);
        let mut done = None;
        let reply = {
            let send = self.send(control, command, false);
            let mut send = std::pin::pin!(send);
            tokio::select! {
                r = &mut send => r?,
                h = &mut handshake => {
                    done = Some(h);
                    send.await?
                }
            }
        };
        if !(100..200).contains(&reply.code) {
            if let Some(Err(e)) = done {
                if tls.verifier.mismatched() {
                    return Err(e);
                }
            }
            return Err(reply_error(&reply));
        }
        let stream = match done {
            Some(h) => h,
            None => {
                tokio::select! {
                    h = handshake => h,
                    _ = self.shutdown.cancelled() => Err(closed_error()),
                }
            }
        };
        match stream {
            Ok(s) => Ok(Box::new(s)),
            Err(e) => {
                // The server still waits on this transfer: the control stream is out of step.
                self.shut();
                Err(e)
            }
        }
    }

    /// The reply after the data connection is done (226/250).
    async fn finish(&self, control: &mut Control) -> Result<()> {
        let reply = self.reply(control, false).await?;
        if (200..300).contains(&reply.code) {
            Ok(())
        } else {
            Err(reply_error(&reply))
        }
    }

    async fn read_data(&self, data: &mut BoxIo, buf: &mut [u8]) -> Result<usize> {
        let read = async {
            match data.read(buf).await {
                // A server that closes without TLS close_notify: the final reply tells
                // whether everything arrived.
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(0),
                other => other,
            }
        };
        tokio::select! {
            r = timed(self.timeout, read) => r,
            _ = self.shutdown.cancelled() => Err(closed_error()),
        }
    }

    async fn list_raw(&self, control: &mut Control, path: &str) -> Result<Vec<FileEntry>> {
        let path = check_arg(path)?;
        let now = chrono::Utc::now().timestamp_millis();
        let commands: &[(&str, u8)] = if self.mlsd {
            &[("MLSD", LIST_UNKNOWN)]
        } else {
            match self.list_mode.load(Ordering::SeqCst) {
                LIST_A => &[("LIST -a", LIST_A)],
                LIST_PLAIN => &[("LIST", LIST_PLAIN)],
                _ => &[("LIST -a", LIST_A), ("LIST", LIST_PLAIN)],
            }
        };
        let mut last_error = None;
        for (i, (command, mode)) in commands.iter().enumerate() {
            let tcp = self.passive(control).await?;
            let line = if path.is_empty() {
                (*command).to_owned()
            } else {
                format!("{command} {path}")
            };
            let mut data = match self.start_transfer(control, tcp, &line).await {
                Ok(d) => d,
                // Fall back only on a refused command: never after a certificate pin mismatch or
                // on a closed session, where the next try would hide the real error.
                Err(e @ SessionError::Permanent(_))
                    if i + 1 < commands.len() && !self.is_closed() && !self.pin_mismatched() =>
                {
                    last_error = Some(e);
                    continue;
                }
                Err(e) => return Err(e),
            };
            let mut listing = ListingReader::new(self.mlsd, now);
            let mut buf = vec![0u8; CHUNK];
            loop {
                let n = self.read_data(&mut data, &mut buf).await?;
                if n == 0 {
                    break;
                }
                if let Err(e) = listing.push(&buf[..n]) {
                    // The server is still sending and its final reply would come out of step.
                    self.shut();
                    return Err(e);
                }
            }
            drop(data);
            self.finish(control).await?;
            if *mode != LIST_UNKNOWN {
                self.list_mode.store(*mode, Ordering::SeqCst);
            }
            return listing.finish();
        }
        Err(last_error.unwrap_or_else(closed_error))
    }
}

type ReplySender = mpsc::Sender<Reply>;
type ReplyReceiver = mpsc::Receiver<Reply>;

fn reply_channel() -> (ReplySender, ReplyReceiver) {
    mpsc::channel(REPLY_QUEUE)
}

/// Reads replies off the control connection until it closes.
async fn read_replies<R: AsyncRead + Unpin>(
    read: R,
    tx: ReplySender,
    closed: Arc<watch::Sender<bool>>,
    log: super::session::LogSink,
    failure: Arc<StdMutex<Option<String>>>,
) {
    let mut read = BufReader::new(read);
    loop {
        match read_reply(&mut read).await {
            Ok(reply) => {
                // Waits while the queue is full: the server's writes then block.
                if tx.send(reply).await.is_err() {
                    break;
                }
            }
            Err(e) => {
                if e.kind() == io::ErrorKind::InvalidData {
                    // Not FTP (or a hostile server): the waiting command reports why.
                    *failure.lock().unwrap() = Some(e.to_string());
                }
                if e.kind() != io::ErrorKind::UnexpectedEof {
                    log(LogKind::Error, e.to_string());
                }
                break;
            }
        }
    }
    closed.send_replace(true);
}

/// Sends NOOP after 30 s without a command, so servers and NAT routers keep an idle connection.
async fn keep_alive(session: Weak<FtpSession>) {
    let mut tick = tokio::time::interval(KEEPALIVE_CHECK);
    tick.tick().await;
    loop {
        tick.tick().await;
        let Some(s) = session.upgrade() else { return };
        if s.is_closed() {
            return;
        }
        if s.last_activity.lock().unwrap().elapsed() < KEEPALIVE_IDLE {
            continue;
        }
        // Busy means not idle: skip this round.
        let Ok(mut guard) = s.control.try_lock() else {
            continue;
        };
        if let Some(control) = guard.as_mut() {
            let _ = s.send(control, "NOOP", true).await;
        }
        s.touch();
        if s.is_closed() {
            *guard = None;
        }
    }
}

#[async_trait]
impl RemoteSession for FtpSession {
    fn site(&self) -> &Site {
        &self.ctx.site
    }

    fn secure(&self) -> bool {
        self.secure
    }

    fn is_closed(&self) -> bool {
        self.shutdown.is_cancelled() || *self.closed.borrow()
    }

    async fn close(&self) {
        self.shut();
        *self.control.lock().await = None;
    }

    async fn pwd(&self) -> Result<String> {
        let mut guard = self.begin().await?;
        let result = async {
            let c = guard.as_mut().ok_or_else(closed_error)?;
            let reply = self.expect(c, "PWD", |code| code == 257).await?;
            parse_pwd(&reply.text).ok_or_else(|| {
                SessionError::Transient(format!("Invalid PWD reply: {}", reply.one_line()))
            })
        }
        .await;
        self.end(&mut guard, result)
    }

    async fn list(&self, path: &str) -> Result<Vec<FileEntry>> {
        let mut guard = self.begin().await?;
        let result = async {
            let c = guard.as_mut().ok_or_else(closed_error)?;
            self.list_raw(c, path).await
        }
        .await;
        let entries = self.end(&mut guard, result)?;
        (self.ctx.log)(
            LogKind::Status,
            format!("Directory listing of \"{path}\" successful"),
        );
        Ok(entries)
    }

    async fn stat(&self, path: &str) -> Result<Option<RemoteStat>> {
        let path = check_arg(path)?;
        let mut guard = self.begin().await?;
        let result = async {
            let c = guard.as_mut().ok_or_else(closed_error)?;
            let reply = self.send(c, &format!("SIZE {path}"), false).await?;
            let size = match reply.code {
                213 => reply_value(&reply).parse::<u64>().ok(),
                500..=599 => return Ok(None),
                _ => return Err(reply_error(&reply)),
            };
            // MDTM is optional.
            let reply = self.send(c, &format!("MDTM {path}"), false).await?;
            let modified = if reply.code == 213 {
                parse_mlsd_time(reply_value(&reply))
            } else {
                None
            };
            Ok(Some(RemoteStat { size, modified }))
        }
        .await;
        self.end(&mut guard, result)
    }

    async fn mkdir(&self, path: &str) -> Result<()> {
        self.simple(&format!("MKD {}", check_arg(path)?)).await
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let (from, to) = (check_arg(from)?, check_arg(to)?);
        let mut guard = self.begin().await?;
        let result = async {
            let c = guard.as_mut().ok_or_else(closed_error)?;
            self.expect(c, &format!("RNFR {from}"), |code| code == 350)
                .await?;
            self.expect(c, &format!("RNTO {to}"), |code| (200..300).contains(&code))
                .await
                .map(drop)
        }
        .await;
        self.end(&mut guard, result)
    }

    async fn delete_file(&self, path: &str) -> Result<()> {
        self.simple(&format!("DELE {}", check_arg(path)?)).await
    }

    async fn remove_directory(&self, path: &str) -> Result<()> {
        self.simple(&format!("RMD {}", check_arg(path)?)).await
    }

    async fn chmod(&self, path: &str, mode: u32) -> Result<()> {
        self.simple(&format!(
            "SITE CHMOD {} {}",
            permissions::octal(mode),
            check_arg(path)?
        ))
        .await
    }

    async fn raw_command(&self, cmd: &str) -> Result<String> {
        let command = check_arg(cmd.trim())?;
        let mut guard = self.begin().await?;
        let result = async {
            let c = guard.as_mut().ok_or_else(closed_error)?;
            Ok(self.send(c, command, false).await?.text)
        }
        .await;
        self.end(&mut guard, result)
    }

    async fn download(
        &self,
        remote: &str,
        local: &Path,
        offset: u64,
        cancel: CancellationToken,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<()> {
        let remote = check_arg(remote)?;
        if cancel.is_cancelled() {
            return Err(SessionError::cancelled());
        }
        let mut guard = self.begin().await?;
        let work = async {
            let c = guard.as_mut().ok_or_else(closed_error)?;
            self.download_raw(c, remote, local, offset, &cancel, progress)
                .await
        };
        let result = tokio::select! {
            r = work => r,
            _ = cancel.cancelled() => Err(SessionError::cancelled()),
        };
        self.end(&mut guard, result)
    }

    async fn upload(
        &self,
        local: &Path,
        remote: &str,
        offset: u64,
        cancel: CancellationToken,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<()> {
        let remote = check_arg(remote)?;
        if cancel.is_cancelled() {
            return Err(SessionError::cancelled());
        }
        let mut guard = self.begin().await?;
        let work = async {
            let c = guard.as_mut().ok_or_else(closed_error)?;
            self.upload_raw(c, local, remote, offset, &cancel, progress)
                .await
        };
        let result = tokio::select! {
            r = work => r,
            _ = cancel.cancelled() => Err(SessionError::cancelled()),
        };
        self.end(&mut guard, result)
    }
}

/// Whether a refused command is one the server does not know or support (500, 502, 504).
fn command_unknown(reply: &str) -> bool {
    ["500", "502", "504"].iter().any(|c| reply.starts_with(c))
}

/// The text after the reply code ("213 1000" → "1000").
fn reply_value(reply: &Reply) -> &str {
    reply.text.get(4..).unwrap_or("").trim()
}

impl FtpSession {
    fn restarting(&self, remote: &str) {
        (self.ctx.log)(
            LogKind::Status,
            format!("The server cannot resume transfers; starting {remote} again."),
        );
    }

    /// One command that must succeed (2xx).
    async fn simple(&self, command: &str) -> Result<()> {
        let mut guard = self.begin().await?;
        let result = async {
            let c = guard.as_mut().ok_or_else(closed_error)?;
            self.expect(c, command, |code| (200..300).contains(&code))
                .await
                .map(drop)
        }
        .await;
        self.end(&mut guard, result)
    }

    async fn download_raw(
        &self,
        c: &mut Control,
        remote: &str,
        local: &Path,
        offset: u64,
        cancel: &CancellationToken,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<()> {
        let tcp = self.passive(c).await?;
        let mut offset = offset;
        if offset > 0 {
            match self
                .expect(c, &format!("REST {offset}"), |code| code == 350)
                .await
            {
                Ok(_) => {}
                // This server cannot resume: every retry would fail the same way, so start over.
                Err(SessionError::Permanent(_)) => {
                    self.restarting(remote);
                    offset = 0;
                }
                Err(e) => return Err(e),
            }
        }
        let mut data = self
            .start_transfer(c, tcp, &format!("RETR {remote}"))
            .await?;
        // Opened once the server accepted RETR, so a missing remote file leaves nothing behind.
        let file = async {
            if offset > 0 {
                let mut f = tokio::fs::OpenOptions::new()
                    .write(true)
                    .open(local)
                    .await?;
                f.seek(io::SeekFrom::Start(offset)).await?;
                Ok::<_, io::Error>(f)
            } else {
                tokio::fs::File::create(local).await
            }
        }
        .await;
        let file = match file {
            Ok(f) => f,
            Err(e) => {
                // The server is already sending: the control stream is out of step.
                self.shut();
                return Err(e.into());
            }
        };
        let mut out = BufWriter::with_capacity(1 << 20, file);
        let mut throttle = Throttle::new(self.ctx.options.download_limit);
        let mut buf = vec![0u8; CHUNK];
        let mut done = offset;
        let copied: Result<()> = async {
            loop {
                let n = self.read_data(&mut data, &mut buf).await?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n]).await?;
                done += n as u64;
                progress(done);
                pace(&mut throttle, n, cancel).await?;
            }
            out.flush().await?;
            Ok(())
        }
        .await;
        if let Err(e) = copied {
            // The server may still be sending: the control stream is out of step.
            self.shut();
            return Err(e);
        }
        drop(data);
        self.finish(c).await
    }

    async fn upload_raw(
        &self,
        c: &mut Control,
        local: &Path,
        remote: &str,
        offset: u64,
        cancel: &CancellationToken,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<()> {
        let mut file = tokio::fs::File::open(local).await?;
        let mut offset = offset;
        let mut appending = None;
        if offset > 0 {
            let tcp = self.passive(c).await?;
            let command = format!("APPE {remote}");
            appending = match self.start_transfer(c, tcp, &command).await {
                Ok(data) => Some(data),
                // Only "I don't know that command": a refusal for another reason (no permission) stands.
                Err(SessionError::Permanent(m)) if command_unknown(&m) => {
                    self.restarting(remote);
                    offset = 0;
                    None
                }
                Err(e) => return Err(e),
            };
        }
        let mut data = match appending {
            Some(data) => {
                file.seek(io::SeekFrom::Start(offset)).await?;
                data
            }
            None => {
                let tcp = self.passive(c).await?;
                self.start_transfer(c, tcp, &format!("STOR {remote}"))
                    .await?
            }
        };
        let mut throttle = Throttle::new(self.ctx.options.upload_limit);
        let mut buf = vec![0u8; CHUNK];
        let mut done = offset;
        let copied: Result<()> = async {
            loop {
                let n = file.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                let write = timed(self.timeout, data.write_all(&buf[..n]));
                tokio::select! {
                    r = write => r?,
                    _ = self.shutdown.cancelled() => return Err(closed_error()),
                }
                done += n as u64;
                progress(done);
                pace(&mut throttle, n, cancel).await?;
            }
            // TLS close_notify, then FIN: the server knows the file is complete. Then wait for
            // the server to close its side: closing a socket with unread data (the server's
            // close_notify) sends a reset, which can make the server drop the file's last bytes.
            timed(self.timeout, data.shutdown()).await?;
            let mut rest = [0u8; 512];
            while self.read_data(&mut data, &mut rest).await? > 0 {}
            Ok(())
        }
        .await;
        if let Err(e) = copied {
            self.shut();
            return Err(e);
        }
        drop(data);
        self.finish(c).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::certificates::CertificateStore;
    use crate::store::known_hosts::KnownHostsStore;
    use crate::store::tls_hosts::TlsHostsStore;
    use crate::types::ServerProtocol;
    use std::sync::Mutex;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

    fn cert(name: &str) -> Vec<u8> {
        rcgen::generate_simple_self_signed(vec![name.to_owned()])
            .unwrap()
            .cert
            .der()
            .to_vec()
    }

    fn verify(v: &PinningVerifier, der: &[u8]) -> std::result::Result<(), rustls::Error> {
        v.verify_server_cert(
            &CertificateDer::from(der.to_vec()),
            &[],
            &ServerName::try_from("localhost").unwrap(),
            &[],
            UnixTime::now(),
        )
        .map(drop)
    }

    #[test]
    fn data_connections_accept_only_the_control_certificate() {
        let a = cert("localhost");
        let b = cert("localhost");
        let (pin, _) = fingerprint(&a);
        let v = PinningVerifier::data(pin, crypto_provider());
        assert!(verify(&v, &a).is_ok());
        assert!(!v.mismatched());
        assert!(verify(&v, &b).is_err());
        assert!(v.mismatched());
    }

    #[test]
    fn the_control_verifier_records_instead_of_failing() {
        let a = cert("localhost");
        let v = PinningVerifier::control(crypto_provider());
        assert!(v.seen().is_none());
        assert!(verify(&v, &a).is_ok());
        let seen = v.seen().unwrap();
        assert_eq!(seen.der, a);
        assert_eq!(seen.sha256, fingerprint(&a).0);
        assert_eq!(seen.fingerprint.len(), 32 * 3 - 1);
        assert!(seen
            .fingerprint
            .chars()
            .all(|c| c == ':' || c.is_ascii_hexdigit()));
        assert!(seen.error.as_deref().unwrap().contains("self-signed"));
    }

    fn ctx(dir: &Path, trust: bool) -> SessionContext {
        struct No;
        #[async_trait]
        impl super::super::session::Prompter for No {
            async fn ask(&self, _: PromptRequest) -> serde_json::Value {
                serde_json::Value::Null
            }
        }
        let site = crate::site::make_site(crate::site::SiteFields {
            server_protocol: Some(ServerProtocol::Ftp),
            host: Some("ftp.example.com".into()),
            port: Some(21),
            trust_invalid_certificate: Some(trust),
            ..Default::default()
        });
        SessionContext {
            site,
            password: String::new(),
            options: super::super::session::SessionOptions {
                connect_timeout: Duration::from_secs(5),
                keep_alive: false,
                download_limit: 0,
                upload_limit: 0,
                require_tls: false,
            },
            prompter: Arc::new(No),
            log: Arc::new(|_, _| {}),
            host_keys: Arc::new(KnownHostsStore::open(dir)),
            certificates: Arc::new(CertificateStore::open(dir)),
            tls_hosts: Arc::new(TlsHostsStore::open(dir)),
            on_trust_certificate: Arc::new(|_| {}),
        }
    }

    fn seen(der: &[u8], error: Option<&str>) -> SeenCertificate {
        let (sha256, fingerprint) = fingerprint(der);
        SeenCertificate {
            der: der.to_vec(),
            fingerprint,
            sha256,
            error: error.map(str::to_owned),
        }
    }

    #[test]
    fn certificate_errors_read_as_plain_sentences() {
        use rustls::{CertificateError as C, Error as E, OtherError};
        use std::sync::Arc;
        let host = "files.example.com";
        let wrap = |e: webpki::Error| E::InvalidCertificate(C::Other(OtherError(Arc::new(e))));
        let cases = [
            (
                wrap(webpki::Error::CaUsedAsEndEntity),
                "The certificate is issued to a certificate authority, not to a server. Self-signed certificates often look like this.",
            ),
            (
                wrap(webpki::Error::UnsupportedCertVersion),
                "The certificate uses an old format (X.509 version 1) that cannot be checked.",
            ),
            (
                E::InvalidCertificate(C::UnknownIssuer),
                "The certificate is self-signed or not issued by a trusted authority.",
            ),
            (E::InvalidCertificate(C::Expired), "The certificate has expired."),
            (
                E::InvalidCertificate(C::NotValidForName),
                "The certificate is not valid for files.example.com.",
            ),
            (E::InvalidCertificate(C::BadEncoding), "The certificate is malformed."),
            (
                E::InvalidCertificate(C::InvalidPurpose),
                "The certificate is not meant for a server.",
            ),
            (
                E::General("something new".into()),
                "The certificate could not be verified.",
            ),
        ];
        for (error, text) in cases {
            let plain = describe_verify_error(&error, host);
            assert_eq!(plain, text, "{error:?}");
            assert!(
                !plain.contains("Error") && !plain.contains("Other("),
                "no technical text: {plain}"
            );
        }
    }

    #[test]
    fn same_pinned_certificate_passes_and_a_different_one_is_changed() {
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), true);
        let a = seen(&cert("a"), Some("self-signed"));
        let b = seen(&cert("b"), Some("self-signed"));
        c.certificates
            .trust("ftp.example.com", 21, &a.fingerprint, true)
            .unwrap();
        assert_eq!(decide_certificate(&c, &a), CertificateDecision::Trusted);
        assert_eq!(
            decide_certificate(&c, &b),
            CertificateDecision::Ask { changed: true }
        );
        // A verified certificate never asks.
        let ok = seen(&cert("c"), None);
        assert_eq!(decide_certificate(&c, &ok), CertificateDecision::Trusted);
    }

    #[test]
    fn an_unknown_certificate_is_asked_about() {
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), false);
        let a = seen(&cert("a"), Some("self-signed"));
        assert_eq!(
            decide_certificate(&c, &a),
            CertificateDecision::Ask { changed: false }
        );
    }

    #[test]
    fn a_legacy_trusted_site_pins_the_current_certificate() {
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), true);
        let a = seen(&cert("a"), Some("self-signed"));
        assert_eq!(decide_certificate(&c, &a), CertificateDecision::Trusted);
        assert!(c.certificates.has_pin("ftp.example.com", 21));
        let b = seen(&cert("b"), Some("self-signed"));
        assert_eq!(
            decide_certificate(&c, &b),
            CertificateDecision::Ask { changed: true }
        );
    }

    #[test]
    fn describes_a_certificate_like_node() {
        let der = cert("localhost");
        let (subject, issuer, from, to) = describe_certificate(&der);
        assert!(subject.contains("CN="), "{subject}");
        assert!(issuer.contains("CN="), "{issuer}");
        assert!(
            from.ends_with(" GMT") && to.ends_with(" GMT"),
            "{from} {to}"
        );
    }

    #[test]
    fn parses_passive_and_pwd_replies() {
        assert_eq!(
            parse_epsv("229 Entering Extended Passive Mode (|||6446|)"),
            Some(6446)
        );
        assert_eq!(parse_epsv("229 nonsense"), None);
        assert_eq!(
            parse_pasv("227 Entering Passive Mode (192,168,1,2,19,137)"),
            Some(19 * 256 + 137)
        );
        assert_eq!(parse_pasv("227 Entering Passive Mode (1,2,3)"), None);
        // Multi-byte text right after the code must not panic.
        assert_eq!(parse_pasv("227é"), None);
        assert_eq!(parse_pasv("22é"), None);
        assert_eq!(parse_pasv("227Ü(1,2,3,4,0,21)"), Some(21));
        assert_eq!(parse_epsv("229 é(|||é|)"), None);
        assert_eq!(parse_pwd("257 \"é"), None);
        assert_eq!(
            parse_pwd(r#"257 "/a ""b"" c" is the current directory"#).as_deref(),
            Some(r#"/a "b" c"#)
        );
        assert_eq!(parse_pwd("257 no quotes"), None);
    }

    #[tokio::test]
    async fn reads_single_and_multi_line_replies() {
        let data: &[u8] =
            b"220 hello\r\n211-Features:\r\n MLST type*;\r\n UTF8\r\n211 End\r\n500 bad\xff\r\n";
        let mut r = BufReader::new(data);
        let a = read_reply(&mut r).await.unwrap();
        assert_eq!((a.code, a.text.as_str()), (220, "220 hello"));
        let b = read_reply(&mut r).await.unwrap();
        assert_eq!(b.code, 211);
        assert_eq!(b.text.lines().count(), 4);
        let c = read_reply(&mut r).await.unwrap();
        assert_eq!(c.code, 500);
        assert!(c.text.ends_with('\u{FFFD}'));
        assert_eq!(
            read_reply(&mut r).await.unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        let mut bad = BufReader::new(&b"hello\r\n"[..]);
        assert!(read_reply(&mut bad).await.is_err());
    }

    fn read_listing(chunks: &[&[u8]], set: impl Fn(&mut ListingReader)) -> Result<Vec<FileEntry>> {
        let mut r = ListingReader::new(true, 0);
        set(&mut r);
        for c in chunks {
            r.push(c)?;
        }
        r.finish()
    }

    #[test]
    fn listings_are_read_line_by_line_however_they_arrive() {
        let listing = b"type=file; a\r\ntype=cdir; .\r\ntype=file; \xc3\xa9t\xc3\xa9\ntype=dir; c";
        let whole = read_listing(&[listing], |_| {}).unwrap();
        let names: Vec<&str> = whole.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["a", "\u{e9}t\u{e9}", "c"]);
        // One byte at a time: a line break or a letter may be cut anywhere.
        let bytes: Vec<&[u8]> = listing.chunks(1).collect();
        assert_eq!(read_listing(&bytes, |_| {}).unwrap(), whole);
        assert!(read_listing(&[], |_| {}).unwrap().is_empty());
    }

    #[test]
    fn listings_stop_at_every_cap() {
        let listing: &[u8] = b"type=file; aaaa\r\ntype=file; bbbb\r\ntype=file; cccc\r\n";
        assert_eq!(
            read_listing(&[listing], |r| r.max_entries = 3)
                .unwrap()
                .len(),
            3
        );
        let too_many = read_listing(&[listing], |r| r.max_entries = 2).unwrap_err();
        assert!(
            too_many.to_string().contains("too large to list"),
            "{too_many}"
        );
        let too_much = read_listing(&[listing], |r| r.max_text = 11).unwrap_err();
        assert!(too_much.is_permanent() && too_much.to_string().contains("too large"));
        // Bytes received count also when no line is an entry.
        let endless = read_listing(&[b"x\r\n"], |r| r.received = MAX_LIST_BYTES).unwrap_err();
        assert!(endless.is_permanent());
        // A line without an end does not grow for ever.
        let part = vec![b'x'; CHUNK];
        let long = read_listing(&[&part, &part], |_| {}).unwrap_err();
        assert!(long.to_string().contains("too long"), "{long}");
    }

    #[test]
    fn twenty_thousand_entries_are_read_quickly() {
        let big: Vec<u8> = (0..20_000)
            .flat_map(|i| format!("type=file;size=1; f{i}\r\n").into_bytes())
            .collect();
        let start = std::time::Instant::now();
        let chunks: Vec<&[u8]> = big.chunks(CHUNK).collect();
        assert_eq!(read_listing(&chunks, |_| {}).unwrap().len(), 20_000);
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn tls_errors_read_as_plain_sentences() {
        use rustls::{AlertDescription as A, Error as E, InvalidMessage, PeerIncompatible};
        for (error, text) in [
            (E::AlertReceived(A::HandshakeFailure), "TLS 1.2 or newer"),
            (E::AlertReceived(A::ProtocolVersion), "TLS 1.2 or newer"),
            (
                E::PeerIncompatible(PeerIncompatible::ServerDoesNotSupportTls12Or13),
                "TLS 1.2 or newer",
            ),
            (
                E::AlertReceived(A::CertificateRequired),
                "client certificate",
            ),
            (E::AlertReceived(A::InternalError), "ended the encrypted"),
            (
                E::InvalidMessage(InvalidMessage::InvalidContentType),
                "encryption setting",
            ),
            (E::General("odd".into()), "(TLS) failed"),
        ] {
            let raw = error.to_string();
            let got = io_error(io::Error::new(io::ErrorKind::InvalidData, error));
            assert!(got.to_string().contains(text), "{raw}: {got}");
            assert!(!got.to_string().contains(&raw), "{got}");
            assert!(!got.is_permanent(), "a retry may still help");
        }
        let other = io_error(io::Error::new(io::ErrorKind::TimedOut, "slow"));
        assert_eq!(other.to_string(), "slow");
    }

    #[tokio::test]
    async fn refuses_a_reply_over_the_byte_cap() {
        // 200 lines of 8 KiB: under the line and line-count limits, over 1 MiB in all.
        let mut data = b"211-start\r\n".to_vec();
        for _ in 0..200 {
            data.push(b' ');
            data.extend(std::iter::repeat_n(b'x', 8 * 1024));
            data.extend_from_slice(b"\r\n");
        }
        data.extend_from_slice(b"211 end\r\n");
        let Err(err) = read_reply(&mut BufReader::new(&data[..])).await else {
            panic!("a reply of {} bytes was accepted", data.len());
        };
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("too long"), "{err}");
        // A normal multi-line reply of some size still passes.
        let mut ok = b"211-start\r\n".to_vec();
        for _ in 0..50 {
            ok.extend_from_slice(b" feature\r\n");
        }
        ok.extend_from_slice(b"211 end\r\n");
        assert_eq!(
            read_reply(&mut BufReader::new(&ok[..])).await.unwrap().code,
            211
        );
    }

    #[tokio::test]
    async fn unread_replies_stop_the_server_instead_of_filling_memory() {
        // A server that streams unsolicited replies while no command waits: once the queue is
        // full the reader stops reading, so the server's writes block (TCP backpressure).
        let (client, mut server) = tokio::io::duplex(1024);
        let (tx, mut rx) = reply_channel();
        let (closed, _closed_rx) = watch::channel(false);
        let log: super::super::session::LogSink = Arc::new(|_, _| {});
        let failure = Arc::new(StdMutex::new(None));
        tokio::spawn(read_replies(client, tx, Arc::new(closed), log, failure));
        let flood = tokio::spawn(async move {
            for _ in 0..100_000 {
                server.write_all(b"200 ok\r\n").await?;
            }
            io::Result::Ok(server)
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(
            !flood.is_finished(),
            "the reader kept reading with nobody waiting"
        );
        // Taking the replies lets the server go on.
        let mut taken = 0;
        while taken < 100_000 {
            match tokio::time::timeout(Duration::from_secs(5), rx.recv()).await {
                Ok(Some(r)) => {
                    assert_eq!(r.code, 200);
                    taken += 1;
                }
                other => panic!("stopped after {taken} replies: {other:?}"),
            }
        }
        assert!(flood.await.unwrap().is_ok());
    }

    #[test]
    fn classifies_replies_and_refuses_line_breaks() {
        let r = |code| Reply {
            code,
            text: format!("{code} x"),
        };
        assert!(reply_error(&r(550)).is_permanent());
        assert!(reply_error(&r(530)).is_permanent());
        assert!(!reply_error(&r(421)).is_permanent());
        assert!(!reply_error(&r(150)).is_permanent());
        assert!(check_arg("/a b").is_ok());
        assert!(check_arg("/a\r\nDELE x").is_err());
        assert!(check_arg("a\0").is_err());
    }

    /// A plain FTP server for one session: knows one file and neither resumes downloads (REST) nor
    /// appends (APPE). Returns its port and the commands it gets.
    async fn server_without_resume(
        content: &'static [u8],
    ) -> (u16, Arc<Mutex<Vec<String>>>, Arc<Mutex<Vec<u8>>>) {
        use tokio::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stored = Arc::new(Mutex::new(Vec::new()));
        let (log, sink) = (seen.clone(), stored.clone());
        tokio::spawn(async move {
            let (mut io, _) = listener.accept().await.unwrap();
            let (r, mut w) = io.split();
            let mut lines = BufReader::new(r).lines();
            w.write_all(b"220 ready\r\n").await.unwrap();
            let mut data: Option<TcpListener> = None;
            while let Ok(Some(line)) = lines.next_line().await {
                log.lock().unwrap().push(line.clone());
                let reply = match line.split(' ').next().unwrap_or_default() {
                    "USER" => "331 password".to_owned(),
                    "PASS" => "230 in".into(),
                    "PWD" => "257 \"/\"".into(),
                    "TYPE" => "200 ok".into(),
                    "EPSV" => {
                        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
                        let port = l.local_addr().unwrap().port();
                        data = Some(l);
                        format!("229 ok (|||{port}|)")
                    }
                    verb @ ("RETR" | "STOR") => {
                        let (mut d, _) = data.take().unwrap().accept().await.unwrap();
                        w.write_all(b"150 go\r\n").await.unwrap();
                        if verb == "RETR" {
                            d.write_all(content).await.unwrap();
                            d.shutdown().await.unwrap();
                        } else {
                            let mut got = Vec::new();
                            d.read_to_end(&mut got).await.unwrap();
                            *sink.lock().unwrap() = got;
                        }
                        "226 done".into()
                    }
                    _ => "502 not implemented".into(),
                };
                w.write_all(format!("{reply}\r\n").as_bytes())
                    .await
                    .unwrap();
            }
        });
        (port, seen, stored)
    }

    async fn plain_session(dir: &Path, port: u16) -> Arc<FtpSession> {
        let mut ctx = ctx(dir, false);
        ctx.site.host = "127.0.0.1".into();
        ctx.site.port = port;
        ctx.site.encryption = FtpEncryption::Plain;
        FtpSession::connect(ctx).await.unwrap()
    }

    #[tokio::test]
    async fn a_server_that_cannot_resume_sends_the_whole_file_again() {
        let dir = tempfile::tempdir().unwrap();
        let (port, seen, _) = server_without_resume(b"complete file").await;
        let s = plain_session(dir.path(), port).await;
        let local = dir.path().join("a.txt");
        std::fs::write(&local, "compl").unwrap();
        s.download("/a.txt", &local, 5, CancellationToken::new(), &|_| {})
            .await
            .unwrap();
        assert_eq!(std::fs::read(&local).unwrap(), b"complete file");
        assert!(seen.lock().unwrap().contains(&"REST 5".to_owned()));
        s.close().await;
    }

    #[tokio::test]
    async fn a_server_that_cannot_append_gets_the_whole_file_again() {
        let dir = tempfile::tempdir().unwrap();
        let (port, _, stored) = server_without_resume(b"").await;
        let s = plain_session(dir.path(), port).await;
        let local = dir.path().join("a.txt");
        std::fs::write(&local, "complete file").unwrap();
        s.upload(&local, "/a.txt", 5, CancellationToken::new(), &|_| {})
            .await
            .unwrap();
        assert_eq!(*stored.lock().unwrap(), b"complete file");
        s.close().await;
    }

    /// aws-lc (TLS and SSH) must take its first random numbers from the operating system. Its default measures the
    /// CPU's timing instead and ends the whole app when that fails, which happens on Windows in virtual machines
    /// (aws/aws-lc-rs issue 1072). The switch is in `.cargo/config.toml`; without that file it would be lost silently.
    #[test]
    fn random_numbers_come_from_the_operating_system() {
        assert_eq!(option_env!("AWS_LC_SYS_NO_JITTER_ENTROPY"), Some("1"));
    }
}
