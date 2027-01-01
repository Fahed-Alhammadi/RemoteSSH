# Security Policy

RemoteSSH handles passwords, private keys and connections to your servers, so security reports are taken seriously. Thank you for helping keep its users safe.

## Supported versions

Only the [latest release](https://github.com/Fahed-Alhammadi/RemoteSSH/releases/latest) receives security fixes. Every platform (macOS, Windows, Linux) shares one version number, and fixes ship as a new release for all of them. The apps offer to install new releases themselves, so please update before reporting.

| Version | Supported |
| --- | --- |
| 3.1.x | ✅ |
| 3.0.x and older | ❌ |

3.1.4 updates the D-Bus library on Linux for [RUSTSEC-2026-0752](https://rustsec.org/advisories/RUSTSEC-2026-0752). RemoteSSH does not do what leads to that fault, so this is a precaution.

Fixed in 3.1.3, Linux only: another program running as the same user could cut RemoteSSH off from the desktop's message bus (D-Bus) or make it use a lot of memory ([RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724), [-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740), [-0741](https://rustsec.org/advisories/RUSTSEC-2026-0741)). 3.1.1 and older are affected: please update.

The 2.x Mac app does not update itself to 3.0. Export your sites, remove it and install 3.0 (see [Installing and updating](docs/guides/install.md#updating-to-30-on-macos)). RemoteSSH 1.x for Windows and Linux does not update itself either (see [Updating from 1.x](docs/guides/install.md#updating-from-1x-on-windows-and-linux)).

## Reporting a vulnerability

**Please do not open a public issue, discussion or pull request for a security problem.**

Report it privately through GitHub instead:

1. Go to the repository's [Security tab](https://github.com/Fahed-Alhammadi/RemoteSSH/security/advisories/new).
2. Choose **Report a vulnerability**.
3. Fill in the form. Only the maintainer can see it.

What to include:

- The app and version (*About RemoteSSH*), and your operating system.
- The protocol involved (SFTP, FTP, FTPS) and any relevant site settings.
- Steps to reproduce, a proof of concept, or a minimal test server setup.
- What an attacker could achieve, and under which conditions (for example a malicious server, a network attacker, or a hostile file name).

What not to include: real passwords, private keys and server addresses. If a reproduction needs a server, a local one is ideal: `scripts/test-servers.sh` starts throwaway SFTP and FTP servers.

## What happens next

RemoteSSH is maintained by one person in their spare time, so these are goals rather than guarantees:

- An acknowledgement within **7 days**.
- An assessment, and a fix plan if the report is confirmed, within **30 days**.
- A fixed release as soon as practical, followed by a published [security advisory](https://github.com/Fahed-Alhammadi/RemoteSSH/security/advisories). You will be credited unless you prefer not to be.

Please give us a reasonable chance to release a fix before disclosing the problem publicly.

## Scope

In scope:

- The app for macOS, Windows and Linux (`desktop/`).
- Host key and certificate checks, TLS handling and downgrade protection.
- Storage of passwords, known hosts, trusted certificates and `.remotessh` site files.
- Anything a malicious server can cause: file names, listings, terminal output, transfers that write outside the chosen folder.
- The app's interface boundary: its content security policy, the Tauri capabilities it grants to its window, and the rule that the window only shows the app's own page.
- The update mechanism (the Tauri updater) and the release workflows in `.github/workflows/`.
- The project website in `Website/`.

Out of scope:

- Vulnerabilities in the servers you connect to, or in their configuration.
- Attacks that need an already compromised local account or administrator access to your computer.
- Plain FTP sending data unencrypted. That is how the protocol works, and RemoteSSH points out sites that use it.
- The known limitations listed below.
- Problems in third-party dependencies that don't affect RemoteSSH. If they do, a report here is welcome; please also report them upstream.

## Running RemoteSSH safely

- **Download it only from the [releases page](https://github.com/Fahed-Alhammadi/RemoteSSH/releases) or the [website](https://fahed-alhammadi.github.io/RemoteSSH/).** The release page lists each file's SHA-256 checksum.
- **Keep automatic updates on.** Updates are installed only if they carry the release's Ed25519 (minisign) signature made for that exact version. The Mac app and disk image are also signed with a Developer ID and notarized by Apple.
- **Check host keys and certificates** the first time you connect, and take a "changed" warning seriously.
- **Prefer SFTP or FTPS** over plain FTP, and keep *TLS if available* or stricter on FTP sites.
- **Use a system keyring.** Passwords are saved in the macOS Keychain, Windows Credential Manager, or the Secret Service on Linux. Exported `.remotessh` files contain passwords only if you choose so; treat such a file like a password.

## Known limitations

- **Windows and Linux builds are not code-signed.** Windows shows *Unknown publisher*, and SmartScreen may warn the first time. In-app updates are still checked against the release's Ed25519 signature. The release page lists each file's SHA-256 checksum for manual verification.
- **Linux without a keyring.** When no Secret Service is available, passwords are not saved at all, and RemoteSSH asks for them when you connect.

See [How RemoteSSH keeps you safe](docs/guides/security.md) for how RemoteSSH protects connections and stored data.
