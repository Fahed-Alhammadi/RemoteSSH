# All features

What RemoteSSH 3.1 can do, on macOS, Windows and Linux alike. [Everyday use](guides/everyday-use.md) shows how to use
it; [How RemoteSSH keeps you safe](guides/security.md) has the security details.

## Contents

- [Features](#features)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Known limitations](#known-limitations)
- [What is tested](#what-is-tested)

## Features

| Area | What you get |
| --- | --- |
| **Protocols** | SFTP with a password, keyboard-interactive login or a key (OpenSSH, or PuTTY `.ppk` v2 and v3). FTP, FTP with explicit TLS (FTPES) and implicit TLS (FTPS). |
| **Connect** | Type an address such as `sftp://user@host:port/path` and press Connect, or save servers in the Site Manager with folders, logon types (normal, anonymous, ask for password, key file) and default folders. Saved sites are listed in a sidebar with a search; one click connects. |
| **Browse** | Sortable columns, a filter, file-type icons, hidden files, directory comparison, synchronized browsing, and drag and drop between the panes and from your file manager. |
| **Files** | Create, rename, delete (recursively) and change permissions (also recursively). *View / Edit* opens a remote file in your editor and offers to upload it again when you save. *Copy URL* copies a file's address. |
| **Transfer queue** | Parallel transfers, queued, failed and done tabs, automatic retries for dropped connections, resume, a choice of what to do when a file already exists, and speed limits. Unfinished transfers are kept across restarts, ready to retry. |
| **SSH terminal** | For SFTP sites, the Terminal tab opens a shell on its own connection, in the folder you are viewing. *Open Terminal Here* on a remote folder; drag a file in to type its path. Copy and paste with ⌘C / ⌘V on a Mac, Ctrl+Shift+C / Ctrl+Shift+V on Windows and Linux. |
| **Workspace** | The activity log, the transfer queue and the terminal share one resizable panel below the panes. Drag its top edge to resize it or flick it down to collapse it; the terminal can be maximized. |
| **Appearance** | Light, dark, or follow the system, with a switch in the sidebar. The sidebar shrinks to initials. Follows the system's reduce motion, reduce transparency and increase contrast settings. |
| **Import and export** | *File → Export Sites…* writes a `.remotessh` file that *File → Import from RemoteSSH…* reads on any system. Passwords are included only if you choose. |
| **Updates** | Checks once a day, downloads in the background, installs on restart. Signed with Ed25519. A switch in Settings turns it off. |
| **About** | Links to help, feedback, the website, the source and the release notes of the installed version; the MIT license and the licenses of every library, readable offline. |

## Keyboard shortcuts

On a Mac use ⌘ where this table says Ctrl. When the terminal has the focus, keys it uses go to the terminal first.

| Keys | Does |
| --- | --- |
| Ctrl+S | Site Manager |
| Ctrl+R / Ctrl+D | Reconnect / Disconnect |
| F5 | Refresh |
| Ctrl+, | Settings |
| Ctrl+P | Pause or resume the queue |
| Ctrl+. | Stop all transfers |
| Ctrl+Shift+H | Show hidden files |
| Ctrl+Shift+C | Directory comparison |
| Ctrl+Shift+Y | Synchronized browsing |
| Ctrl+Shift+L | Activity log |
| Ctrl+` | Terminal (on a Mac too) |
| Ctrl+Shift+I / Ctrl+Shift+E | Import sites / Export sites |

## Known limitations

- **Windows and Linux builds are not code-signed** (the Mac build is). Windows shows *Unknown publisher* and
  SmartScreen may warn the first time (*More info → Run anyway*). Updates are still checked against the release's
  Ed25519 signature.
- **No way back to older data.** 3.0 on the Mac and 2.0 on Windows and Linux start with an empty site list. Export
  from the old version first, then import (see [Installing and updating](guides/install.md)).
- **Opening a `.remotessh` file** by double-clicking it starts the app but does not import it. Use
  *File → Import from RemoteSSH…*. The AppImage does not register the file type at all.
- **Linux without a keyring** does not save passwords.
- **The terminal** is for SFTP sites only.
- **Paste from the terminal's right-click menu on a Mac** shows a small *Paste* button from macOS that you click once
  more when the text comes from another app. ⌘V pastes at once.
- **Paste on Linux** needs a program that offers its text as plain text (`text/plain`), as desktop apps do. Text from a
  few old X11 tools, such as `xclip` with its default settings, pastes nothing.

## What is tested

- Unit tests of the interface and the Rust core run in GitHub Actions on macOS, Windows and Linux, on every push and
  pull request.
- Live tests against real SFTP, FTP and FTPS servers (started for the test by `scripts/test-servers.sh`) run on macOS
  and Linux.
- Saved passwords are tested in the real Keychain, Credential Manager and GNOME Keyring, on every push and pull request.
- Every release is installed over the one before, with a site list, and opened on clean machines before it is published:
  Windows, Linux (`.deb` and AppImage) and macOS, each on Intel and Arm. 3.1.1 is the first release checked this way.
- For 3.1.1, the finished Windows and Linux packages were also used in a real session on x64: connecting, the terminal,
  permissions, View/Edit, saved passwords and FTPS. On a Mac (Apple silicon) this was a test build: connecting, the
  terminal, upload, download and permissions.
- After 3.1.1 was published, an installed 3.0.3 on Windows 11 updated itself to it and kept its sites. On macOS and Linux
  (`.deb` and AppImage) the updater was last tried with 3.0.3.
- On Arm (Windows and Linux) and on an Intel Mac, the app has been opened, but not used with a server.
