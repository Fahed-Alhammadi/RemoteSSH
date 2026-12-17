# RemoteSSH 2.0 for Windows and Linux: Tauri design

Date: 2026-12-17. Status: draft, waiting for owner approval.

## Intent

Replace the Electron app for Windows and Linux with a Tauri 2 app: a Rust core and the existing React screens.
The goals are a small download (the Electron packages are 110 to 128 MB), lower memory use, and no more
Chromium security churn. The macOS app stays native SwiftUI and does not change.

Users today are the owner and two friends. The owner tells them to uninstall 1.x and install 2.0 by hand.

## Goals

- Same features and behaviour as Electron 1.4.1 on Windows (x64, arm64) and Linux (x64, arm64).
- Same look: the React renderer (`App.tsx`, `components/`, `styles.css`, "Workbench" tokens) is reused as is.
- Same security rules as today (listed under Constraints).
- A professional result: typed Rust core, tests, CI per platform, signed updates, docs and screenshots updated.

## Non-goals

- No migration from 1.x: no reading of the old Electron data folder or `secrets.json`, no bridge release, no
  Electron update files (`latest.yml`, `latest-linux*.yml`, `update-signatures.json`) in 2.0 or later.
- No changes to the macOS app, its Sparkle feed or its features.
- No new features. Parity first.
- No portable `.exe` and no `.tar.gz` (Tauri does not build them well; AppImage covers "no install" on Linux).

## Anti-goals (a failure even if it works)

- Any weaker security than 1.4.1 (host keys, certificate pinning, password handling).
- A UI that looks or behaves noticeably different from the Mac app and 1.4.1.
- Hand-written updater code. Use Tauri's updater plugin.
- Secrets in the repo, logs or test fixtures.

## Constraints

- Shared `.remotessh` site file format with the Mac app (import/export must round-trip with it).
- One version and one GitHub release for all platforms (`vX.Y.Z` tag). 2.0.0 is the first Tauri release.
- Keep every security behaviour of the Electron engine (see `CLAUDE.md` Conventions):
  - SFTP host keys checked against `known_hosts.json`; unknown or changed keys go to the user as a prompt.
  - Keyboard-interactive: the saved password answers only one hidden prompt that is exactly a password prompt
    ("Password:", "user@host's password:"); OTP and other prompts go to the user. Own connect timeout.
  - FTPS: certificate checked before login; every data connection pinned to the control connection's
    certificate; unverifiable certificates are pinned ("once" or "always"), never trusted blindly; "TLS if
    available" downgrade lock; TLS 1.2 minimum.
  - FTP serialises commands (one at a time per connection).
  - Transfer throttle and queue semantics as in `transfers.ts`, queue persisted in `queue.json`.
  - Terminal output batched every 16 ms with flow control (pause above 1 MB unacknowledged, resume below 200 KB).
  - Webview locked down: strict CSP, no navigation, no remote content, Tauri capabilities limited to what the
    app uses.
  - Also kept, as listed in `CLAUDE.md` Conventions: "TLS if available" lock (`tls-hosts.json`); server file names
    with `..` or separators rejected for local paths; Windows downloads get Mark-of-the-Web (`Zone.Identifier`,
    ZoneId=3); the View/Edit blocklist (scripts and programs are revealed, not opened); paths with control
    characters are never typed into a shell; drag and drop only accepts the app's own drag payload; transfer
    retry rules (connection errors only, backoff 1 to 30 s, permanent errors fail at once, resume own partial
    file); interrupted queue items restored as failed on start; log lines batched every 50 ms; queue updates
    at 10 Hz.
  - Every Conventions rule in `CLAUDE.md` that names Electron is the reference for the Rust version. Where the
    Rust libraries cannot do the same thing, stop and ask the owner rather than weaken it.
- Updates follow global rule 15: GitHub Releases only, fixed file `releases/latest/download/latest.json`, never the
  GitHub API, daily background download then "Restart to update", Settings switch for automatic updates (on by
  default), signed with `UPDATE_SIGNING_KEY` (one key per project). `appcast.xml` for the Mac stays in the same
  release, so every release marked Latest carries both `appcast.xml` and `latest.json`.
- CI rules from global section 2a: read-only token, actions pinned to SHAs, `persist-credentials: false`,
  `timeout-minutes`, `cargo audit` + `npm audit` on push and weekly.

## Approaches considered

1. **Tauri 2, Rust core, keep the React renderer (chosen).** Only the Electron main process (about 3,200 lines)
   is rewritten. The renderer talks to the core through one typed API (`shared/api.ts`, about 40 calls and 8
   events), so only the 9-line `renderer/api.ts` bridge changes. Small packages, same look.
2. **Pure Rust UI (egui, iced or Slint).** Rewrites every screen, loses xterm.js, looks less polished. Rejected.
3. **Stay on Electron.** No work, keeps 120 MB packages and Chromium churn. Rejected by the owner.

## Design

### Repository layout

- `desktop/` (new, replaces `electron/`, `windows/`, `linux/`):
  - `src/` the React renderer moved from `electron/src/renderer`, plus `shared/` types.
  - `src/api.ts` implements `RemoteSSHApi` with `@tauri-apps/api` `invoke` and `listen`.
  - `src-tauri/` the Rust crate: `tauri.conf.json`, `capabilities/`, `src/`.
- `electron/`, `windows/`, `linux/` are deleted in the same branch once 2.0 reaches parity.
- `macos/` unchanged.

### Rust core (`desktop/src-tauri/src/`)

Same shape as the Electron main process, one module per file:

| Module | Replaces | Library |
|---|---|---|
| `commands.rs` | IPC handlers in `controller.ts` | Tauri commands, one per API method |
| `controller.rs` | `controller.ts` | tokio |
| `engine/session.rs` | `session.ts` (trait, throttle, mutex) | tokio |
| `engine/sftp.rs` | `sftpSession.ts` | `russh` + `russh-sftp` |
| `engine/ftp.rs` | `ftpSession.ts` | `suppaftp` (async, rustls) with a custom certificate verifier for pinning |
| `engine/local_fs.rs` | `localFS.ts` | std, `trash` crate |
| `transfers.rs` | `transfers.ts` | tokio |
| `terminal.rs` | `terminal.ts` | russh channel with PTY |
| `store/*.rs` | `store/*.ts` | serde JSON files in the Tauri app data folder |
| `secrets.rs` | `safeStorage` | `keyring` crate (Windows Credential Manager, Linux Secret Service) |
| `edits.rs` | View/Edit watcher | `notify` crate, temp folders cleaned on quit |
| `menu.rs` | Electron menu | Tauri menu, emits `MenuAction` events |
| `updater.rs` | `updater.ts` | `tauri-plugin-updater` |

Every API method and event in `shared/api.ts` keeps its name and payload shape, so the renderer does not change.
Types are mirrored in Rust with serde (`camelCase`).

### Renderer changes (small)

- `api.ts`: Tauri bridge instead of `window.remotessh`.
- Drag and drop from the file manager: Tauri gives paths through its window drag-drop event, not `File`
  objects, so `pathForFile` is replaced by those paths in `FilePane`.
- `platform` comes from `@tauri-apps/plugin-os`.
- About dialog: version read at runtime from Tauri (`getVersion()`). Third-party licenses page lists the Rust
  crates (generated at build time, for example with `cargo-about`) plus the npm libraries bundled in the
  renderer; the Chromium notices file goes away.

### Data and secrets

- Data folder: Tauri's app data folder for identifier `app.remotessh.RemoteSSH`. Fresh start: no import from
  1.x (users can still import a `.remotessh` file).
- Saved passwords and key passphrases in the OS keyring, keyed by site ID. If the keyring is not available
  (Linux without Secret Service), passwords are not saved and the user is told once, same as today's
  `basic_text` refusal.

### Packaging and release

- Windows: NSIS installer, per-user, x64 and arm64. Needs WebView2 (built into Windows 10/11; installer uses the
  bootstrapper if missing).
- Linux: AppImage and `.deb`, x64 and arm64. `.deb` depends on `libwebkit2gtk-4.1-0` and `libsecret-1-0`.
- `.remotessh` file association on both.
- `release.yml`: builds Mac (unchanged) and Tauri for the four targets, writes `latest.json`, publishes one
  release. `windows.yml` and `linux.yml` become one `desktop.yml` (Rust tests, clippy, renderer tests, build).
- Dependabot: cargo and npm for `desktop/`, Electron entries removed.

### Testing

- Rust unit tests for the pure logic (paths, listing parse, throttle, prompt matching, pin store, site file
  round-trip with a fixture written by the Mac app).
- Integration tests against `scripts/test-servers.sh` (sshd + pyftpdlib): connect, list, mkdir, rename, delete,
  chmod, upload, download, resume, FTPS pinning, keyboard-interactive.
- Renderer tests kept (`listing`, `spring`).
- Manual run on Linux and Windows (virtual machines or CI runners) and screenshots for `screenshots/windows`,
  `screenshots/linux`, README and website.

### Docs

README (install, tech stack, structure, build from source, sizes), `SECURITY.md`, `CHANGELOG.md` (2.0.0 with a
"Before you update: uninstall 1.x first" note), website download section, privacy page if the updater text
changes, `CLAUDE.md`.

## Calls made after the builder check (owner to confirm)

- **Feature parity includes key and server support.** PuTTY `.ppk` keys (v2 and v3) load as in 1.4.1 (ssh2
  `parseKey`); if russh cannot read them, the app converts them itself. SSH algorithms: enable exactly what
  ssh2 accepted in 1.4.1, nothing weaker. Plain feature gaps are closed, not dropped; if one truly cannot be
  closed, stop and ask.
- **In-app drag and drop moves to pointer events.** Tauri's file-drop handling on Windows disables HTML drag
  and drop inside the page, which would break pane-to-pane drags and drag-to-terminal. In-app drags are
  re-done with pointer events (still only the app's own payload); drops from the file manager use Tauri's
  drag-drop event. This is the one larger renderer change.
- **Minimum systems (proposed):** Windows 10 and 11; Linux with WebKitGTK 4.1 (Ubuntu 22.04, Debian 12,
  Fedora 38 and newer). Linux builds run on Ubuntu 22.04 so the AppImage and `.deb` work there and later.
  The Workbench styles get fallbacks where WebKitGTK lacks a feature (`linear()` springs, `backdrop-filter`).

## Left to the builder

- Exact crate versions (latest stable at build time) and how the custom FTPS verifier is wired into suppaftp.
- Whether `UPDATE_SIGNING_KEY` (Ed25519 PEM) can be converted to Tauri's minisign key format. If it cannot,
  stop and ask the owner before creating a second key.
- How Windows and Linux are run for screenshots (CI runner, VM or both).
