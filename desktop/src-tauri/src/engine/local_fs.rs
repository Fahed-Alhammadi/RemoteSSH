//! Pure local-file-system rules for names that come from a server listing. Nothing here touches
//! the disk except `unique_local_name`, which asks which names are taken. The second half lists,
//! creates, renames, trashes, opens and reveals local files for the local pane.

use crate::engine::session::SessionError;
use crate::types::{FileEntry, LocalListing};
#[cfg(unix)]
use crate::util::permissions;
use crate::util::Platform;
use std::path::{Component, Path, PathBuf};

/// Characters Windows refuses in a file name (path separators included).
const WINDOWS_FORBIDDEN: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// Device names Windows reserves, with or without an extension ("con", "NUL.txt").
const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM1", "COM2", "COM3", "COM4", "COM5",
    "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8",
    "LPT9",
];

/// True when Windows can create a file called `name`.
fn valid_on_windows(name: &str) -> bool {
    if name
        .chars()
        .any(|c| WINDOWS_FORBIDDEN.contains(&c) || c < ' ')
    {
        return false;
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ');
    !WINDOWS_RESERVED
        .iter()
        .any(|r| r.eq_ignore_ascii_case(stem))
}

/// `dir` joined with a file name that came from a server listing, or `None` when the name would leave
/// `dir` ("..", "../x", and on Windows "..\x" or "C:x") or cannot exist on this OS (on Windows `a:b`,
/// `con`, a trailing dot). A hostile server must not make a download write elsewhere; the caller
/// renames or refuses the entry instead.
pub fn local_child(dir: &Path, name: &str, platform: Platform) -> Option<PathBuf> {
    if name.is_empty() || name == "." || name == ".." || name.contains('\0') {
        return None;
    }
    match platform {
        Platform::Unix if name.contains('/') => return None,
        Platform::Windows if !valid_on_windows(name) => return None,
        _ => {}
    }
    Some(dir.join(name))
}

/// File types each OS runs (or installs) when opened with their default handler, instead of showing them.
const WINDOWS_PROGRAMS: &[&str] = &[
    "exe",
    "com",
    "scr",
    "pif",
    "bat",
    "cmd",
    "msi",
    "msp",
    "msc",
    "cpl",
    "hta",
    "js",
    "jse",
    "vbs",
    "vbe",
    "wsf",
    "wsh",
    "ps1",
    "reg",
    "lnk",
    "url",
    "scf",
    "inf",
    "application",
    "appref-ms",
    "jar",
    "appx",
    "msix",
    "settingcontent-ms",
    // Run scripts or connect out when opened: compiled help, remote desktop, search/library connectors,
    // Excel add-ins, and disk images (which mount and hide their contents from Mark-of-the-Web checks).
    "chm",
    "rdp",
    "library-ms",
    "search-ms",
    "searchconnector-ms",
    "xll",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "appinstaller",
    "diagcab",
];

/// Linux, plus the macOS list (a development build on a Mac stays just as careful).
const UNIX_PROGRAMS: &[&str] = &[
    "desktop", "appimage", "run", "jar", "deb", "rpm", "app", "command", "tool", "terminal",
    "workflow", "action", "pkg", "mpkg", "scpt", "fileloc", "inetloc", "webloc",
];

/// True when opening `name` with its default app would run it (View/Edit then only reveals the file).
pub fn opens_as_program(name: &str, platform: Platform) -> bool {
    let Some(dot) = name.rfind('.') else {
        return false;
    };
    let ext = name[dot + 1..].to_lowercase();
    let list = match platform {
        Platform::Windows => WINDOWS_PROGRAMS,
        Platform::Unix => UNIX_PROGRAMS,
    };
    list.contains(&ext.as_str())
}

/// `file` with " (n)" before the extension, for the first n that does not exist yet.
pub fn unique_local_name(file: &Path) -> PathBuf {
    let dir = file.parent().unwrap_or_else(|| Path::new(""));
    let ext = file
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let base = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    (1..)
        .map(|n| dir.join(format!("{base} ({n}){ext}")))
        .find(|c| !c.exists())
        .expect("an unused name")
}

/// A single file name: no path separators, not "." or "..", no control characters.
pub fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| matches!(c, '/' | '\\' | '\u{0}'..='\u{1f}' | '\u{7f}'))
}

type Result<T> = std::result::Result<T, SessionError>;

/// Opens and reveals files in the desktop's own programs. Tests replace it so nothing really opens.
pub trait FileShell {
    fn open(&self, path: &Path) -> Result<()>;
    /// Shows `path` selected in the file manager.
    fn reveal(&self, path: &Path) -> Result<()>;
}

/// The real desktop: the default app (`opener`), and the file manager (`explorer /select,`, Finder,
/// or the FileManager1 D-Bus service with the parent folder as fallback, all inside `opener`).
pub struct SystemShell;

impl FileShell for SystemShell {
    fn open(&self, path: &Path) -> Result<()> {
        opener::open(path).map_err(|e| SessionError::Permanent(e.to_string()))
    }

    fn reveal(&self, path: &Path) -> Result<()> {
        opener::reveal(path).map_err(|e| SessionError::Permanent(e.to_string()))
    }
}

/// `path` made absolute with "." and ".." folded away (no disk access, symlinks are not followed).
fn resolve(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    None | Some(Component::RootDir | Component::Prefix(_))
                ) {
                    out.pop();
                }
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Milliseconds since the epoch, truncated (fractions are dropped); negative before 1970.
fn millis(t: std::time::SystemTime) -> i64 {
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

#[cfg(unix)]
fn mode_string(md: &std::fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    permissions::symbolic(md.mode())
}

#[cfg(not(unix))]
fn mode_string(_: &std::fs::Metadata) -> String {
    String::new()
}

/// Windows: the hidden attribute, and dot files too, as everywhere else (Electron's file pane
/// hides dot names on every platform).
#[cfg(windows)]
fn is_hidden(md: &std::fs::Metadata, name: &str) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    name.starts_with('.') || md.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
}

#[cfg(not(windows))]
fn is_hidden(_md: &std::fs::Metadata, name: &str) -> bool {
    name.starts_with('.')
}

/// One directory entry, or `None` when it vanished or cannot be read (locked system files).
fn entry_for(dir: &Path, name: std::ffi::OsString, show_hidden: bool) -> Option<FileEntry> {
    let full = dir.join(&name);
    // A name that is not valid UTF-8 is stat-ed by its real bytes and shown lossily.
    let name = name.to_string_lossy().into_owned();
    let lst = std::fs::symlink_metadata(&full).ok()?;
    if !show_hidden && is_hidden(&lst, &name) {
        return None;
    }
    let is_link = lst.file_type().is_symlink();
    let st = if is_link {
        std::fs::metadata(&full).unwrap_or_else(|_| lst.clone())
    } else {
        lst.clone()
    };
    Some(FileEntry {
        name,
        is_directory: st.is_dir(),
        is_link,
        size: if st.is_dir() { None } else { Some(st.len()) },
        modified: st.modified().ok().map(millis),
        permissions: mode_string(&lst),
        owner: String::new(),
        group: String::new(),
    })
}

/// The Windows "Computer" view: one entry per drive letter that exists.
#[cfg(windows)]
fn list_drives() -> Vec<FileEntry> {
    (b'A'..=b'Z')
        .map(|c| format!("{}:\\", c as char))
        .filter(|root| Path::new(root).exists())
        .map(|name| FileEntry {
            name,
            is_directory: true,
            is_link: false,
            size: None,
            modified: None,
            permissions: String::new(),
            owner: String::new(),
            group: String::new(),
        })
        .collect()
}

/// Lists a local folder. On Windows the empty path is the list of drives (no parent).
pub fn list_local(path: &Path, show_hidden: bool) -> Result<LocalListing> {
    #[cfg(windows)]
    if path.as_os_str().is_empty() {
        return Ok(LocalListing {
            path: String::new(),
            parent: None,
            entries: list_drives(),
        });
    }
    let resolved = resolve(path);
    let mut entries = Vec::new();
    for item in std::fs::read_dir(&resolved)? {
        let Ok(item) = item else { continue };
        if let Some(e) = entry_for(&resolved, item.file_name(), show_hidden) {
            entries.push(e);
        }
    }
    let parent = match resolved.parent() {
        Some(p) => Some(p.to_string_lossy().into_owned()),
        None if cfg!(windows) => Some(String::new()),
        None => None,
    };
    Ok(LocalListing {
        path: resolved.to_string_lossy().into_owned(),
        parent,
        entries,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalStat {
    pub size: u64,
    pub modified: i64,
    pub is_dir: bool,
}

pub fn local_stat(path: &Path) -> Option<LocalStat> {
    let md = std::fs::metadata(path).ok()?;
    Some(LocalStat {
        size: md.len(),
        modified: md.modified().ok().map(millis).unwrap_or(0),
        is_dir: md.is_dir(),
    })
}

fn plain_child(dir: &Path, name: &str) -> Result<PathBuf> {
    if !is_plain_name(name) {
        return Err(SessionError::Permanent(format!(
            "\"{name}\" is not a valid file name."
        )));
    }
    Ok(dir.join(name))
}

pub fn local_mkdir(dir: &Path, name: &str) -> Result<()> {
    Ok(std::fs::create_dir(plain_child(dir, name)?)?)
}

/// Renames inside `dir`. An existing target is never replaced.
pub fn local_rename(dir: &Path, from: &str, to: &str) -> Result<()> {
    let (from, to) = (plain_child(dir, from)?, plain_child(dir, to)?);
    if std::fs::symlink_metadata(&to).is_ok() {
        return Err(SessionError::Permanent(format!(
            "\"{}\" already exists.",
            to.file_name().unwrap_or_default().to_string_lossy()
        )));
    }
    Ok(std::fs::rename(from, to)?)
}

/// Moves the named items to the Trash or Recycle Bin.
pub fn local_trash(dir: &Path, names: &[String]) -> Result<()> {
    for n in names {
        trash::delete(plain_child(dir, n)?).map_err(|e| SessionError::Permanent(e.to_string()))?;
    }
    Ok(())
}

/// Opens each item with its default app. A program or script (see `opens_as_program`) is shown in
/// its folder instead, so "open" can never run it.
pub fn local_open(
    dir: &Path,
    names: &[String],
    shell: &dyn FileShell,
    platform: Platform,
) -> Result<()> {
    for n in names {
        let p = plain_child(dir, n)?;
        if opens_as_program(n, platform) {
            shell.reveal(&p)?;
        } else {
            shell.open(&p)?;
        }
    }
    Ok(())
}

/// Shows the first named item selected in the file manager, or `dir` itself when none is named.
pub fn local_reveal(dir: &Path, names: &[String], shell: &dyn FileShell) -> Result<()> {
    match names.first() {
        Some(n) => shell.reveal(&plain_child(dir, n)?),
        None => shell.open(dir),
    }
}

/// The `Zone.Identifier` stream text for a file downloaded from `source_url` (Internet zone).
pub fn zone_identifier(source_url: &str) -> String {
    let url: String = source_url
        .chars()
        .filter(|c| *c != '\r' && *c != '\n')
        .collect();
    format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={url}\r\n")
}

/// The `com.apple.quarantine` value for a file downloaded at `now_secs` (Unix time): flags 0081
/// (quarantined, from another app), the time in hex, and the agent name Gatekeeper shows.
pub fn quarantine_value(now_secs: u64) -> String {
    format!("0081;{now_secs:08x};RemoteSSH;")
}

/// Tags a downloaded file as coming from the Internet. Windows: Mark-of-the-Web, so SmartScreen
/// and Office Protected View treat it that way. macOS: the quarantine attribute, so Gatekeeper
/// checks a downloaded app or script before it opens. No-op on Linux. Best effort: a file system
/// without alternate data streams or extended attributes (FAT32, some network shares) is skipped.
pub fn mark_from_internet(file: &Path, source_url: &str) {
    #[cfg(windows)]
    {
        let mut stream = file.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, zone_identifier(source_url));
    }
    #[cfg(target_os = "macos")]
    {
        let _ = source_url;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let _ = xattr::set(
            file,
            "com.apple.quarantine",
            quarantine_value(now).as_bytes(),
        );
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let _ = (file, source_url);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::Platform;
    use std::path::{Path, PathBuf};

    fn unix(name: &str) -> Option<PathBuf> {
        local_child(Path::new("/dl"), name, Platform::Unix)
    }
    fn windows(name: &str) -> Option<PathBuf> {
        local_child(Path::new("/dl"), name, Platform::Windows)
    }

    #[test]
    fn keeps_names_inside_the_target_folder() {
        assert_eq!(unix("a.txt"), Some(PathBuf::from("/dl/a.txt")));
        // a valid POSIX name
        assert_eq!(unix("a\\b"), Some(PathBuf::from("/dl/a\\b")));
        for bad in ["", ".", "..", "../x", "a/../../x", "/etc/passwd", "x\0y"] {
            assert_eq!(unix(bad), None, "{bad:?}");
        }
        for bad in [
            "..\\x", "a\\b", "C:x", "C:\\x", "", ".", "..", "x\0y", "a/b",
        ] {
            assert_eq!(windows(bad), None, "{bad:?}");
        }
        assert_eq!(windows("a.txt"), Some(PathBuf::from("/dl/a.txt")));
    }

    #[test]
    fn refuses_names_windows_cannot_create() {
        for bad in [
            "a:b",
            "con",
            "CON",
            "con.txt",
            "NUL.tar.gz",
            "com1",
            "LPT9.log",
            "x.",
            "x ",
            "a<b",
            "a>b",
            "a\"b",
            "a|b",
            "a?b",
            "a*b",
            "a\x01b",
            "CONIN$",
        ] {
            assert_eq!(windows(bad), None, "{bad:?}");
        }
        // fine on Windows
        for ok in [
            "console",
            "com10",
            "a b",
            ".hidden",
            "x.y",
            "\u{e9}t\u{e9}",
            "lpt",
        ] {
            assert!(windows(ok).is_some(), "{ok:?}");
        }
        // the same names are fine on Unix
        for ok in ["a:b", "con", "x.", "a<b"] {
            assert!(unix(ok).is_some(), "{ok:?}");
        }
    }

    #[test]
    fn knows_which_files_would_run_instead_of_opening_in_an_editor() {
        assert!(opens_as_program("deploy.BAT", Platform::Windows));
        assert!(opens_as_program("app.js", Platform::Windows));
        assert!(!opens_as_program("app.js", Platform::Unix));
        assert!(opens_as_program("x.desktop", Platform::Unix));
        assert!(opens_as_program("x.AppImage", Platform::Unix));
        assert!(opens_as_program("run.command", Platform::Unix));
        assert!(!opens_as_program("index.html", Platform::Windows));
        assert!(!opens_as_program("noext", Platform::Windows));
        assert!(!opens_as_program("exe", Platform::Windows));
    }

    #[test]
    fn finds_a_free_local_name() {
        let dir = std::env::temp_dir().join(format!("remotessh-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "").unwrap();
        std::fs::write(dir.join("a (1).txt"), "").unwrap();
        assert_eq!(
            unique_local_name(&dir.join("a.txt")).file_name().unwrap(),
            "a (2).txt"
        );
        assert_eq!(
            unique_local_name(&dir.join("new.txt")).file_name().unwrap(),
            "new (1).txt"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn accepts_only_plain_names_as_rename_answers() {
        assert!(is_plain_name("report.txt"));
        for bad in ["", ".", "..", "../x", "a/b", "a\\b", "a\nb", "a\x7f"] {
            assert!(!is_plain_name(bad), "{bad:?}");
        }
    }

    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        calls: RefCell<Vec<String>>,
    }
    impl FileShell for Fake {
        fn open(&self, p: &Path) -> Result<()> {
            self.calls.borrow_mut().push(call("open", p));
            Ok(())
        }
        fn reveal(&self, p: &Path) -> Result<()> {
            self.calls.borrow_mut().push(call("reveal", p));
            Ok(())
        }
    }

    /// "open <path>" with the platform's own separator ("/d/a" here is "/d\\a" on Windows).
    fn call(verb: &str, p: &Path) -> String {
        format!("{verb} {}", p.display())
    }

    fn names(l: &LocalListing) -> Vec<String> {
        let mut n: Vec<_> = l.entries.iter().map(|e| e.name.clone()).collect();
        n.sort();
        n
    }

    #[test]
    fn lists_files_folders_and_hides_dot_files() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("a.txt"), b"hello").unwrap();
        std::fs::create_dir(t.path().join("sub")).unwrap();
        std::fs::write(t.path().join(".hidden"), b"").unwrap();
        let shown = list_local(t.path(), true).unwrap();
        assert_eq!(names(&shown), [".hidden", "a.txt", "sub"]);
        let hidden = list_local(t.path(), false).unwrap();
        assert_eq!(names(&hidden), ["a.txt", "sub"]);
        let file = hidden.entries.iter().find(|e| e.name == "a.txt").unwrap();
        assert_eq!((file.is_directory, file.size), (false, Some(5)));
        assert!(file.modified.unwrap() > 0);
        let dir = hidden.entries.iter().find(|e| e.name == "sub").unwrap();
        assert_eq!((dir.is_directory, dir.size), (true, None));
        assert!(hidden.parent.is_some());
        assert!(list_local(&t.path().join("nope"), true)
            .unwrap_err()
            .is_permanent());
    }

    #[cfg(unix)]
    #[test]
    fn lists_permissions_links_and_lossy_names() {
        use std::os::unix::ffi::OsStrExt;
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("f");
        std::fs::write(&f, b"x").unwrap();
        std::fs::set_permissions(&f, std::os::unix::fs::PermissionsExt::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&f, t.path().join("link")).unwrap();
        std::os::unix::fs::symlink(t.path().join("gone"), t.path().join("broken")).unwrap();
        // macOS refuses names that are not UTF-8; Linux allows them.
        let bad = std::ffi::OsStr::from_bytes(b"bad\xff.txt");
        let has_bad = std::fs::write(t.path().join(bad), b"").is_ok();
        let l = list_local(t.path(), true).unwrap();
        let get = |n: &str| l.entries.iter().find(|e| e.name == n).unwrap();
        assert_eq!(get("f").permissions, "-rw-r-----");
        assert!(get("link").is_link && !get("link").is_directory);
        assert_eq!(get("link").size, Some(1));
        assert!(get("broken").is_link);
        assert_eq!(
            l.entries.iter().any(|e| e.name == "bad\u{fffd}.txt"),
            has_bad
        );
    }

    #[test]
    fn modified_truncates_to_whole_milliseconds() {
        let t = std::time::UNIX_EPOCH + std::time::Duration::new(1, 999_999_999);
        assert_eq!(millis(t), 1999);
        let before = std::time::UNIX_EPOCH - std::time::Duration::from_millis(1500);
        assert_eq!(millis(before), -1500);
    }

    #[test]
    fn resolves_dots_and_stops_at_the_root() {
        // Absolute already on Unix; on Windows "/a" is on the current drive ("D:\\a").
        let abs = |p: &str| std::path::absolute(p).unwrap();
        assert_eq!(resolve(Path::new("/a/b/../c/./d")), abs("/a/c/d"));
        assert_eq!(resolve(Path::new("/a/b/..")), abs("/a"));
        #[cfg(windows)]
        assert_eq!(resolve(Path::new("C:\\..\\..")), Path::new("C:\\"));
        #[cfg(unix)]
        {
            assert_eq!(resolve(Path::new("/../..")), Path::new("/"));
            let l = list_local(Path::new("/"), true).unwrap();
            assert_eq!(l.path, "/");
            assert_eq!(l.parent, None);
        }
    }

    #[test]
    fn lists_twenty_thousand_files_quickly() {
        let t = tempfile::tempdir().unwrap();
        for i in 0..20_000 {
            std::fs::write(t.path().join(format!("f{i:05}.txt")), b"").unwrap();
        }
        let start = std::time::Instant::now();
        let l = list_local(t.path(), false).unwrap();
        let took = start.elapsed();
        assert_eq!(l.entries.len(), 20_000);
        // A shared CI runner (Windows: NTFS + Defender) takes about 1 s; 3 s still catches anything quadratic.
        assert!(took < std::time::Duration::from_secs(3), "{took:?}");
    }

    #[test]
    fn mkdir_and_rename_refuse_bad_names_and_existing_targets() {
        let t = tempfile::tempdir().unwrap();
        local_mkdir(t.path(), "d").unwrap();
        assert!(local_mkdir(t.path(), "d").unwrap_err().is_permanent());
        assert!(local_mkdir(t.path(), "../x").unwrap_err().is_permanent());
        std::fs::write(t.path().join("a"), b"A").unwrap();
        std::fs::write(t.path().join("b"), b"B").unwrap();
        let err = local_rename(t.path(), "a", "b").unwrap_err();
        assert!(matches!(err, SessionError::Permanent(_)), "{err:?}");
        assert_eq!(std::fs::read(t.path().join("b")).unwrap(), b"B");
        assert!(local_rename(t.path(), "a", "../c").is_err());
        local_rename(t.path(), "a", "c").unwrap();
        assert!(t.path().join("c").exists() && !t.path().join("a").exists());
        assert!(local_rename(t.path(), "missing", "z")
            .unwrap_err()
            .is_permanent());
    }

    #[test]
    fn stat_reports_size_and_kind() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("a"), b"abc").unwrap();
        let s = local_stat(&t.path().join("a")).unwrap();
        assert_eq!((s.size, s.is_dir), (3, false));
        assert!(s.modified > 0);
        assert!(local_stat(t.path()).unwrap().is_dir);
        assert_eq!(local_stat(&t.path().join("nope")), None);
    }

    #[test]
    fn open_reveals_programs_instead_of_running_them() {
        let fake = Fake::default();
        let dir = Path::new("/d");
        let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        local_open(
            dir,
            &n(&["a.txt", "run.EXE", "x.sh.desktop"]),
            &fake,
            Platform::Windows,
        )
        .unwrap();
        assert_eq!(
            *fake.calls.borrow(),
            [
                call("open", &dir.join("a.txt")),
                call("reveal", &dir.join("run.EXE")),
                call("open", &dir.join("x.sh.desktop"))
            ]
        );
        fake.calls.borrow_mut().clear();
        local_open(dir, &n(&["x.desktop", "b.pdf"]), &fake, Platform::Unix).unwrap();
        assert_eq!(
            *fake.calls.borrow(),
            [
                call("reveal", &dir.join("x.desktop")),
                call("open", &dir.join("b.pdf"))
            ]
        );
        fake.calls.borrow_mut().clear();
        assert!(local_open(dir, &n(&["../etc"]), &fake, Platform::Unix).is_err());
        assert!(fake.calls.borrow().is_empty());
    }

    #[test]
    fn reveal_selects_the_first_item_or_opens_the_folder() {
        let fake = Fake::default();
        let dir = Path::new("/d");
        local_reveal(dir, &["a".into(), "b".into()], &fake).unwrap();
        local_reveal(dir, &[], &fake).unwrap();
        assert_eq!(
            *fake.calls.borrow(),
            [call("reveal", &dir.join("a")), call("open", dir)]
        );
    }

    // Moves a file into the real Trash, so it stays out of normal runs on a developer machine.
    // Run with `cargo test -- --ignored` where a trash exists (CI Windows, desktop Linux).
    #[test]
    #[ignore = "puts a temp file into the user's real Trash"]
    fn trash_moves_files_out_of_the_folder() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("gone.txt"), b"x").unwrap();
        match local_trash(t.path(), &["gone.txt".into()]) {
            Ok(()) => assert!(!t.path().join("gone.txt").exists()),
            Err(e) => eprintln!("no trash available, skipped: {e}"),
        }
    }

    #[test]
    fn trash_refuses_names_outside_the_folder() {
        let t = tempfile::tempdir().unwrap();
        assert!(local_trash(t.path(), &["../x".into()]).is_err());
    }

    #[test]
    fn zone_identifier_text_is_exact_and_single_line() {
        assert_eq!(
            zone_identifier("sftp://h/p\r\nZoneId=0"),
            "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=sftp://h/pZoneId=0\r\n"
        );
    }

    #[test]
    fn quarantine_value_has_flags_time_and_agent() {
        assert_eq!(quarantine_value(0x5f5e100), "0081;05f5e100;RemoteSSH;");
    }

    #[test]
    fn mark_from_internet_tags_the_file() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("a");
        std::fs::write(&f, b"x").unwrap();
        mark_from_internet(&f, "sftp://h/a");
        #[cfg(target_os = "macos")]
        {
            let v = xattr::get(&f, "com.apple.quarantine").unwrap().unwrap();
            assert!(String::from_utf8(v).unwrap().starts_with("0081;"));
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 1);
        #[cfg(windows)]
        assert_eq!(
            std::fs::read_to_string(format!("{}:Zone.Identifier", f.display())).unwrap(),
            "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=sftp://h/a\r\n"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_lists_drives_and_the_hidden_attribute() {
        let drives = list_local(Path::new(""), false).unwrap();
        assert_eq!(drives.path, "");
        assert_eq!(drives.parent, None);
        assert!(drives.entries.iter().any(|e| e.name == "C:\\"));
        let t = tempfile::tempdir().unwrap();
        let h = t.path().join("h.txt");
        std::fs::write(&h, b"").unwrap();
        std::fs::write(t.path().join("v.txt"), b"").unwrap();
        assert!(std::process::Command::new("attrib")
            .arg("+h")
            .arg(&h)
            .status()
            .unwrap()
            .success());
        assert_eq!(names(&list_local(t.path(), false).unwrap()), ["v.txt"]);
        assert_eq!(names(&list_local(t.path(), true).unwrap()).len(), 2);
        let root = list_local(Path::new("C:\\"), true).unwrap();
        assert_eq!(root.parent, Some(String::new()));
    }
}
