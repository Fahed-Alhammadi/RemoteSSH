<h1 align="center">
  <a href="https://fahed-alhammadi.github.io/RemoteSSH/"><img src="docs/assets/header.png" alt="RemoteSSH: your folder and the server's side by side, a transfer queue, and a shell in the folder you are looking at" width="100%"></a>
</h1>

<p align="center">
  <b>A free SFTP, FTP and FTPS client for macOS, Windows and Linux.</b><br>
  Your computer and your server side by side, with a transfer queue and an SSH terminal.
</p>

<p align="center">
  <a href="https://github.com/Fahed-Alhammadi/RemoteSSH/releases/latest"><img src="https://img.shields.io/github/v/release/Fahed-Alhammadi/RemoteSSH?label=release&color=0064D2" alt="Latest release"></a>
  <a href="https://github.com/Fahed-Alhammadi/RemoteSSH/actions/workflows/desktop.yml"><img src="https://github.com/Fahed-Alhammadi/RemoteSSH/actions/workflows/desktop.yml/badge.svg?branch=main" alt="Build and tests"></a>
  <img src="https://img.shields.io/badge/macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-141A23" alt="macOS, Windows and Linux">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-0064D2" alt="MIT License"></a>
</p>

<p align="center">
  <a href="#quick-start"><b>Download</b></a> ·
  <a href="https://fahed-alhammadi.github.io/RemoteSSH/">Website</a> ·
  <a href="docs/README.md">Documentation</a> ·
  <a href="CHANGELOG.md">What's new</a> ·
  <a href="SUPPORT.md">Get help</a>
</p>

---

You run a website, a home server or a few machines you rent, and you need to get files onto them and back. RemoteSSH
shows your folder and the server's folder side by side, moves files through a queue that retries and resumes, and
opens a shell on the server in the folder you are looking at. It is one small app for macOS, Windows and Linux, with
no account and no analytics.

## Contents

- [Why RemoteSSH](#why-remotessh)
- [Quick start](#quick-start)
- [Features](#features)
- [How it works](#how-it-works)
- [Updating](#updating) and [backup](#backup-and-restore)
- [Documentation](#documentation)
- [Screenshots](#screenshots)
- [Development](#development)
- [Security](#security), [support](#support), [contributing](#contributing) and [license](#license)

## Why RemoteSSH

- **Both sides at once.** Your folder and the server's side by side, with newer, missing and different-size files marked.
- **The protocols hosts use.** SFTP with a password or a key (OpenSSH or PuTTY `.ppk`), and FTP with explicit or
  implicit TLS.
- **Asks before it trusts.** Host keys and certificates are checked before your password is sent. Saved passwords go
  into the system keychain.
- **Small.** A Rust core in the system's own web view: the Windows installer is about 3.5 MB, the Mac disk image
  about 10 MB.
- **At home on your system.** Light, dark, or the same as your system, and one app for all three.
- **Free and private.** No account, no analytics, MIT licensed. It contacts only your servers, and GitHub for updates.

## Quick start

1. Download the file for your system from the [latest release](https://github.com/Fahed-Alhammadi/RemoteSSH/releases/latest),
   or let the [website](https://fahed-alhammadi.github.io/RemoteSSH/#download) pick it:

   | System | File |
   | --- | --- |
   | macOS 15 or later | `RemoteSSH_x.y.z_universal.dmg` |
   | Windows 10 or 11 | `RemoteSSH_x.y.z_x64-setup.exe` (or `_arm64-setup.exe`) |
   | Ubuntu 22.04+, Debian 12+ | `RemoteSSH_x.y.z_amd64.deb` (or `_arm64.deb`) |
   | Other Linux | `RemoteSSH_x.y.z_amd64.AppImage` (or `_aarch64.AppImage`) |

2. Install it. On Linux: `sudo apt install ./RemoteSSH_x.y.z_amd64.deb`.
3. Type an address such as `sftp://user@example.com` in the bar at the top, add the password, and press Connect.
4. Check the host key or certificate RemoteSSH shows you the first time, then accept it. Drag files between the panes.

> [!IMPORTANT]
> The Windows installer is not code-signed, so SmartScreen may say *Windows protected your PC* the first time. Choose
> *More info*, then *Run anyway*. The release page lists a SHA-256 checksum for every file if you want to compare.

[Installing and updating](docs/guides/install.md) has every system in detail.

## Features

### See both sides

<img src="docs/assets/both-sides.png" alt="Your local folder on the left and the server's public_html on the right. Rows have a coloured edge: green for newer, amber for only on one side, red for a different size." width="100%">

- Your folder on the left, the server's on the right, with sortable columns and a filter.
- Directory comparison marks files that are newer, only on one side, or a different size.
- Synchronized browsing opens the same folder on both sides.
- Drag between the panes, or from your file manager to upload.
- Saved sites in a sidebar, in folders, with a search. One click connects. Shrink the sidebar to initials when your files
  need the room.

### Let the queue move it

- Several transfers at once, with *Queued*, *Failed* and *Done* tabs.
- A dropped connection is retried by itself, and the file carries on where it stopped.
- When a file exists, you choose: overwrite, if newer, if the size differs, resume, rename or skip.
- Speed limits, and unfinished transfers are kept for next time.
- *View / Edit* opens a server file in your editor and offers to upload it when you save. You keep browsing meanwhile.

### A shell where you are

<img src="docs/assets/terminal.png" alt="The Terminal tab below the file panes: a shell on the demo server in public_html, listing files and the last lines of an access log." width="100%">

- For SFTP sites, the Terminal tab opens a shell in the folder you are looking at.
- It has its own connection, so it stays open when the file browser disconnects.
- Ctrl+` opens it; *Open Terminal Here* on a folder goes there.

### Safe by default

<img src="docs/assets/certificate.png" alt="The Unknown certificate question: why the certificate could not be verified, its host, subject, issuer, dates and SHA-256 fingerprint, and the buttons Cancel, Trust Once and Always Trust." width="560">

- Host keys and certificates are checked before any password is sent, and you are warned when one changes.
- Every FTPS data connection must use the same certificate as the control connection.
- Once a server has used TLS, RemoteSSH never falls back to plain FTP for it.
- Downloads cannot write outside the folder you chose, and are marked as coming from the internet.

[**See the full list of features**](docs/features.md), with keyboard shortcuts, known limitations and what is tested.

## How it works

```mermaid
flowchart LR
    you(["You"]) --> ui["<b>Interface</b><br>React, in the system web view"]
    ui <--> core["<b>Rust core</b><br>SFTP, FTP, FTPS, queue, terminal"]
    core --> keys[("System keychain<br>passwords")]
    core <--> server[("Your servers")]
    core -. "once a day" .-> gh["GitHub<br>latest.json"]
```

RemoteSSH is a Tauri app. The Rust core makes every connection and moves every file; the interface only shows them.
SFTP and the terminal use russh; FTP and FTPS use RemoteSSH's own client on rustls, so each data connection can be
checked against the server's certificate.

It contacts your servers, and GitHub once a day to look for an update. Nothing else, and no analytics. The
[privacy page](https://fahed-alhammadi.github.io/RemoteSSH/privacy.html) has the details.

## Updating

RemoteSSH looks for a new version once a day, downloads it in the background and offers *Restart to update*. It never
restarts by itself, and every update must carry the release's Ed25519 signature. You can turn this off in Settings.

Coming from the 2.x Mac app, or 1.x on Windows and Linux? Those do not update by themselves: export your sites first,
see [Installing and updating](docs/guides/install.md#updating-to-30-on-macos).

## Backup and restore

*File → Export Sites…* writes your sites to a `.remotessh` file, with passwords only if you choose.
A double click on it, or *File → Import from RemoteSSH…*, reads it on any system. [Everyday use](docs/guides/everyday-use.md#where-your-data-is)
lists where everything else is kept.

## Documentation

| | |
| --- | --- |
| [Installing and updating](docs/guides/install.md) | Every system, checksums, updates, moving from older versions, removing it |
| [Everyday use](docs/guides/everyday-use.md) | Connecting, saving servers, the queue, the terminal, settings, where your data is |
| [How RemoteSSH keeps you safe](docs/guides/security.md) | Host keys, certificates, passwords, downloads, updates |
| [All features](docs/features.md) | Everything it does, keyboard shortcuts, known limitations, what is tested |
| [Getting help](SUPPORT.md) | The usual problems and what to try first |

## Screenshots

<details>
<summary><b>Show more of RemoteSSH</b></summary>
<br>

| | |
| --- | --- |
| <img src="screenshots/linux/app-dark.png" alt="RemoteSSH in dark mode: saved sites, both folders side by side and the activity log." width="420"> | <img src="screenshots/macos/app-light.png" alt="RemoteSSH on a Mac, connected to an FTPS server: files that differ between the two sides are marked." width="420"> |
| <img src="screenshots/linux/terminal-dark.png" alt="The terminal tab in dark mode, open in the folder shown in the remote pane." width="420"> | <img src="screenshots/linux/about-light.png" alt="About RemoteSSH: the brand panel with the version, then Support, Project and Legal rows." width="420"> |
| <img src="docs/assets/updates.png" alt="Settings, Updates: the switch for checking for updates automatically." width="300"> | <img src="screenshots/macos/certificate-dark.png" alt="The certificate question on a Mac, in dark mode." width="420"> |

</details>

The pictures come from RemoteSSH 3.1, with sample data. More in
[`screenshots/`](screenshots/).

## Development

Rust and TypeScript, built with [Tauri 2](https://tauri.app). With Node.js 22+ and Rust stable:

```bash
cd desktop && npm ci && npm run tauri dev -- --config '{"identifier":"app.remotessh.RemoteSSH.dev"}'
```

[CONTRIBUTING.md](CONTRIBUTING.md) has the setup for each system, the checks CI runs, the live tests and a map of the
code. Thanks to [Tauri](https://tauri.app), [russh](https://github.com/Eugeny/russh), [rustls](https://github.com/rustls/rustls),
[React](https://react.dev) and [xterm.js](https://xtermjs.org).

## Security

Found a weak spot? Please [report it privately](https://github.com/Fahed-Alhammadi/RemoteSSH/security/advisories/new), not
in an issue. [SECURITY.md](SECURITY.md) says what happens then, and
[How RemoteSSH keeps you safe](docs/guides/security.md) what the app does.

## Support

Questions and problems go to [GitHub Issues](https://github.com/Fahed-Alhammadi/RemoteSSH/issues). [SUPPORT.md](SUPPORT.md)
has a few things to look at first, which often solve it. Please leave out passwords, keys and server addresses.

## Contributing

Bug reports, ideas and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md), and please keep to
the [code of conduct](CODE_OF_CONDUCT.md).

## License

RemoteSSH is free and open source under the [MIT License](LICENSE), and comes without warranty of any kind. The
libraries it is built with keep their own licenses; the app lists them all under *About RemoteSSH → Legal*, readable
offline. The website's IBM Plex fonts are under the [SIL Open Font License](Website/fonts/OFL.txt).

---

© 2026 Fahed Alhammadi. All rights reserved.
