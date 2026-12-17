//! `settings.json`: missing keys take their defaults, so an older file still loads.

use super::json_file;
use crate::types::AppSettings;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct SettingsStore {
    file: PathBuf,
    value: Mutex<AppSettings>,
}

/// The defaults overlaid with the keys of `raw` that are valid; a key with a wrong type is skipped.
fn merge(raw: &Value) -> AppSettings {
    let mut merged = serde_json::to_value(AppSettings::default()).expect("settings serialize");
    if let Some(fields) = raw.as_object() {
        for (key, value) in fields {
            let Some(slot) = merged.get_mut(key) else {
                continue;
            };
            let old = std::mem::replace(slot, value.clone());
            if serde_json::from_value::<AppSettings>(merged.clone()).is_err() {
                merged[key] = old;
            }
        }
    }
    serde_json::from_value(merged).unwrap_or_default()
}

impl SettingsStore {
    pub fn open(dir: &std::path::Path) -> Self {
        let file = dir.join("settings.json");
        let value = merge(&json_file::read(&file, Value::Null));
        Self {
            file,
            value: Mutex::new(value),
        }
    }

    pub fn get(&self) -> AppSettings {
        self.value.lock().unwrap().clone()
    }

    pub fn save(&self, value: AppSettings) -> std::io::Result<()> {
        let mut current = self.value.lock().unwrap();
        json_file::write(&self.file, &value)?;
        *current = value;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ThemeMode;

    #[test]
    fn fills_in_missing_settings() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("settings.json"), r#"{"retryCount":5}"#).unwrap();
        let s = SettingsStore::open(dir.path()).get();
        assert_eq!(s.retry_count, 5);
        assert_eq!(s.max_concurrent_transfers, 2);
        assert_eq!(s.theme, ThemeMode::System);
    }

    #[test]
    fn a_wrongly_typed_key_does_not_lose_the_others() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"retryCount":"many","theme":"dark","unknown":1}"#,
        )
        .unwrap();
        let s = SettingsStore::open(dir.path()).get();
        assert_eq!(s.retry_count, AppSettings::default().retry_count);
        assert_eq!(s.theme, ThemeMode::Dark);
    }

    #[test]
    fn saves_and_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::open(dir.path());
        let mut s = store.get();
        s.theme = ThemeMode::Light;
        s.download_limit_kib = 500;
        store.save(s.clone()).unwrap();
        assert_eq!(store.get(), s);
        assert_eq!(SettingsStore::open(dir.path()).get(), s);
    }
}
