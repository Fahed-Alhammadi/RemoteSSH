//! Site passwords in the OS credential store (Windows Credential Manager, Secret Service on Linux,
//! Keychain on macOS). Without one, passwords are never written to disk.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("secure storage is not available")]
    Unavailable,
    #[error("secure storage failed: {0}")]
    Backend(String),
}

pub trait SecretStore: Send + Sync {
    /// Whether passwords can be stored securely on this computer.
    fn available(&self) -> bool;
    fn get(&self, id: &str) -> Option<String>;
    fn set(&self, id: &str, value: &str) -> Result<(), SecretError>;
    /// Deleting something that does not exist is fine.
    fn delete(&self, id: &str) -> Result<(), SecretError>;
}

/// An account that no site id can equal, used to find out whether the backend works.
const PROBE_ACCOUNT: &str = "availability-probe";

/// The OS keyring. `service` is the app identifier (`app.remotessh.RemoteSSH`, `.dev` for a
/// development run), never "RemoteSSH": the old SwiftUI Mac app (2.x and older) kept its Keychain
/// items under that name. The account is the site id.
pub struct KeyringStore {
    service: String,
    available: OnceLock<bool>,
}

impl KeyringStore {
    pub fn new(service: &str) -> Self {
        Self {
            service: service.to_owned(),
            available: OnceLock::new(),
        }
    }

    fn entry(&self, id: &str) -> Result<keyring::Entry, keyring::Error> {
        keyring::Entry::new(&self.service, id)
    }
}

fn backend(e: keyring::Error) -> SecretError {
    SecretError::Backend(e.to_string())
}

impl SecretStore for KeyringStore {
    /// False when the keyring backend errors on a read probe (no Secret Service, locked and refused...).
    /// Checked once per run.
    fn available(&self) -> bool {
        *self.available.get_or_init(|| {
            matches!(
                self.entry(PROBE_ACCOUNT).and_then(|e| e.get_password()),
                Ok(_) | Err(keyring::Error::NoEntry)
            )
        })
    }

    fn get(&self, id: &str) -> Option<String> {
        self.entry(id).ok()?.get_password().ok()
    }

    fn set(&self, id: &str, value: &str) -> Result<(), SecretError> {
        if !self.available() {
            return Err(SecretError::Unavailable);
        }
        self.entry(id)
            .and_then(|e| e.set_password(value))
            .map_err(backend)
    }

    fn delete(&self, id: &str) -> Result<(), SecretError> {
        if !self.available() {
            return Ok(());
        }
        match self.entry(id).and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(backend(e)),
        }
    }
}

/// In-memory secrets for tests (and a stand-in when no keyring exists).
pub struct MemorySecrets {
    available: bool,
    map: Mutex<HashMap<String, String>>,
}

impl MemorySecrets {
    pub fn new(available: bool) -> Self {
        Self {
            available,
            map: Mutex::default(),
        }
    }
}

impl SecretStore for MemorySecrets {
    fn available(&self) -> bool {
        self.available
    }

    fn get(&self, id: &str) -> Option<String> {
        self.map.lock().unwrap().get(id).cloned()
    }

    fn set(&self, id: &str, value: &str) -> Result<(), SecretError> {
        if !self.available {
            return Err(SecretError::Unavailable);
        }
        self.map
            .lock()
            .unwrap()
            .insert(id.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, id: &str) -> Result<(), SecretError> {
        self.map.lock().unwrap().remove(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_secrets_behave_like_a_store() {
        let m = MemorySecrets::new(true);
        assert!(m.available());
        m.set("A", "pw").unwrap();
        assert_eq!(m.get("A").as_deref(), Some("pw"));
        m.delete("A").unwrap();
        m.delete("A").unwrap();
        assert_eq!(m.get("A"), None);
        let off = MemorySecrets::new(false);
        assert!(!off.available());
        assert!(off.set("A", "pw").is_err());
    }

    /// Touches the real OS keyring, so it only runs on request: `cargo test -- --ignored keyring`.
    #[test]
    #[ignore]
    fn keyring_smoke_test() {
        let k = KeyringStore::new("app.remotessh.RemoteSSH.test");
        if !k.available() {
            return;
        }
        k.set("SMOKE-TEST-ID", "pw").unwrap();
        assert_eq!(k.get("SMOKE-TEST-ID").as_deref(), Some("pw"));
        k.delete("SMOKE-TEST-ID").unwrap();
        assert_eq!(k.get("SMOKE-TEST-ID"), None);
        k.delete("SMOKE-TEST-ID").unwrap();
    }
}
