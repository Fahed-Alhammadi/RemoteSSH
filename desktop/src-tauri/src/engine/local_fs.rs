//! Pure local-file-system rules for names that come from a server listing. Nothing here touches
//! the disk except `unique_local_name`, which asks which names are taken.

use crate::util::Platform;
use std::path::{Path, PathBuf};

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
}
