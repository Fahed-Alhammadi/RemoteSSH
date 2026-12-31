//! Updates from GitHub releases (global rule 15), with Tauri's updater plugin.
//!
//! The newest version comes from `releases/latest/download/latest.json` (the endpoint and the public
//! key are in `tauri.conf.json` `plugins.updater`); nothing here uses the GitHub API. Every package
//! is signed with the project's update key (`UPDATE_SIGNING_KEY`, converted by
//! `scripts/tauri-update-key.mjs`) and the plugin verifies the signature, and the version the
//! signature was made for (`requireSignedVersion`), before anything is installed.
//!
//! As in Electron's `updater.ts`: when `checkForUpdates` is on, the app checks 5 s after start and
//! then every 24 h, downloads in the background without asking, then asks "Restart Now / Later";
//! Later installs when the app quits. The app never restarts by itself. "Check for Updates…" always
//! works, reports "up to date" and errors, and asks before downloading. Builds that cannot replace
//! themselves (development runs: no bundle type) only link to the release page. The questions are
//! native dialogs: the renderer contract (`shared/api.ts`) has no update prompt or event.

use crate::controller::Controller;
use crate::types::LogKind;
use async_trait::async_trait;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

/// Release pages; a build that cannot install updates links to `RELEASES/tag/v<version>`.
pub const RELEASES: &str = "https://github.com/Fahed-Alhammadi/RemoteSSH/releases";
/// The first background check, after start (as Electron).
pub const FIRST_CHECK: Duration = Duration::from_secs(5);
/// Time between background checks.
pub const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// How often the schedule looks at the clock and the setting.
const TICK: Duration = Duration::from_secs(60 * 60);

/// Where updates come from (the plugin, or a fake in tests).
#[async_trait]
pub trait Source: Send + Sync {
    fn current_version(&self) -> String;
    /// False when this build cannot replace itself: it only links to the release page.
    fn can_install(&self) -> bool;
    /// The newer version, if the latest release is one.
    async fn check(&self) -> Result<Option<String>, String>;
    /// Downloads the update found by the last `check` and verifies its signature; keeps it.
    async fn download(&self) -> Result<(), String>;
    /// Installs the downloaded update. `restart`: the Windows installer starts the app again.
    fn install(&self, restart: bool) -> Result<(), String>;
}

/// The updater's questions and side effects (native dialogs, or a fake in tests).
#[async_trait]
pub trait Ui: Send + Sync {
    /// True for `yes`.
    async fn ask(&self, message: &str, detail: &str, yes: &str, no: &str) -> bool;
    async fn tell(&self, error: bool, message: &str, detail: &str);
    fn open_url(&self, url: &str);
    fn restart(&self);
    fn log(&self, kind: LogKind, text: &str);
}

pub struct Updater {
    source: Arc<dyn Source>,
    ui: Arc<dyn Ui>,
    busy: AtomicBool,
    /// The version that is downloaded, verified and waiting for a restart or quit.
    ready: Mutex<Option<String>>,
}

impl Updater {
    pub fn new(source: Arc<dyn Source>, ui: Arc<dyn Ui>) -> Self {
        Self {
            source,
            ui,
            busy: AtomicBool::new(false),
            ready: Mutex::new(None),
        }
    }

    /// `manual` checks report "up to date" and errors and ask before downloading; background checks
    /// stay silent (errors go to the message log) unless an update is ready.
    pub async fn check(&self, manual: bool) {
        if self.busy.swap(true, Ordering::SeqCst) {
            // A background check (or download) is running; its own questions follow.
            if manual {
                self.ui
                    .tell(
                        false,
                        "A check for updates is already running.",
                        "RemoteSSH will ask you when it has finished.",
                    )
                    .await;
            }
            return;
        }
        let result = if self.source.can_install() {
            self.check_and_install(manual).await
        } else {
            self.check_only(manual).await
        };
        if let Err(e) = result {
            if manual {
                self.ui.tell(true, "Could not check for updates", &e).await;
            } else {
                self.ui.log(
                    LogKind::Status,
                    &format!("Could not check for updates: {e}"),
                );
            }
        }
        self.busy.store(false, Ordering::SeqCst);
    }

    fn ready(&self) -> Option<String> {
        self.ready.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    async fn check_and_install(&self, manual: bool) -> Result<(), String> {
        if let Some(version) = self.ready() {
            self.offer_restart(&version).await;
            return Ok(());
        }
        let Some(version) = self.source.check().await? else {
            return self.up_to_date(manual).await;
        };
        if manual
            && !self
                .ui
                .ask(
                    &format!("RemoteSSH {version} is available"),
                    &format!(
                        "You have version {}. Download and install it now?",
                        self.source.current_version()
                    ),
                    "Download",
                    "Later",
                )
                .await
        {
            return Ok(());
        }
        if let Err(e) = self.source.download().await {
            // A background download that fails stays quiet (logged); the next check tries again.
            self.ui.log(
                LogKind::Error,
                &format!("The update to {version} was not installed: {e}"),
            );
            if manual {
                self.ui.tell(true, "The update was not installed", &e).await;
            }
            return Ok(());
        }
        *self.ready.lock().unwrap_or_else(|e| e.into_inner()) = Some(version.clone());
        self.offer_restart(&version).await;
        Ok(())
    }

    async fn offer_restart(&self, version: &str) {
        let now = self
            .ui
            .ask(
                &format!("RemoteSSH {version} is ready to install"),
                "Restart now to finish updating, or it will be installed when you quit.",
                "Restart Now",
                "Later",
            )
            .await;
        if !now {
            return;
        }
        match self.install(true) {
            Ok(true) => self.ui.restart(),
            Ok(false) => {}
            Err(e) => {
                self.ui.log(
                    LogKind::Error,
                    &format!("The update was not installed: {e}"),
                );
                self.ui.tell(true, "The update was not installed", &e).await;
            }
        }
    }

    /// Installs the waiting update, once. Ok(false) when there is none.
    fn install(&self, restart: bool) -> Result<bool, String> {
        let Some(_version) = self.ready.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return Ok(false);
        };
        self.source.install(restart).map(|()| true)
    }

    /// At quit: installs an update the user put off with Later (never restarts).
    pub fn install_pending(&self) {
        if let Err(e) = self.install(false) {
            self.ui.log(
                LogKind::Error,
                &format!("The update was not installed: {e}"),
            );
        }
    }

    async fn check_only(&self, manual: bool) -> Result<(), String> {
        let Some(version) = self.source.check().await? else {
            return self.up_to_date(manual).await;
        };
        let open = self
            .ui
            .ask(
                &format!("RemoteSSH {version} is available"),
                &format!(
                    "You have version {}. This build can't update itself; download the new version from GitHub.",
                    self.source.current_version()
                ),
                "Open Download Page",
                "Later",
            )
            .await;
        if open {
            self.ui.open_url(&format!("{RELEASES}/tag/v{version}"));
        }
        Ok(())
    }

    async fn up_to_date(&self, manual: bool) -> Result<(), String> {
        if manual {
            self.ui
                .tell(
                    false,
                    "You're up to date",
                    &format!(
                        "RemoteSSH {} is the latest version.",
                        self.source.current_version()
                    ),
                )
                .await;
        }
        Ok(())
    }
}

/// Background checks: `FIRST_CHECK` after start, then every `INTERVAL`, only while `enabled()`.
/// `wake` (a settings change) makes it look again at once: turning the switch on checks without a
/// restart if no check ran in the last 24 h (else at the usual time), and turning it off stops the
/// next check. Runs until the app quits.
pub async fn schedule(updater: Arc<Updater>, enabled: impl Fn() -> bool, wake: Arc<Notify>) {
    tokio::time::sleep(FIRST_CHECK).await;
    let mut last: Option<Instant> = None;
    loop {
        if enabled() && last.is_none_or(|t| t.elapsed() >= INTERVAL) {
            last = Some(Instant::now());
            updater.check(false).await;
        }
        tokio::select! {
            _ = tokio::time::sleep(TICK) => {}
            _ = wake.notified() => {}
        }
    }
}

// MARK: Tauri

/// App state: the updater and the schedule's wake-up.
pub struct State {
    pub updater: Arc<Updater>,
    wake: Arc<Notify>,
}

/// Starts the updater: the menu item and the background schedule. Called once from `setup`.
pub fn start(app: &tauri::AppHandle) {
    let source = Arc::new(plugin::PluginSource::new(app.clone()));
    let ui = Arc::new(plugin::DialogUi::new(app.clone()));
    let updater = Arc::new(Updater::new(source, ui));
    let wake = Arc::new(Notify::new());
    let handle = app.clone();
    let enabled = move || {
        use tauri::Manager;
        handle
            .try_state::<Controller>()
            .is_some_and(|c| c.settings().check_for_updates)
    };
    tauri::async_runtime::spawn(schedule(updater.clone(), enabled, wake.clone()));
    use tauri::Manager;
    app.manage(State { updater, wake });
}

/// "Check for Updates…".
pub fn check_now<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    if let Some(s) = app.try_state::<State>() {
        let updater = s.updater.clone();
        tauri::async_runtime::spawn(async move { updater.check(true).await });
    }
}

/// Settings were saved: `checkForUpdates` applies without a restart.
pub fn settings_changed<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    if let Some(s) = app.try_state::<State>() {
        s.wake.notify_one();
    }
}

/// At quit: installs an update the user put off.
pub fn on_exit<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    if let Some(s) = app.try_state::<State>() {
        s.updater.install_pending();
    }
}

mod plugin {
    use super::{Source, Ui};
    use crate::types::LogKind;
    use async_trait::async_trait;
    use std::sync::{Arc, Mutex};
    use tauri::window::{ProgressBarState, ProgressBarStatus};
    use tauri::{AppHandle, Manager};
    use tauri_plugin_dialog::{
        DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
    };
    use tauri_plugin_updater::{Update, UpdaterExt};
    use tokio::sync::oneshot;

    pub struct PluginSource {
        app: AppHandle,
        found: Mutex<Option<Update>>,
        downloaded: Mutex<Option<(Update, Vec<u8>)>>,
    }

    impl PluginSource {
        pub fn new(app: AppHandle) -> Self {
            Self {
                app,
                found: Mutex::new(None),
                downloaded: Mutex::new(None),
            }
        }

        fn builder(&self) -> Result<tauri_plugin_updater::UpdaterBuilder, String> {
            let app = self.app.clone();
            #[allow(unused_mut)]
            let mut b = self
                .app
                .updater_builder()
                // Windows: the installer is started, then the app exits without the usual exit
                // events, so the queue is saved and connections closed here first.
                .on_before_exit(move || crate::shutdown(&app));
            // Development and test builds only: a local update server (release builds always use
            // the GitHub endpoint from tauri.conf.json).
            #[cfg(debug_assertions)]
            if let Ok(url) = std::env::var("TAURI_UPDATER_ENDPOINT") {
                let url = url.parse().map_err(|e| format!("{e}"))?;
                b = b.endpoints(vec![url]).map_err(|e| e.to_string())?;
            }
            Ok(b)
        }

        fn progress(&self, status: ProgressBarStatus, progress: Option<u64>) {
            if let Some(w) = self.app.get_webview_window(crate::window::MAIN) {
                let _ = w.set_progress_bar(ProgressBarState {
                    status: Some(status),
                    progress,
                });
            }
        }
    }

    /// Whether this build was installed from a package the updater can replace (NSIS, AppImage,
    /// .deb, the `.app` bundle on macOS). A bare binary (development run) cannot.
    fn installable() -> bool {
        if tauri::utils::platform::bundle_type().is_none() {
            return false;
        }
        // macOS reports App for every binary, `tauri dev` too: only a real bundle counts.
        !cfg!(target_os = "macos")
            || std::env::current_exe()
                .is_ok_and(|p| p.to_string_lossy().contains(".app/Contents/MacOS/"))
    }

    /// The plugin's error, in the words the user sees.
    fn describe(e: tauri_plugin_updater::Error) -> String {
        use tauri_plugin_updater::Error as E;
        match e {
            E::Minisign(_) | E::Base64(_) | E::SignatureUtf8(_) => {
                "The update is not signed by RemoteSSH, so it was not installed.".into()
            }
            E::SignedVersionMismatch { .. } | E::MissingSignedVersion => {
                "The update's signature is not for the version announced, so it was not installed."
                    .into()
            }
            E::ReleaseNotFound => {
                "The latest release has no update information (latest.json).".into()
            }
            other => other.to_string(),
        }
    }

    #[async_trait]
    impl Source for PluginSource {
        fn current_version(&self) -> String {
            self.app.package_info().version.to_string()
        }

        fn can_install(&self) -> bool {
            installable()
        }

        async fn check(&self) -> Result<Option<String>, String> {
            if !self.can_install() {
                // Only the version is needed: a comparator that records it and declines, so the
                // plugin does not look for a package for this build.
                let latest = Arc::new(Mutex::new(None));
                let seen = latest.clone();
                self.builder()?
                    .version_comparator(move |current, release| {
                        if release.version > current {
                            *seen.lock().unwrap_or_else(|e| e.into_inner()) =
                                Some(release.version.to_string());
                        }
                        false
                    })
                    .build()
                    .map_err(describe)?
                    .check()
                    .await
                    .map_err(describe)?;
                return Ok(latest.lock().unwrap_or_else(|e| e.into_inner()).take());
            }
            let update = self
                .builder()?
                .build()
                .map_err(describe)?
                .check()
                .await
                .map_err(describe)?;
            let version = update.as_ref().map(|u| u.version.clone());
            *self.found.lock().unwrap_or_else(|e| e.into_inner()) = update;
            Ok(version)
        }

        async fn download(&self) -> Result<(), String> {
            let update = self
                .found
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .ok_or("No update was found.")?;
            let mut received = 0u64;
            let result = update
                .download(
                    |chunk, total| {
                        received += chunk as u64;
                        if let Some(total) = total.filter(|t| *t > 0) {
                            self.progress(
                                ProgressBarStatus::Normal,
                                Some((received * 100 / total).min(100)),
                            );
                        }
                    },
                    || {},
                )
                .await;
            self.progress(ProgressBarStatus::None, None);
            // `download` verified the signature: unsigned bytes never get here.
            let bytes = result.map_err(describe)?;
            *self.downloaded.lock().unwrap_or_else(|e| e.into_inner()) = Some((update, bytes));
            Ok(())
        }

        fn install(&self, restart: bool) -> Result<(), String> {
            let (update, bytes) = self
                .downloaded
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .ok_or("No update was downloaded.")?;
            if restart && cfg!(windows) {
                // The installer starts the new version with this one's arguments.
                crate::opened::note_restart(&self.app);
            }
            // `install` verifies the bytes again before it changes anything.
            update
                .restart_after_install(restart)
                .install(bytes)
                .map_err(describe)
        }
    }

    pub struct DialogUi {
        app: AppHandle,
    }

    impl DialogUi {
        pub fn new(app: AppHandle) -> Self {
            Self { app }
        }

        async fn show(
            &self,
            kind: MessageDialogKind,
            message: &str,
            detail: &str,
            buttons: MessageDialogButtons,
        ) -> MessageDialogResult {
            let (tx, rx) = oneshot::channel();
            let mut b = self
                .app
                .dialog()
                .message(detail)
                .title(message)
                .kind(kind)
                .buttons(buttons);
            if let Some(w) = self.app.get_webview_window(crate::window::MAIN) {
                b = b.parent(&w);
            }
            b.show_with_result(move |r| {
                let _ = tx.send(r);
            });
            rx.await.unwrap_or_default()
        }
    }

    #[async_trait]
    impl Ui for DialogUi {
        async fn ask(&self, message: &str, detail: &str, yes: &str, no: &str) -> bool {
            let r = self
                .show(
                    MessageDialogKind::Info,
                    message,
                    detail,
                    MessageDialogButtons::OkCancelCustom(yes.into(), no.into()),
                )
                .await;
            match r {
                MessageDialogResult::Ok | MessageDialogResult::Yes => true,
                MessageDialogResult::Custom(label) => label == yes,
                _ => false,
            }
        }

        async fn tell(&self, error: bool, message: &str, detail: &str) {
            let kind = if error {
                MessageDialogKind::Error
            } else {
                MessageDialogKind::Info
            };
            self.show(kind, message, detail, MessageDialogButtons::Ok)
                .await;
        }

        fn open_url(&self, url: &str) {
            crate::shell::open_browser(url);
        }

        fn restart(&self) {
            // Not Tauri's `restart()` on a Mac: it starts a second copy first (see `restart.rs`).
            #[cfg(target_os = "macos")]
            match crate::restart::open_after_exit() {
                Ok(true) => return self.app.exit(0),
                Ok(false) => {}
                Err(e) => self.log(
                    LogKind::Error,
                    &format!("The restart could not wait for this version to end: {e}"),
                ),
            }
            crate::opened::note_restart(&self.app);
            self.app.restart();
        }

        fn log(&self, kind: LogKind, text: &str) {
            if let Some(c) = self.app.try_state::<crate::controller::Controller>() {
                c.log(kind, text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    struct FakeSource {
        cannot_install: bool,
        latest: Mutex<Option<String>>,
        check_error: Mutex<Option<String>>,
        download_error: Mutex<Option<String>>,
        install_error: Mutex<Option<String>>,
        checks: AtomicUsize,
        downloads: AtomicUsize,
        installs: Mutex<Vec<bool>>,
    }

    #[async_trait]
    impl Source for FakeSource {
        fn current_version(&self) -> String {
            "2.0.0".into()
        }
        fn can_install(&self) -> bool {
            !self.cannot_install
        }
        async fn check(&self) -> Result<Option<String>, String> {
            self.checks.fetch_add(1, Ordering::SeqCst);
            match self.check_error.lock().unwrap().clone() {
                Some(e) => Err(e),
                None => Ok(self.latest.lock().unwrap().clone()),
            }
        }
        async fn download(&self) -> Result<(), String> {
            self.downloads.fetch_add(1, Ordering::SeqCst);
            match self.download_error.lock().unwrap().clone() {
                Some(e) => Err(e),
                None => Ok(()),
            }
        }
        fn install(&self, restart: bool) -> Result<(), String> {
            self.installs.lock().unwrap().push(restart);
            match self.install_error.lock().unwrap().clone() {
                Some(e) => Err(e),
                None => Ok(()),
            }
        }
    }

    /// Answers questions from a list (true = first button) and records everything.
    #[derive(Default)]
    struct FakeUi {
        answers: Mutex<Vec<bool>>,
        asked: Mutex<Vec<String>>,
        told: Mutex<Vec<(bool, String, String)>>,
        opened: Mutex<Vec<String>>,
        restarts: AtomicUsize,
        logged: Mutex<Vec<(LogKind, String)>>,
    }

    impl FakeUi {
        fn answering(answers: &[bool]) -> Self {
            Self {
                answers: Mutex::new(answers.iter().rev().copied().collect()),
                ..Default::default()
            }
        }
        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl Ui for FakeUi {
        async fn ask(&self, message: &str, _detail: &str, yes: &str, no: &str) -> bool {
            self.asked
                .lock()
                .unwrap()
                .push(format!("{message} [{yes}/{no}]"));
            self.answers
                .lock()
                .unwrap()
                .pop()
                .expect("unexpected question")
        }
        async fn tell(&self, error: bool, message: &str, detail: &str) {
            self.told
                .lock()
                .unwrap()
                .push((error, message.into(), detail.into()));
        }
        fn open_url(&self, url: &str) {
            self.opened.lock().unwrap().push(url.into());
        }
        fn restart(&self) {
            self.restarts.fetch_add(1, Ordering::SeqCst);
        }
        fn log(&self, kind: LogKind, text: &str) {
            self.logged.lock().unwrap().push((kind, text.into()));
        }
    }

    fn setup(source: FakeSource, ui: FakeUi) -> (Arc<FakeSource>, Arc<FakeUi>, Arc<Updater>) {
        let source = Arc::new(source);
        let ui = Arc::new(ui);
        let updater = Arc::new(Updater::new(source.clone(), ui.clone()));
        (source, ui, updater)
    }

    fn newer() -> FakeSource {
        FakeSource {
            latest: Mutex::new(Some("2.1.0".into())),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn background_check_downloads_without_asking_then_offers_the_restart() {
        let (source, ui, updater) = setup(newer(), FakeUi::answering(&[true]));
        updater.check(false).await;
        assert_eq!(source.downloads.load(Ordering::SeqCst), 1);
        assert_eq!(
            ui.asked(),
            ["RemoteSSH 2.1.0 is ready to install [Restart Now/Later]"]
        );
        assert_eq!(*source.installs.lock().unwrap(), [true]);
        assert_eq!(ui.restarts.load(Ordering::SeqCst), 1);
        // Installed once: quitting afterwards does not install again.
        updater.install_pending();
        assert_eq!(source.installs.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn later_installs_at_quit_without_a_restart() {
        let (source, ui, updater) = setup(newer(), FakeUi::answering(&[false]));
        updater.check(false).await;
        assert!(source.installs.lock().unwrap().is_empty());
        assert_eq!(ui.restarts.load(Ordering::SeqCst), 0);
        updater.install_pending();
        assert_eq!(*source.installs.lock().unwrap(), [false]);
        assert_eq!(ui.restarts.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_ready_update_is_offered_again_without_a_new_download() {
        let (source, ui, updater) = setup(newer(), FakeUi::answering(&[false, false]));
        updater.check(false).await;
        updater.check(true).await;
        assert_eq!(source.checks.load(Ordering::SeqCst), 1);
        assert_eq!(source.downloads.load(Ordering::SeqCst), 1);
        assert_eq!(ui.asked().len(), 2);
        assert!(ui.asked()[1].contains("ready to install"));
    }

    #[tokio::test]
    async fn manual_check_asks_before_downloading() {
        let (source, ui, updater) = setup(newer(), FakeUi::answering(&[false]));
        updater.check(true).await;
        assert_eq!(
            ui.asked(),
            ["RemoteSSH 2.1.0 is available [Download/Later]"]
        );
        assert_eq!(source.downloads.load(Ordering::SeqCst), 0);

        let (source, ui, updater) = setup(newer(), FakeUi::answering(&[true, false]));
        updater.check(true).await;
        assert_eq!(source.downloads.load(Ordering::SeqCst), 1);
        assert!(ui.asked()[1].contains("ready to install [Restart Now/Later]"));
    }

    #[tokio::test]
    async fn up_to_date_is_reported_only_for_manual_checks() {
        let (_, ui, updater) = setup(FakeSource::default(), FakeUi::default());
        updater.check(false).await;
        assert!(ui.told.lock().unwrap().is_empty());
        updater.check(true).await;
        let told = ui.told.lock().unwrap().clone();
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].1, "You're up to date");
        assert!(!told[0].0);
    }

    #[tokio::test]
    async fn check_errors_are_logged_in_the_background_and_shown_when_manual() {
        let source = FakeSource {
            check_error: Mutex::new(Some("offline".into())),
            ..Default::default()
        };
        let (_, ui, updater) = setup(source, FakeUi::default());
        updater.check(false).await;
        assert!(ui.told.lock().unwrap().is_empty());
        assert_eq!(
            *ui.logged.lock().unwrap(),
            [(
                LogKind::Status,
                "Could not check for updates: offline".into()
            )]
        );
        updater.check(true).await;
        assert_eq!(
            *ui.told.lock().unwrap(),
            [(true, "Could not check for updates".into(), "offline".into())]
        );
    }

    #[tokio::test]
    async fn a_refused_download_installs_nothing() {
        let bad = || FakeSource {
            download_error: Mutex::new(Some("not signed".into())),
            ..newer()
        };
        // Background: logged, no dialog, nothing waits for quit.
        let (source, ui, updater) = setup(bad(), FakeUi::default());
        updater.check(false).await;
        assert!(ui.told.lock().unwrap().is_empty());
        assert_eq!(ui.logged.lock().unwrap()[0].0, LogKind::Error);
        updater.install_pending();
        assert!(source.installs.lock().unwrap().is_empty());
        // Manual: the user is told why.
        let (source, ui, updater) = setup(bad(), FakeUi::answering(&[true]));
        updater.check(true).await;
        assert_eq!(
            *ui.told.lock().unwrap(),
            [(
                true,
                "The update was not installed".into(),
                "not signed".into()
            )]
        );
        assert!(source.installs.lock().unwrap().is_empty());
        assert_eq!(ui.restarts.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_failed_install_does_not_restart() {
        let source = FakeSource {
            install_error: Mutex::new(Some("disk full".into())),
            ..newer()
        };
        let (source, ui, updater) = setup(source, FakeUi::answering(&[true]));
        updater.check(false).await;
        assert_eq!(ui.restarts.load(Ordering::SeqCst), 0);
        assert_eq!(ui.told.lock().unwrap()[0].1, "The update was not installed");
        // Not tried again at quit.
        updater.install_pending();
        assert_eq!(source.installs.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_build_that_cannot_install_only_links_to_the_release_page() {
        let source = FakeSource {
            cannot_install: true,
            ..newer()
        };
        let (source, ui, updater) = setup(source, FakeUi::answering(&[true]));
        updater.check(false).await;
        assert_eq!(source.downloads.load(Ordering::SeqCst), 0);
        assert_eq!(
            ui.asked(),
            ["RemoteSSH 2.1.0 is available [Open Download Page/Later]"]
        );
        assert_eq!(
            *ui.opened.lock().unwrap(),
            [format!("{RELEASES}/tag/v2.1.0")]
        );
        updater.install_pending();
        assert!(source.installs.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_check_while_one_runs_says_so_when_manual() {
        let (source, ui, updater) = setup(newer(), FakeUi::default());
        updater.busy.store(true, Ordering::SeqCst);
        updater.check(false).await;
        assert!(ui.told.lock().unwrap().is_empty());
        updater.check(true).await;
        assert_eq!(source.checks.load(Ordering::SeqCst), 0);
        let told = ui.told.lock().unwrap().clone();
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].1, "A check for updates is already running.");
        assert!(!told[0].0);
    }

    /// The public key in tauri.conf.json is the project's update key: it accepts a file signed by
    /// `tauri signer sign` with the key `scripts/tauri-update-key.mjs` made from UPDATE_SIGNING_KEY,
    /// and refuses the same signature on other bytes.
    #[test]
    fn the_configured_public_key_verifies_the_project_key() {
        use base64::Engine;
        let b64 = |s: &str| {
            String::from_utf8(base64::engine::general_purpose::STANDARD.decode(s).unwrap()).unwrap()
        };
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let updater = &config["plugins"]["updater"];
        assert_eq!(updater["requireSignedVersion"], true);
        let key =
            minisign_verify::PublicKey::decode(&b64(updater["pubkey"].as_str().unwrap())).unwrap();
        // Signature of "hello\n" (app version 1.2.3).
        let sig = minisign_verify::Signature::decode(&b64("dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTc0R2aDlNZk45TG5pRWtQMkFFN0k3NDQ5SVF3OGdZZjQ3NTh5TVJtdytUenV0OVJENm5UVFBaL1YzSXNBR2psZlVLWWZwUm5iMVNMNm5qREFHM3kwcUlZK3NTSFZsMGdzPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3NDg3NTkzCWZpbGU6Zi5iaW4JdmVyc2lvbjoxLjIuMwpSQzNqYXNBdmRQRjZhcmtVWG5tOFVhYWVHVlZQRk0xcS9iWlA0TnhOR0ZBYzJnaGhKWldUT21yREVpOG1Bd0FyUTJjcFlPNVlXamdYQlJZc0ZrLzZCZz09Cg==")).unwrap();
        assert!(sig.trusted_comment().contains("version:1.2.3"));
        key.verify(b"hello\n", &sig, true).unwrap();
        assert!(key.verify(b"hellO\n", &sig, true).is_err());
    }

    // The schedule, on Tokio's paused clock.

    async fn run_schedule(
        enabled: Arc<AtomicBool>,
        wake: Arc<Notify>,
    ) -> (Arc<FakeSource>, tokio::task::JoinHandle<()>) {
        let (source, _ui, updater) = setup(FakeSource::default(), FakeUi::default());
        let task = tokio::spawn(schedule(
            updater,
            move || enabled.load(Ordering::SeqCst),
            wake,
        ));
        // Let it start (and set its first timer) before the clock moves.
        advance(Duration::ZERO).await;
        (source, task)
    }

    async fn advance(d: Duration) {
        tokio::time::advance(d).await;
        // Let the schedule run what became due.
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn switch_off_means_no_background_check() {
        let enabled = Arc::new(AtomicBool::new(false));
        let (source, task) = run_schedule(enabled, Arc::new(Notify::new())).await;
        advance(FIRST_CHECK).await;
        advance(INTERVAL * 3).await;
        assert_eq!(source.checks.load(Ordering::SeqCst), 0);
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn checks_after_start_and_then_daily() {
        let enabled = Arc::new(AtomicBool::new(true));
        let (source, task) = run_schedule(enabled, Arc::new(Notify::new())).await;
        advance(FIRST_CHECK - Duration::from_secs(1)).await;
        assert_eq!(source.checks.load(Ordering::SeqCst), 0);
        advance(Duration::from_secs(1)).await;
        assert_eq!(source.checks.load(Ordering::SeqCst), 1);
        advance(INTERVAL - TICK).await;
        assert_eq!(source.checks.load(Ordering::SeqCst), 1);
        advance(TICK).await;
        assert_eq!(source.checks.load(Ordering::SeqCst), 2);
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn turning_the_switch_on_or_off_applies_without_a_restart() {
        let enabled = Arc::new(AtomicBool::new(false));
        let wake = Arc::new(Notify::new());
        let (source, task) = run_schedule(enabled.clone(), wake.clone()).await;
        advance(FIRST_CHECK + Duration::from_secs(60)).await;
        assert_eq!(source.checks.load(Ordering::SeqCst), 0);
        enabled.store(true, Ordering::SeqCst);
        wake.notify_one();
        advance(Duration::ZERO).await;
        assert_eq!(source.checks.load(Ordering::SeqCst), 1);
        enabled.store(false, Ordering::SeqCst);
        wake.notify_one();
        advance(INTERVAL * 2).await;
        assert_eq!(source.checks.load(Ordering::SeqCst), 1);
        task.abort();
    }
}
