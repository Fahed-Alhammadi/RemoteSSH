# Getting help

RemoteSSH is made by one person. A question with the right details gets a good answer much sooner.

## Look here first

| What you see | Try this |
| --- | --- |
| Windows says *Windows protected your PC* | The installer is not code-signed. Choose *More info*, then *Run anyway*. Compare the checksum on the release page if you want to be sure. |
| *Host key has CHANGED* or *Certificate changed* | The server shows a different key than last time. If you know it was reinstalled or got a new certificate, check the new fingerprint with its admin, then accept it. If not, do not connect. |
| *Unknown certificate* on an FTPS server | Often a self-signed certificate. Check the SHA-256 fingerprint with the server's admin, then choose *Trust Once* or *Always Trust*. |
| A key file is refused | RemoteSSH reads OpenSSH keys and PuTTY `.ppk` (v2 and v3). A key with a passphrase asks for it when you connect. |
| The connection works, but listings or transfers hang | Often a firewall in the way of FTP data connections. Try SFTP, or FTP with TLS, or raise the timeout in Settings. |
| Linux asks for the password every time | No keyring (Secret Service) is running. Install GNOME Keyring or KeePassXC with Secret Service, or keep typing it. |
| The Terminal tab says it cannot open | The terminal works on SFTP sites only, and the server must allow a shell for your user. |
| My sites are gone after updating from 2.x on a Mac, or 1.x on Windows and Linux | Those updates start fresh. Export sites in the old version and import them, see [Installing and updating](docs/guides/install.md). |
| Double-clicking a `.remotessh` file does not import it | Not yet. Use *File → Import from RemoteSSH…*. |

The [documentation](docs/README.md) has the rest. The *Activity* tab shows every line the server sent, which often
says what went wrong.

## Ask

- **A question or a problem:** [open an issue](https://github.com/Fahed-Alhammadi/RemoteSSH/issues/new/choose). Look through the
  [existing ones](https://github.com/Fahed-Alhammadi/RemoteSSH/issues?q=is%3Aissue) first, also the closed ones.
- **A security problem:** [report it privately](https://github.com/Fahed-Alhammadi/RemoteSSH/security/advisories/new).

Please leave out passwords, private keys, tokens and server addresses you do not want to make public.

Only the [latest release](https://github.com/Fahed-Alhammadi/RemoteSSH/releases/latest) is supported. If yours is older, update first:
the problem may be gone.
