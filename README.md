<p align="center"><img src="assets/icon.png" alt="" width="88"></p>

<h1 align="center">RemoteSSH</h1>

<p align="center">A free SFTP, FTP and FTPS client for macOS, Windows and Linux.<br>Your computer and your server side by side, with a transfer queue and an SSH terminal.</p>

<p align="center">
  <a href="CHANGELOG.md"><img src="https://img.shields.io/github/v/release/Fahed-Alhammadi/RemoteSSH?label=latest&color=2F5FD0" alt="Latest release"></a>
  <a href="https://github.com/Fahed-Alhammadi/RemoteSSH/actions/workflows/desktop.yml"><img src="https://github.com/Fahed-Alhammadi/RemoteSSH/actions/workflows/desktop.yml/badge.svg?branch=main" alt="Build and tests"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-141A23" alt="MIT License"></a>
</p>

<p align="center">
  <a href="https://fahed-alhammadi.github.io/RemoteSSH/">Website</a> ·
  <a href="#install">Download</a> ·
  <a href="#features">Features</a> ·
  <a href="CHANGELOG.md">What's new</a> ·
  <a href="SECURITY.md">Security</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="Website/images/app-dark.webp">
    <img src="Website/images/app-light.webp" alt="RemoteSSH connected over SFTP: saved sites in the sidebar, the local and remote folders side by side with changed files marked, and the activity log below." width="860">
  </picture>
</p>

RemoteSSH is a file transfer client for the servers you run or rent. It shows your local folder and the server's
folder side by side, moves files through a queue that retries and resumes, and opens an SSH terminal in the folder
you are looking at. It is one app for macOS, Windows and Linux, built with Tauri: a Rust core and the same
interface on all three systems.

> **Status:** version 3.0 brings the Tauri app to the Mac and retires the old SwiftUI Mac app. If you used 2.x on a
> Mac, read [Updating to 3.0 on macOS](#updating-to-30-on-macos) first.

## Why RemoteSSH

- **Both sides at once.** Your local folder and the server's folder side by side, with newer, missing and different files marked.
- **The protocols hosts use.** SFTP with a password or a key (OpenSSH or PuTTY `.ppk`), and FTP with explicit or implicit TLS.
- **Asks before it trusts.** Host keys and certificates are checked before your password is sent. Saved passwords go into the system keychain.
- **Small and fast.** A Rust core with the system's own web view: the Windows installer is about 3 MB and the Linux `.deb` about 5 MB.
- **Free and private.** No account, no analytics, MIT licensed.

## Contents

- [Features](#features)
- [Install](#install)
- [Everyday use](#everyday-use)
- [Updating](#updating)
- [Configuration](#configuration)
- [Screenshots](#screenshots)
- [Tech stack](#tech-stack)
- [Project structure](#project-structure)
- [Build from source](#build-from-source)
- [Known limitations](#known-limitations)
- [Security](#security)
- [Support](#support)
- [Contributing](#contributing)
- [License](#license)

## Features

| Area | What you get |
| --- | --- |
| **Connect** | Type an address such as `sftp://user@host:port/path` and press Connect, or save servers in the Site Manager with folders, logon types (normal, anonymous, ask for password, key file) and default folders. Saved sites are listed in a sidebar; one click connects. |
| **Browse** | Sortable columns, a filter, file-type icons, hidden files, directory comparison, synchronized browsing, and drag and drop between the panes and from your file manager. |
| **Files** | Create, rename, delete (recursively) and change permissions. View/Edit opens a remote file in your editor and uploads it again when you save. |
| **Transfer queue** | Parallel transfers, queued/failed/done tabs, automatic retries for dropped connections, resume, a choice of what to do when a file already exists, and speed limits. Unfinished transfers are kept across restarts, ready to retry. |
| **SSH terminal** | For SFTP sites, the Terminal tab opens a shell on its own connection, in the folder you're viewing. Toggle it with Ctrl+`, or use *Open Terminal Here* on a remote folder. Copy and paste with ⌘C / ⌘V on a Mac, Ctrl+Shift+C / Ctrl+Shift+V on Windows and Linux. |
| **Workspace** | The activity log, transfer queue and terminal share one resizable panel below the panes. Drag its top edge to resize it or flick it down to collapse it; the terminal can be maximized. |
| **Appearance** | Light, dark, or follow the system. Honours the system's reduce motion, reduce transparency and increase contrast settings. |
| **Import and export** | *File → Export Sites…* writes a `.remotessh` file that *File → Import from RemoteSSH…* reads on any platform. Passwords are included only if you choose. |

## Install

Every [release](https://github.com/Fahed-Alhammadi/RemoteSSH/releases/latest) includes packages for all platforms.
The [website](https://fahed-alhammadi.github.io/RemoteSSH/#download) picks the right file for your system.

| System | Requirements | File | Size |
| --- | --- | --- | --- |
| macOS | macOS 15 or later, Apple silicon or Intel | `RemoteSSH_x.y.z_universal.dmg`: open it and drag RemoteSSH into Applications | |
| Windows | Windows 10 or 11, x64 or Arm64 | `RemoteSSH_x.y.z_x64-setup.exe` or `RemoteSSH_x.y.z_arm64-setup.exe` | about 3 MB |
| Linux (Debian, Ubuntu) | Ubuntu 22.04 or later, Debian 12 or later, x64 or Arm64 | `RemoteSSH_x.y.z_amd64.deb` or `RemoteSSH_x.y.z_arm64.deb` | about 5 MB |
| Linux (other) | x64 or Arm64 | `RemoteSSH_x.y.z_amd64.AppImage` or `RemoteSSH_x.y.z_aarch64.AppImage` | about 80 MB |

- **macOS.** The app and the disk image are signed with a Developer ID and notarized by Apple, so they open
  without a warning.
- **Windows.** The installer installs for your user only and needs no administrator rights. It uses Microsoft Edge
  WebView2, which Windows 10 and 11 usually have; if it is missing, the installer downloads it. The installer is
  not code-signed, so Windows lists the publisher as *Unknown publisher* and SmartScreen may show
  *Windows protected your PC* the first time. Choose *More info → Run anyway*.
- **Linux `.deb`.** Install it with `sudo apt install ./RemoteSSH_x.y.z_amd64.deb`. It needs `libwebkit2gtk-4.1-0`
  and `libsecret-1-0`, which apt installs with it. It also registers `.remotessh` files.
- **Linux AppImage.** Make it executable (`chmod +x`) and run it. It brings its own libraries, so it is larger.

Every release file is built from this repository by GitHub Actions, and the release page lists each file's SHA-256
checksum if you want to compare it with your download.

### Updating to 3.0 on macOS

RemoteSSH 2.x for the Mac (the SwiftUI app) does not update itself to 3.0, and 3.0 does not read its data. Do this
once:

1. In RemoteSSH 2.x, choose *File → Export Sites…* and save your sites to a `.remotessh` file. Include passwords
   only if you want them carried over.
2. Quit RemoteSSH and move it from Applications to the Trash.
3. Install 3.0 from the disk image and choose *File → Import from RemoteSSH…*.

Known host keys and trusted certificates start fresh, so you will be asked to confirm each server again. The old
data folder (`~/Library/Application Support/RemoteSSH/`), its settings file
(`~/Library/Preferences/app.remotessh.RemoteSSH.plist`) and the Keychain entries under the service `RemoteSSH` can
be deleted afterwards. Windows and Linux update from 2.x to 3.0 as usual.

### Updating from 1.x on Windows and Linux

RemoteSSH 1.x for Windows and Linux does not update itself to 2.0. Do this once:

1. In RemoteSSH 1.x, choose *File → Export Sites…* and save your sites to a `.remotessh` file. Include passwords
   only if you want them carried over.
2. Uninstall RemoteSSH 1.x (Windows: *Settings → Apps*; Linux: `sudo apt remove remotessh`, or delete the old
   AppImage).
3. Install 2.0 and choose *File → Import from RemoteSSH…* to bring your sites back.

RemoteSSH 2.0 does not read the 1.x data folder, so sites, known host keys and trusted certificates start fresh.
You will be asked to confirm each server's host key or certificate again.

## Everyday use

1. Type an address in the bar at the top (for example `sftp://user@example.com`) and press Connect, or open the
   Site Manager to save a server.
2. The first time you connect, check the host key or certificate RemoteSSH shows you, then accept it.
3. Drag files between the two panes, or use the right-click menu. Transfers go into the queue in the panel below.
4. Open the Terminal tab (Ctrl+`) for a shell on the server, in the folder you are looking at.

Only one copy of RemoteSSH runs at a time.

## Updating

<p align="center"><img src="screenshots/linux/settings-updates-light.png" alt="RemoteSSH on Linux: Settings, Updates, with the switch for checking for updates automatically." width="420"></p>

The app looks for a new version shortly after it starts and then once a day, by reading
  one small file (`latest.json`) from the latest GitHub release. It downloads a new version in the background and
  then offers *Restart to update*: choose *Restart Now*, or *Later* to install it when you quit. *Check for
  Updates…* always works and asks before it downloads. You can turn automatic checks off in Settings; they are
  on by default. Every update must carry the release's Ed25519 signature for that exact version, or it is not
  installed. The `.deb` installs updates through the system, so it asks for an administrator password.

## Configuration

Everything is set inside the app, under Settings: transfers (parallel transfers, retries, speed limits, what to do
when a file exists), the connection timeout and keep-alive, the interface (appearance, hidden files, comparison) and
updates. There are no configuration files to edit.

**Where data is stored**

| | Sites, known hosts, trusted certificates, queue, settings | Passwords |
| --- | --- | --- |
| macOS | `~/Library/Application Support/app.remotessh.RemoteSSH/` | Keychain (service `app.remotessh.RemoteSSH`) |
| Windows | `%APPDATA%\app.remotessh.RemoteSSH\` | Windows Credential Manager |
| Linux | `~/.local/share/app.remotessh.RemoteSSH/` | The Secret Service (for example GNOME Keyring), through libsecret |

On Linux without a keyring, passwords are not saved; RemoteSSH asks for them when you connect. The apps contact
only your servers and GitHub (to look for updates). There are no analytics. The
[privacy page](https://fahed-alhammadi.github.io/RemoteSSH/privacy.html) has the details, for the apps and the website.

## Screenshots

| | |
| --- | --- |
| <img src="screenshots/linux/app-light.png" alt="RemoteSSH on Linux, light mode: local and remote folders side by side with the activity log." width="420"> | <img src="screenshots/linux/app-dark.png" alt="RemoteSSH on Linux, dark mode: local and remote folders side by side with the activity log." width="420"> |
| <img src="screenshots/linux/terminal-light.png" alt="The SSH terminal tab open in the folder shown in the remote pane." width="420"> | <img src="screenshots/linux/certificate-light.png" alt="The certificate question for an FTPS server, in plain sentences." width="420"> |
| <img src="screenshots/linux/about-light.png" alt="About RemoteSSH: brand panel with the version, then Support, Project and Legal rows." width="420"> | <img src="screenshots/macos/app-light.png" alt="RemoteSSH on a Mac, light mode: a download from an FTPS server, with the new file marked in the local pane." width="420"> |

More in [`screenshots/`](screenshots/).

## Tech stack

- **App (macOS, Windows, Linux):** [Tauri 2](https://tauri.app) with a Rust core and a React 19 + TypeScript
  interface, shown in the system's web view (WebKit on macOS and Linux, WebView2 on Windows).
  - SFTP and the terminal: russh and russh-sftp, with OpenSSH and PuTTY `.ppk` (v2 and v3) keys.
  - FTP and FTPS: RemoteSSH's own client on rustls, with certificate pinning that also covers data connections.
  - Passwords: the system keyring (keyring crate). Terminal: xterm.js. Updates: the Tauri updater.
- **Website:** static HTML, CSS and JavaScript on GitHub Pages.

## Project structure

| Path | What |
| --- | --- |
| `desktop/` | The app: `src/` is the React interface, `src-tauri/` the Rust core |
| `Website/` | The website (deployed to GitHub Pages by `.github/workflows/pages.yml`) |
| `scripts/` | Throwaway SFTP/FTP test servers, the icon generator and the update key converter |
| `screenshots/` | Screenshots of the apps and the website |
| `assets/` | The app icon |

## Build from source

Node.js 22 or later and Rust stable, on macOS, Windows or Linux:

```bash
cd desktop
npm ci
npm run tauri dev      # run a development build
npm test               # interface unit tests
npm run tauri build    # packages in src-tauri/target/release/bundle/
```

A development run uses the same data folder and keyring entries as an installed RemoteSSH. To keep them apart,
give it its own identifier: `npm run tauri dev -- --config '{"identifier":"app.remotessh.RemoteSSH.dev"}'`.

Rust tests: `cd desktop/src-tauri && cargo test`. The live SFTP/FTP/FTPS tests run against throwaway local
servers: `../../scripts/test-servers.sh cargo test --test live_sftp --test live_ftp` (Linux or macOS; needs sshd,
python3 and openssl). The frontend build also lists the Rust crates' licenses, so install
[cargo-about](https://github.com/EmbarkStudios/cargo-about) first (`cargo install cargo-about`).

On Ubuntu or Debian, install the build dependencies first:

```bash
sudo apt install build-essential file libssl-dev libwebkit2gtk-4.1-dev \
  libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev patchelf
```

On Windows you need the Visual Studio C++ build tools and WebView2, on macOS the Xcode Command Line Tools (see
Tauri's [prerequisites](https://tauri.app/start/prerequisites/)). A universal Mac build:
`rustup target add aarch64-apple-darwin x86_64-apple-darwin`, then
`npm run tauri build -- --target universal-apple-darwin`.

## Known limitations

- **Windows and Linux builds are not code-signed** (the Mac build is). Windows shows *Unknown publisher* and SmartScreen may warn the
  first time (*More info → Run anyway*). Updates are still checked against the release's Ed25519 signature.
- **No way back from 2.0 to 1.x data.** 2.0 starts with an empty site list on Windows and Linux. Export from 1.x
  first, then import (see [Updating from 1.x](#updating-from-1x-on-windows-and-linux)).
- **Opening a `.remotessh` file** by double-clicking it starts the app but does not import it. Use
  *File → Import from RemoteSSH…*. The AppImage does not register the file type at all.
- **Linux without a keyring** does not save passwords.
- **What is tested.** Unit tests run on macOS, Windows and Linux, and live tests against real SFTP, FTP and FTPS
  servers on macOS and Linux. The real `.deb` package has been run on Linux and a development build on a Mac. On
  Windows, the installer and the interface have only been checked by automated runs in GitHub Actions, not by hand
  on a real PC.

## Security

- **SFTP host keys** are remembered after you accept them (shown as a SHA-256 fingerprint), and you are warned if a server's key changes.
- **FTPS certificates** are checked before any password is sent. If one can't be verified, you're told why in plain words and decide whether to connect. *Always Trust* trusts only that certificate (by its SHA-256 fingerprint); if the server later presents a different one, you are warned that it changed.
- **No silent downgrade.** With *TLS if available*, once a server has used TLS, RemoteSSH refuses to fall back to plain FTP for it, also after a restart.
- **Passwords** are saved in the system keychain: the macOS Keychain, Windows Credential Manager, or the Secret Service on Linux. Without a keyring, RemoteSSH asks when you connect instead of storing them in plain text.
- **Downloads** can't write outside the folder you chose, and View/Edit shows scripts and programs in their folder instead of opening them. Downloaded files are marked as coming from the internet (quarantine on macOS, Mark-of-the-Web on Windows), so Gatekeeper and SmartScreen check them.
- **Terminal.** A folder name with control characters is never typed into the shell, so a hostile file name can't run commands.
- **Imports** never carry certificate trust from another computer, and sites that use plain FTP are pointed out.
- **Updates** are installed only if they carry the release's Ed25519 signature for that exact version.

To report a vulnerability, follow [SECURITY.md](SECURITY.md). Please don't open a public issue.

## Support

*About RemoteSSH* links to the documentation, feedback, the website, the source code and the release notes of the
installed version. Questions and bug reports go to [GitHub Issues](https://github.com/Fahed-Alhammadi/RemoteSSH/issues).
Please leave out passwords, private keys and server addresses you don't want to make public.

## Contributing

Bug reports and pull requests are welcome. Keep changes small and focused, run the tests of the app you changed
(see [Build from source](#build-from-source)), and never put real hosts, users, keys or local paths in code, tests,
docs or screenshots.

## License

RemoteSSH is released under the [MIT License](LICENSE). The libraries it includes keep their own licenses: the npm
packages are mostly MIT or Apache-2.0, and the Rust crates use MIT,
Apache-2.0, BSD-3-Clause, ISC, Zlib, Unicode-3.0, CC0-1.0, MPL-2.0, BSL-1.0 (xxhash-rust) and CDLA-Permissive-2.0
(Mozilla's root certificate list in webpki-roots). The app shows all of them, and its own license, under
*About RemoteSSH → Legal*; they work offline. The website's IBM Plex fonts are under the
[SIL Open Font License](Website/fonts/OFL.txt).

© 2026 Fahed Alhammadi. All rights reserved.
