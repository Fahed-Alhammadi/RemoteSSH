//! Site lists (`.remotessh`) opened from the desktop: a double click starts the app with the file, hands it
//! to the running one, or (macOS) sends it as an event. The files wait here until the window asks for them,
//! because it may not be loaded yet or may be showing a dialog. Nothing is imported without the user's yes.

use crate::controller::events;
use crate::store::archive::ARCHIVE_EXTENSION;
use crate::window;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter, Manager, Url};

/// More are not taken: nobody answers a hundred questions.
const MAX_WAITING: usize = 20;
/// An update's restart passes the old arguments on; the note about them is valid this long.
const NOTE_AGE: Duration = Duration::from_secs(10 * 60);
const NOTE: &str = "opened-before-restart.json";

#[derive(Default)]
pub struct Opened(Mutex<VecDeque<PathBuf>>);

impl Opened {
    /// Adds files that are not waiting already; `true` if there is something new.
    fn add(&self, files: Vec<PathBuf>) -> bool {
        let mut waiting = self.0.lock().unwrap();
        let before = waiting.len();
        for file in files {
            if waiting.len() < MAX_WAITING && !waiting.contains(&file) {
                waiting.push_back(file);
            }
        }
        waiting.len() > before
    }

    pub fn first(&self) -> Option<PathBuf> {
        self.0.lock().unwrap().front().cloned()
    }

    pub fn take(&self) -> Option<PathBuf> {
        self.0.lock().unwrap().pop_front()
    }
}

/// The site lists among a launch's arguments: paths (relative to `cwd`) or `file:` URLs of existing files.
fn site_lists<S: AsRef<str>>(args: impl IntoIterator<Item = S>, cwd: &Path) -> Vec<PathBuf> {
    args.into_iter()
        .filter_map(|arg| {
            let arg = arg.as_ref();
            let path = match Url::parse(arg) {
                Ok(url) if url.scheme() == "file" => url.to_file_path().ok()?,
                _ => cwd.join(arg),
            };
            is_site_list(&path).then_some(path)
        })
        .collect()
}

fn is_site_list(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ARCHIVE_EXTENSION))
        && path.is_file()
}

/// Files of this launch, without those the version before an update was started with.
pub fn from_launch(app: &AppHandle, data_dir: &Path) {
    let files = site_lists(launch_args(), &std::env::current_dir().unwrap_or_default());
    add(app, without_old(files, &data_dir.join(NOTE)));
}

/// Files a second launch was started with.
pub fn from_second_launch(app: &AppHandle, args: Vec<String>, cwd: &str) {
    add(app, site_lists(args.into_iter().skip(1), Path::new(cwd)));
}

/// Files macOS sends to the app.
#[cfg(target_os = "macos")]
pub fn from_urls(app: &AppHandle, urls: Vec<Url>) {
    let files = urls
        .iter()
        .filter_map(|u| u.to_file_path().ok())
        .filter(|p| is_site_list(p))
        .collect();
    add(app, files);
}

/// Called before a restart that passes this launch's arguments on (Windows, Linux).
pub fn note_restart(app: &AppHandle) {
    let files = site_lists(launch_args(), &std::env::current_dir().unwrap_or_default());
    if let (false, Ok(dir)) = (files.is_empty(), app.path().app_data_dir()) {
        let _ = std::fs::write(
            dir.join(NOTE),
            serde_json::to_vec(&files).unwrap_or_default(),
        );
    }
}

fn add(app: &AppHandle, files: Vec<PathBuf>) {
    if app.state::<Opened>().add(files) {
        // Before the window is loaded nobody hears this; it asks by itself once it is.
        let _ = app.emit_to(window::MAIN, events::OPENED, ());
    }
}

/// Lossy: an argument that is not Unicode cannot name a file here, it is simply not found.
fn launch_args() -> Vec<String> {
    std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

/// Reads the note once and removes it.
fn without_old(files: Vec<PathBuf>, note: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read(note) else {
        return files;
    };
    let fresh = std::fs::metadata(note)
        .and_then(|m| m.modified())
        .is_ok_and(|at| {
            SystemTime::now()
                .duration_since(at)
                .is_ok_and(|age| age < NOTE_AGE)
        });
    let _ = std::fs::remove_file(note);
    let old: Vec<PathBuf> = serde_json::from_slice(&text).unwrap_or_default();
    files
        .into_iter()
        .filter(|f| !(fresh && old.contains(f)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_site_lists_among_the_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (
            dir.path().join("my sites.remotessh"),
            dir.path().join("B.REMOTESSH"),
        );
        for f in [&a, &b, &dir.path().join("c.txt")] {
            std::fs::write(f, "{}").unwrap();
        }
        std::fs::create_dir(dir.path().join("folder.remotessh")).unwrap();
        let url = Url::from_file_path(&a).unwrap();
        let absolute = b.to_string_lossy().into_owned();
        let found = site_lists(
            [
                "my sites.remotessh",
                url.as_str(),
                &absolute,
                "c.txt",
                "missing.remotessh",
                "folder.remotessh",
                "--flag",
                "https://example.com/x.remotessh",
                "",
            ],
            dir.path(),
        );
        assert_eq!(found, [a.clone(), a, b]);
    }

    #[test]
    fn a_waiting_file_is_kept_once_and_in_order() {
        let o = Opened::default();
        assert!(o.add(vec!["/a".into(), "/b".into(), "/a".into()]));
        assert!(!o.add(vec!["/b".into()]), "already waiting");
        assert!(!o.add(vec![]));
        assert_eq!(o.first(), Some("/a".into()));
        assert_eq!(o.take(), Some("/a".into()));
        assert!(o.add(vec!["/a".into()]), "opened again after its answer");
        assert_eq!(
            (o.take(), o.take(), o.take()),
            (Some("/b".into()), Some("/a".into()), None)
        );
        o.add((0..100).map(|i| format!("/{i}").into()).collect());
        assert_eq!(o.0.lock().unwrap().len(), MAX_WAITING);
    }

    #[test]
    fn the_restart_after_an_update_does_not_open_the_same_file_again() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join(NOTE);
        let files = || vec![PathBuf::from("/a.remotessh"), PathBuf::from("/b.remotessh")];
        assert_eq!(without_old(files(), &note), files(), "no note");
        std::fs::write(&note, r#"["/a.remotessh"]"#).unwrap();
        assert_eq!(without_old(files(), &note), [PathBuf::from("/b.remotessh")]);
        assert!(!note.exists());
        assert_eq!(without_old(files(), &note), files(), "only once");
        // An old note (the restart never came) and a broken one do not hide a file.
        std::fs::write(&note, r#"["/a.remotessh"]"#).unwrap();
        let old = SystemTime::now() - NOTE_AGE - Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&note)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert_eq!(without_old(files(), &note), files());
        std::fs::write(&note, "x").unwrap();
        assert_eq!(without_old(files(), &note), files());
    }
}
