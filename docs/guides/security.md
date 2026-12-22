# How RemoteSSH keeps you safe

RemoteSSH holds the keys to your servers: passwords, private keys and open connections. This guide says what it does
to protect them. To report a problem, see the [security policy](../../SECURITY.md).

## Connections

- **SFTP host keys** are remembered after you accept them (shown as a SHA-256 fingerprint). If a server's key
  changes, you are warned before anything is sent.
- **FTPS certificates** are checked before any password is sent. If one cannot be verified, RemoteSSH says why in plain
  words, and you decide. *Always Trust* trusts only that one certificate (by its SHA-256 fingerprint). If the server
  later shows a different one, you are warned that it changed.
- **Data connections** of FTPS must use the same certificate as the control connection, so nobody can slip in between.
- **No silent downgrade.** With *TLS if available*, once a server has used TLS, RemoteSSH refuses to fall back to plain
  FTP for it, also after a restart.
- **SSH algorithms:** a modern set. Old, weak ones are left out.
- **One-time codes:** a saved password answers only a plain password question. Verification codes and other questions
  go to you.

## Stored data

- **Passwords** are saved in the system keychain: the macOS Keychain, Windows Credential Manager, or the Secret
  Service on Linux. Without a keyring, RemoteSSH asks when you connect instead of writing them to a file.
- **Other files** (sites, known hosts, certificates, queue, settings) are written so that only your user can read them.
  [Everyday use](everyday-use.md#where-your-data-is) lists where they are.
- **Imports** never carry certificate trust from another computer, and sites that use plain FTP are pointed out.

## Files from the server

- **Downloads cannot write outside the folder you chose.** A server file name with `..` or a path separator is refused.
- **Downloaded files are marked as coming from the internet** (quarantine on macOS, Mark-of-the-Web on Windows), so
  Gatekeeper and SmartScreen check them before they open.
- **View / Edit** shows scripts and programs in their folder instead of opening them.

## Terminal

- A folder name with control characters is never typed into the shell, so a hostile file name cannot run commands.

## The app itself

- **Updates** are installed only if they carry the release's Ed25519 signature for that exact version.
- **The Mac build** is signed with a Developer ID and notarized by Apple. The Windows and Linux builds are not
  code-signed; compare the checksum on the release page if you want to be sure (see
  [Installing](install.md#checking-a-download)).
- **The window** loads only the app's own pages, under a strict content security policy. Links open in your browser.
- **Privacy:** RemoteSSH contacts only your servers and GitHub. No account, no analytics.
