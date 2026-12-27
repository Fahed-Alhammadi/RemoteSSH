//! The restart that finishes an update on macOS.
//!
//! Tauri's own `restart()` runs `open -n` and only then exits: a second copy starts while the old
//! one still runs, and the Dock gives it an icon of its own beside the one kept in the Dock. Here a
//! small shell waits until this process has ended, then opens the bundle; the app itself only quits.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// `$1` is the process to wait for (30 s at most; quitting takes about 2), the rest is the command.
/// It is tried up to ten times: macOS may need a moment to notice that the old copy is gone.
const WAIT_THEN_RUN: &str = r#"id=$1; shift
n=0; while kill -0 "$id" 2>/dev/null && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done
n=0; until "$@"; do n=$((n+1)); [ $n -ge 10 ] && exit 1; sleep 0.5; done"#;

/// Opens this app's bundle once this process has ended; the caller then quits. `Ok(false)` when
/// the app does not run from a bundle: nothing will be opened.
pub fn open_after_exit() -> std::io::Result<bool> {
    let program = std::env::current_exe()?;
    let Some(bundle) = bundle_of(&program) else {
        return Ok(false);
    };
    let mut open = Command::new("/usr/bin/open");
    open.arg(bundle);
    start_after(std::process::id(), &open).map(|()| true)
}

/// The `.app` a program runs from; none for a bare binary (development run).
fn bundle_of(program: &Path) -> Option<&Path> {
    let macos = program.parent()?;
    let bundle = macos.parent()?.parent()?;
    (macos.ends_with("Contents/MacOS") && bundle.extension().is_some_and(|e| e == "app"))
        .then_some(bundle)
}

/// Runs `command` once process `id` has ended. Returns at once: the shell that waits has its own
/// process group and outlives this process.
fn start_after(id: u32, command: &Command) -> std::io::Result<()> {
    Command::new("/bin/sh")
        .args(["-c", WAIT_THEN_RUN, "sh", &id.to_string()])
        .arg(command.get_program())
        .args(command.get_args())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn within(limit: Duration, done: impl Fn() -> bool) -> bool {
        let end = Instant::now() + limit;
        while !done() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        done()
    }

    #[test]
    fn the_new_copy_starts_only_after_the_old_process_has_ended() {
        let dir = tempfile::tempdir().unwrap();
        // Spaces and quotes: the path is handed over as an argument, never as script text.
        let started = dir.path().join("it's \"started\" $(now)");
        let mut old = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let mut new = Command::new("/usr/bin/touch");
        new.arg(&started);
        start_after(old.id(), &new).unwrap();
        std::thread::sleep(Duration::from_millis(800));
        let early = started.exists();
        old.kill().unwrap();
        old.wait().unwrap();
        assert!(!early, "started while the old process was still running");
        assert!(within(Duration::from_secs(10), || started.exists()));
    }

    #[test]
    fn a_start_that_fails_is_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let tries = dir.path().join("tries");
        let mut old = Command::new("/usr/bin/true").spawn().unwrap();
        let id = old.id();
        old.wait().unwrap();
        // Fails the first time, works the second.
        let mut new = Command::new("/bin/sh");
        new.args(["-c", r#"echo x >> "$0"; [ $(wc -l < "$0") -ge 2 ]"#])
            .arg(&tries);
        start_after(id, &new).unwrap();
        let count = || std::fs::read_to_string(&tries).map_or(0, |t| t.lines().count());
        assert!(within(Duration::from_secs(10), || count() == 2));
        // Once it has worked it is not started again.
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(count(), 2);
    }

    #[test]
    fn only_a_program_inside_an_app_bundle_has_one() {
        let of = |p: &'static str| bundle_of(Path::new(p)).and_then(Path::to_str);
        assert_eq!(
            of("/Applications/My Tools/RemoteSSH.app/Contents/MacOS/remotessh"),
            Some("/Applications/My Tools/RemoteSSH.app")
        );
        assert_eq!(of("/src/target/debug/remotessh"), None);
        assert_eq!(of("/src/Contents/MacOS/remotessh"), None);
        assert_eq!(of("/src/RemoteSSH.app/remotessh"), None);
        assert_eq!(of(""), None);
    }
}
