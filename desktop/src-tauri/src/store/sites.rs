//! Site Manager persistence. Site metadata is `sites.json`; passwords live in the OS credential store
//! under the site id. Without one, passwords are never written anywhere.

use super::json_file;
use super::secrets::{SecretError, SecretStore};
use crate::site::normalize_site;
use crate::types::{Site, SitesState, SitesUpdate};
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("could not save: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Secret(#[from] SecretError),
}

pub struct SiteStore {
    file: PathBuf,
    secrets: Box<dyn SecretStore>,
    /// Ids (upper case) known to have a stored password; the credential store cannot be listed.
    with_password: Mutex<HashSet<String>>,
    /// Serializes `save` and `update`.
    write: Mutex<()>,
}

impl SiteStore {
    pub fn open(dir: &std::path::Path, secrets: Box<dyn SecretStore>) -> Self {
        let store = Self {
            file: dir.join("sites.json"),
            secrets,
            with_password: Mutex::default(),
            write: Mutex::default(),
        };
        if store.secrets.available() {
            let known = store
                .load()
                .into_iter()
                .filter(|s| store.secrets.get(&s.id).is_some())
                .map(|s| s.id)
                .collect();
            *store.with_password.lock().unwrap() = known;
        }
        store
    }

    fn load(&self) -> Vec<Site> {
        let raw: Value = json_file::read(&self.file, Value::Null);
        raw.as_array()
            .map(|a| a.iter().map(normalize_site).collect())
            .unwrap_or_default()
    }

    pub fn state(&self) -> SitesState {
        let sites = self.load();
        let known = self.with_password.lock().unwrap();
        SitesState {
            with_password: sites
                .iter()
                .filter(|s| known.contains(&s.id))
                .map(|s| s.id.clone())
                .collect(),
            can_store_passwords: self.secrets.available(),
            sites,
        }
    }

    pub fn site(&self, id: &str) -> Option<Site> {
        let id = id.to_uppercase();
        self.load().into_iter().find(|s| s.id == id)
    }

    pub fn password(&self, id: &str) -> Option<String> {
        if !self.secrets.available() {
            return None;
        }
        self.secrets.get(&id.to_uppercase())
    }

    /// Replaces the site list. A password of `None` (or empty) clears it, an id missing from
    /// `passwords` keeps what is stored, and passwords of sites that are gone are deleted. Without
    /// secure storage no password is stored. Passwords for ids that are not in `sites` are ignored.
    pub fn save(&self, update: SitesUpdate) -> Result<SitesState, StoreError> {
        let _guard = self.write.lock().unwrap();
        let sites: Vec<Site> = update
            .sites
            .iter()
            .map(|s| normalize_site(&serde_json::to_value(s).expect("site serializes")))
            .collect();
        let ids: HashSet<&str> = sites.iter().map(|s| s.id.as_str()).collect();
        let usable = self.secrets.available();
        let mut known = self.with_password.lock().unwrap();

        if usable {
            let gone: Vec<String> = known
                .iter()
                .cloned()
                .chain(self.load().into_iter().map(|s| s.id))
                .filter(|id| !ids.contains(id.as_str()))
                .collect();
            for id in gone {
                self.secrets.delete(&id)?;
                known.remove(&id);
            }
            for (id, password) in &update.passwords {
                let key = id.to_uppercase();
                if !ids.contains(key.as_str()) {
                    continue;
                }
                match password.as_deref() {
                    Some(pw) if !pw.is_empty() => {
                        self.secrets.set(&key, pw)?;
                        known.insert(key);
                    }
                    _ => {
                        self.secrets.delete(&key)?;
                        known.remove(&key);
                    }
                }
            }
        }
        json_file::write(&self.file, &sites)?;
        drop(known);
        Ok(self.state())
    }

    /// Replaces one site, keeping the others as they are (no-op when the id is unknown).
    pub fn update(&self, site: Site) -> std::io::Result<()> {
        let _guard = self.write.lock().unwrap();
        let mut sites = self.load();
        let Some(slot) = sites.iter_mut().find(|s| s.id == site.id) else {
            return Ok(());
        };
        *slot = site;
        json_file::write(&self.file, &sites)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::{make_site, SiteFields};
    use crate::store::secrets::MemorySecrets;
    use std::collections::HashMap;
    use std::sync::Arc;

    /// A `MemorySecrets` the test can still look into after handing it to the store.
    struct Shared(Arc<MemorySecrets>);
    impl SecretStore for Shared {
        fn available(&self) -> bool {
            self.0.available()
        }
        fn get(&self, id: &str) -> Option<String> {
            self.0.get(id)
        }
        fn set(&self, id: &str, v: &str) -> Result<(), SecretError> {
            self.0.set(id, v)
        }
        fn delete(&self, id: &str) -> Result<(), SecretError> {
            self.0.delete(id)
        }
    }

    fn setup(available: bool) -> (tempfile::TempDir, Arc<MemorySecrets>, SiteStore) {
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemorySecrets::new(available));
        let store = SiteStore::open(dir.path(), Box::new(Shared(secrets.clone())));
        (dir, secrets, store)
    }

    fn site() -> Site {
        make_site(SiteFields {
            host: Some("h.example.com".into()),
            ..Default::default()
        })
    }

    fn update(sites: Vec<Site>, passwords: &[(&str, Option<&str>)]) -> SitesUpdate {
        SitesUpdate {
            sites,
            passwords: passwords
                .iter()
                .map(|(k, v)| (k.to_string(), v.map(str::to_owned)))
                .collect::<HashMap<_, _>>(),
        }
    }

    #[test]
    fn keeps_passwords_in_the_secret_store_and_out_of_sites_json() {
        let (dir, secrets, store) = setup(true);
        let s = site();
        let state = store
            .save(update(vec![s.clone()], &[(&s.id, Some("hunter2"))]))
            .unwrap();
        assert!(state.can_store_passwords);
        assert_eq!(state.with_password, vec![s.id.clone()]);
        assert!(!std::fs::read_to_string(dir.path().join("sites.json"))
            .unwrap()
            .contains("hunter2"));
        assert!(!dir.path().join("secrets.json").exists());
        assert_eq!(secrets.get(&s.id).as_deref(), Some("hunter2"));
        // A new store (a restart) finds it again.
        let again = SiteStore::open(dir.path(), Box::new(Shared(secrets.clone())));
        assert_eq!(
            again.password(&s.id.to_lowercase()).as_deref(),
            Some("hunter2")
        );
        assert_eq!(again.state().with_password, vec![s.id.clone()]);
        assert_eq!(again.site(&s.id).unwrap().host, "h.example.com");
    }

    #[test]
    fn null_clears_a_password_and_a_missing_key_keeps_it() {
        let (_dir, _secrets, store) = setup(true);
        let (a, b) = (site(), site());
        store
            .save(update(
                vec![a.clone(), b.clone()],
                &[(&a.id, Some("one")), (&b.id, Some("two"))],
            ))
            .unwrap();
        let state = store
            .save(update(vec![a.clone(), b.clone()], &[(&a.id, None)]))
            .unwrap();
        assert_eq!(state.with_password, vec![b.id.clone()]);
        assert_eq!(store.password(&a.id), None);
        assert_eq!(store.password(&b.id).as_deref(), Some("two"));
        // An empty string clears too.
        store
            .save(update(vec![a.clone(), b.clone()], &[(&b.id, Some(""))]))
            .unwrap();
        assert_eq!(store.password(&b.id), None);
    }

    #[test]
    fn removing_a_site_deletes_its_password() {
        let (_dir, secrets, store) = setup(true);
        let s = site();
        store
            .save(update(vec![s.clone()], &[(&s.id, Some("pw"))]))
            .unwrap();
        let state = store.save(update(vec![], &[])).unwrap();
        assert!(state.sites.is_empty() && state.with_password.is_empty());
        assert_eq!(secrets.get(&s.id), None);
    }

    #[test]
    fn never_stores_a_password_without_secure_storage() {
        let (dir, secrets, store) = setup(false);
        let s = site();
        let state = store
            .save(update(vec![s.clone()], &[(&s.id, Some("hunter2"))]))
            .unwrap();
        assert!(!state.can_store_passwords);
        assert!(state.with_password.is_empty());
        assert_eq!(state.sites.len(), 1);
        assert_eq!(secrets.get(&s.id), None);
        assert_eq!(store.password(&s.id), None);
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            assert!(!text.contains("hunter2"));
        }
    }

    #[test]
    fn ignores_passwords_of_unknown_sites_and_normalizes_sites() {
        let (_dir, secrets, store) = setup(true);
        let mut s = site();
        s.id = s.id.to_lowercase();
        let state = store
            .save(update(vec![s.clone()], &[("NOT-A-SITE", Some("pw"))]))
            .unwrap();
        assert_eq!(state.sites[0].id, s.id.to_uppercase());
        assert_eq!(secrets.get("NOT-A-SITE"), None);
    }

    #[test]
    fn update_replaces_one_site() {
        let (_dir, _s, store) = setup(true);
        let (a, b) = (site(), site());
        store.save(update(vec![a.clone(), b.clone()], &[])).unwrap();
        let mut changed = b.clone();
        changed.name = "Renamed".into();
        store.update(changed).unwrap();
        store.update(site()).unwrap();
        let sites = store.state().sites;
        assert_eq!(sites.len(), 2);
        assert_eq!(sites[1].name, "Renamed");
    }

    #[cfg(unix)]
    #[test]
    fn sites_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, _s, store) = setup(true);
        store.save(update(vec![site()], &[])).unwrap();
        let mode = std::fs::metadata(dir.path().join("sites.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
