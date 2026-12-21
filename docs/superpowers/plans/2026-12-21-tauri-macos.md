# RemoteSSH 3.0: Tauri on macOS Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship the Tauri app in `desktop/` as the macOS app (universal, signed, notarized, self-updating) and remove the SwiftUI app.

**Architecture:** The Rust core and React interface already carry macOS code paths (native menu, ⌘ shortcuts, Keychain via `keyring/apple-native`, FSEvents, `.app` check in `updater.rs`). This plan adds the Mac bundle config, quarantine on downloads, Mac entries in `latest.json`, a Mac build in `release.yml` and CI, then deletes `macos/` and updates the docs.

**Tech Stack:** Tauri 2, Rust, React/TypeScript, Vitest, GitHub Actions (`macos-15`), Apple `codesign`/`notarytool`.

**Spec:** `docs/superpowers/specs/2026-12-21-tauri-macos-design.md`

## Global Constraints

- Version 3.0.0; CHANGELOG "Before you update": Mac users export sites in 2.x, quit and delete the old app, install 3.0, import.
- One universal Mac build: `RemoteSSH_<v>_universal.dmg` (download) and `RemoteSSH_<v>_universal.app.tar.gz` (updater, signed by the sign job).
- `latest.json` keys `darwin-aarch64`, `darwin-x86_64`, `darwin-aarch64-app`, `darwin-x86_64-app` → the `.app.tar.gz`.
- Minimum macOS 15.0 (`bundle.macOS.minimumSystemVersion`).
- Same update key; no new secrets. Developer ID signing from `MACOS_CERTIFICATE_P12`, notarization from `APPLE_API_*`.
- No `unsafe` outside Windows API calls; clippy `-D warnings`; `tsc` strict.
- Dev runs use identifier `app.remotessh.RemoteSSH.dev` (global rule 16).

## Review Focus

1. A Mac download opened from Finder: quarantine attribute set, so Gatekeeper checks a downloaded app or script → test in Task 1.
2. `latest.json` missing the Mac package → script must refuse to write (as for other platforms) → test in Task 2.
3. The dmg itself must be notarized and stapled, not only the app inside → checked in Task 3 (`spctl -a -t open --context context:primary-signature`, `stapler validate`).
4. The updater on a `tauri dev` run must not try to replace itself (only a real `.app`) → existing `installable()`; seen in Task 5.
5. Keychain: the dev build must use its own service (identifier), never "RemoteSSH" or the release identifier → seen in Task 5.

---

### Task 1: Quarantine on macOS downloads

**Files:** Modify `desktop/src-tauri/src/engine/local_fs.rs`, `desktop/src-tauri/Cargo.toml` (add `xattr = "1.7.0"` under `[target.'cfg(target_os = "macos")'.dependencies]`).

**Interfaces:** `mark_from_internet(file: &Path, source_url: &str)` keeps its signature; new `pub fn quarantine_value(now_secs: u64) -> String` returns `format!("0081;{now_secs:08x};RemoteSSH;")`.

- [ ] Test `quarantine_value_has_flags_time_and_agent`: `quarantine_value(0x5f5e100) == "0081;05f5e100;RemoteSSH;"`.
- [ ] Rewrite `mark_from_internet_is_a_no_op_off_windows` as `mark_from_internet_tags_the_file`: on macOS `xattr::get(&f, "com.apple.quarantine")` starts with `0081;`; on Linux the folder still has 1 entry; Windows unchanged.
- [ ] Implement with `xattr::set` under `#[cfg(target_os = "macos")]`, best effort (ignore errors). Update the doc comment.
- [ ] `cargo test --locked engine::local_fs`, `cargo clippy --all-targets --locked -- -D warnings` pass on the Mac.

### Task 2: Mac entries in latest.json

**Files:** Modify `desktop/scripts/latest-json.mjs`, `desktop/tests/latest-json.test.ts`.

- [ ] Test: with `RemoteSSH_3.0.0_universal.app.tar.gz` (+ `.sig`) among the files, `platforms['darwin-aarch64'].url` and `['darwin-x86_64-app'].url` end with that name; without it, `buildLatestJson` throws naming `darwin-aarch64`. Replace the old `RemoteSSH-2.1.0-macos.zip` fixture (it is no longer an extra file the script ignores; keep an ignored-file case with the `.dmg`).
- [ ] Add `{ pattern: ^${p}universal\.app\.tar\.gz$, keys: ['darwin-aarch64', 'darwin-x86_64', 'darwin-aarch64-app', 'darwin-x86_64-app'] }`; update the header comment (all three systems).
- [ ] `npx vitest run tests/latest-json.test.ts` passes.

### Task 3: Mac bundle, release and CI

**Files:** Modify `desktop/src-tauri/tauri.conf.json`, `.github/workflows/release.yml`, `.github/workflows/desktop.yml`; delete `.github/workflows/macos.yml`.

- [ ] `tauri.conf.json`: `bundle.targets` add `"app"`, `"dmg"`; `bundle.macOS = { "minimumSystemVersion": "15.0" }`.
- [ ] `release.yml` job `macos` (env `desktop-release`, tag runs only, `macos-15`): keep the keychain import step; Node 24, Rust stable with targets `aarch64-apple-darwin,x86_64-apple-darwin`, cargo-about; `npm ci`, `npm test`; same "Set the version" step (BSD `sed -i ''`); `npm run tauri -- build --ci --target universal-apple-darwin --bundles app,dmg --config <version conf>` with `APPLE_SIGNING_IDENTITY=$SIGN_IDENTITY`, `APPLE_API_KEY`, `APPLE_API_ISSUER`, `APPLE_API_KEY_PATH` (Tauri signs + notarizes + staples the app). Then codesign the dmg, `notarytool submit --wait`, `stapler staple`; `tar -czf RemoteSSH_${VERSION}_universal.app.tar.gz -C <bundle>/macos RemoteSSH.app`; check `spctl -a -vv` on the app and `stapler validate` on the dmg; upload artifact `desktop-macos`.
- [ ] `sign` job `needs: [desktop, macos]`, signs `*.app.tar.gz` too (7 packages). A manual run has no Mac build: the sign job and latest.json then cover 6 packages; keep the dry run working by letting the count and latest.json Mac entry depend on `RELEASE` (latest-json gets `--allow-missing darwin` only on a dry run).
- [ ] `release` job: `needs: [sign]`; required files `latest.json`, `RemoteSSH_${v}_universal.dmg`; no `appcast.xml`/zip; drop `*.app.tar.gz.sig` like other `.sig`.
- [ ] `desktop.yml`: test matrix adds `macos-15` (no live tests there; `test-servers.sh` on Ubuntu only). Delete `macos.yml`.
- [ ] actionlint (VM) clean.

### Task 4: Remove the SwiftUI app and update the docs

**Files:** delete `macos/`; modify `README.md`, `CHANGELOG.md`, `SECURITY.md`, `Website/index.html`, `Website/app.js`, `Website/privacy.html`, `CLAUDE.md`, `.github/dependabot.yml` (drop swift).

- [ ] CHANGELOG `## Unreleased` → content for 3.0.0 with "Before you update".
- [ ] README: one Tauri app on three systems; Mac download is the dmg; data locations (`~/Library/Application Support/app.remotessh.RemoteSSH`, Keychain service `app.remotessh.RemoteSSH`); build from source; tech stack; badges (drop macOS badge).
- [ ] Website: `app.js` `HERO_ASSET.mac = '_universal\\.dmg$'` and the download column; copy that says SwiftUI/Sparkle; privacy page (updates via `latest.json` on all three, Mac data path), date 2026-12-21.
- [ ] SECURITY: scope (one app), updates (Tauri updater everywhere), Mac signed + notarized.
- [ ] CLAUDE.md: structure, commands, release, owner's override of global rule 15 for this project.

### Task 5: Build and try it on the Mac

- [ ] `npm ci`, `npm test`, `npm run typecheck`, `cargo fmt --check`, clippy, `cargo test`, live tests via `../../scripts/test-servers.sh cargo test --locked --test live_sftp --test live_ftp --test live_controller`.
- [ ] `npm run tauri build -- --bundles app --config '{"identifier":"app.remotessh.RemoteSSH.dev"}'` (unsigned, ad hoc), start it, connect to the test servers, download a file and check `xattr -p com.apple.quarantine`; Mac screenshots in `screenshots/macos/` and the website.
- [ ] Clean up: stop the app and servers by PID, delete `target/`, `dist/`, `node_modules/`, the dev app's data folder and its Keychain entries.
