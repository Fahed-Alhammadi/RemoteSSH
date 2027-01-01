# Installing and updating

Every [release](https://github.com/Fahed-Alhammadi/RemoteSSH/releases/latest) has packages for all three systems. The
[website](https://fahed-alhammadi.github.io/RemoteSSH/#download) picks the right file for your system.

## Contents

- [Which file](#which-file)
- [macOS](#macos)
- [Windows](#windows)
- [Linux](#linux)
- [Checking a download](#checking-a-download)
- [Updates](#updates)
- [Updating to 3.0 on macOS](#updating-to-30-on-macos)
- [Updating from 1.x on Windows and Linux](#updating-from-1x-on-windows-and-linux)
- [Removing RemoteSSH](#removing-remotessh)

## Which file

Sizes are from 3.1.4.

| System | Requirements | File | Size |
| --- | --- | --- | --- |
| macOS | macOS 15 or later, Apple silicon or Intel | `RemoteSSH_x.y.z_universal.dmg` | about 10 MB |
| Windows | Windows 10 or 11, x64 or Arm64 | `RemoteSSH_x.y.z_x64-setup.exe` or `RemoteSSH_x.y.z_arm64-setup.exe` | about 3.5 MB |
| Linux (Debian, Ubuntu) | Ubuntu 22.04 or later, Debian 12 or later, x64 or Arm64 | `RemoteSSH_x.y.z_amd64.deb` or `RemoteSSH_x.y.z_arm64.deb` | about 6 MB |
| Linux (other) | x64 or Arm64 | `RemoteSSH_x.y.z_amd64.AppImage` or `RemoteSSH_x.y.z_aarch64.AppImage` | about 80 MB |

Only one copy of RemoteSSH runs at a time. Starting it again brings the open window to the front.

## macOS

Open the disk image and drag RemoteSSH into Applications. The app and the disk image are signed with a Developer ID
and notarized by Apple, so they open without a warning.

## Windows

Run the installer. It installs for your user only and needs no administrator rights. It uses Microsoft Edge
WebView2, which Windows 10 and 11 usually have; if it is missing, the installer downloads it.

The installer is not code-signed, so Windows lists the publisher as *Unknown publisher*, and SmartScreen may show
*Windows protected your PC* the first time. Choose *More info*, then *Run anyway*. If you want to be sure the file
is the real one, compare its checksum first (see below).

## Linux

**`.deb` (Debian, Ubuntu):**

```bash
sudo apt install ./RemoteSSH_x.y.z_amd64.deb
```

It needs `libwebkit2gtk-4.1-0` and `libsecret-1-0`, which apt installs with it. It also registers `.remotessh` files; for that apt installs
`desktop-file-utils` and `shared-mime-info` if they are missing.

**AppImage (other distributions):** make it executable and run it. It brings its own libraries, so it is larger.
At its first start it registers `.remotessh` files for your user, so that a double click opens them.

```bash
chmod +x RemoteSSH_x.y.z_amd64.AppImage
./RemoteSSH_x.y.z_amd64.AppImage
```

Passwords are saved through the Secret Service (for example GNOME Keyring). Without one, RemoteSSH does not save
passwords and asks for them when you connect.

## Checking a download

Every release file is built from this repository by GitHub Actions. The release page lists each file's SHA-256
checksum. To compare:

```bash
shasum -a 256 RemoteSSH_x.y.z_universal.dmg      # macOS
sha256sum RemoteSSH_x.y.z_amd64.deb              # Linux
```

On Windows, in PowerShell: `Get-FileHash .\RemoteSSH_x.y.z_x64-setup.exe`.

## Updates

<img src="../../screenshots/linux/settings-updates-light.png" alt="RemoteSSH Settings, Updates: the switch for checking for updates automatically, and a Check for Updates button." width="420">

- RemoteSSH looks for a new version shortly after it starts and then once a day. It reads one small file
  (`latest.json`) from the latest GitHub release. It does not use the GitHub API and sends nothing about you.
- It downloads a new version in the background, then offers *Restart to update*. Choose *Restart Now*, or *Later* to
  install it when you quit. It never restarts by itself.
- *Check for Updates…* always works, and asks before it downloads.
- You can turn automatic checks off in Settings, under Updates. They are on by default.
- Every update must carry the release's Ed25519 signature for that exact version, or it is not installed.
- The `.deb` installs updates through the system, so it asks for an administrator password.
- A development build, or one that cannot replace itself, only links to the release page.

## Updating to 3.0 on macOS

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

## Updating from 1.x on Windows and Linux

RemoteSSH 1.x for Windows and Linux does not update itself to 2.0 or later. Do this once:

1. In RemoteSSH 1.x, choose *File → Export Sites…* and save your sites to a `.remotessh` file. Include passwords
   only if you want them carried over.
2. Uninstall RemoteSSH 1.x (Windows: *Settings → Apps*; Linux: `sudo apt remove remotessh`, or delete the old
   AppImage).
3. Install the latest version and choose *File → Import from RemoteSSH…* to bring your sites back.

The new version does not read the 1.x data folder, so sites, known host keys and trusted certificates start fresh.
You will be asked to confirm each server's host key or certificate again.

## Removing RemoteSSH

- **macOS:** move RemoteSSH from Applications to the Trash.
- **Windows:** *Settings → Apps → RemoteSSH → Uninstall*.
- **Linux:** `sudo apt remove remote-ssh`, or delete the AppImage and the two small files that made it open
  `.remotessh` files: `~/.local/share/applications/app.remotessh.RemoteSSH.desktop` and
  `~/.local/share/mime/packages/app.remotessh.RemoteSSH.xml`.

Your sites and settings stay behind, so a new install finds them. The Windows uninstaller has a box to delete them as well. To remove them too, delete the data folder and the
saved passwords listed in [Everyday use](everyday-use.md#where-your-data-is).
