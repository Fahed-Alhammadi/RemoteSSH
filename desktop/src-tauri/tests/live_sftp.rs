//! SFTP session tests.
//!
//! The live tests need the throwaway sshd from `scripts/test-servers.sh` (run from this folder:
//! `../../scripts/test-servers.sh cargo test --test live_sftp`) and skip when `RSSH_SFTP_HOST` is
//! not set. The server runs as the current user, so every test works only inside its own fresh
//! temporary folder, which is deleted afterwards.
//!
//! The keyboard-interactive and timeout tests run against small in-process servers instead (the
//! test sshd has keyboard-interactive off), so they always run.

use async_trait::async_trait;
use remotessh_lib::engine::ppk;
use remotessh_lib::engine::session::{
    CancellationToken, Prompter, RemoteSession, SessionContext, SessionError, SessionOptions,
};
use remotessh_lib::engine::sftp::SftpSession;
use remotessh_lib::site::{make_site, SiteFields};
use remotessh_lib::store::certificates::CertificateStore;
use remotessh_lib::store::known_hosts::{HostKeyStatus, KnownHostsStore};
use remotessh_lib::store::tls_hosts::TlsHostsStore;
use remotessh_lib::types::{LogonType, PromptRequest, ServerProtocol, Site};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    fn new(answer: impl Fn(&PromptRequest) -> Value + Send + Sync + 'static) -> Arc<Self> {
        Self::slow(Duration::ZERO, answer)
    }

    fn slow(
        delay: Duration,
        answer: impl Fn(&PromptRequest) -> Value + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            asked: Mutex::new(Vec::new()),
            answer: Arc::new(answer),
            delay,
        })
    }

    fn kinds(&self) -> Vec<&'static str> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|r| match r {
                PromptRequest::HostKey { .. } => "hostKey",
                PromptRequest::Password { .. } => "password",
                PromptRequest::Text { .. } => "text",
                _ => "other",
            })
            .collect()
    }
}

/// "once" for host keys, the RSA key passphrase for passwords.
fn default_answers(req: &PromptRequest) -> Value {
    match req {
        PromptRequest::HostKey { .. } => json!("once"),
        PromptRequest::Password { .. } => std::env::var("RSSH_SFTP_RSA_PASS")
            .map(Value::from)
            .unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

struct Env {
    host: String,
    port: u16,
    user: String,
    key: String,
    rsa_key: String,
}

fn live() -> Option<Env> {
    let host = std::env::var("RSSH_SFTP_HOST").ok()?;
    Some(Env {
        host,
        port: std::env::var("RSSH_SFTP_PORT").unwrap().parse().unwrap(),
        user: std::env::var("RSSH_SFTP_USER").unwrap(),
        key: std::env::var("RSSH_SFTP_KEY").unwrap(),
        rsa_key: std::env::var("RSSH_SFTP_RSA_KEY").unwrap(),
    })
}

macro_rules! live_or_skip {
    () => {
        match live() {
            Some(env) => env,
            None => {
                eprintln!("skipped: RSSH_SFTP_HOST is not set");
                return;
            }
        }
    };
}

fn site(host: &str, port: u16, user: &str, logon: LogonType, key: &str) -> Site {
    make_site(SiteFields {
        server_protocol: Some(ServerProtocol::Sftp),
        host: Some(host.into()),
        port: Some(port),
        user: Some(user.into()),
        logon_type: Some(logon),
        key_file_path: Some(key.into()),
        ..Default::default()
    })
}

fn key_site(env: &Env, key: &str) -> Site {
    site(&env.host, env.port, &env.user, LogonType::KeyFile, key)
}

struct Ctx {
    ctx: SessionContext,
    prompter: Arc<TestPrompter>,
    _stores: tempfile::TempDir,
}

fn context(site: Site, password: &str, prompter: Arc<TestPrompter>) -> Ctx {
    context_with(site, password, prompter, 15, None)
}

fn context_with(
    site: Site,
    password: &str,
    prompter: Arc<TestPrompter>,
    timeout_secs: u64,
    host_keys: Option<Arc<KnownHostsStore>>,
) -> Ctx {
    let stores = tempfile::tempdir().unwrap();
    let ctx = SessionContext {
        site,
        password: password.into(),
        options: SessionOptions {
            connect_timeout: Duration::from_secs(timeout_secs),
            keep_alive: true,
            download_limit: 0,
            upload_limit: 0,
            require_tls: false,
        },
        prompter: prompter.clone(),
        log: Arc::new(|_, _| {}),
        host_keys: host_keys.unwrap_or_else(|| Arc::new(KnownHostsStore::open(stores.path()))),
        certificates: Arc::new(CertificateStore::open(stores.path())),
        tls_hosts: Arc::new(TlsHostsStore::open(stores.path())),
        on_trust_certificate: Arc::new(|_| {}),
    };
    Ctx {
        ctx,
        prompter,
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

fn s(p: &Path) -> String {
    p.to_str().unwrap().to_owned()
}

fn no_progress() -> impl Fn(u64) + Send + Sync {
    |_| {}
}

/// The same scenario as Electron's `exercise`: transfers with resume and every file operation.
async fn exercise(session: &SftpSession, local: &Path, base: &Path) {
    let dir = format!("{}/rssh-exercise", s(base));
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
    assert_eq!(
        session.stat(&remote).await.unwrap().unwrap().size,
        Some(1_000_000)
    );
    assert_eq!(session.stat(&format!("{dir}/missing")).await.unwrap(), None);
    let listing = session.list(&dir).await.unwrap();
    assert_eq!(listing.len(), 1);
    assert_eq!(listing[0].name, "file.bin");
    assert!(!listing[0].is_directory);
    assert_eq!(listing[0].size, Some(1_000_000));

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

    // Resume an upload from a partial remote file.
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
    session.chmod(&renamed, 0o600).await.unwrap();
    let entry = session
        .list(&dir)
        .await
        .unwrap()
        .into_iter()
        .find(|e| e.name == "renamed.bin")
        .unwrap();
    assert_eq!(entry.permissions, "-rw-------");
    assert!(!entry.owner.is_empty());
    assert!(entry.modified.unwrap() > 1_600_000_000_000);
    session.mkdir(&format!("{dir}/sub")).await.unwrap();
    let sub = session
        .list(&dir)
        .await
        .unwrap()
        .into_iter()
        .find(|e| e.name == "sub")
        .unwrap();
    assert!(sub.is_directory && sub.size.is_none());

    // A missing file is a permanent error, not worth a retry.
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
    assert!(!local.join("never").exists());

    // Cleanup also covers delete and rmdir.
    session.delete_file(&renamed).await.unwrap();
    session.delete_file(&remote).await.unwrap();
    session
        .remove_directory(&format!("{dir}/sub"))
        .await
        .unwrap();
    session.remove_directory(&dir).await.unwrap();
    assert!(!session
        .list(&s(base))
        .await
        .unwrap()
        .iter()
        .any(|e| e.name == "rssh-exercise"));
}

/// A fresh folder for one test: `local` for our files, `remote` for the server's (both on this
/// machine, the test server runs as the current user). Deleted when dropped.
fn workdir() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let root = tempfile::Builder::new()
        .prefix("remotessh-live-")
        .tempdir()
        .unwrap();
    // The server sees the resolved path (macOS /var is a link to /private/var).
    let canonical = root.path().canonicalize().unwrap();
    let (local, remote) = (canonical.join("local"), canonical.join("remote"));
    std::fs::create_dir(&local).unwrap();
    std::fs::create_dir(&remote).unwrap();
    (root, local, remote)
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_in_with_an_ed25519_key_and_verifies_the_host_key() {
    let env = live_or_skip!();
    let (_root, local, remote) = workdir();
    let c = context(
        key_site(&env, &env.key),
        "",
        TestPrompter::new(default_answers),
    );
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    assert_eq!(c.prompter.kinds(), ["hostKey"]);
    match &c.prompter.asked.lock().unwrap()[0] {
        PromptRequest::HostKey {
            key_type,
            fingerprint,
            changed,
            port,
            ..
        } => {
            assert_eq!(key_type, "ssh-ed25519");
            assert!(fingerprint.starts_with("SHA256:"));
            assert!(!changed);
            assert_eq!(*port, env.port);
        }
        other => panic!("{other:?}"),
    }
    assert!(session.secure());
    assert!(!session.is_closed());
    assert!(session.pwd().await.unwrap().starts_with('/'));
    exercise(&session, &local, &remote).await;
    session.close().await;
    assert!(session.is_closed());
    tokio::time::timeout(Duration::from_secs(5), session.closed())
        .await
        .expect("closed() resolves after close()");
    assert!(session.list(&s(&remote)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn asks_for_the_passphrase_of_an_encrypted_rsa_key() {
    let env = live_or_skip!();
    let (_root, _local, remote) = workdir();
    let c = context(
        key_site(&env, &env.rsa_key),
        "",
        TestPrompter::new(default_answers),
    );
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    assert!(c.prompter.kinds().contains(&"password"));
    assert!(session.list(&s(&remote)).await.unwrap().is_empty());
    session.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dismissed_passphrase_cancels_the_login() {
    let env = live_or_skip!();
    let c = context(
        key_site(&env, &env.rsa_key),
        "",
        TestPrompter::new(|_| Value::Null),
    );
    let err = SftpSession::connect(c.ctx.clone()).await.err().unwrap();
    assert!(err.is_cancelled(), "{err:?}");
    // The passphrase is asked before connecting, so the host key never came up.
    assert_eq!(c.prompter.kinds(), ["password"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_in_with_a_putty_key() {
    let env = live_or_skip!();
    // The test server's authorized_keys sits next to its user key, in the script's temp folder.
    let authorized = Path::new(&env.key).with_file_name("authorized_keys");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ppk");
    let public = std::fs::read_to_string(fixtures.join("ed25519-v2-enc.pub")).unwrap();
    let mut keys = std::fs::read_to_string(&authorized).unwrap();
    if !keys.contains(public.trim()) {
        keys.push_str(&public);
        std::fs::write(&authorized, keys).unwrap();
    }
    let c = context(
        key_site(&env, &s(&fixtures.join("ed25519-v2-enc.ppk"))),
        "",
        TestPrompter::new(|r| match r {
            PromptRequest::HostKey { .. } => json!("once"),
            _ => json!("test"),
        }),
    );
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    assert_eq!(c.prompter.kinds(), ["password", "hostKey"]);
    session.close().await;

    // A key the server doesn't know: a permanent login failure, not a connection problem.
    let c = context(
        key_site(&env, &s(&fixtures.join("ed25519-v3.ppk"))),
        "",
        TestPrompter::new(default_answers),
    );
    let err = SftpSession::connect(c.ctx.clone()).await.err().unwrap();
    assert!(
        matches!(&err, SessionError::Permanent(m) if m.starts_with("Authentication failed")),
        "{err:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_a_rejected_host_key() {
    let env = live_or_skip!();
    let c = context(
        key_site(&env, &env.key),
        "",
        TestPrompter::new(|_| json!("reject")),
    );
    let err = SftpSession::connect(c.ctx.clone()).await.err().unwrap();
    assert!(err.is_cancelled(), "{err:?}");
    assert!(err.to_string().to_lowercase().contains("host key"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn remembers_an_always_trusted_host_key() {
    let env = live_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let hosts = Arc::new(KnownHostsStore::open(dir.path()));
    let c = context_with(
        key_site(&env, &env.key),
        "",
        TestPrompter::new(|_| json!("always")),
        15,
        Some(hosts.clone()),
    );
    SftpSession::connect(c.ctx.clone())
        .await
        .unwrap()
        .close()
        .await;
    assert_eq!(c.prompter.kinds(), ["hostKey"]);
    let again = context_with(
        key_site(&env, &env.key),
        "",
        TestPrompter::new(|_| json!("reject")),
        15,
        Some(hosts),
    );
    SftpSession::connect(again.ctx.clone())
        .await
        .unwrap()
        .close()
        .await;
    assert!(again.prompter.kinds().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn warns_about_a_changed_host_key_and_keeps_the_stored_one_when_rejected() {
    use base64::Engine;
    let env = live_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let hosts = Arc::new(KnownHostsStore::open(dir.path()));
    let wrong = base64::engine::general_purpose::STANDARD
        .decode("AAAAC3NzaC1lZDI1NTE5AAAAIPUbS24Qa1ge84W6FhPjOR3LpXZfNmS6iDXnK3uZ7j2s")
        .unwrap();
    hosts.trust(&env.host, env.port, &wrong).unwrap();
    let c = context_with(
        key_site(&env, &env.key),
        "",
        TestPrompter::new(|_| json!("reject")),
        15,
        Some(hosts.clone()),
    );
    let err = SftpSession::connect(c.ctx.clone()).await.err().unwrap();
    assert!(err.is_cancelled(), "{err:?}");
    assert!(matches!(
        c.prompter.asked.lock().unwrap()[..],
        [PromptRequest::HostKey { changed: true, .. }]
    ));
    assert_eq!(
        hosts.check(&env.host, env.port, &wrong),
        HostKeyStatus::Trusted
    );
}

/// Review Focus 3: a host key question left open longer than the connect timeout.
#[tokio::test(flavor = "multi_thread")]
async fn the_connect_timeout_waits_while_the_host_key_question_is_open() {
    let env = live_or_skip!();
    let c = context_with(
        key_site(&env, &env.key),
        "",
        TestPrompter::slow(Duration::from_secs(3), default_answers),
        1,
        None,
    );
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    assert_eq!(c.prompter.kinds(), ["hostKey"]);
    session.close().await;
}

/// Review Focus 5 against the real server: all 20,000 entries in one listing. The time here is
/// mostly the server's (OpenSSH's sftp-server stats every entry): on macOS ssh2, as Electron
/// uses it, needs about 2.9 s for the same folder. The client's own share is held under 2 s by
/// `lists_twenty_thousand_entries_quickly`, against an in-process server. The bound here is loose
/// (30 s) on purpose: alone it takes about 4.5 s on a Mac, but next to the other live tests on a busy
/// machine it was seen at 14.7 s. It catches a listing that hangs or goes quadratic, not small slowdowns.
#[tokio::test(flavor = "multi_thread")]
async fn lists_a_huge_folder() {
    let env = live_or_skip!();
    let (_root, _local, remote) = workdir();
    for i in 0..20_000 {
        std::fs::File::create(remote.join(format!("file-{i:05}.txt"))).unwrap();
    }
    let c = context(
        key_site(&env, &env.key),
        "",
        TestPrompter::new(default_answers),
    );
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let started = Instant::now();
    let entries = session.list(&s(&remote)).await.unwrap();
    let took = started.elapsed();
    assert_eq!(entries.len(), 20_000);
    eprintln!("20,000 entries from the test server in {took:?}");
    assert!(took < Duration::from_secs(30), "{took:?}");
    session.close().await;
}

#[cfg(unix)]
/// Review Focus 1: a server file name that is not valid UTF-8. macOS file systems refuse such
/// names, so there this runs only against the in-process server
/// (`lists_a_non_utf8_name_from_any_server`); on Linux it runs against the real one too.
#[tokio::test(flavor = "multi_thread")]
async fn lists_a_name_that_is_not_utf8() {
    use std::os::unix::ffi::OsStrExt;
    let env = live_or_skip!();
    let (_root, _local, remote) = workdir();
    let name = std::ffi::OsStr::from_bytes(b"bad\xffname.txt");
    if let Err(e) = std::fs::write(remote.join(name), b"x") {
        eprintln!("skipped: this file system refuses the name ({e})");
        return;
    }
    std::fs::write(remote.join("good.txt"), b"y").unwrap();
    let c = context(
        key_site(&env, &env.key),
        "",
        TestPrompter::new(default_answers),
    );
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let mut names: Vec<String> = session
        .list(&s(&remote))
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    names.sort();
    assert_eq!(names, ["bad\u{FFFD}name.txt", "good.txt"]);
    session.close().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn shows_links_without_following_them_further() {
    let env = live_or_skip!();
    let (_root, _local, remote) = workdir();
    std::fs::create_dir(remote.join("folder")).unwrap();
    std::os::unix::fs::symlink(remote.join("folder"), remote.join("to-folder")).unwrap();
    std::os::unix::fs::symlink(remote.join("gone"), remote.join("dangling")).unwrap();
    let c = context(
        key_site(&env, &env.key),
        "",
        TestPrompter::new(default_answers),
    );
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let entries = session.list(&s(&remote)).await.unwrap();
    let get = |n: &str| entries.iter().find(|e| e.name == n).unwrap().clone();
    let link = get("to-folder");
    assert!(link.is_link && link.is_directory, "{link:?}");
    let dangling = get("dangling");
    assert!(dangling.is_link && !dangling.is_directory, "{dangling:?}");
    assert!(get("folder").is_directory && !get("folder").is_link);
    session.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancels_transfers_and_honours_the_bandwidth_limit() {
    let env = live_or_skip!();
    let (_root, local, remote) = workdir();
    let mut c = context(
        key_site(&env, &env.key),
        "",
        TestPrompter::new(default_answers),
    );
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let big = random_file(&local, "big.bin", 20_000_000);
    let target = format!("{}/big.bin", s(&remote));

    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let progress = move |n: u64| {
        if n > 1_000_000 {
            stop.cancel();
        }
    };
    let err = session
        .upload(&big, &target, 0, cancel, &progress)
        .await
        .unwrap_err();
    assert!(err.is_cancelled(), "{err:?}");

    // The session still works after a cancelled transfer.
    session
        .upload(&big, &target, 0, CancellationToken::new(), &no_progress())
        .await
        .unwrap();
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let progress = move |n: u64| {
        if n > 1_000_000 {
            stop.cancel();
        }
    };
    let err = session
        .download(&target, &local.join("big-down.bin"), 0, cancel, &progress)
        .await
        .unwrap_err();
    assert!(err.is_cancelled(), "{err:?}");
    session.close().await;

    // 1 MB at 2 MB/s each way: at least about half a second, and the bytes still match.
    c.ctx.options.download_limit = 2_000_000;
    c.ctx.options.upload_limit = 2_000_000;
    let limited = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let small = random_file(&local, "small.bin", 1_000_000);
    let small_remote = format!("{}/small.bin", s(&remote));
    let started = Instant::now();
    limited
        .upload(
            &small,
            &small_remote,
            0,
            CancellationToken::new(),
            &no_progress(),
        )
        .await
        .unwrap();
    let back = local.join("small-back.bin");
    limited
        .download(
            &small_remote,
            &back,
            0,
            CancellationToken::new(),
            &no_progress(),
        )
        .await
        .unwrap();
    assert!(started.elapsed() > Duration::from_millis(900));
    assert_eq!(sha(&back), sha(&small));
    limited.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn opens_an_interactive_shell() {
    let env = live_or_skip!();
    let c = context(
        key_site(&env, &env.key),
        "",
        TestPrompter::new(default_answers),
    );
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let mut shell = session.open_shell(100, 30).await.unwrap();
    shell
        .data(&b"echo \"cols=$(tput cols)\"; exit 3\n"[..])
        .await
        .unwrap();
    let mut output = Vec::new();
    let mut status = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while let Ok(Some(msg)) = tokio::time::timeout_at(deadline, shell.wait()).await {
        match msg {
            russh::ChannelMsg::Data { data } => output.extend_from_slice(&data),
            russh::ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
            _ => {}
        }
    }
    assert!(String::from_utf8_lossy(&output).contains("cols=100"));
    assert_eq!(status, Some(3));
    session.close().await;
}

// ---------------------------------------------------------------------------------------------
// In-process servers: keyboard-interactive and the connect timeout.

mod fake {
    use super::*;
    use russh::server::{Auth, Handler, Msg, Session};
    use russh::{Channel, ChannelId, MethodKind, MethodSet};
    use std::borrow::Cow;
    use std::collections::HashMap;

    pub const PASSWORD: &str = "saved secret";
    pub const CODE: &str = "123456";

    /// Rounds of keyboard-interactive prompts (text, echo); login succeeds when every answer
    /// matches `expected`.
    #[derive(Clone)]
    pub struct Script {
        pub rounds: Vec<Vec<(&'static str, bool)>>,
        pub expected: Vec<Vec<&'static str>>,
        pub password_method: bool,
        /// Never answers a second session channel (the shell's; the first one is SFTP).
        pub hold_shell: bool,
        /// What the SFTP server lists for any folder.
        pub names: Arc<Vec<Vec<u8>>>,
        /// Never confirms the first block written, as a server that writes out of order may do late.
        pub stall_first_write: bool,
        /// Where each block written starts and ends.
        pub writes: Writes,
    }

    pub type Writes = Arc<Mutex<Vec<(u64, u64)>>>;

    pub struct Server {
        script: Script,
        round: usize,
        channels: HashMap<ChannelId, Channel<Msg>>,
        opened: usize,
        held: Vec<russh::server::ChannelOpenHandle>,
        pub log: Arc<Mutex<Vec<String>>>,
    }

    fn put_u32(out: &mut Vec<u8>, v: u32) {
        out.extend_from_slice(&v.to_be_bytes());
    }

    fn put_str(out: &mut Vec<u8>, v: &[u8]) {
        put_u32(out, v.len() as u32);
        out.extend_from_slice(v);
    }

    fn status(id: u32, code: u32) -> Vec<u8> {
        let mut p = vec![101];
        put_u32(&mut p, id);
        put_u32(&mut p, code);
        put_str(&mut p, b"");
        put_str(&mut p, b"");
        p
    }

    /// A tiny SFTP v3 server written byte by byte (russh-sftp's own server only sends UTF-8
    /// names): every folder lists `names` in batches of 100, nothing else exists.
    async fn serve_sftp(
        mut stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
        script: Script,
        server: russh::server::Handle,
    ) -> std::io::Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let names = script.names;
        let mut listed = 0;
        loop {
            let len = stream.read_u32().await? as usize;
            let mut packet = vec![0; len];
            stream.read_exact(&mut packet).await?;
            let kind = packet[0];
            let id = u32::from_be_bytes(packet[1..5].try_into().unwrap());
            let reply = match kind {
                1 => {
                    let mut p = vec![2];
                    put_u32(&mut p, 3);
                    p
                }
                // OPENDIR
                11 => {
                    listed = 0;
                    let mut p = vec![102];
                    put_u32(&mut p, id);
                    put_str(&mut p, b"dir");
                    p
                }
                // READDIR
                12 if listed < names.len() => {
                    let batch = &names[listed..(listed + 100).min(names.len())];
                    listed += batch.len();
                    let mut p = vec![104];
                    put_u32(&mut p, id);
                    put_u32(&mut p, batch.len() as u32);
                    for name in batch {
                        put_str(&mut p, name);
                        let mut long = b"-rw-r--r--    1 tester   staff  5 Jan  1 00:00 ".to_vec();
                        long.extend_from_slice(name);
                        put_str(&mut p, &long);
                        // SIZE | PERMISSIONS | ACMODTIME
                        put_u32(&mut p, 0x1 | 0x4 | 0x8);
                        p.extend_from_slice(&5u64.to_be_bytes());
                        put_u32(&mut p, 0o100644);
                        put_u32(&mut p, 1_700_000_000);
                        put_u32(&mut p, 1_700_000_000);
                    }
                    p
                }
                12 => status(id, 1),
                // OPEN: any file; READ: endless 64 KiB of zeros; WRITE: accepted.
                3 => {
                    let mut p = vec![102];
                    put_u32(&mut p, id);
                    put_str(&mut p, b"file");
                    p
                }
                5 => {
                    let mut p = vec![103];
                    put_u32(&mut p, id);
                    put_str(&mut p, &[0u8; 64 * 1024]);
                    p
                }
                6 => {
                    let u32_at =
                        |at: usize| u32::from_be_bytes(packet[at..at + 4].try_into().unwrap());
                    let at = 9 + u32_at(5) as usize;
                    let start = u64::from_be_bytes(packet[at..at + 8].try_into().unwrap());
                    let first = {
                        let mut writes = script.writes.lock().unwrap();
                        writes.push((start, start + u64::from(u32_at(at + 8))));
                        writes.len() == 1
                    };
                    if first && script.stall_first_write {
                        continue;
                    }
                    status(id, 0)
                }
                4 => status(id, 0),
                7 | 17 => status(id, 2),
                // REMOVE: the server hangs up, as a dropped connection would.
                13 => {
                    let _ = server
                        .disconnect(russh::Disconnect::ByApplication, "bye".into(), "".into())
                        .await;
                    return Ok(());
                }
                _ => status(id, 8),
            };
            // One write per reply, length included, as OpenSSH's sftp-server does. Two writes
            // become two SSH packets; with Nagle on, the second waits for the client's ACK of the
            // first, which Linux delays by 40 ms (every READDIR then took ~43 ms on CI).
            let mut framed = Vec::with_capacity(4 + reply.len());
            put_str(&mut framed, &reply);
            stream.write_all(&framed).await?;
            stream.flush().await?;
        }
    }

    impl Server {
        fn prompts(&self) -> Auth {
            let prompts: Vec<(Cow<'static, str>, bool)> = self.script.rounds[self.round]
                .iter()
                .map(|(p, e)| (Cow::Borrowed(*p), *e))
                .collect();
            Auth::Partial {
                name: "".into(),
                instructions: "Two steps".into(),
                prompts: prompts.into(),
            }
        }
    }

    impl Handler for Server {
        type Error = russh::Error;

        async fn auth_none(&mut self, _: &str) -> Result<Auth, Self::Error> {
            let mut methods = vec![MethodKind::KeyboardInteractive];
            if self.script.password_method {
                methods.insert(0, MethodKind::Password);
            }
            Ok(Auth::Reject {
                proceed_with_methods: Some(MethodSet::from(&methods[..])),
                partial_success: false,
            })
        }

        async fn auth_password(&mut self, _: &str, password: &str) -> Result<Auth, Self::Error> {
            self.log
                .lock()
                .unwrap()
                .push(format!("password:{password}"));
            Ok(if self.script.password_method && password == PASSWORD {
                Auth::Accept
            } else {
                Auth::reject()
            })
        }

        async fn auth_keyboard_interactive<'a>(
            &'a mut self,
            _: &str,
            _: &str,
            response: Option<russh::server::Response<'a>>,
        ) -> Result<Auth, Self::Error> {
            let Some(response) = response else {
                self.round = 0;
                return Ok(self.prompts());
            };
            let answers: Vec<String> = response
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .collect();
            self.log
                .lock()
                .unwrap()
                .push(format!("answers:{}", answers.join("|")));
            if answers != self.script.expected[self.round] {
                return Ok(Auth::reject());
            }
            self.round += 1;
            Ok(if self.round == self.script.rounds.len() {
                Auth::Accept
            } else {
                self.prompts()
            })
        }

        async fn channel_open_session(
            &mut self,
            channel: Channel<Msg>,
            reply: russh::server::ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            self.opened += 1;
            if self.script.hold_shell && self.opened > 1 {
                // Dropping the handle would refuse the channel; keeping it never answers.
                self.held.push(reply);
                return Ok(());
            }
            self.channels.insert(channel.id(), channel);
            reply.accept().await;
            Ok(())
        }

        async fn subsystem_request(
            &mut self,
            id: ChannelId,
            name: &str,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            if let (Some(channel), "sftp") = (self.channels.remove(&id), name) {
                session.channel_success(id)?;
                tokio::spawn(serve_sftp(
                    channel.into_stream(),
                    self.script.clone(),
                    session.handle(),
                ));
            } else {
                session.channel_failure(id)?;
            }
            Ok(())
        }
    }

    /// Serves `script` on a free local port; returns the port and the server's log.
    pub async fn serve(script: Script) -> (u16, Arc<Mutex<Vec<String>>>) {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ppk");
        let host_key = ppk::parse(
            &std::fs::read_to_string(fixtures.join("ed25519-v3.ppk")).unwrap(),
            None,
        )
        .unwrap();
        let mut config = russh::server::Config::default();
        config.keys = vec![host_key];
        config.auth_rejection_time = Duration::from_millis(10);
        config.auth_rejection_time_initial = Some(Duration::ZERO);
        let config = Arc::new(config);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let server_log = log.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                // Like russh's own `Config::nodelay`, which `run_stream` does not apply.
                let _ = socket.set_nodelay(true);
                let handler = Server {
                    script: script.clone(),
                    round: 0,
                    channels: HashMap::new(),
                    opened: 0,
                    held: Vec::new(),
                    log: server_log.clone(),
                };
                let config = config.clone();
                tokio::spawn(async move {
                    if let Ok(running) = russh::server::run_stream(config, socket, handler).await {
                        let _ = running.await;
                    }
                });
            }
        });
        (port, log)
    }
}

fn kbd_context(port: u16, answer: Arc<TestPrompter>, timeout_secs: u64) -> Ctx {
    let site = site("127.0.0.1", port, "tester", LogonType::Normal, "");
    context_with(site, fake::PASSWORD, answer, timeout_secs, None)
}

fn otp_answers(req: &PromptRequest) -> Value {
    match req {
        PromptRequest::HostKey { .. } => json!("once"),
        _ => json!(fake::CODE),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn keyboard_interactive_answers_only_the_password_prompt_itself() {
    let (port, log) = fake::serve(fake::Script {
        rounds: vec![
            vec![("Password:", false)],
            vec![("Verification code:", true)],
        ],
        expected: vec![vec![fake::PASSWORD], vec![fake::CODE]],
        password_method: false,
        hold_shell: false,
        names: Arc::default(),
        stall_first_write: false,
        writes: Default::default(),
    })
    .await;
    let c = kbd_context(port, TestPrompter::new(otp_answers), 15);
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    assert_eq!(c.prompter.kinds(), ["hostKey", "text"]);
    match &c.prompter.asked.lock().unwrap()[1] {
        PromptRequest::Text { title, message, .. } => {
            assert_eq!(title, "tester@127.0.0.1");
            assert_eq!(message, "Two steps\nVerification code:");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        *log.lock().unwrap(),
        [
            format!("answers:{}", fake::PASSWORD),
            format!("answers:{}", fake::CODE)
        ]
    );
    session.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn keyboard_interactive_never_sends_the_saved_password_to_a_one_time_prompt() {
    // A hidden "One-time password:" prompt, then a second "Password:" (as after a wrong one):
    // both go to the user, the saved password is used only once.
    let (port, log) = fake::serve(fake::Script {
        rounds: vec![
            vec![("Password:", false), ("One-time password:", false)],
            vec![("Password:", false)],
        ],
        expected: vec![vec![fake::PASSWORD, fake::CODE], vec![fake::CODE]],
        password_method: false,
        hold_shell: false,
        names: Arc::default(),
        stall_first_write: false,
        writes: Default::default(),
    })
    .await;
    let c = kbd_context(port, TestPrompter::new(otp_answers), 15);
    SftpSession::connect(c.ctx.clone())
        .await
        .unwrap()
        .close()
        .await;
    assert_eq!(c.prompter.kinds(), ["hostKey", "password", "password"]);
    assert_eq!(log.lock().unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dismissed_keyboard_interactive_prompt_cancels_the_login() {
    let (port, _) = fake::serve(fake::Script {
        rounds: vec![vec![("Verification code:", false)]],
        expected: vec![vec![fake::CODE]],
        password_method: false,
        hold_shell: false,
        names: Arc::default(),
        stall_first_write: false,
        writes: Default::default(),
    })
    .await;
    let c = kbd_context(
        port,
        TestPrompter::new(|r| match r {
            PromptRequest::HostKey { .. } => json!("once"),
            _ => Value::Null,
        }),
        15,
    );
    let err = SftpSession::connect(c.ctx.clone()).await.err().unwrap();
    assert_eq!(err, SessionError::Cancelled("Login cancelled.".into()));
}

/// Review Focus 3 for keyboard-interactive: a code typed after the connect timeout.
#[tokio::test(flavor = "multi_thread")]
async fn the_connect_timeout_waits_while_a_login_prompt_is_open() {
    let (port, _) = fake::serve(fake::Script {
        rounds: vec![vec![("Verification code:", true)]],
        expected: vec![vec![fake::CODE]],
        password_method: false,
        hold_shell: false,
        names: Arc::default(),
        stall_first_write: false,
        writes: Default::default(),
    })
    .await;
    let c = kbd_context(
        port,
        TestPrompter::slow(Duration::from_secs(3), otp_answers),
        1,
    );
    SftpSession::connect(c.ctx.clone())
        .await
        .unwrap()
        .close()
        .await;
    assert_eq!(c.prompter.kinds(), ["hostKey", "text"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn tries_the_saved_password_before_keyboard_interactive() {
    let (port, log) = fake::serve(fake::Script {
        rounds: vec![vec![("Verification code:", true)]],
        expected: vec![vec![fake::CODE]],
        password_method: true,
        hold_shell: false,
        names: Arc::default(),
        stall_first_write: false,
        writes: Default::default(),
    })
    .await;
    let c = kbd_context(port, TestPrompter::new(otp_answers), 15);
    SftpSession::connect(c.ctx.clone())
        .await
        .unwrap()
        .close()
        .await;
    assert_eq!(c.prompter.kinds(), ["hostKey"]);
    assert_eq!(
        *log.lock().unwrap(),
        [format!("password:{}", fake::PASSWORD)]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_answer_is_a_permanent_login_failure() {
    let (port, _) = fake::serve(fake::Script {
        rounds: vec![vec![("Verification code:", true)]],
        expected: vec![vec!["something else"]],
        password_method: false,
        hold_shell: false,
        names: Arc::default(),
        stall_first_write: false,
        writes: Default::default(),
    })
    .await;
    let c = kbd_context(port, TestPrompter::new(otp_answers), 15);
    let err = SftpSession::connect(c.ctx.clone()).await.err().unwrap();
    assert!(
        matches!(&err, SessionError::Permanent(m) if m.starts_with("Authentication failed")),
        "{err:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn times_out_when_the_server_never_answers() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let c = kbd_context(port, TestPrompter::new(otp_answers), 1);
    let started = Instant::now();
    let err = SftpSession::connect(c.ctx.clone()).await.err().unwrap();
    assert_eq!(
        err,
        SessionError::Transient("Timed out while connecting.".into())
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    // The abandoned connection is closed, not left open in the background.
    use std::io::Read;
    let (mut socket, _) = listener.accept().unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut buf = [0u8; 256];
    loop {
        match socket.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => continue, // the client's version line
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => break,
            Err(e) => panic!("the client kept the connection open: {e}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn times_out_when_the_server_never_starts_the_shell() {
    let (port, _) = fake::serve(fake::Script {
        hold_shell: true,
        ..listing_script(Vec::new())
    })
    .await;
    let c = kbd_context(port, TestPrompter::new(otp_answers), 1);
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let started = Instant::now();
    let err = tokio::time::timeout(Duration::from_secs(10), session.open_shell(80, 24))
        .await
        .expect("open_shell never gave up")
        .err()
        .unwrap();
    assert_eq!(
        err,
        SessionError::Transient("Timed out while starting the shell.".into())
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    session.close().await;
}

fn listing_script(names: Vec<Vec<u8>>) -> fake::Script {
    fake::Script {
        rounds: vec![vec![("Password:", false)]],
        expected: vec![vec![fake::PASSWORD]],
        password_method: false,
        hold_shell: false,
        names: Arc::new(names),
        stall_first_write: false,
        writes: Default::default(),
    }
}

/// Review Focus 1: a name that is not valid UTF-8 is shown (lossy), the rest of the listing is
/// intact.
#[tokio::test(flavor = "multi_thread")]
async fn lists_a_non_utf8_name_from_any_server() {
    let (port, _) = fake::serve(listing_script(vec![
        b"bad\xffname.txt".to_vec(),
        b"good.txt".to_vec(),
    ]))
    .await;
    let c = kbd_context(port, TestPrompter::new(otp_answers), 15);
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let entries = session.list("/").await.unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["bad\u{FFFD}name.txt", "good.txt"]);
    assert_eq!(entries[0].owner, "tester");
    assert_eq!(entries[0].group, "staff");
    assert_eq!(entries[0].permissions, "-rw-r--r--");
    assert_eq!(entries[0].size, Some(5));
    assert_eq!(entries[0].modified, Some(1_700_000_000_000));
    session.close().await;
}

/// `closed()` tells the controller when the server drops the connection.
#[tokio::test(flavor = "multi_thread")]
async fn reports_a_connection_the_server_dropped() {
    let (port, _) = fake::serve(listing_script(Vec::new())).await;
    let c = kbd_context(port, TestPrompter::new(otp_answers), 15);
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let closed = session.closed();
    assert!(!session.is_closed());
    assert!(session.delete_file("/anything").await.is_err());
    tokio::time::timeout(Duration::from_secs(5), closed)
        .await
        .expect("closed() resolves when the server hangs up");
    assert!(session.is_closed());
    let err = session.list("/").await.unwrap_err();
    assert!(!err.is_permanent(), "{err:?}");
}

/// Review Focus 5, the client's share: 20,000 entries from a server that answers at once.
#[tokio::test(flavor = "multi_thread")]
async fn lists_twenty_thousand_entries_quickly() {
    let names = (0..20_000)
        .map(|i| format!("file-{i:05}.txt").into_bytes())
        .collect();
    let (port, _) = fake::serve(listing_script(names)).await;
    let c = kbd_context(port, TestPrompter::new(otp_answers), 15);
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let started = Instant::now();
    let entries = session.list("/").await.unwrap();
    let took = started.elapsed();
    assert_eq!(entries.len(), 20_000);
    assert!(took < Duration::from_secs(2), "{took:?}");
    session.close().await;
}

/// Stop on a throttled transfer answers at once, not after the bandwidth limit's pause.
#[tokio::test(flavor = "multi_thread")]
async fn cancels_a_throttled_transfer_at_once() {
    let (port, _) = fake::serve(listing_script(Vec::new())).await;
    let mut c = kbd_context(port, TestPrompter::new(otp_answers), 15);
    // 1 KiB/s: one 64 KiB chunk would hold the transfer for about a minute.
    c.ctx.options.download_limit = 1024;
    c.ctx.options.upload_limit = 1024;
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let source = random_file(dir.path(), "up.bin", 1_000_000);

    for upload in [false, true] {
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            stop.cancel();
        });
        let started = Instant::now();
        let result = if upload {
            session
                .upload(&source, "/up.bin", 0, cancel, &no_progress())
                .await
        } else {
            session
                .download(
                    "/down.bin",
                    &dir.path().join("down.bin"),
                    0,
                    cancel,
                    &no_progress(),
                )
                .await
        };
        let err = result.unwrap_err();
        assert!(err.is_cancelled(), "upload={upload}: {err:?}");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "upload={upload}: {:?}",
            started.elapsed()
        );
    }
    session.close().await;
}

/// An upload never writes further than 4 MiB past a block the server has not confirmed, and a resumed one writes
/// those last 4 MiB again: a gap that an interrupted upload left behind is always filled.
#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_upload_covers_every_gap_an_interrupted_one_can_leave() {
    const MIB: u64 = 1024 * 1024;
    let dir = tempfile::tempdir().unwrap();
    let source = random_file(dir.path(), "up.bin", 12 * MIB as usize);

    let mut script = listing_script(Vec::new());
    script.stall_first_write = true;
    let writes = script.writes.clone();
    let (port, _) = fake::serve(script).await;
    let c = kbd_context(port, TestPrompter::new(otp_answers), 15);
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        stop.cancel();
    });
    let err = session
        .upload(&source, "/up.bin", 0, cancel, &no_progress())
        .await
        .unwrap_err();
    assert!(err.is_cancelled(), "{err:?}");
    session.close().await;
    let reached = writes.lock().unwrap().iter().map(|w| w.1).max().unwrap();
    assert_eq!(
        reached,
        4 * MIB,
        "written past a block that is not confirmed"
    );

    // The server says the file has 10 MiB: any gap lies in the last 4.
    let script = listing_script(Vec::new());
    let writes = script.writes.clone();
    let (port, _) = fake::serve(script).await;
    let c = kbd_context(port, TestPrompter::new(otp_answers), 15);
    let session = SftpSession::connect(c.ctx.clone()).await.unwrap();
    session
        .upload(
            &source,
            "/up.bin",
            10 * MIB,
            CancellationToken::new(),
            &no_progress(),
        )
        .await
        .unwrap();
    session.close().await;
    let mut writes = writes.lock().unwrap().clone();
    writes.sort_unstable();
    assert_eq!(writes.first().unwrap().0, 6 * MIB);
    assert_eq!(writes.last().unwrap().1, 12 * MIB);
    assert!(writes.windows(2).all(|w| w[0].1 == w[1].0), "{writes:?}");
}
