# Contributing to RemoteSSH

Thank you for wanting to help. You do not have to write code for that: a clear bug report, or a word that confused you, is just as
useful.

| You want to | Do this |
| --- | --- |
| report a bug | [Open a bug report](https://github.com/Fahed-Alhammadi/RemoteSSH/issues/new?template=bug_report.yml) |
| suggest something | [Open a suggestion](https://github.com/Fahed-Alhammadi/RemoteSSH/issues/new?template=feature_request.yml) |
| report a security problem | [Report it privately](https://github.com/Fahed-Alhammadi/RemoteSSH/security/advisories/new), never in an issue |
| fix a text or a guide | Send a pull request right away |
| change how RemoteSSH works | Open an issue first, so that we agree on the way before you spend an evening on it |

## Set up

You need Node.js 22 or later (CI uses 24), Rust stable (1.89 or later) and
[cargo-about](https://github.com/EmbarkStudios/cargo-about) (`cargo install cargo-about`; the build lists the licenses of
the Rust crates for the About screen). Plus, per system, Tauri's [prerequisites](https://tauri.app/start/prerequisites/):

- **macOS:** the Xcode Command Line Tools.
- **Windows:** the Visual Studio C++ build tools and WebView2.
- **Ubuntu or Debian:**

  ```bash
  sudo apt install build-essential file libssl-dev libwebkit2gtk-4.1-dev \
    libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev patchelf
  ```

Then:

```bash
git clone https://github.com/Fahed-Alhammadi/RemoteSSH.git
cd RemoteSSH/desktop
npm ci
npm run tauri dev -- --config '{"identifier":"app.remotessh.RemoteSSH.dev"}'
```

The `--config` part gives the development build its own data folder and keyring entries. Without it, it would use
the same sites and passwords as an installed RemoteSSH.

Packages: `npm run tauri build` puts them in `desktop/src-tauri/target/release/bundle/` (NSIS on Windows, AppImage and
`.deb` on Linux, app and dmg on macOS). A universal Mac build:
`rustup target add aarch64-apple-darwin x86_64-apple-darwin`, then
`npm run tauri build -- --target universal-apple-darwin`.

## Check your change

The same commands CI runs (`.github/workflows/desktop.yml`), from `desktop/`:

```bash
npm test                 # interface unit tests (Vitest)
npx tsc --noEmit         # types
npm run build            # the interface build
cd src-tauri
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

Live tests against real SFTP, FTP and FTPS servers, on Linux or macOS (needs `sshd`, `python3` and `openssl`;
`scripts/test-servers.sh` starts throwaway servers as your user and stops them afterwards):

```bash
../../scripts/test-servers.sh cargo test --locked --test live_sftp --test live_ftp --test live_controller
```

Tests of saved passwords use the real keyring under a test name. On macOS and Windows:

```bash
cargo test --lib -- --ignored keyring_keeps
```

On Linux, `scripts/test-keyring.sh` runs them against a throwaway GNOME Keyring. It only starts in a container or on CI,
because it ends the keyring of its user.

The interface and the core must build without warnings. No `unsafe` outside Windows API calls.

## Screenshots

The pictures in `screenshots/linux/`, the README and the website come from a released version, with sample data
only (the demo user `alex` on the server `demo`):

```bash
scripts/linux-screenshots.sh 3.1.1        # needs Docker (DOCKER_HOST); runs the .deb in a throwaway container
npm i --prefix /tmp/pw playwright-core    # once, outside the project
PLAYWRIGHT_CORE=/tmp/pw/ node scripts/readme-pictures.mjs
```

The first command starts a virtual display, a demo SSH and FTPS server and the app, and drives it through
WebKitWebDriver (`desktop/e2e/linux_shots.py`). The second makes the README pictures in `docs/assets/` and the website
pictures in `Website/images/` from those screenshots.

## What a good pull request looks like

- **One thing at a time.** Two small pull requests are easier than one big one.
- **A test that fails without your change**, if the project has tests for that part.
- **Say how you tried it**, not only that the tests pass.
- **A line in [CHANGELOG.md](CHANGELOG.md)** under "Unreleased" when users notice the change.
- **No secrets**, real hosts, user names, keys or local paths in code, tests, guides or pictures. Use
  `example.com` and the demo user `alex`.
- **Docs in the same change:** a feature users see updates the README, the guides in `docs/` and the website.

GitHub starts only the tests that your change can break. The check `CI passed` sums them up and must be green before a
merge; a change of only texts gets it within a minute.

## How RemoteSSH is made

- **One app for three systems.** A Tauri 2 app: the Rust core in `desktop/src-tauri/` does every connection, transfer
  and file, the React interface in `desktop/src/` shows it, in the system's web view (WebKit on macOS and Linux,
  WebView2 on Windows).
- **One contract between them.** `desktop/src/shared/api.ts` lists every command and event. The Rust names and JSON
  shapes must match it; `tests/api-parity.test.ts` checks that.
- **The engines know nothing about the window.** Questions to the user (host keys, certificates, passwords, files that
  exist) go through `prompts.rs`, and the interface queues them.
- **One connection, one session.** Browsing, transfers (a pool per site) and the terminal each have their own
  connection. FTP runs one command at a time per connection.
- **Its own FTP client.** FTP and FTPS are written on tokio and rustls, so every data connection can be pinned to the
  control connection's certificate. SFTP uses russh and russh-sftp.
- **Design tokens** live in `desktop/src/styles.css` (light and dark). Components never hard-code colours.

Thanks to the projects RemoteSSH is built on: [Tauri](https://tauri.app), [russh](https://github.com/Eugeny/russh),
[rustls](https://github.com/rustls/rustls), [tokio](https://tokio.rs), [React](https://react.dev),
[xterm.js](https://xtermjs.org) and [Lucide](https://lucide.dev).

## Where things are

| Path | What |
| --- | --- |
| `desktop/src/` | The React interface: `App.tsx`, hooks, `components/`, `shared/` (types and the command contract) |
| `desktop/src-tauri/src/` | The Rust core: `commands.rs`, `controller.rs`, `transfers.rs`, `terminal.rs`, `updater.rs` |
| `desktop/src-tauri/src/engine/` | SFTP (`sftp.rs`), FTP and FTPS (`ftp.rs`, `ftp_list.rs`), PuTTY keys (`ppk.rs`), local files |
| `desktop/src-tauri/src/store/` | Sites, settings, queue, known hosts, certificates and passwords (keyring) |
| `desktop/src-tauri/tests/` | Live tests against real servers |
| `desktop/tests/` | Interface unit tests (Vitest) |
| `Website/` | The website, deployed to GitHub Pages by `.github/workflows/pages.yml` |
| `docs/` | The guides, and `docs/assets/` with the README pictures |
| `scripts/` | Test servers, the icon and README picture scripts, the update key converter |
| `screenshots/` | Screenshots of the app and the website |
| `assets/` | The app icon |

## License

What you contribute is released under the [MIT License](LICENSE), like the rest of RemoteSSH.
