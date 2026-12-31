# Everyday use

## Contents

- [Connect](#connect)
- [Save a server](#save-a-server)
- [Move files](#move-files)
- [The transfer queue](#the-transfer-queue)
- [The terminal](#the-terminal)
- [Edit a file on the server](#edit-a-file-on-the-server)
- [Settings](#settings)
- [Move your sites to another computer](#move-your-sites-to-another-computer)
- [Where your data is](#where-your-data-is)

## Connect

1. Type an address in the bar at the top and press Connect. For example `sftp://user@example.com`,
   `ftpes://user@example.com:21/public_html` or just `example.com`. Type the password in the field next to it.
2. The first time you connect, RemoteSSH shows the server's host key (SFTP) or certificate (FTPS). Check it, then
   accept it. RemoteSSH remembers it and warns you if it changes.
3. Your computer's folder is on the left, the server's folder on the right.

Addresses can carry the protocol (`sftp://`, `ftp://`, `ftps://` for implicit TLS, `ftpes://` for explicit TLS), a
user, a port and a starting folder.

## Save a server

Open the Site Manager (the button in the Sites sidebar, or *File → Site Manager…*, Ctrl+S or ⌘S). A site has:

- **Protocol:** SFTP, or FTP with *TLS if available*, *require explicit TLS*, *require implicit TLS* or *plain FTP*.
- **Logon type:** normal (user and password), anonymous, ask for password, or key file. Key files can be OpenSSH or
  PuTTY `.ppk` (v2 and v3).
- **Default folders** on your computer and on the server, so a connect opens where you work.
- **Folders** in the sidebar, to keep many sites in order.

Saved sites are listed in the sidebar. One click connects. The colour of a site tells its protocol: green is SFTP, blue is
FTP with TLS (when the server offers it), orange is plain FTP without encryption. Search above the list finds a site by name, server, user or folder. The
« button shrinks the sidebar to initials, for more room for your files; the switch below the list changes between system,
light and dark.

Passwords go into the system keychain, never into a file.

## Move files

- **Drag** files between the two panes, or from your file manager onto the server's pane to upload.
- Or right-click and choose *Upload* or *Download*.
- **Directory comparison** marks files that are newer, only on one side, or a different size (a coloured edge on
  the row, with a tooltip saying why).
- **Synchronized browsing** opens the same folder on the other side when you open one.
- Each pane has sortable columns, a filter, file-type icons and a switch for hidden files.
- Create folders, rename, delete (also whole folders; on your computer, files go to the Trash or Recycle Bin) and change permissions from the right-click menu. Changing
  permissions on a folder can include everything inside it. Four digits, such as `2755`, also set the setuid, setgid or
  sticky bit; files inside a folder keep their own.

## The transfer queue

The panel below the panes has three tabs: *Activity* (the log of what was said to the server), *Transfers* and
*Terminal*. Drag its top edge to resize it, or flick it down to close it.

- Several transfers run at the same time. You choose how many in Settings.
- *Queued*, *Failed* and *Done* tabs show where each file is.
- A dropped connection is retried by itself (after 1, 2, 4 seconds, up to 30 seconds between tries). Errors that
  will not go away, like a missing file or no permission, fail at once.
- A retry carries on from where the file stopped.
- When a file already exists, you choose: overwrite, overwrite if the source is newer, overwrite if the size differs,
  resume, rename or skip. *Apply to all* covers the rest of the queue. Settings has a default for uploads and one for
  downloads.
- Speed limits for uploads and downloads are in Settings.
- Unfinished transfers are kept when you quit. Next time they wait under *Failed*, ready to retry.

## The terminal

For SFTP sites, the *Terminal* tab opens a shell on the server, on its own connection. It opens in the folder you are
looking at.

- Ctrl+` opens and closes it, on every system.
- Right-click a folder on the server and choose *Open Terminal Here* to go there.
- Drag a file onto the terminal to type its path.
- Copy and paste: ⌘C and ⌘V on a Mac, Ctrl+Shift+C and Ctrl+Shift+V on Windows and Linux. Ctrl+C stops the running
  command, as usual.
- The terminal can fill the whole window. It stays open when the file browser disconnects.

## Edit a file on the server

Right-click a file on the server and choose *View / Edit*. RemoteSSH downloads it and opens it in your usual editor.
The download shows in *Transfers*, where you can stop it. When you save the file, RemoteSSH asks whether to upload it again. Scripts and programs are shown in their folder instead of being
opened.

## Settings

Everything is set inside the app, under Settings. There are no configuration files to edit.

| Part | What you set |
| --- | --- |
| Transfers | Parallel transfers, retries, speed limits, what to do when a file exists |
| Connection | Timeout and keep-alive |
| Interface | Light, dark or system appearance; hidden files; directory comparison |
| Updates | Check for updates automatically (on by default) |

RemoteSSH follows the system's reduce motion, reduce transparency and increase contrast settings.

## Move your sites to another computer

*File → Export Sites…* writes a `.remotessh` file. *File → Import from RemoteSSH…* reads it on any system. Passwords
are included only if you choose; keep such a file somewhere safe.

An import never carries certificate trust from another computer, and sites that use plain FTP are pointed out.
You can also double-click a `.remotessh` file: RemoteSSH opens, says what the file holds and asks before it imports it.
With the AppImage this works once you have started it for the first time.

This is also the backup: export your sites now and then. Known host keys and certificates are learned again on the
next connect.

## Where your data is

| | Sites, known hosts, trusted certificates, queue, settings | Passwords |
| --- | --- | --- |
| macOS | `~/Library/Application Support/app.remotessh.RemoteSSH/` | Keychain (service `app.remotessh.RemoteSSH`) |
| Windows | `%APPDATA%\app.remotessh.RemoteSSH\` | Windows Credential Manager |
| Linux | `~/.local/share/app.remotessh.RemoteSSH/` | The Secret Service (for example GNOME Keyring), through libsecret |

On Linux without a keyring, passwords are not saved; RemoteSSH asks for them when you connect. The activity log is
kept in memory only.

RemoteSSH contacts only your servers and GitHub (to look for updates). There are no analytics. The
[privacy page](https://fahed-alhammadi.github.io/RemoteSSH/privacy.html) has the details.
