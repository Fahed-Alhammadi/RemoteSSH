//! JSON files in the data folder: tolerant reads, atomic private writes.

use serde::{de::DeserializeOwned, Serialize};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// The parsed file, or `fallback` when it is missing or not valid for `T`.
pub fn read<T: DeserializeOwned>(file: &Path, fallback: T) -> T {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(fallback)
}

/// Atomic write (temp file + rename), indented, readable only by the current user.
pub fn write(file: &Path, value: &impl Serialize) -> io::Result<()> {
    write_bytes(
        file,
        &serde_json::to_vec_pretty(value).map_err(io::Error::other)?,
    )
}

/// Like `write`, without indentation (for large, frequently saved files).
pub fn write_compact(file: &Path, value: &impl Serialize) -> io::Result<()> {
    write_bytes(file, &serde_json::to_vec(value).map_err(io::Error::other)?)
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn write_bytes(file: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let tmp = file.with_file_name(name);
    let result = (|| {
        let mut f = open_private(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, file)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(unix)]
fn open_private(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_private(path: &Path) -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn missing_or_broken_file_gives_the_fallback() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(&dir.path().join("none.json"), 7), 7);
        let bad = dir.path().join("bad.json");
        std::fs::write(&bad, "{nope").unwrap();
        assert_eq!(read(&bad, json!([1])), json!([1]));
    }

    #[test]
    fn writes_atomically_and_creates_folders() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a/b/x.json");
        write(&file, &json!({"k": 1})).unwrap();
        assert_eq!(read::<Value>(&file, Value::Null), json!({"k": 1}));
        write_compact(&file, &json!({"k": 2})).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"k":2}"#);
        let leftovers: Vec<_> = std::fs::read_dir(file.parent().unwrap()).unwrap().collect();
        assert_eq!(leftovers.len(), 1, "no temp files left");
    }

    #[cfg(unix)]
    #[test]
    fn file_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.json");
        write(&file, &json!(1)).unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // Replacing an existing, wider file also ends up 0600.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        write(&file, &json!(2)).unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
