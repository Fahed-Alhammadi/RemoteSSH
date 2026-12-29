//! View/Edit: server files are downloaded into private temporary folders (`remotessh-edit-*`) and
//! opened locally; when one is saved, the user is asked whether to upload it back (Electron's
//! `EditWatcher`). The folders are removed once their file is gone and on quit.
//!
//! Electron polled every 2 s; here `notify` watches each temporary folder (not the file, since
//! editors often save by replacing it), and a change is checked after a short quiet period.

use crate::engine::local_fs::local_stat;
use crate::engine::session::{ask_confirm, Prompter};
use crate::types::PromptRequest;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

/// Editors write a file in several steps; changes are checked once it has been quiet this long.
const QUIET: Duration = Duration::from_millis(300);
/// A file that is gone may be an editor replacing it: it gets this long to come back.
const GONE: Duration = Duration::from_secs(2);

/// Called with (local file, remote path, site id) when the user agreed to upload a saved file.
pub type OnChange = Arc<dyn Fn(PathBuf, String, String) + Send + Sync>;

struct Watched {
    local: PathBuf,
    remote: String,
    site_id: String,
    modified: Option<i64>,
}

#[derive(Default)]
struct State {
    files: Vec<Watched>,
    temp_dirs: HashSet<PathBuf>,
    /// Present while at least one file is watched; dropping it ends the check loop.
    watcher: Option<RecommendedWatcher>,
}

struct Inner {
    prompter: Arc<dyn Prompter>,
    on_change: OnChange,
    runtime: Handle,
    state: Mutex<State>,
}

/// Cheap to clone; clones share one watcher.
#[derive(Clone)]
pub struct EditWatcher {
    inner: Arc<Inner>,
}

fn modified(path: &Path) -> Option<i64> {
    local_stat(path).map(|s| s.modified)
}

fn remove_dir(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

/// Creates `dir` readable only by the user (mode 0700 on Unix; Windows keeps the user-only ACL
/// of the user's temporary folder).
#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir(dir)
}

impl EditWatcher {
    /// Needs a Tokio runtime (the current one, else Tauri's).
    pub fn new(prompter: Arc<dyn Prompter>, on_change: OnChange) -> Self {
        Self {
            inner: Arc::new(Inner {
                prompter,
                on_change,
                runtime: Handle::try_current()
                    .unwrap_or_else(|_| tauri::async_runtime::handle().inner().clone()),
                state: Mutex::default(),
            }),
        }
    }

    /// A new private folder for one View/Edit copy (blocking file system call).
    pub fn temp_dir(&self) -> std::io::Result<PathBuf> {
        let base = std::env::temp_dir();
        loop {
            let id = uuid::Uuid::new_v4().simple().to_string();
            let dir = base.join(format!("remotessh-edit-{}", &id[..12]));
            match create_private_dir(&dir) {
                Ok(()) => {
                    self.inner.lock().temp_dirs.insert(dir.clone());
                    return Ok(dir);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }

    /// Removes a folder whose download failed.
    pub fn discard(&self, dir: &Path) {
        remove_dir(dir);
        self.inner.lock().temp_dirs.remove(dir);
    }

    /// Starts watching `local` (inside a folder from `temp_dir`) for saves.
    pub fn watch(&self, local: PathBuf, remote: String, site_id: String) -> notify::Result<()> {
        let dir = local.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut st = self.inner.lock();
        if st.watcher.is_none() {
            let (tx, rx) = mpsc::unbounded_channel::<()>();
            let watcher = notify::recommended_watcher(move |_: notify::Result<notify::Event>| {
                let _ = tx.send(());
            })?;
            st.watcher = Some(watcher);
            self.inner.runtime.spawn(Inner::run(self.inner.clone(), rx));
        }
        let watcher = st.watcher.as_mut().expect("watcher was just created");
        watcher.watch(&dir, RecursiveMode::NonRecursive)?;
        st.files.push(Watched {
            modified: modified(&local),
            local,
            remote,
            site_id,
        });
        Ok(())
    }

    /// (watched files, temporary folders), for tests.
    #[cfg(test)]
    pub fn counts(&self) -> (usize, usize) {
        let st = self.inner.lock();
        (st.files.len(), st.temp_dirs.len())
    }

    /// Stops watching and removes every temporary folder (quit).
    pub fn stop_all(&self) {
        let dirs: Vec<PathBuf> = {
            let mut st = self.inner.lock();
            st.watcher = None;
            st.files.clear();
            st.temp_dirs.drain().collect()
        };
        for d in dirs {
            remove_dir(&d);
        }
    }
}

impl Inner {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    async fn run(self: Arc<Self>, mut events: mpsc::UnboundedReceiver<()>) {
        while events.recv().await.is_some() {
            tokio::time::sleep(QUIET).await;
            while events.try_recv().is_ok() {}
            // One question at a time: further saves wait here and are checked afterwards.
            self.check().await;
        }
    }

    /// Electron's `poll`: forgets files that are gone, removes their folders, and asks about each
    /// file saved since it was last seen.
    async fn check(&self) {
        let missing = || self.lock().files.iter().any(|f| !f.local.exists());
        let deadline = tokio::time::Instant::now() + GONE;
        while missing() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(QUIET).await;
        }
        let (changed, gone) = {
            let mut st = self.lock();
            st.files.retain(|f| f.local.exists());
            let watched: HashSet<PathBuf> = st
                .files
                .iter()
                .filter_map(|f| f.local.parent().map(Path::to_path_buf))
                .collect();
            let gone: Vec<PathBuf> = st
                .temp_dirs
                .iter()
                .filter(|d| !watched.contains(*d))
                .cloned()
                .collect();
            for d in &gone {
                st.temp_dirs.remove(d);
                if let Some(w) = st.watcher.as_mut() {
                    let _ = w.unwatch(d);
                }
            }
            if st.files.is_empty() {
                st.watcher = None;
            }
            let mut changed = Vec::new();
            for f in st.files.iter_mut() {
                let now = modified(&f.local);
                if now.is_some() && now != f.modified {
                    f.modified = now;
                    changed.push((f.local.clone(), f.remote.clone(), f.site_id.clone()));
                }
            }
            (changed, gone)
        };
        for d in gone {
            remove_dir(&d);
        }
        for (local, remote, site_id) in changed {
            let name = local
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let upload = ask_confirm(
                self.prompter.as_ref(),
                PromptRequest::Confirm {
                    title: format!("{name} has changed"),
                    message: format!("Upload it back to {remote}?"),
                    confirm: "Upload".into(),
                    destructive: None,
                },
            )
            .await;
            if upload {
                (self.on_change)(local, remote, site_id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use serde_json::{json, Value};

    #[derive(Default)]
    struct Yes(Mutex<Vec<PromptRequest>>);

    #[async_trait]
    impl Prompter for Yes {
        async fn ask(&self, req: PromptRequest) -> Value {
            self.0.lock().unwrap().push(req);
            json!(true)
        }
    }

    async fn until(what: &str, mut ok: impl FnMut() -> bool) {
        for _ in 0..200 {
            if ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("timed out waiting for {what}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn asks_before_uploading_a_saved_file_and_cleans_up() {
        let prompter = Arc::new(Yes::default());
        let uploads = Arc::new(Mutex::new(Vec::new()));
        let sink = uploads.clone();
        let w = EditWatcher::new(
            prompter.clone(),
            Arc::new(move |l, r, s| sink.lock().unwrap().push((l, r, s))),
        );
        let dir = w.temp_dir().unwrap();
        assert!(dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("remotessh-edit-"));
        let file = dir.join("notes.txt");
        std::fs::write(&file, "one").unwrap();
        w.watch(file.clone(), "/srv/notes.txt".into(), "SITE".into())
            .unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;

        std::fs::write(&file, "two").unwrap();
        let later = std::time::SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(later)
            .unwrap();
        until("the upload", || !uploads.lock().unwrap().is_empty()).await;
        assert_eq!(
            uploads.lock().unwrap()[0],
            (file.clone(), "/srv/notes.txt".into(), "SITE".into())
        );
        assert_eq!(
            prompter.0.lock().unwrap()[0],
            PromptRequest::Confirm {
                title: "notes.txt has changed".into(),
                message: "Upload it back to /srv/notes.txt?".into(),
                confirm: "Upload".into(),
                destructive: None,
            }
        );

        // Deleting the copy forgets it and removes its folder.
        std::fs::remove_file(&file).unwrap();
        until("the folder to go", || !dir.exists()).await;
        assert_eq!(uploads.lock().unwrap().len(), 1);
    }

    /// Editors save by removing the file and putting a new one in its place; a slow disk or a sync
    /// tool can leave a gap in between, which must not end the watch.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_file_that_comes_back_is_still_watched() {
        let uploads = Arc::new(Mutex::new(0));
        let sink = uploads.clone();
        let w = EditWatcher::new(
            Arc::new(Yes::default()),
            Arc::new(move |_, _, _| *sink.lock().unwrap() += 1),
        );
        let file = w.temp_dir().unwrap().join("notes.txt");
        std::fs::write(&file, "one").unwrap();
        w.watch(file.clone(), "/srv/notes.txt".into(), "SITE".into())
            .unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;

        std::fs::remove_file(&file).unwrap();
        tokio::time::sleep(QUIET + Duration::from_millis(500)).await;
        std::fs::write(&file, "two").unwrap();
        until("the upload", || *uploads.lock().unwrap() == 1).await;
        w.stop_all();
    }

    #[tokio::test]
    async fn stop_all_and_discard_remove_the_folders() {
        let w = EditWatcher::new(Arc::new(Yes::default()), Arc::new(|_, _, _| {}));
        let a = w.temp_dir().unwrap();
        let b = w.temp_dir().unwrap();
        assert_ne!(a, b);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&a).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        std::fs::write(a.join("x"), "x").unwrap();
        w.watch(a.join("x"), "/x".into(), "S".into()).unwrap();
        w.discard(&b);
        assert!(!b.exists());
        w.stop_all();
        assert!(!a.exists());
    }

    /// Two app instances: quitting one removes only its own folders, never the other's open
    /// copies or folders it did not create (Electron's `removeTempDirs` works the same way).
    #[tokio::test]
    async fn stop_all_leaves_other_instances_folders_alone() {
        let first = EditWatcher::new(Arc::new(Yes::default()), Arc::new(|_, _, _| {}));
        let second = EditWatcher::new(Arc::new(Yes::default()), Arc::new(|_, _, _| {}));
        let mine = first.temp_dir().unwrap();
        let theirs = second.temp_dir().unwrap();
        std::fs::write(theirs.join("open.txt"), "x").unwrap();
        second
            .watch(theirs.join("open.txt"), "/open.txt".into(), "S".into())
            .unwrap();
        // A leftover of an instance that was killed: not ours, so it stays too.
        let stale = std::env::temp_dir().join(format!(
            "remotessh-edit-{}",
            &uuid::Uuid::new_v4().simple().to_string()[..12]
        ));
        std::fs::create_dir(&stale).unwrap();

        first.stop_all();
        assert!(!mine.exists());
        assert!(theirs.join("open.txt").exists());
        assert!(stale.exists());
        assert_eq!(second.counts(), (1, 1));

        second.stop_all();
        assert!(!theirs.exists());
        std::fs::remove_dir(&stale).unwrap();
    }
}
