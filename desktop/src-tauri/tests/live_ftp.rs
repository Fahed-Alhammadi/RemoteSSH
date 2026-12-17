//! FTP and FTPS session tests.
//!
//! The live tests need the throwaway pyftpdlib server from `scripts/test-servers.sh` (run from
//! this folder: `../../scripts/test-servers.sh cargo test --test live_ftp`) and skip when
//! `RSSH_FTP_HOST` is not set. The server's root is a temporary folder of that script; every
//! test works only inside its own fresh folder there and removes it.
//!
//! The certificate-ordering, data-pinning, TLS-lock, timeout and close tests run against a small
//! in-process FTP server instead (they need a server that misbehaves), so they always run.

use async_trait::async_trait;
use remotessh_lib::engine::ftp::FtpSession;
use remotessh_lib::engine::session::{
    CancellationToken, Prompter, RemoteSession, SessionContext, SessionError, SessionOptions,
};
use remotessh_lib::site::{make_site, SiteFields};
use remotessh_lib::store::certificates::CertificateStore;
use remotessh_lib::store::known_hosts::KnownHostsStore;
use remotessh_lib::store::tls_hosts::TlsHostsStore;
use remotessh_lib::types::{
    FtpEncryption, LogKind, LogonType, PromptRequest, ServerProtocol, Site,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Answer = Arc<dyn Fn(&PromptRequest) -> Value + Send + Sync>;

/// Records every question and answers it with `answer`, after `delay`.
struct TestPrompter {
    asked: Mutex<Vec<PromptRequest>>,
    answer: Answer,
    delay: Duration,
}

#[async_trait]
impl Prompter for TestPrompter {
    async fn ask(&self, req: PromptRequest) -> Value {
        self.asked.lock().unwrap().push(req.clone());
        tokio::time::sleep(self.delay).await;
        (self.answer)(&req)
    }
}

impl TestPrompter {
    fn answering(answer: &'static str) -> Arc<Self> {
        Self::with(Duration::ZERO, move |_| json!(answer))
    }

    fn with(
        delay: Duration,
        answer: impl Fn(&PromptRequest) -> Value + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            asked: Mutex::new(Vec::new()),
            answer: Arc::new(answer),
            delay,
        })
    }

    fn asked(&self) -> Vec<PromptRequest> {
        self.asked.lock().unwrap().clone()
    }
}

fn fingerprint_of(req: &PromptRequest) -> String {
    match req {
        PromptRequest::Certificate { fingerprint, .. } => fingerprint.clone(),
        other => panic!("not a certificate question: {other:?}"),
    }
}

fn changed_of(req: &PromptRequest) -> bool {
    match req {
        PromptRequest::Certificate { changed, .. } => changed.unwrap_or(false),
        other => panic!("not a certificate question: {other:?}"),
    }
}

struct Ctx {
    ctx: SessionContext,
    logs: Arc<Mutex<Vec<(LogKind, String)>>>,
    _stores: tempfile::TempDir,
}

fn ftp_site(host: &str, port: u16, user: &str, encryption: FtpEncryption) -> Site {
    make_site(SiteFields {
        server_protocol: Some(ServerProtocol::Ftp),
        host: Some(host.into()),
        port: Some(port),
        user: Some(user.into()),
        logon_type: Some(LogonType::Normal),
        encryption: Some(encryption),
        ..Default::default()
    })
}

fn context(site: Site, password: &str, prompter: Arc<TestPrompter>, timeout: u64) -> Ctx {
    let stores = tempfile::tempdir().unwrap();
    let logs = Arc::new(Mutex::new(Vec::new()));
    let sink = logs.clone();
    let ctx = SessionContext {
        site,
        password: password.into(),
        options: SessionOptions {
            connect_timeout: Duration::from_secs(timeout),
            keep_alive: true,
            download_limit: 0,
            upload_limit: 0,
            require_tls: false,
        },
        prompter,
        log: Arc::new(move |kind, text| sink.lock().unwrap().push((kind, text))),
        host_keys: Arc::new(KnownHostsStore::open(stores.path())),
        certificates: Arc::new(CertificateStore::open(stores.path())),
        tls_hosts: Arc::new(TlsHostsStore::open(stores.path())),
        on_trust_certificate: Arc::new(|_| {}),
    };
    Ctx {
        ctx,
        logs,
        _stores: stores,
    }
}

fn sha(path: &Path) -> Vec<u8> {
    Sha256::digest(std::fs::read(path).unwrap()).to_vec()
}

fn random_file(dir: &Path, name: &str, size: usize) -> PathBuf {
    let mut data = vec![0u8; size];
    let mut x: u32 = 0x9E37_79B9 ^ size as u32;
    for b in data.iter_mut() {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *b = x as u8;
    }
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    path
}

fn no_progress() -> impl Fn(u64) + Send + Sync {
    |_| {}
}

fn unique(prefix: &str) -> String {
    format!(
        "{prefix}-{}",
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    )
}

// ---------------------------------------------------------------------------------------------
// Live tests (pyftpdlib from scripts/test-servers.sh)

struct Env {
    host: String,
    port: u16,
    user: String,
    pass: String,
}

fn live() -> Option<Env> {
    let host = std::env::var("RSSH_FTP_HOST").ok()?;
    Some(Env {
        host,
        port: std::env::var("RSSH_FTP_PORT").unwrap().parse().unwrap(),
        user: std::env::var("RSSH_FTP_USER").unwrap(),
        pass: std::env::var("RSSH_FTP_PASS").unwrap(),
    })
}

macro_rules! live_or_skip {
    () => {
        match live() {
            Some(env) => env,
            None => {
                eprintln!("skipped: RSSH_FTP_HOST is not set");
                return;
            }
        }
    };
}

fn live_site(env: &Env, encryption: FtpEncryption) -> Site {
    ftp_site(&env.host, env.port, &env.user, encryption)
}

/// The same scenario as Electron's `exercise`: listing, transfers with resume and every file
/// operation, in a fresh folder under `base` that is removed again.
async fn exercise(session: &FtpSession, base: &str) {
    let local = tempfile::tempdir().unwrap();
    let local = local.path();
    let dir = format!("{}/{}", base.trim_end_matches('/'), unique("rssh"));
    session.mkdir(&dir).await.unwrap();
    let src = random_file(local, "src.bin", 1_000_000);
    let remote = format!("{dir}/file.bin");

    let last = Arc::new(Mutex::new(0u64));
    let seen = last.clone();
    let progress = move |n: u64| *seen.lock().unwrap() = n;
    session
        .upload(&src, &remote, 0, CancellationToken::new(), &progress)
        .await
        .unwrap();
    assert_eq!(*last.lock().unwrap(), 1_000_000);
    let stat = session.stat(&remote).await.unwrap().unwrap();
    assert_eq!(stat.size, Some(1_000_000));
    assert!(stat.modified.unwrap() > 1_600_000_000_000);
    assert_eq!(session.stat(&format!("{dir}/missing")).await.unwrap(), None);
    let listing = session.list(&dir).await.unwrap();
    assert_eq!(listing.len(), 1, "{listing:?}");
    assert_eq!(listing[0].name, "file.bin");
    assert!(!listing[0].is_directory);
    assert_eq!(listing[0].size, Some(1_000_000));
    assert!(listing[0].modified.unwrap() > 1_600_000_000_000);

    // Full download, then resume a partial one.
    let down = local.join("down.bin");
    session
        .download(&remote, &down, 0, CancellationToken::new(), &no_progress())
        .await
        .unwrap();
    assert_eq!(sha(&down), sha(&src));
    std::fs::OpenOptions::new()
        .write(true)
        .open(&down)
        .unwrap()
        .set_len(300_000)
        .unwrap();
    let first = Arc::new(Mutex::new(None));
    let first_seen = first.clone();
    let resume_progress = move |n: u64| {
        first_seen.lock().unwrap().get_or_insert(n);
    };
    session
        .download(
            &remote,
            &down,
            300_000,
            CancellationToken::new(),
            &resume_progress,
        )
        .await
        .unwrap();
    assert_eq!(sha(&down), sha(&src));
    assert!(first.lock().unwrap().unwrap() > 300_000);

    // Resume an upload from a partial remote file (APPE).
    let head = local.join("head.bin");
    std::fs::write(&head, &std::fs::read(&src).unwrap()[..500_000]).unwrap();
    let partial = format!("{dir}/partial.bin");
    session
        .upload(&head, &partial, 0, CancellationToken::new(), &no_progress())
        .await
        .unwrap();
    session
        .upload(
            &src,
            &partial,
            500_000,
            CancellationToken::new(),
            &no_progress(),
        )
        .await
        .unwrap();
    let back = local.join("back.bin");
    session
        .download(&partial, &back, 0, CancellationToken::new(), &no_progress())
        .await
        .unwrap();
    assert_eq!(sha(&back), sha(&src));

    let renamed = format!("{dir}/renamed.bin");
    session.rename(&partial, &renamed).await.unwrap();
    session.mkdir(&format!("{dir}/sub")).await.unwrap();
    let sub = session
        .list(&dir)
        .await
        .unwrap()
        .into_iter()
        .find(|e| e.name == "sub")
        .unwrap();
    assert!(sub.is_directory && sub.size.is_none());

    // A missing file is a permanent error (550) and leaves no local file behind.
    let err = session
        .download(
            &format!("{dir}/missing"),
            &local.join("never"),
            0,
            CancellationToken::new(),
            &no_progress(),
        )
        .await
        .unwrap_err();
    assert!(err.is_permanent() && !err.is_cancelled(), "{err:?}");
    assert!(err.to_string().starts_with("550"), "{err}");
    assert!(!local.join("never").exists());
    // The session still works after a refused command.
    assert!(session.stat(&renamed).await.unwrap().is_some());

    // Cleanup also covers delete and rmdir.
    session.delete_file(&renamed).await.unwrap();
    session.delete_file(&remote).await.unwrap();
    session
        .remove_directory(&format!("{dir}/sub"))
        .await
        .unwrap();
    session.remove_directory(&dir).await.unwrap();
    let name = dir.rsplit('/').next().unwrap().to_owned();
    assert!(!session
        .list(base)
        .await
        .unwrap()
        .iter()
        .any(|e| e.name == name));
}

#[tokio::test(flavor = "multi_thread")]
async fn works_over_plain_ftp() {
    let env = live_or_skip!();
    let prompter = TestPrompter::answering("reject");
    let c = context(
        live_site(&env, FtpEncryption::Plain),
        &env.pass,
        prompter.clone(),
        15,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    assert!(!session.secure());
    let base = session.pwd().await.unwrap();
    exercise(&session, &base).await;
    assert!(session
        .raw_command("NOOP")
        .await
        .unwrap()
        .starts_with("200"));
    assert!(prompter.asked().is_empty());
    // The password never shows in the log.
    assert!(!c
        .logs
        .lock()
        .unwrap()
        .iter()
        .any(|(_, t)| t.contains(&env.pass)));
    session.close().await;
    assert!(session.is_closed());
    let err = session.pwd().await.unwrap_err();
    assert!(!err.is_permanent(), "{err:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn works_over_explicit_tls_and_asks_about_the_certificate_first() {
    let env = live_or_skip!();
    let prompter = TestPrompter::answering("once");
    let c = context(
        live_site(&env, FtpEncryption::RequireExplicit),
        &env.pass,
        prompter.clone(),
        15,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    assert!(session.secure());
    let asked = prompter.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    match &asked[0] {
        PromptRequest::Certificate {
            host,
            port,
            subject,
            valid_to,
            reason,
            changed,
            ..
        } => {
            assert_eq!((host.as_str(), *port), (env.host.as_str(), env.port));
            assert!(subject.contains("CN=localhost"), "{subject}");
            assert!(valid_to.ends_with("GMT"), "{valid_to}");
            assert!(!reason.is_empty());
            assert_eq!(*changed, Some(false));
        }
        other => panic!("{other:?}"),
    }
    // Every data connection (listing, transfers) is TLS and pinned to this certificate.
    let base = session.pwd().await.unwrap();
    exercise(&session, &base).await;
    assert!(c.ctx.tls_hosts.requires_tls(&env.host, env.port));
    session.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tls_if_available_uses_tls_and_locks_it_in() {
    let env = live_or_skip!();
    let prompter = TestPrompter::answering("once");
    let c = context(
        live_site(&env, FtpEncryption::ExplicitIfAvailable),
        &env.pass,
        prompter.clone(),
        15,
    );
    assert!(!c.ctx.tls_hosts.requires_tls(&env.host, env.port));
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    assert!(session.secure());
    assert!(c.ctx.tls_hosts.requires_tls(&env.host, env.port));
    let entries = session.list(&session.pwd().await.unwrap()).await.unwrap();
    drop(entries);
    session.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_a_wrong_password() {
    let env = live_or_skip!();
    let c = context(
        live_site(&env, FtpEncryption::Plain),
        "wrong",
        TestPrompter::answering("reject"),
        15,
    );
    let err = FtpSession::connect(c.ctx.clone()).await.err().unwrap();
    assert!(err.is_permanent() && !err.is_cancelled(), "{err:?}");
    assert!(err.to_string().contains("530"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancels_a_transfer_and_honours_the_bandwidth_limit() {
    let env = live_or_skip!();
    let local = tempfile::tempdir().unwrap();
    let c = context(
        live_site(&env, FtpEncryption::Plain),
        &env.pass,
        TestPrompter::answering("reject"),
        15,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    let base = session.pwd().await.unwrap();
    let dir = format!("{}/{}", base.trim_end_matches('/'), unique("rssh-cancel"));
    session.mkdir(&dir).await.unwrap();
    let src = random_file(local.path(), "big.bin", 20_000_000);
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let progress = move |n: u64| {
        if n > 1_000_000 {
            stop.cancel();
        }
    };
    let err = session
        .upload(&src, &format!("{dir}/cancelled.bin"), 0, cancel, &progress)
        .await
        .unwrap_err();
    assert!(err.is_cancelled(), "{err:?}");
    // Like Electron, a cancel closes the connection.
    assert!(session.is_closed());

    // A throttled download: 256 KB at 512 KB/s takes about half a second.
    let mut limited = c.ctx.clone();
    limited.options.download_limit = 512 * 1024;
    let cleanup = FtpSession::connect(limited).await.unwrap();
    let small = random_file(local.path(), "small.bin", 256 * 1024);
    cleanup
        .upload(
            &small,
            &format!("{dir}/small.bin"),
            0,
            CancellationToken::new(),
            &no_progress(),
        )
        .await
        .unwrap();
    let started = std::time::Instant::now();
    cleanup
        .download(
            &format!("{dir}/small.bin"),
            &local.path().join("small.down"),
            0,
            CancellationToken::new(),
            &no_progress(),
        )
        .await
        .unwrap();
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(350), "{took:?}");
    assert_eq!(sha(&small), sha(&local.path().join("small.down")));

    let _ = cleanup.delete_file(&format!("{dir}/cancelled.bin")).await;
    cleanup
        .delete_file(&format!("{dir}/small.bin"))
        .await
        .unwrap();
    cleanup.remove_directory(&dir).await.unwrap();
    cleanup.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pins_certificates_once_always_and_asks_again_when_one_changes() {
    let env = live_or_skip!();
    let stores = tempfile::tempdir().unwrap();
    let connect = |answer: &'static str, trusted: bool, certs: Arc<CertificateStore>| {
        let mut site = live_site(&env, FtpEncryption::RequireExplicit);
        site.trust_invalid_certificate = trusted;
        let prompter = TestPrompter::answering(answer);
        let mut c = context(site, &env.pass, prompter.clone(), 15);
        c.ctx.certificates = certs;
        let trusted_sites = Arc::new(Mutex::new(Vec::new()));
        let record = trusted_sites.clone();
        c.ctx.on_trust_certificate =
            Arc::new(move |s: &Site| record.lock().unwrap().push(s.clone()));
        async move {
            let result = FtpSession::connect(c.ctx.clone()).await;
            if let Ok(s) = &result {
                s.close().await;
            }
            let trusted = trusted_sites.lock().unwrap().clone();
            (result.map(drop), prompter.asked(), trusted)
        }
    };

    // "once": asked, then accepted for the rest of this run only.
    let run = Arc::new(CertificateStore::open(stores.path()));
    let (r, asked, _) = connect("once", false, run.clone()).await;
    r.unwrap();
    assert_eq!(asked.len(), 1);
    let fp = fingerprint_of(&asked[0]);
    let (r, asked, _) = connect("reject", false, run.clone()).await;
    r.unwrap();
    assert!(asked.is_empty(), "{asked:?}");
    let next_run = Arc::new(CertificateStore::open(stores.path()));
    let (r, asked, _) = connect("reject", false, next_run).await;
    assert!(r.unwrap_err().is_cancelled());
    assert_eq!(asked.len(), 1);

    // "always": saved, and the site is switched to trust its certificate.
    let (r, asked, trusted) = connect("always", false, run.clone()).await;
    r.unwrap();
    assert_eq!(asked.len(), 0, "accepted once already in this run");
    assert!(trusted.is_empty());
    let fresh_dir = tempfile::tempdir().unwrap();
    let fresh = Arc::new(CertificateStore::open(fresh_dir.path()));
    let (r, asked, trusted) = connect("always", false, fresh).await;
    r.unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(trusted.len(), 1);
    assert!(trusted[0].trust_invalid_certificate);
    let restarted = Arc::new(CertificateStore::open(fresh_dir.path()));
    let (r, asked, _) = connect("reject", true, restarted.clone()).await;
    r.unwrap();
    assert!(asked.is_empty(), "pinned: no question");

    // Another certificate was pinned (a changed byte): asked again as "changed".
    let last = &fp[fp.len() - 2..];
    let other = format!(
        "{}{}",
        &fp[..fp.len() - 2],
        if last == "00" { "FF" } else { "00" }
    );
    restarted.trust(&env.host, env.port, &other, true).unwrap();
    let (r, asked, _) = connect("reject", true, restarted).await;
    assert!(r.unwrap_err().is_cancelled());
    assert_eq!(asked.len(), 1);
    assert!(changed_of(&asked[0]));
}

// ---------------------------------------------------------------------------------------------
// In-process FTP server for the cases a real server cannot show

mod fake {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use rustls::ServerConfig;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;
    use tokio::sync::Notify;
    use tokio_rustls::TlsAcceptor;

    pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
    impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

    pub fn tls_config() -> Arc<ServerConfig> {
        twin_configs().0
    }

    /// Two configs with the same certificate but their own session caches, so a connection to
    /// one cannot resume a session of the other.
    pub fn twin_configs() -> (Arc<ServerConfig>, Arc<ServerConfig>) {
        let key = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let cert = CertificateDer::from(key.cert.der().to_vec());
        let private = PrivateKeyDer::Pkcs8(key.signing_key.serialize_der().into());
        (
            same_cert_config(cert.clone(), private.clone_key()),
            same_cert_config(cert, private),
        )
    }

    pub fn same_cert_config(
        cert: CertificateDer<'static>,
        key: PrivateKeyDer<'static>,
    ) -> Arc<ServerConfig> {
        Arc::new(
            ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap(),
        )
    }

    #[derive(Default, Clone)]
    pub struct Script {
        /// `None`: AUTH TLS is refused.
        pub control_tls: Option<Arc<ServerConfig>>,
        pub data_tls: Option<Arc<ServerConfig>>,
        pub listing: Vec<u8>,
        pub file: Vec<u8>,
        /// FEAT without MLST: listings use `LIST -a`, then `LIST`.
        pub no_mlsd: bool,
        /// Sent instead of the normal PWD reply.
        pub pwd_reply: Option<Vec<u8>>,
    }

    pub struct Server {
        pub port: u16,
        pub commands: Arc<Mutex<Vec<String>>>,
        /// Closes the control connection.
        pub hang_up: Arc<Notify>,
    }

    pub async fn serve(script: Script) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let commands = Arc::new(Mutex::new(Vec::new()));
        let hang_up = Arc::new(Notify::new());
        let (log, stop) = (commands.clone(), hang_up.clone());
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let (script, log, stop) = (script.clone(), log.clone(), stop.clone());
                tokio::spawn(async move {
                    let _ = session(Box::new(tcp), script, log, stop).await;
                });
            }
        });
        Server {
            port,
            commands,
            hang_up,
        }
    }

    async fn session(
        stream: Box<dyn Io>,
        script: Script,
        log: Arc<Mutex<Vec<String>>>,
        stop: Arc<Notify>,
    ) -> std::io::Result<()> {
        let mut io = BufReader::new(stream);
        io.get_mut().write_all(b"220 fake\r\n").await?;
        let mut prot_p = false;
        let mut passive: Option<TcpListener> = None;
        loop {
            let mut line = String::new();
            let n = tokio::select! {
                n = io.read_line(&mut line) => n?,
                _ = stop.notified() => return Ok(()),
            };
            if n == 0 {
                return Ok(());
            }
            let line = line.trim_end().to_owned();
            log.lock().unwrap().push(line.clone());
            let verb = line.split(' ').next().unwrap_or("").to_ascii_uppercase();
            let reply: &[u8] = match verb.as_str() {
                "AUTH" => match &script.control_tls {
                    Some(config) => {
                        io.get_mut().write_all(b"234 go\r\n").await?;
                        let tcp = io.into_inner();
                        let tls = TlsAcceptor::from(config.clone()).accept(tcp).await?;
                        io = BufReader::new(Box::new(tls));
                        continue;
                    }
                    None => b"500 AUTH not understood\r\n",
                },
                "USER" => b"331 password please\r\n",
                "PASS" => b"230 welcome\r\n",
                "FEAT" if script.no_mlsd => b"211-Features:\r\n UTF8\r\n211 End\r\n",
                "FEAT" => b"211-Features:\r\n MLST type*;size*;modify*;\r\n UTF8\r\n211 End\r\n",
                "PROT" => {
                    prot_p = line.ends_with('P');
                    b"200 ok\r\n"
                }
                "OPTS" | "TYPE" | "STRU" | "PBSZ" | "NOOP" => b"200 ok\r\n",
                "PWD" => match &script.pwd_reply {
                    Some(reply) => {
                        io.get_mut().write_all(reply).await?;
                        continue;
                    }
                    None => b"257 \"/\" is current\r\n",
                },
                "EPSV" => {
                    let l = TcpListener::bind("127.0.0.1:0").await?;
                    let reply = format!(
                        "229 Entering Extended Passive Mode (|||{}|)\r\n",
                        l.local_addr()?.port()
                    );
                    passive = Some(l);
                    io.get_mut().write_all(reply.as_bytes()).await?;
                    continue;
                }
                "MLSD" | "LIST" | "RETR" => {
                    let Some(l) = passive.take() else {
                        io.get_mut()
                            .write_all(b"425 no data connection\r\n")
                            .await?;
                        continue;
                    };
                    io.get_mut().write_all(b"150 here it comes\r\n").await?;
                    let (tcp, _) = l.accept().await?;
                    let payload = if verb != "RETR" {
                        &script.listing
                    } else {
                        &script.file
                    };
                    let sent = match (&script.data_tls, prot_p) {
                        (Some(config), true) => {
                            match TlsAcceptor::from(config.clone()).accept(tcp).await {
                                Ok(mut tls) => {
                                    tls.write_all(payload).await?;
                                    tls.shutdown().await?;
                                    true
                                }
                                Err(_) => false,
                            }
                        }
                        _ => {
                            let mut tcp = tcp;
                            tcp.write_all(payload).await?;
                            tcp.shutdown().await?;
                            true
                        }
                    };
                    if sent {
                        b"226 done\r\n"
                    } else {
                        b"426 data connection failed\r\n"
                    }
                }
                "QUIT" => {
                    io.get_mut().write_all(b"221 bye\r\n").await?;
                    return Ok(());
                }
                _ => b"502 not implemented\r\n",
            };
            io.get_mut().write_all(reply).await?;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Tests against the in-process server

fn fake_site(port: u16, encryption: FtpEncryption) -> Site {
    ftp_site("127.0.0.1", port, "tester", encryption)
}

fn sent_credentials(commands: &[String]) -> bool {
    commands
        .iter()
        .any(|c| c.starts_with("USER") || c.starts_with("PASS"))
}

#[tokio::test(flavor = "multi_thread")]
async fn never_sends_the_password_before_the_certificate_is_accepted() {
    for encryption in [
        FtpEncryption::RequireExplicit,
        FtpEncryption::ExplicitIfAvailable,
    ] {
        let server = fake::serve(fake::Script {
            control_tls: Some(fake::tls_config()),
            ..Default::default()
        })
        .await;
        // Rejected: nothing but AUTH TLS ever reaches the server.
        let c = context(
            fake_site(server.port, encryption),
            "s3cret",
            TestPrompter::answering("reject"),
            5,
        );
        let err = FtpSession::connect(c.ctx.clone()).await.err().unwrap();
        assert!(err.is_cancelled(), "{err:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
        let commands = server.commands.lock().unwrap().clone();
        assert_eq!(commands, vec!["AUTH TLS".to_owned()], "{encryption:?}");

        // Accepted: at the moment of the question the server had still seen only AUTH TLS.
        let at_question = Arc::new(Mutex::new(None));
        let (snapshot, log) = (at_question.clone(), server.commands.clone());
        let prompter = TestPrompter::with(Duration::from_millis(200), move |_| {
            *snapshot.lock().unwrap() = Some(log.lock().unwrap().clone());
            json!("once")
        });
        server.commands.lock().unwrap().clear();
        let c = context(fake_site(server.port, encryption), "s3cret", prompter, 5);
        let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
        assert!(session.secure());
        let before = at_question.lock().unwrap().clone().unwrap();
        assert!(!sent_credentials(&before), "{before:?}");
        assert!(sent_credentials(&server.commands.lock().unwrap()));
        session.close().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn implicit_tls_also_asks_before_logging_in() {
    let config = fake::tls_config();
    // An implicit-TLS server: TLS from the first byte.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let got_bytes = Arc::new(Mutex::new(Vec::new()));
    let seen = got_bytes.clone();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (tcp, _) = listener.accept().await.unwrap();
        let mut tls = tokio_rustls::TlsAcceptor::from(config)
            .accept(tcp)
            .await
            .unwrap();
        tls.write_all(b"220 implicit\r\n").await.unwrap();
        let mut buf = [0u8; 256];
        while let Ok(n) = tls.read(&mut buf).await {
            if n == 0 {
                break;
            }
            seen.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    let prompter = TestPrompter::answering("reject");
    let c = context(
        fake_site(port, FtpEncryption::RequireImplicit),
        "s3cret",
        prompter.clone(),
        5,
    );
    let err = FtpSession::connect(c.ctx.clone()).await.err().unwrap();
    assert!(err.is_cancelled(), "{err:?}");
    assert_eq!(prompter.asked().len(), 1);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(got_bytes.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_a_data_connection_with_another_certificate() {
    let server = fake::serve(fake::Script {
        control_tls: Some(fake::tls_config()),
        data_tls: Some(fake::tls_config()),
        listing: b"type=file;size=3; a.txt\r\n".to_vec(),
        file: b"secret file contents".to_vec(),
        ..Default::default()
    })
    .await;
    let c = context(
        fake_site(server.port, FtpEncryption::RequireExplicit),
        "s3cret",
        TestPrompter::answering("once"),
        5,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    let err = session.list("/").await.unwrap_err();
    assert!(err.to_string().contains("different certificate"), "{err}");
    assert!(err.is_permanent());

    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("down.bin");
    let err = session
        .download(
            "/a.txt",
            &local,
            0,
            CancellationToken::new(),
            &no_progress(),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("different certificate"), "{err}");
    assert!(!local.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn accepts_a_data_connection_with_the_same_certificate_without_resumption() {
    let (control, data) = fake::twin_configs();
    let server = fake::serve(fake::Script {
        control_tls: Some(control),
        data_tls: Some(data),
        listing: b"type=file;size=20; a.txt\r\ntype=dir; sub\r\n".to_vec(),
        file: b"secret file contents".to_vec(),
        ..Default::default()
    })
    .await;
    let c = context(
        fake_site(server.port, FtpEncryption::RequireExplicit),
        "s3cret",
        TestPrompter::answering("once"),
        5,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    let names: Vec<String> = session
        .list("/")
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, ["a.txt", "sub"]);
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("down.bin");
    session
        .download(
            "/a.txt",
            &local,
            0,
            CancellationToken::new(),
            &no_progress(),
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read(&local).unwrap(), b"secret file contents");
    session.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tls_if_available_falls_back_only_while_tls_never_worked() {
    let server = fake::serve(fake::Script::default()).await;
    let c = context(
        fake_site(server.port, FtpEncryption::ExplicitIfAvailable),
        "s3cret",
        TestPrompter::answering("reject"),
        5,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    assert!(!session.secure());
    assert!(c
        .logs
        .lock()
        .unwrap()
        .iter()
        .any(|(k, t)| *k == LogKind::Error && t.contains("continuing unencrypted")));
    session.close().await;

    // Once TLS worked for this host:port, a server that refuses it is refused.
    c.ctx.tls_hosts.remember("127.0.0.1", server.port).unwrap();
    server.commands.lock().unwrap().clear();
    let err = FtpSession::connect(c.ctx.clone()).await.err().unwrap();
    assert!(err.to_string().contains("refused TLS"), "{err}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!sent_credentials(&server.commands.lock().unwrap()));

    // The same through the option the controller sets.
    let mut locked = context(
        fake_site(server.port, FtpEncryption::ExplicitIfAvailable),
        "s3cret",
        TestPrompter::answering("reject"),
        5,
    );
    locked.ctx.options.require_tls = true;
    assert!(FtpSession::connect(locked.ctx.clone()).await.is_err());

    // "Require explicit TLS" never falls back.
    let strict = context(
        fake_site(server.port, FtpEncryption::RequireExplicit),
        "s3cret",
        TestPrompter::answering("reject"),
        5,
    );
    let err = FtpSession::connect(strict.ctx.clone()).await.err().unwrap();
    assert!(err.to_string().starts_with("500"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_connect_timeout_waits_while_the_certificate_question_is_open() {
    let server = fake::serve(fake::Script {
        control_tls: Some(fake::tls_config()),
        ..Default::default()
    })
    .await;
    let prompter = TestPrompter::with(Duration::from_millis(2500), |_| json!("once"));
    let c = context(
        fake_site(server.port, FtpEncryption::RequireExplicit),
        "s3cret",
        prompter,
        1,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    assert_eq!(session.pwd().await.unwrap(), "/");
    session.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_a_name_that_is_not_utf8() {
    let mut listing = b"type=file;size=1; caf".to_vec();
    listing.extend_from_slice(&[0xE9]);
    listing.extend_from_slice(b".txt\r\ntype=cdir; .\r\ntype=file;size=2; ok.txt\r\n");
    let server = fake::serve(fake::Script {
        listing,
        ..Default::default()
    })
    .await;
    let c = context(
        fake_site(server.port, FtpEncryption::Plain),
        "s3cret",
        TestPrompter::answering("reject"),
        5,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    let names: Vec<String> = session
        .list("/")
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, ["caf\u{FFFD}.txt", "ok.txt"]);
    session.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_a_connection_the_server_dropped() {
    let server = fake::serve(fake::Script::default()).await;
    let c = context(
        fake_site(server.port, FtpEncryption::Plain),
        "s3cret",
        TestPrompter::answering("reject"),
        5,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    assert!(!session.is_closed());
    server.hang_up.notify_waiters();
    tokio::time::timeout(Duration::from_secs(3), session.closed())
        .await
        .expect("closed() resolves");
    assert!(session.is_closed());
    let err = session.pwd().await.unwrap_err();
    assert!(matches!(err, SessionError::Transient(_)), "{err:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_names_with_line_breaks() {
    let server = fake::serve(fake::Script::default()).await;
    let c = context(
        fake_site(server.port, FtpEncryption::Plain),
        "s3cret",
        TestPrompter::answering("reject"),
        5,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    let err = session.delete_file("/a\r\nDELE /b").await.unwrap_err();
    assert!(err.is_permanent());
    assert!(!server
        .commands
        .lock()
        .unwrap()
        .iter()
        .any(|c| c.starts_with("DELE")));
    session.close().await;
}

#[tokio::test(start_paused = true)]
async fn sends_a_quiet_noop_after_thirty_idle_seconds() {
    let server = fake::serve(fake::Script::default()).await;
    // No timeouts: the paused clock jumps ahead whenever the runtime waits for the network.
    let c = context(
        fake_site(server.port, FtpEncryption::Plain),
        "s3cret",
        TestPrompter::answering("reject"),
        0,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    let noops = || {
        server
            .commands
            .lock()
            .unwrap()
            .iter()
            .filter(|c| *c == "NOOP")
            .count()
    };
    tokio::time::sleep(Duration::from_secs(25)).await;
    assert_eq!(noops(), 0);
    tokio::time::sleep(Duration::from_secs(20)).await;
    for _ in 0..50 {
        if noops() > 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(noops() >= 1);
    // Kept out of the message log.
    assert!(!c
        .logs
        .lock()
        .unwrap()
        .iter()
        .any(|(_, t)| t.contains("NOOP")));
    assert!(!session.is_closed());
    session.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pin_mismatch_on_list_is_not_hidden_by_the_list_fallback() {
    // No MLSD: the first listing tries `LIST -a`, then `LIST`. A data connection with another
    // certificate must stop there with the security message, not retry on a closed session.
    let server = fake::serve(fake::Script {
        control_tls: Some(fake::tls_config()),
        data_tls: Some(fake::tls_config()),
        listing: b"-rw-r--r-- 1 a b 3 Jan 05 12:30 a.txt\r\n".to_vec(),
        no_mlsd: true,
        ..Default::default()
    })
    .await;
    let c = context(
        fake_site(server.port, FtpEncryption::RequireExplicit),
        "s3cret",
        TestPrompter::answering("once"),
        5,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    let err = session.list("/").await.unwrap_err();
    assert!(err.to_string().contains("different certificate"), "{err:?}");
    assert!(err.is_permanent(), "{err:?}");
    let lists = server
        .commands
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.starts_with("LIST"))
        .count();
    assert_eq!(lists, 1, "no fallback after a pin error");
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_list_fallback_still_works_without_mlsd() {
    let server = fake::serve(fake::Script {
        listing: b"-rw-r--r-- 1 a b 3 Jan 05 12:30 a.txt\r\n".to_vec(),
        no_mlsd: true,
        ..Default::default()
    })
    .await;
    let c = context(
        fake_site(server.port, FtpEncryption::Plain),
        "s3cret",
        TestPrompter::answering("reject"),
        5,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    let names: Vec<String> = session
        .list("/")
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, ["a.txt"]);
    session.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_over_one_mebibyte_closes_the_session_with_a_plain_message() {
    // 40 lines of 50 KiB (2 MB): each line is allowed, the reply is not.
    let mut reply = b"257-here\r\n".to_vec();
    for _ in 0..40 {
        reply.push(b' ');
        reply.extend(std::iter::repeat_n(b'x', 50 * 1024));
        reply.extend_from_slice(b"\r\n");
    }
    reply.extend_from_slice(b"257 \"/\" done\r\n");
    let server = fake::serve(fake::Script {
        pwd_reply: Some(reply),
        ..Default::default()
    })
    .await;
    let c = context(
        fake_site(server.port, FtpEncryption::Plain),
        "s3cret",
        TestPrompter::answering("reject"),
        5,
    );
    let session = FtpSession::connect(c.ctx.clone()).await.unwrap();
    let err = session.pwd().await.unwrap_err();
    assert!(
        err.to_string().contains("reply that is too long"),
        "{err:?}"
    );
    assert!(err.is_permanent(), "{err:?}");
    assert!(session.is_closed());
}
