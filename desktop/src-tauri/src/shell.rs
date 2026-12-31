//! Opens files and links in the desktop's own programs.
//!
//! An AppImage starts with paths into itself (its libraries, GTK's modules). A program that gets them loads the
//! wrong libraries and may not start, so there it is started without them.

use std::ffi::OsStr;

pub fn open(target: &OsStr) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if let Some(result) = linux::open(target) {
        return result;
    }
    opener::open(target).map_err(|e| e.to_string())
}

pub fn open_browser(url: &str) {
    #[cfg(target_os = "linux")]
    if linux::open(OsStr::new(url)).is_some() {
        return;
    }
    let _ = opener::open_browser(url);
}

#[cfg(target_os = "linux")]
pub use linux::register_appimage;

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::{OsStr, OsString};
    use std::path::Path;
    use std::process::{Command, Stdio};

    const MIME: &str = include_str!("../linux/remotessh-mime.xml");

    /// `None` outside an AppImage: `opener` does it.
    pub fn open(target: &OsStr) -> Option<Result<(), String>> {
        std::env::var_os("APPDIR")?;
        Some(
            command("xdg-open")
                .arg(target)
                .spawn()
                .map(|mut child| {
                    // It may run as long as the program it starts; waiting for it leaves no zombie.
                    std::thread::spawn(move || child.wait());
                })
                .map_err(|e| format!("Could not start xdg-open: {e}")),
        )
    }

    /// A program of the system, without the AppImage's own paths in its environment.
    fn command(program: &str) -> Command {
        let mut command = Command::new(program);
        for (name, value) in outside(std::env::vars_os().collect()) {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    /// What to change for a program outside the AppImage: each variable with a path into it, and its value
    /// without those (`None`: not set at all).
    fn outside(vars: Vec<(OsString, OsString)>) -> Vec<(OsString, Option<OsString>)> {
        // Set by the AppImage without a path in them.
        const OWN: [&str; 6] = [
            "APPDIR",
            "APPIMAGE",
            "ARGV0",
            "OWD",
            "GTK_THEME",
            "PYTHONDONTWRITEBYTECODE",
        ];
        let Some(appdir) = vars.iter().find(|(k, _)| k == "APPDIR").map(|(_, v)| v) else {
            return vec![];
        };
        // After an update the variables also name the folder of the AppImage that started this one.
        let inside = |path: &Path| {
            path.starts_with(appdir)
                || path.components().any(|c| {
                    let name = c.as_os_str().to_string_lossy();
                    name.starts_with(".mount_") || name.starts_with("appimage_extracted_")
                })
        };
        vars.iter()
            .filter_map(|(name, value)| {
                if OWN.iter().any(|own| name == own) {
                    return Some((name.clone(), None));
                }
                let paths: Vec<_> = std::env::split_paths(value).collect();
                if !paths.iter().any(|p| inside(p)) {
                    return None;
                }
                let rest = paths
                    .into_iter()
                    .filter(|p| !inside(p) && !p.as_os_str().is_empty());
                let rest = std::env::join_paths(rest).ok().filter(|r| !r.is_empty());
                Some((name.clone(), rest))
            })
            .collect()
    }

    /// An AppImage is not installed, so nothing tells the desktop that it opens `.remotessh` files: it does so
    /// itself, for this user, at each start (it may have been moved). Two small files in the user's data folder;
    /// the entry is not shown in the menus. Not next to an installed `.deb`, which has its own.
    pub fn register_appimage(data: &Path, identifier: &str) {
        let Some(appimage) = std::env::var_os("APPIMAGE") else {
            return;
        };
        if Path::new("/usr/share/mime/packages/remotessh.xml").exists() {
            return;
        }
        let Some(entry) = appimage.to_str().and_then(desktop_entry) else {
            return;
        };
        let changed = [
            (format!("mime/packages/{identifier}.xml"), MIME),
            (format!("applications/{identifier}.desktop"), entry.as_str()),
        ]
        .map(|(file, text)| write_if_changed(&data.join(file), text));
        if changed.contains(&true) {
            // Missing tools are no fault: the desktop then finds the files at its next login.
            for (tool, folder) in [
                ("update-mime-database", "mime"),
                ("update-desktop-database", "applications"),
            ] {
                let _ = command(tool).arg(data.join(folder)).status();
            }
        }
    }

    fn write_if_changed(file: &Path, text: &str) -> bool {
        if std::fs::read(file).is_ok_and(|old| old == text.as_bytes()) {
            return false;
        }
        file.parent()
            .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
            && std::fs::write(file, text).is_ok()
    }

    /// `None` for a path a desktop entry cannot hold.
    fn desktop_entry(appimage: &str) -> Option<String> {
        if appimage.chars().any(char::is_control) {
            return None;
        }
        // Quoted as the desktop entry specification says: first for the command line, then for the file.
        let mut exec = String::new();
        for c in appimage.chars() {
            match c {
                '"' | '`' | '$' => exec.extend(['\\', '\\', c]),
                '\\' => exec.push_str(r"\\\\"),
                '%' => exec.push_str("%%"),
                _ => exec.push(c),
            }
        }
        Some(format!(
            "[Desktop Entry]\nType=Application\nName=RemoteSSH\nComment=SFTP, FTP and FTPS file transfer client\nExec=\"{exec}\" %F\nTerminal=false\nNoDisplay=true\nMimeType=application/x-remotessh;\n"
        ))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn changes(vars: &[(&str, &str)]) -> Vec<(String, Option<String>)> {
            outside(vars.iter().map(|(k, v)| (k.into(), v.into())).collect())
                .into_iter()
                .map(|(k, v)| {
                    (
                        k.into_string().unwrap(),
                        v.map(|v| v.into_string().unwrap()),
                    )
                })
                .collect()
        }

        #[test]
        fn opened_programs_do_not_get_the_appimages_paths() {
            assert!(changes(&[("PATH", "/usr/bin"), ("LD_LIBRARY_PATH", "/opt/lib")]).is_empty());
            let some = |s: &str| Some(s.to_owned());
            assert_eq!(
                changes(&[
                    ("APPDIR", "/tmp/.mount_Remote1"),
                    ("APPIMAGE", "/home/alex/RemoteSSH.AppImage"),
                    ("LD_LIBRARY_PATH", "/tmp/.mount_Remote1/usr/lib:/opt/lib"),
                    ("GTK_PATH", "/tmp/.mount_Remote1/usr/lib/gtk-3.0"),
                    ("XDG_DATA_DIRS", "/tmp/.mount_Old2/usr/share:/usr/share"),
                    ("HOME", "/home/alex"),
                    ("DISPLAY", ":0"),
                ]),
                [
                    ("APPDIR".to_owned(), None),
                    ("APPIMAGE".to_owned(), None),
                    ("LD_LIBRARY_PATH".to_owned(), some("/opt/lib")),
                    ("GTK_PATH".to_owned(), None),
                    ("XDG_DATA_DIRS".to_owned(), some("/usr/share")),
                ]
            );
        }

        #[test]
        fn the_desktop_entry_names_the_appimage_safely() {
            let entry = desktop_entry("/home/alex/My Apps/RemoteSSH.AppImage").unwrap();
            assert!(entry.contains("\nExec=\"/home/alex/My Apps/RemoteSSH.AppImage\" %F\n"));
            assert!(entry.contains("\nMimeType=application/x-remotessh;\n"));
            let odd = desktop_entry(r#"/a$b"c`d\e%f"#).unwrap();
            assert!(odd.contains(r#"Exec="/a\\$b\\"c\\`d\\\\e%%f" %F"#), "{odd}");
            assert!(desktop_entry("/a\nExec=evil").is_none());
        }

        #[test]
        fn a_file_is_written_only_when_it_changes() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("a/b.desktop");
            assert!(write_if_changed(&file, "x"));
            assert!(!write_if_changed(&file, "x"));
            assert!(write_if_changed(&file, "y"));
        }
    }
}
