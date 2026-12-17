# RemoteSSH 2.0 Tauri (Windows and Linux) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Electron app for Windows and Linux with a Tauri 2 app (Rust core, existing React renderer), same features, same security, small packages.

**Architecture:** The Electron main process (`electron/src/main`, about 3,200 lines of TypeScript) is ported module by module to a Rust crate in `desktop/src-tauri`. The renderer moves to `desktop/src` unchanged except the API bridge, drag and drop and a few style fallbacks. The contract between the two is `shared/api.ts` (40 commands, 8 events): every Tauri command and event keeps the same name and payload shape.

**Tech Stack:** Tauri 2, Rust stable (1.99 here), tokio, serde/serde_json, russh + russh-sftp, suppaftp (async, rustls), rustls, keyring, trash, notify, opener/dialog/os/updater Tauri plugins; React 19, TypeScript 7, Vite 8, Vitest 5, xterm.js 6.

**Spec:** `docs/superpowers/specs/2026-12-17-tauri-windows-linux-design.md`. Behaviour reference: `CLAUDE.md` Conventions and the Electron sources named in each task. Where this plan and the Electron code disagree on behaviour, the Electron code wins.

## Global Constraints

- Branch `tauri-rewrite`. `macos/` is never touched.
- Tauri identifier `app.remotessh.RemoteSSH`, product name `RemoteSSH`, version `2.0.0` (release sets it from the tag).
- Targets: Windows 10/11 x64 + arm64 (NSIS, per-user, WebView2 bootstrapper); Linux x64 + arm64 (AppImage, `.deb`), built on Ubuntu 22.04. `.deb` depends on `libwebkit2gtk-4.1-0`, `libsecret-1-0`. No portable `.exe`, no `.tar.gz`.
- No migration: never read the Electron data folder or `secrets.json`. No `latest.yml`, `latest-linux*.yml`, `update-signatures.json` after 2.0.
- Command and event names, argument names and JSON shapes identical to `electron/src/shared/api.ts` and `types.ts` (serde `rename_all = "camelCase"`, enums as the same strings).
- `.remotessh` format: `{format:"remotessh.sites", version:1, exportedAt, sites, passwords?}`, passwords keyed by uppercase UUID, `exportedAt` ISO 8601 without fractional seconds.
- Security rules from `CLAUDE.md` Conventions → Security, Transfers, Terminal, Hot paths apply unchanged. If a library cannot do one, stop and ask the owner. Feature gaps are closed, not dropped.
- SSH algorithms: exactly what ssh2 1.17 accepts by default, nothing weaker. PuTTY `.ppk` v2 and v3 keys load.
- Updates: `https://github.com/Fahed-Alhammadi/RemoteSSH/releases/latest/download/latest.json`, never the GitHub API; daily background check and download, then "Restart to update"; manual check asks first; Settings switch `checkForUpdates` (default on); signed with `UPDATE_SIGNING_KEY`.
- Rust: `cargo fmt`, `cargo clippy -- -D warnings`, no `unsafe` outside Windows API calls. TypeScript strict as today. Both build warning-free.
- No real hosts, users, keys or paths in code, tests, docs or screenshots.
- Dev runs never touch installed apps (global rule 16): dev identifier `app.remotessh.RemoteSSH.dev`, own data folder.

## Review Focus

1. **Server file names that are not valid UTF-8 or not valid on Windows** (`a:b`, `con`, trailing dot): listing shows them (lossy), downloads refuse or rename them, nothing panics. Test in Task 2 (`local_child`) and Task 5/6 (listing with a non-UTF-8 name).
2. **Connection drops in the middle of a transfer**: the retry resumes the item's own partial file and the final file is byte-identical. Test in Task 8 (fake session that fails once at 50%).
3. **A prompt left open longer than the connect timeout** (host key, keyboard-interactive): the timeout is paused while a prompt is open. Test in Task 5.
4. **Flood output in the terminal** (`yes`, `cat` of a large file): output stays batched and paused above 1 MB unacknowledged; the app stays responsive. Test in Task 10 (fake channel, ack accounting).
5. **Huge folders** (20,000 entries) remote and local: list returns in one event under 2 s on the test server; the renderer's virtual rows are unchanged. Test in Task 5 (live) and Task 7 (local temp dir).

---

## File structure

```
desktop/
  package.json, tsconfig.json, vite.config.mts, index.html
  src/                       renderer moved from electron/src/renderer (App.tsx, components/, hooks, styles.css)
  src/shared/                moved from electron/src/shared (types.ts, site.ts, util.ts, api.ts)
  src/api.ts                 Tauri bridge implementing RemoteSSHApi
  src/drag.ts                pointer-event in-app drag (new)
  tests/                     listing.test.ts, spring.test.ts, api-parity.test.ts, drag.test.ts
  src-tauri/
    Cargo.toml, build.rs, tauri.conf.json, capabilities/main.json, icons/
    src/main.rs, lib.rs      app setup, plugins, window, menu
    src/types.rs             serde mirrors of shared/types.ts
    src/util.rs              RemotePath, Permissions, shell_quote, has_control_chars, compare_versions
    src/site.rs              make_site, normalize_site, effective_port/user, parse_quick_connect, new_id
    src/store/{json_file,settings,queue,known_hosts,certificates,tls_hosts,sites,archive,secrets}.rs
    src/engine/{session,sftp,ftp,ftp_list,ppk,local_fs}.rs
    src/transfers.rs, terminal.rs, edits.rs, prompts.rs, log.rs, controller.rs, commands.rs, menu.rs, updater.rs
    tests/live_sftp.rs, tests/live_ftp.rs   (env-gated like integration.test.ts)
scripts/test-servers.sh      unchanged
scripts/tauri-update-key.mjs (new) UPDATE_SIGNING_KEY → Tauri key format, refuses a mismatch
.github/workflows/desktop.yml (new), release.yml (rewritten desktop part)
```

---

### Task 1: Scaffold `desktop/` with the renderer running in Tauri

**Files:**
- Create: `desktop/package.json`, `desktop/vite.config.mts`, `desktop/tsconfig.json`, `desktop/src-tauri/**` (crate, `tauri.conf.json`, `capabilities/main.json`, icons from `assets/icon.png` via `tauri icon`)
- Copy (not move, so the Electron app keeps building until Task 15): `electron/src/renderer/*` → `desktop/src/`, `electron/src/shared/*` → `desktop/src/shared/`, `electron/tests/{listing,spring}.test.ts` → `desktop/tests/`
- Create: `desktop/src/api.ts`, `desktop/tests/api-parity.test.ts`

**Interfaces:**
- Produces: `desktop/src/api.ts` exports `api: RemoteSSHApi` (same name the renderer imports today from `./api`). Each command is `invoke(method, args)` with args as an object whose keys are the parameter names in `shared/api.ts` (e.g. `listRemote(path)` → `invoke('listRemote', { path })`); each `onX(cb)` is `listen(Events.x, e => cb(e.payload))` returning a sync unsubscribe (`onRefresh` payload `[pane, dir]` spread).
- Produces: Rust `pub const COMMANDS: &[&str]` in `commands.rs` listing every registered command name.

- [ ] **Step 1:** Copy dependency versions from `electron/package.json` for React, xterm, lucide, Vite, Vitest, TypeScript; add `@tauri-apps/api`, `@tauri-apps/cli`, `@tauri-apps/plugin-{os,dialog,opener,updater,process}` latest 2.x. Keep `virtual:licenses` plugin out for now (Task 11).
- [ ] **Step 2: Write `tests/api-parity.test.ts`**: reads `src-tauri/src/commands.rs`, extracts the `COMMANDS` array with a regex, and `expect(new Set(rustCommands)).toEqual(new Set(invokeMethods))`.
- [ ] **Step 3:** Run `npm test` in `desktop/` → parity test FAILS (no commands yet), listing and spring PASS.
- [ ] **Step 4:** Create the crate (`cargo tauri init` layout), `commands.rs` with every command as `#[tauri::command] async fn <name>(...) -> Result<T, String>` returning `Err("not implemented")`, registered in `lib.rs` via `generate_handler!`. CSP in `tauri.conf.json`: `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src ipc: http://ipc.localhost; object-src 'none'; base-uri 'none'; form-action 'none'`. Capabilities: core defaults, `dialog:allow-open`, `dialog:allow-save`, `opener:allow-open-path`, `opener:allow-reveal-item-in-dir`, `os:default`, `updater:default`, `process:allow-restart`. Navigation blocked with `on_navigation` returning false for anything but the app origin.
- [ ] **Step 5:** Run `npm test` → all PASS. Run `npm run tauri dev -- --config '{"identifier":"app.remotessh.RemoteSSH.dev"}'` on this Mac → window shows the renderer with the "disconnected" layout; commands log "not implemented". Stop the dev process by PID.
- [ ] **Step 6:** `cargo clippy -- -D warnings` and `npx tsc --noEmit` clean. Commit `desktop: scaffold Tauri app with the existing renderer`.

### Task 2: Rust types and shared logic

**Files:**
- Create: `src-tauri/src/types.rs`, `util.rs`, `site.rs`, `engine/local_fs.rs` (pure functions only in this task)
- Test: unit tests in each module (`#[cfg(test)]`)

**Interfaces:**
- Produces in `types.rs`: `Site`, `FileEntry`, `AppSettings` (+ `Default` = `defaultSettings`), `OverwriteAction`, `ThemeMode`, `TransferItem`, `TransferDirection`, `TransferStatus`, `LogKind`, `LogLine`, `ConnectionInfo`, `ConnectionState`, `LocalListing`, `RemoteListing`, `SitesUpdate`, `SitesState`, `PromptRequest` (`#[serde(tag = "kind")]`), `TrustAnswer`, `OverwriteAnswer`, `ChmodAnswer`, `PromptEnvelope`, `MenuAction`, `ConnectResult`, `TerminalEvent`, `QueueUpdate`. Times are `i64` ms, sizes `Option<u64>`.
- Produces in `util.rs`: `remote_path::{join, parent, name, normalize}` (port `RemotePath`), `permissions::{parse(&str) -> Option<u32>, symbolic(u32, is_dir) -> String, folder_mode(u32) -> u32}`, `shell_quote(&str) -> String`, `has_control_chars(&str) -> bool`, `compare_versions(&str, &str) -> Ordering`.
- Produces in `site.rs`: `new_id() -> String` (uppercase UUID v4), `make_site(Partial) -> Site`, `normalize_site(serde_json::Value) -> Site`, `invalid_site_fields(&Value) -> Vec<String>`, `effective_port(&Site) -> u16`, `effective_user(&Site) -> String`, `display_address(&Site) -> String`, `parse_quick_connect(host, user, password, port) -> Result<QuickConnect, InputError>` with `QuickConnect { site, password, initial_path: Option<String> }`.
- Produces in `local_fs.rs`: `local_child(dir: &Path, name: &str) -> Option<PathBuf>`, `opens_as_program(name: &str) -> bool` (Windows blocklist from `localFS.ts`), `unique_local_name(&Path) -> PathBuf`, `is_plain_name(&str) -> bool`.

- [ ] **Step 1: Write failing tests** ported 1:1 from `electron/tests/core.test.ts` blocks `quickconnect`, `paths and permissions`, `shellQuote`, `local names from server listings`, `normalizeSite`, `compareVersions` (same inputs and expected values). Add: JSON round-trip of every type against the literal JSON the TS side produces (one fixture string per type, e.g. `{"kind":"hostKey","host":"h","port":22,"keyType":"ssh-ed25519","fingerprint":"SHA256:x","changed":false}`). Add Review Focus 1: `local_child(dir, "a:b")`, `"con"`, `"x."`, `"../x"`, `"a\\b"` → `None` on Windows rules (test both rule sets by passing a `Platform` enum argument, as the TS takes `p`).
- [ ] **Step 2:** `cargo test` → FAIL (not defined).
- [ ] **Step 3:** Implement each function as its TS original does.
- [ ] **Step 4:** `cargo test` → PASS. Commit `desktop: port shared types and pure logic to Rust`.

### Task 3: Stores and secrets

**Files:**
- Create: `src-tauri/src/store/{json_file,settings,queue,known_hosts,certificates,tls_hosts,sites,archive,secrets}.rs`
- Test: unit tests per module; fixture `src-tauri/tests/fixtures/mac-export.remotessh` written by the Mac app's `SiteArchive` encoder (generate with `swift test --filter` helper or hand-write from `macos/Sources/RemoteSSHCore/Storage` format, no real data)

**Interfaces:**
- `json_file::{read<T: DeserializeOwned>(&Path, fallback: T) -> T, write(&Path, &impl Serialize) -> io::Result<()>}` atomic temp+rename, mode 0600 on Unix; `write_async` with debounce support used by queue.
- `SettingsStore::{open(dir), get() -> AppSettings, save(AppSettings)}`; `QueueStore::{load() -> Vec<TransferItem>, schedule_save(Vec<TransferItem>), save_now()}` (compact JSON, 2 s debounce, sync save on quit wins).
- `KnownHostsStore::{check(host, port, key_blob) -> HostKeyStatus {Trusted, Unknown, Changed}, trust(host, port, key_blob)}`; `fingerprint(blob) -> String` ("SHA256:" + base64 no padding).
- `CertificateStore::{has_pin, check(host, port, fp, use_pin) -> Status, trust(host, port, fp, persist)}` (`certificates.json`, "once" kept in memory).
- `TlsHostsStore::{requires_tls(host, port) -> bool, remember(host, port)}`.
- `trait SecretStore: Send + Sync { fn available(&self) -> bool; fn get(&self, id: &str) -> Option<String>; fn set(&self, id: &str, value: &str) -> Result<()>; fn delete(&self, id: &str) -> Result<()>; }` with `KeyringStore` (service `RemoteSSH`, account = site id; `available()` false when the keyring backend errors on a probe) and `MemorySecrets` for tests.
- `SiteStore::{open(dir, Box<dyn SecretStore>), state() -> SitesState, save(SitesUpdate) -> SitesState, password(id) -> Option<String>, site(id) -> Option<Site>}`.
- `archive::{encode(&[Site], Option<&HashMap<String,String>>) -> String, decode(&str) -> Result<(Vec<Site>, HashMap<String,String>), ArchiveError>}`; decode rejects invalid enum values and resets `trustInvalidCertificate`.

- [ ] **Step 1: Failing tests** ported from `core.test.ts` blocks `site archive (.remotessh)` and `stores`, plus: decoding `mac-export.remotessh` gives the same sites, and `encode` output parses in the Mac format (`exportedAt` matches `^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$`); `SiteStore` with `MemorySecrets { available: false }` never stores a password and reports `canStorePasswords: false`.
- [ ] **Step 2:** `cargo test store::` → FAIL.
- [ ] **Step 3:** Implement. Data folder = Tauri `app_data_dir()` passed in by the caller.
- [ ] **Step 4:** `cargo test` → PASS. Commit `desktop: stores, keyring secrets and .remotessh archive`.

### Task 4: Session core

**Files:**
- Create: `src-tauri/src/engine/session.rs`, `src-tauri/src/prompts.rs`

**Interfaces:**
- `enum SessionError { Cancelled(String), Permanent(String), Transient(String) }` with `is_permanent()`; `From<io::Error>` maps `NotFound, PermissionDenied, StorageFull, QuotaExceeded, IsADirectory, NotADirectory, ReadOnlyFilesystem, InvalidFilename, AlreadyExists` to Permanent, the rest Transient; SFTP status codes 2,3,4,5,8 Permanent.
- `#[async_trait] trait RemoteSession: Send + Sync { fn site(&self) -> &Site; fn secure(&self) -> bool; fn is_closed(&self) -> bool; async fn close(&self); async fn pwd(&self) -> Result<String>; async fn list(&self, path: &str) -> Result<Vec<FileEntry>>; async fn stat(&self, path: &str) -> Result<Option<RemoteStat>>; async fn mkdir(&self, path: &str) -> Result<()>; async fn rename(&self, from: &str, to: &str) -> Result<()>; async fn delete_file(&self, path: &str) -> Result<()>; async fn remove_directory(&self, path: &str) -> Result<()>; async fn chmod(&self, path: &str, mode: u32) -> Result<()>; async fn raw_command(&self, cmd: &str) -> Result<String>; async fn download(&self, remote: &str, local: &Path, offset: u64, cancel: CancellationToken, progress: &(dyn Fn(u64) + Send + Sync)) -> Result<()>; async fn upload(&self, local: &Path, remote: &str, offset: u64, cancel: CancellationToken, progress: &(dyn Fn(u64) + Send + Sync)) -> Result<()>; }`
- `struct SessionOptions { connect_timeout: Duration, keep_alive: bool, download_limit: u64, upload_limit: u64, require_tls: bool }`; `struct SessionContext { site, password, options, prompter: Arc<dyn Prompter>, log: LogSink, host_keys, certificates, tls_hosts, on_trust_certificate }`.
- `#[async_trait] trait Prompter: Send + Sync { async fn ask(&self, req: PromptRequest) -> serde_json::Value; }` plus typed helpers `ask_trust`, `ask_text`, `ask_password`, `ask_confirm`, `ask_overwrite`, `ask_chmod`.
- `struct Throttle { bytes_per_second: u64, started: Instant, total: u64 }` with `async fn consume(&mut self, n: usize)` sleeping when ahead (same formula, wait > 5 ms).
- `prompts.rs`: `PromptBroker` implementing `Prompter`: assigns ids, emits `event:prompt` `PromptEnvelope`, awaits a `oneshot` resolved by `answer(id, Value)`; `cancel_all()` resolves every open prompt with `null`.

- [ ] **Step 1: Failing tests:** error classification table; throttle: 1 MiB at 512 KiB/s takes 1.9–2.2 s (tokio paused clock); `PromptBroker` round trip (ask, answer, result) and `cancel_all` → `Value::Null`.
- [ ] **Step 2:** `cargo test engine::session prompts` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** PASS. Commit `desktop: session trait, errors, throttle and prompt broker`.

### Task 5: SFTP session (russh)

**Files:**
- Create: `src-tauri/src/engine/sftp.rs`, `src-tauri/src/engine/ppk.rs`
- Test: unit tests; `src-tauri/tests/live_sftp.rs` (skips unless `RSSH_SFTP_HOST` is set)

**Interfaces:**
- `SftpSession::connect(ctx: SessionContext) -> Result<Arc<SftpSession>>` implementing `RemoteSession`.
- `SftpSession::open_shell(&self, cols: u32, rows: u32) -> Result<ShellChannel>` (used by Task 10; a terminal uses its own `SftpSession` connection).
- `pub fn is_password_prompt(prompt: &str) -> bool` (port from `sftpSession.ts` exactly).
- `ppk::parse(text: &str, passphrase: Option<&str>) -> Result<ssh_key::PrivateKey>` for PuTTY v2 and v3 (RSA, ECDSA, Ed25519; v3 Argon2 KDF).

Behaviour to match `sftpSession.ts`: host key check via `KnownHostsStore` → `hostKey` prompt (once / always / reject; reject is `Cancelled`, never retried); auth order and methods as in Electron (none → publickey from `keyFilePath` with passphrase prompt → password → keyboard-interactive where the saved password answers only one hidden `is_password_prompt` prompt, other prompts go to the user as `password`/`text` prompts); own connect timeout paused while any prompt is open; keep-alive when enabled; algorithm list = ssh2 1.17 defaults (copy the list from `node_modules/ssh2/lib/protocol/constants.js` `DEFAULT_*` into a const with a comment); listing never follows links; non-UTF-8 names lossy-decoded; download writes at `offset` (append) and upload uses SFTP open with offset; abort on cancel token; progress per chunk; throttle when a limit is set; 64 KiB chunks with up to 64 requests in flight when no limit and no resume (fast path, as fastGet/fastPut).

- [ ] **Step 1: Failing unit tests:** `is_password_prompt` cases from `core.test.ts` review block; `ppk::parse` on three generated test keys (create them in the test with `puttygen` output checked into `tests/fixtures/ppk/`, keys made for tests only, no passphrase and one with passphrase `test`) compares the public key with the matching OpenSSH `.pub` fixture.
- [ ] **Step 2: Failing live tests** ported from `integration.test.ts` SFTP block (connect, list, mkdir, rename, upload, resume, download, chmod, delete, keyboard-interactive) plus Review Focus 3 (`prompter` that waits `connect_timeout + 2 s` before trusting the host key → connect still succeeds) and Review Focus 5 (20,000 empty files listed in < 2 s) and Review Focus 1 (a file named with byte 0xFF listed without error).
- [ ] **Step 3:** `cargo test` (unit FAIL) and `../scripts/test-servers.sh cargo test --test live_sftp` (FAIL).
- [ ] **Step 4:** Implement.
- [ ] **Step 5:** Both PASS. Commit `desktop: SFTP session on russh with PuTTY key support`.

### Task 6: FTP / FTPS session (suppaftp)

**Files:**
- Create: `src-tauri/src/engine/ftp.rs`, `src-tauri/src/engine/ftp_list.rs`
- Test: unit tests; `src-tauri/tests/live_ftp.rs` (skips unless `RSSH_FTP_HOST`)

**Interfaces:**
- `FtpSession::connect(ctx: SessionContext) -> Result<Arc<FtpSession>>` implementing `RemoteSession`; all commands go through one `tokio::sync::Mutex` (one command at a time).
- `ftp_list::{parse_mlsd(line) -> Option<FileEntry>, parse_unix_list(line, now) -> Option<FileEntry>, parse_list_date(raw, now) -> Option<i64>}`.
- `PinningVerifier` (rustls `ServerCertVerifier`): verifies normally; on failure, or for a `trustInvalidCertificate` site, records the leaf cert and returns per the `CertificateStore` decision; data connections accept only the control connection's leaf (SHA-256 equality).

Behaviour to match `ftpSession.ts` and `CLAUDE.md` Security: encryption modes `plain`, `explicitIfAvailable` (falls back to plain only if `TlsHostsStore` has never seen TLS for host:port; logs the fallback as an error), `requireExplicit`, `requireImplicit`; certificate checked before login (password never sent before the user accepted), `certificate` prompt with subject/issuer/validity/fingerprint/reason/changed; TLS 1.2 minimum; passive mode (active not supported, as Electron); MLSD when offered else LIST; SIZE for size; keep-alive NOOP; DELE/RMD/MKD; `raw_command` returns the reply text; resume with REST.

- [ ] **Step 1: Failing unit tests:** `parseListDate` cases from `core.test.ts`; LIST and MLSD lines (Unix, symlink, DOS format); pin verifier: same cert passes, different cert → `changed`.
- [ ] **Step 2: Failing live tests** ported from `integration.test.ts` FTP block (plain FTP and FTPES with the self-signed test cert: first connect asks, "once" works this run only, "always" persists, changed cert asks again; TLS lock refuses plain after TLS worked).
- [ ] **Step 3:** Run both → FAIL.
- [ ] **Step 4:** Implement. If suppaftp cannot pin data connections to the control certificate, stop and ask the owner (do not ship without it).
- [ ] **Step 5:** PASS. Commit `desktop: FTP and FTPS session with certificate pinning`.

### Task 7: Local file system

**Files:**
- Modify: `src-tauri/src/engine/local_fs.rs`

**Interfaces:**
- `list_local(path: &Path, show_hidden: bool) -> Result<LocalListing>` (Windows: `""` lists drives with `parent: None`; Unix hidden = dot files; Windows hidden attribute).
- `local_mkdir`, `local_rename`, `local_trash(dir, names)` (`trash` crate), `local_open(dir, names)` (refuses `opens_as_program` names and reveals them instead, as Electron), `local_reveal(dir, names)` (opener plugin).
- `mark_from_internet(file: &Path, source_url: &str)` writes `Zone.Identifier` (`[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=<url>\r\n`) on Windows, no-op elsewhere.
- `local_stat(&Path) -> Option<LocalStat { size, modified, is_dir }>`.

- [ ] **Step 1: Failing tests:** list a temp dir with a file, a folder, a hidden file (both `show_hidden` values); Review Focus 5 local: 20,000 files listed < 1 s; rename to an existing name fails Permanent; `mark_from_internet` writes the exact stream on Windows (`#[cfg(windows)]` test, runs in CI).
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. Commit `desktop: local file system`.

### Task 8: Transfer manager

**Files:**
- Create: `src-tauri/src/transfers.rs`

**Interfaces:**
- `trait TransferHost: Send + Sync` mirroring `TransferHost` in `transfers.ts` (`settings`, `site`, `connect_session`, `browse_session`, `prompter`, `status`, `error`, `publish(QueueUpdate)`, `transfer_finished`).
- `TransferManager::{new(host, queue_store), enqueue_download(entries, remote_dir, local_dir), enqueue_upload(local_paths, remote_dir), snapshot() -> QueueUpdate, set_processing(bool), stop_all(), remove(ids), retry(ids), clear_finished(), close_idle()}`.

Behaviour: port `transfers.ts` line for line in meaning: workers up to `maxConcurrentTransfers`, one pooled session each, separate from browse; retries only for non-permanent errors with backoff 1, 2, 4 … 30 s up to `retryCount`; one free retry on a fresh session after a failure on a reused one; retry resumes the item's own partial file; overwrite questions serialised and "apply to all" covers waiting ones and resets when the queue drains; upload Rename never overwrites; folder expansion with the session captured at enqueue, links not followed, depth limit 64; recursive chmod order children-first with `folder_mode`; idle sessions closed on Disconnect, on settings change and 60 s after the queue empties; UI updates coalesced to 10 Hz; queue persisted via `QueueStore` (2 s debounce); items unfinished at start restored as `failed` with error "Interrupted when RemoteSSH quit"; Windows downloads call `mark_from_internet`.

- [ ] **Step 1: Failing tests** ported from the `TransferManager` and `review fixes` blocks of `core.test.ts` using a fake `RemoteSession` (in-memory files), plus Review Focus 2: fake download fails with Transient at 50%, retry resumes from the partial size, result equals the source bytes.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. Commit `desktop: transfer queue`.

### Task 9: Controller, commands, log, View/Edit, menu

**Files:**
- Create: `src-tauri/src/controller.rs`, `log.rs`, `edits.rs`, `menu.rs`; fill `commands.rs`

**Interfaces:**
- `Controller` owns stores, `PromptBroker`, `TransferManager`, `Terminals`, the browse session, `connect_generation: AtomicU64`; one method per command with the same semantics as `controller.ts`.
- `log.rs`: `LogBatcher` collecting `LogLine`s and emitting `event:log` every 50 ms.
- `edits.rs`: `EditWatcher::{watch(local, remote, site_id), stop_all()}` with `notify`; temp folders `remotessh-edit-*` removed when unwatched and on quit; re-uploads on change after a `confirm` prompt as Electron does.
- `menu.rs`: native menu with the same items and accelerators as `electron/src/main/main.ts`; each emits `event:menu` with a `MenuAction`. Ctrl+` toggles the terminal.
- Window: `homeDir`, `chooseKeyFile`, `chooseFolder`, `importSites`, `exportSites` via the dialog plugin; theme from `AppSettings.theme` applied with `window.set_theme` before show.

- [ ] **Step 1: Failing tests:** `LogBatcher` emits once per 50 ms window (paused clock); superseded connect (generation check) drops the older result; `api-parity.test.ts` still passes with real handlers; quick connect of a malformed host returns the same error text as TS (`hostname`, `Invalid protocol`, `Invalid port`).
- [ ] **Step 2:** FAIL. **Step 3:** Implement all 40 commands. **Step 4:** PASS, plus manual: `tauri dev` (dev identifier) against `scripts/test-servers.sh` → connect SFTP and FTPES, browse, upload, download, rename, delete, chmod, View/Edit, import/export a `.remotessh` file. Commit `desktop: controller and commands`.

### Task 10: Terminal

**Files:**
- Create: `src-tauri/src/terminal.rs`

**Interfaces:**
- `Terminals::{open(site, cols, rows, dir: Option<String>) -> Result<u32>, input(id, data), resize(id, cols, rows), close(id), ack(id, chars)}` emitting `event:terminal` `Vec<TerminalEvent>` batched every 16 ms; pause reading above 1,048,576 unacknowledged chars, resume below 204,800; `ended` set once ("exit N" or "closed").
- Initial ` cd -- '<dir>' && clear` (leading space) unless `dir` is the login dir; refused when `has_control_chars(dir)`. Own SSH connection, logs only errors, survives browse disconnects.

- [ ] **Step 1: Failing tests** ported from the `Terminals` tests in `core.test.ts` with a fake channel, plus Review Focus 4: fake channel produces 5 MB at once → no more than 1 MB + one batch is emitted before an ack, reading resumes after acks bring it under 200 KB.
- [ ] **Step 2:** FAIL. **Step 3:** Implement on `SftpSession::open_shell`. **Step 4:** PASS, plus live test: open, `echo hi`, exit gives `ended: "exit 0"`. Commit `desktop: SSH terminal`.

### Task 11: Renderer changes (drag and drop, platform, About, styles)

**Files:**
- Create: `desktop/src/drag.ts`, `desktop/tests/drag.test.ts`
- Modify: `desktop/src/components/FilePane.tsx`, `TerminalView.tsx`, `AboutDialog.tsx`, `App.tsx` (only `pathForFile` and platform), `styles.css`, `vite.config.mts`, `scripts/notices.mjs` (moved)

**Interfaces:**
- `drag.ts`: `startDrag(e: PointerEvent, payload: OwnDragPayload, preview: string): void`, `useDropTarget(ref, accepts: (p: OwnDragPayload) => boolean, onDrop: (p) => void)`; threshold 4 px before a drag starts; Escape cancels; drop targets get the same `data-drop` highlight the HTML drag used. `OwnDragPayload` is the object the current `application/x-remotessh` payload carries.
- External drops: `getCurrentWebview().onDragDropEvent` gives paths and position; `FilePane` decides the target pane by hit-testing the position. `pathForFile` is removed from `RemoteSSHApi` (update `shared/api.ts` and the parity test).
- `platform` = `platform()` from `@tauri-apps/plugin-os` mapped to `win32` / `linux` (values the renderer already checks).
- About: version from `getVersion()`; third-party licenses from `cargo about generate` (Rust crates) + existing npm notice collector, bundled offline; Chromium notices removed.
- `styles.css`: `@supports not (transition-timing-function: linear(0, 1))` fallback to `cubic-bezier(0.2, 0.8, 0.2, 1)`; `@supports not (backdrop-filter: blur(1px))` solid menu background.

- [ ] **Step 1: Failing tests** in `drag.test.ts`: no drag below 4 px; drag starts above it; Escape cancels; a payload not created by `startDrag` is never accepted.
- [ ] **Step 2:** FAIL. **Step 3:** Implement and switch `FilePane` and `TerminalView` to it. **Step 4:** PASS; manual on this Mac (dev identifier): pane-to-pane drag, drag to terminal, Finder drop onto both panes. Commit `desktop: renderer bridge, pointer drag and drop, About`.

### Task 12: Updater

**Files:**
- Create: `src-tauri/src/updater.rs`, `scripts/tauri-update-key.mjs`

**Interfaces:**
- `updater::start(app)`: if `checkForUpdates`, check at start and every 24 h, download in the background, then ask "Restart to update" (Restart Now / Later; Later installs on next quit). Menu "Check for Updates…" always works and asks before downloading. Endpoint and public key in `tauri.conf.json` `plugins.updater`.
- `scripts/tauri-update-key.mjs < keys/UPDATE_SIGNING_KEY.pem` prints the key in Tauri's format and the matching public key; exits non-zero if the public key differs from `tauri.conf.json`.

- [ ] **Step 1:** Write the key script; run it on `keys/UPDATE_SIGNING_KEY.pem` locally (never print the private key to the log; write to a file under `keys/`). If Tauri's format cannot carry this Ed25519 key, stop and ask the owner.
- [ ] **Step 2: Test:** build 2.0.0-test1 and 2.0.0-test2 locally with the converted key, serve a `latest.json` from a local HTTP server via `TAURI_UPDATER_ENDPOINT` override in a dev-only build, confirm test1 downloads, verifies and installs test2; confirm a `latest.json` with a wrong signature is refused. Record what was seen.
- [ ] **Step 3:** Commit `desktop: signed updates`.

### Task 13: Packaging, CI and release

**Files:**
- Modify: `desktop/src-tauri/tauri.conf.json` (bundle), `.github/workflows/release.yml`, `.github/dependabot.yml`
- Create: `.github/workflows/desktop.yml`
- Delete: `.github/workflows/windows.yml`, `linux.yml`

**Interfaces:**
- Bundle: NSIS `installMode: currentUser`, `webviewInstallMode: downloadBootstrapper`; Linux `deb.depends` as Global Constraints; `fileAssociations` `.remotessh`; `createUpdaterArtifacts: true`.
- `desktop.yml` on push/PR touching `desktop/**`: matrix `ubuntu-22.04`, `windows-latest`; `npm ci`, `npm test`, `npx tsc --noEmit`, `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`; on Ubuntu also `scripts/test-servers.sh cargo test --test live_sftp --test live_ftp`; `audit` job: `cargo audit` and `npm audit --omit=dev`, weekly schedule opens one issue on findings. Read-only token, SHA-pinned actions, `persist-credentials: false`, `timeout-minutes`.
- `release.yml`: desktop matrix `windows-latest` (x64), `windows-11-arm` (arm64), `ubuntu-22.04` (x64), `ubuntu-22.04-arm` (arm64) builds with `tauri build`, version from the tag; signing of updater artifacts in environment `desktop-release` with `TAURI_SIGNING_PRIVATE_KEY` derived from `UPDATE_SIGNING_KEY` at run time (no new secret if Task 12 conversion works); a final job writes `latest.json` (platforms `windows-x86_64`, `windows-aarch64`, `linux-x86_64`, `linux-aarch64`) and publishes one release with the Mac zip and `appcast.xml`. Nothing published if any job fails.
- Dependabot: npm + cargo for `/desktop`, Electron entries removed, Swift and Actions unchanged.

- [ ] **Step 1:** Push the branch; `desktop.yml` green on both OSes.
- [ ] **Step 2:** Run `release.yml` with `workflow_dispatch` in dry-run mode (build all targets, upload as workflow artifacts, no release). Record package sizes.
- [ ] **Step 3:** Commit `ci: Tauri desktop builds and release`.

### Task 14: Run the real packages, screenshots

- [ ] **Step 1:** Install the dry-run `.deb` and AppImage in an Ubuntu 22.04 VM or container with a display (Xvfb + noVNC is fine) and the Windows x64 installer on a Windows 11 VM or the CI runner; connect to the test servers (SFTP, FTPES with pin prompt, terminal, transfers, View/Edit). Write down what was seen and what was not.
- [ ] **Step 2:** Screenshots into `screenshots/windows/` and `screenshots/linux/` (light and dark: main window, terminal, About, Settings → Updates) with the neutral demo data from `CLAUDE.md`; replace `screenshots/desktop/windows-linux-*` and the matching `Website/images/` files (with `srcset` variants).
- [ ] **Step 3:** Stop every VM, container and test server started; remove their temp data. Commit `screenshots: Tauri 2.0`.

### Task 15: Remove Electron, update docs

**Files:**
- Delete: `electron/`, `windows/`, `linux/`
- Modify: `README.md`, `SECURITY.md`, `CHANGELOG.md`, `Website/index.html`, `Website/app.js` (download names: `.exe` x64/arm64, AppImage, `.deb`), `Website/privacy.html` (updater wording, date), `CLAUDE.md`

- [ ] **Step 1:** Delete the folders; grep the repo for `electron` and fix every remaining reference (workflows, docs, scripts).
- [ ] **Step 2:** README: tech stack, install (uninstall 1.x first on Windows/Linux), minimum systems, sizes, project structure, build from source (`cd desktop && npm ci && npm run tauri build`), Known limitations. CHANGELOG `## 2.0.0 (date)` with **Before you update:** uninstall RemoteSSH 1.x on Windows and Linux, then install 2.0; saved sites do not carry over (export them to a `.remotessh` file in 1.x first, then import).
- [ ] **Step 3:** `CLAUDE.md` rewritten for `desktop/` (structure, commands, conventions that named Electron, secrets `TAURI` key note).
- [ ] **Step 4:** Full check: `desktop.yml` green, `macos.yml` green, website renders. Commit `remove Electron app; docs for 2.0`. Open a PR; release `v2.0.0` only on the owner's word.
