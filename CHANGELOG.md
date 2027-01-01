# Changelog

All notable changes to RemoteSSH. Releases before 1.4.0 are described on the
[releases page](https://github.com/Fahed-Alhammadi/RemoteSSH/releases).

## Unreleased

- **Windows:** uninstalling RemoteSSH now also removes the installer's own registry entries (install folder, language and
  the `.remotessh` file type). Your sites and settings stay, unless you tick the box to delete them.
  If another program opened `.remotessh` files before, or does now, it keeps the file type.

## 3.1.4 (2027-01-01)

**Updated libraries, among them a security fix for the one that talks to the Linux desktop.**

- **Linux, security:** the D-Bus library zbus is updated to 5.19.3. In older versions a program that offers a service on
  D-Bus could stop answering (RUSTSEC-2026-0752). RemoteSSH offers one, to keep a single copy open, but does not do what
  leads to the fault, so this is a precaution.
- Other small library updates on all three systems. Nothing changes in how RemoteSSH works.

## 3.1.3 (2026-12-31)

**Security fixes for Linux, a double click on a `.remotessh` file imports it, and interrupted SFTP uploads can no longer
leave a damaged file.** (3.1.2 was not published: its last check found that site files did not open on a small Linux.)

- **Linux, security:** the libraries that talk to the desktop (D-Bus) are updated to zbus 5.19.2 and zvariant 5.15.2.
  Before, another program running as the same user could cut RemoteSSH off from the desktop or make it use a lot of
  memory (RUSTSEC-2026-0724, RUSTSEC-2026-0740, RUSTSEC-2026-0741). Affected: 3.1.1 and older on Linux.
- **Opening a site list:** double-click a `.remotessh` file and RemoteSSH says what it holds and asks before it imports
  it. The AppImage now registers the file type too, at its first start. The `.deb` also
  brings the two small packages that a Linux without a full desktop needs for it.
- **SFTP uploads:** when an upload was cut off, a server that writes out of order could leave a gap near the end of the
  file, which stayed after resuming. The last 4 MiB are now sent again, also when the size looks complete.
- **Linux AppImage:** programs that RemoteSSH opens (View/Edit, links) no longer get the AppImage's own libraries, which
  could keep them from starting.
- **Questions** (host key, password, overwrite) stay open when you click beside them. Before, a double click on a site
  could reject its host key with the second click.
- **FTP:** very large folder listings are read while they arrive and need much less memory.
- **FTPS:** when an encrypted connection fails, the activity log says why in plain words.
- **macOS:** the question about your local network says what RemoteSSH needs it for.

## 3.1.1 (2026-12-29)

**A new look, and a long list of fixes. On Windows in a virtual machine, RemoteSSH no longer closes by itself when it
connects.** (3.1.0 was not published: this fault was found in its last check.)

- **New design** in light and dark: floating panels on a soft coloured background, rounder controls, and a coloured badge
  for every site (green for SFTP, blue for FTP with TLS, orange for plain FTP).
- **Sites sidebar:** search your sites by name, server, user or folder. Collapse the sidebar to a strip of initials to give
  the files more room; it stays that way after a restart. The switch for system, light or dark is at the bottom.
- On Linux the design is drawn without soft shadows and blur, so that it stays quick without a graphics card.

- **Windows:** RemoteSSH could close by itself at a connection, above all in virtual machines. The encryption library
  ended the app when the processor's timing was uneven; it now takes its random numbers from the operating system.
- **Terminal:** *Open Terminal Here* could type into the shell of another server when two sites have the same user and
  host but different ports. It now opens a new shell for the other site.
- **Quickconnect:** `ftpes://` (TLS required) and `ftp://` (TLS if available) to the same server are now two separate
  connections. Before, waiting transfers of one could switch to the setting of the other.
- **Connecting:** when you disconnect or choose another site, open questions of the old connection (password, host key,
  certificate) go away instead of waiting in front of the new ones.
- **Shortcuts:** keyboard shortcuts and menu actions no longer replace an open dialog and lose what you typed in it.
- **Site Manager:** typing in the password field and erasing it again keeps the saved password; a *Remove* button deletes
  it. Folders such as `Work/Prod` can be typed. Ports above 65535 are not accepted. If saving fails, the window says why.
- **Quickconnect:** the password is cleared from the window once you are connected.
- **View / Edit:** the download runs in the transfer queue with progress and can be stopped, and you can keep browsing
  meanwhile. An editor that replaces the file slowly no longer ends the upload of your changes.
- **FTP:** with a server that cannot resume, an interrupted transfer starts again instead of failing at every retry.
- **Permissions:** the setuid, setgid and sticky bits are shown and kept. Changing a folder with everything in it leaves
  these bits of the files inside alone.
- **Terminal:** a shell started while the panel was opening no longer stays one line high.
- **Linux:** a keyring that was not ready yet when RemoteSSH started is found once it is, so passwords can be saved.
- Smaller fixes: the folder you drop on is always highlighted; *Copy URL* is right for IPv6 addresses, `ftpes://` and user
  names with special characters; more errors appear in the activity log.

## 3.0.3 (2026-12-27)

**Paste in the terminal now works on Linux and no longer asks for permission on Windows. The library that stores
passwords is updated; your saved passwords stay.**

- Linux: Ctrl+Shift+V and *Paste* in the terminal did nothing. They now paste.
- Windows: the first paste in the terminal opened a system question ("http://tauri.localhost wants to see text and
  images copied to the clipboard"), and *Block* turned pasting off. The question is gone.
- Saved passwords: the `keyring` library is updated from version 3 to the packages of version 4 (`keyring-core` and one
  package per system). Passwords are stored in the same place under the same names, so nothing needs to be saved again.
- Development: tests of saved passwords now run in the real keyring of each system on every push.

## 3.0.2 (2026-12-27)

**Fixes the second Dock icon after an update on the Mac, and updates the SSH library with security fixes.**

**Before you update (Mac only):** the version you have now does the restart, so the second icon can appear one last
time after this update. If it does, quit RemoteSSH and open it again. Later updates restart with one icon.

- macOS: after *Restart Now*, the new version opens only once the old one has ended. Before, it opened too early, and
  the Dock could show it as a second icon beside the one you keep there.
- SFTP and terminal: the SSH library `russh` is updated to 0.67.1. A server that changes its host key in the middle of
  a session is now refused, and a hostile server can no longer fill the app's memory by opening channels.
- App: the other libraries are updated to their newest compatible versions.
- Release workflow: `softprops/action-gh-release` is updated to 3.1.1 and `taiki-e/install-action` to 2.91.10.

## 3.0.1 (2026-12-21)

**Dependency updates. Also the first update that installed 3.0 apps receive through the built-in updater, Mac
included.**

- App: `lucide-react` (icons) is updated to 1.94.0 and TypeScript to 7.1.2.
- Website workflow: `actions/upload-pages-artifact` is updated to 5.0.1.

## 3.0.0 (2026-12-21)

**RemoteSSH 3.0: one app for every system. The Mac now gets the same Tauri app as Windows and Linux.**

**Before you update (Mac only):** the old SwiftUI Mac app does not update itself to 3.0, and 3.0 does not read its
data. In 2.x, choose *File → Export Sites…* and save your sites to a `.remotessh` file. Quit RemoteSSH and move it
to the Trash, install 3.0 from the disk image, and choose *File → Import from RemoteSSH…*. You will be asked to
accept each server's host key or certificate again. Windows and Linux update to 3.0 as usual.

macOS:

- The Mac app is now the Tauri app: a Rust core and the same interface as on Windows and Linux. It runs natively
  on Apple silicon and Intel (one universal build) and needs macOS 15 or later.
- New download: `RemoteSSH_3.0.0_universal.dmg`, signed with a Developer ID and notarized. The zip and Sparkle's
  `appcast.xml` are gone; the app updates itself through `latest.json`, like on Windows and Linux.
- Data now lives in `~/Library/Application Support/app.remotessh.RemoteSSH/`, passwords in the Keychain under the
  service `app.remotessh.RemoteSSH`.
- Downloaded files get the quarantine attribute, so Gatekeeper checks them before they open.

Everywhere:

- The SwiftUI app (`macos/`) is removed. CI runs the app's tests on macOS, Windows and Linux.
- CI: the website jobs have a time limit.

## 2.0.1 (2026-12-17)

**Dependency updates: a newer Sparkle updater on the Mac.**

- macOS: Sparkle, the updater, is updated to 2.11.0.
- Release workflow: `softprops/action-gh-release` is updated to 3.0.6.

## 2.0.0 (2026-12-17)

**A new RemoteSSH for Windows and Linux: rebuilt with Tauri, about 3 MB to install instead of 110 MB or more.**

**Before you update:** RemoteSSH 1.x for Windows and Linux does not update itself to 2.0, and 2.0 does not read
its data. In 1.x, choose *File → Export Sites…* and save your sites to a `.remotessh` file. Then uninstall
RemoteSSH 1.x, install 2.0, and choose *File → Import from RemoteSSH…*. You will be asked to accept each server's
host key or certificate again. The Mac app updates to 2.0 as usual and keeps everything.

Windows and Linux:

- The app is rebuilt with Tauri 2: a Rust core and the same interface as before. Same features, same layout.
- SFTP and the terminal use russh. It loads OpenSSH keys and PuTTY `.ppk` keys (versions 2 and 3).
- FTP and FTPS use a new client on rustls. An unverified certificate you trust is pinned, and so is every data
  connection.
- Much smaller packages: the Windows installer is about 3 MB (x64 and Arm64), the Linux `.deb` about 5 MB, the
  AppImage about 80 MB. The 1.x packages were 110 to 128 MB.
- New package names: `RemoteSSH_2.0.0_x64-setup.exe`, `RemoteSSH_2.0.0_arm64-setup.exe`,
  `RemoteSSH_2.0.0_amd64.deb`, `RemoteSSH_2.0.0_arm64.deb`, `RemoteSSH_2.0.0_amd64.AppImage` and
  `RemoteSSH_2.0.0_aarch64.AppImage`.
- The Windows installer installs for your user only and downloads Microsoft Edge WebView2 if it is missing.
- Minimum systems: Windows 10 or 11 (x64, Arm64), Ubuntu 22.04 or Debian 12 or later (x64, Arm64).
- Passwords are saved in Windows Credential Manager, or the Secret Service on Linux. Without a keyring, they are
  not saved.
- Updates: the app checks once a day, downloads in the background, then offers *Restart to update*. *Check for
  Updates…* asks first. Every update is checked against the release's Ed25519 signature for that version. The
  `.deb` installs updates through the system and asks for an administrator password.
- Only one copy of RemoteSSH runs at a time.
- Fixed while testing the packages: the app icon shows in About; on Linux, text selection and the translucent menus
  work as on other systems; the certificate question explains the problem in plain sentences; the `.deb` registers `.remotessh`
  files and has a proper description; quitting removes only its own View/Edit temporary folders.
- Removed: the portable Windows `.exe` and the Linux `.tar.gz`.

Known limitations: the Windows and Linux builds are not code-signed. Double-clicking a `.remotessh` file starts the
app but does not import it; use *File → Import from RemoteSSH…*.

## 1.4.1 (2026-12-15)

**Dependency updates.**

- Windows and Linux: Electron 45.7.0, with the latest Chromium and V8 security fixes.
- Mac: swift-nio 2.106.0.

## 1.4.0 (2026-12-14)

**A new About window in every app.**

- About RemoteSSH has a brand panel with the version (click it to copy), and rows for help, feedback, the website,
  the source code, the release notes of the installed version and the new privacy page.
- The app's license and the licenses of the open-source code it includes can be read inside the app, offline.
- The website has a [privacy page](https://fahed-alhammadi.github.io/RemoteSSH/privacy.html): what the apps and the site
  connect to, and what they store.
