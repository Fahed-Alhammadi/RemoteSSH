# RemoteSSH 3.0: the Tauri app on macOS too

Approved by the owner on 2026-12-21.

## Intent
One app for macOS, Windows and Linux: the Tauri 2 app in `desktop/` (Rust core, React interface). The native
SwiftUI app in `macos/` is removed. Why: one codebase and one updater to maintain instead of two apps kept in step.

## Goals
- The Tauri app builds, is Developer ID signed and notarized, and updates itself on macOS (Apple silicon and Intel).
- `macos/`, Sparkle, `appcast.xml` and `macos.yml` are gone.
- CI runs the desktop tests on macOS too.
- Docs, website, privacy page, SECURITY.md and screenshots describe one app on three systems.

## Non-goals
- No migration from the SwiftUI app (its sites, Keychain entries, known hosts, Sparkle). The owner is the only Mac
  user and will export sites, reinstall and import. 2.x Mac apps are not updated to 3.0.
- No new features and no redesign: the Mac app looks and behaves like the Windows and Linux app.

## Anti-goals
- A Mac build that is not signed and notarized, or that installs an update without checking its signature.
- A dev or test run touching an installed app's data or Keychain entries (global rule 16).

## Constraints
- Same update key (`UPDATE_SIGNING_KEY`, converted by `scripts/tauri-update-key.mjs`); never a new one.
- Existing secrets: `MACOS_CERTIFICATE_P12` / `_PASSWORD` and `UPDATE_SIGNING_KEY` in `desktop-release`,
  `APPLE_API_*` at repo level.
- Global rule 15 says Mac apps are native SwiftUI; the owner overrides it for this project (note in CLAUDE.md).

## Approaches
1. **Tauri on all three (picked).** Most Mac support already exists in `desktop/` (native menu, ⌘ shortcuts,
   Mac selection, `apple-native` keyring, FSEvents, `.app` check in the updater). Costs: the Mac loses native
   SwiftUI controls.
2. Keep the SwiftUI app. Rejected by the owner: two codebases.
3. Tauri on the Mac next to the SwiftUI app for a transition. Rejected by the owner: no transition needed.

## Decisions (owner approved the design as proposed)
- Version 3.0.0, with a "Before you update" note for Mac users.
- One universal build (`universal-apple-darwin`): `RemoteSSH_<v>_universal.dmg` for download and
  `RemoteSSH_<v>_universal.app.tar.gz` (+ `.sig`) for the updater; `latest.json` gets `darwin-aarch64`,
  `darwin-x86_64` (and `-app` variants) pointing at it.
- Minimum macOS 15, as before.
- Downloads get the `com.apple.quarantine` attribute on macOS, like Mark-of-the-Web on Windows.
- `desktop.yml` test matrix adds `macos-latest`; `macos.yml` is deleted.

## Left to the builder
How signing is wired in `release.yml` (Tauri's own `APPLE_*` env signing and notarization, or codesign after the
build), entitlements needed for the hardened runtime in a WKWebView app, and the exact quarantine attribute value.
