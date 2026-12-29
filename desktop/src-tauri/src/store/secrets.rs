//! Site passwords in the OS credential store (Windows Credential Manager, Secret Service on Linux,
//! Keychain on macOS). Without one, passwords are never written to disk.

use keyring_core::{CredentialStore, Entry, Error as KeyringError};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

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

/// Whether the keyring works. Only a "yes" is kept: a keyring that is locked or still starting when the
/// app opens is found later.
#[derive(Default)]
struct Available(AtomicBool);

impl Available {
    fn get(&self, probe: impl Fn() -> bool) -> bool {
        if !self.0.load(Ordering::Relaxed) && probe() {
            self.0.store(true, Ordering::Relaxed);
        }
        self.0.load(Ordering::Relaxed)
    }
}

/// The OS keyring. `service` is the app identifier (`app.remotessh.RemoteSSH`, `.dev` for a
/// development run), never "RemoteSSH": the old SwiftUI Mac app (2.x and older) kept its Keychain
/// items under that name. The account is the site id.
pub struct KeyringStore {
    service: String,
    available: Available,
}

impl KeyringStore {
    pub fn new(service: &str) -> Self {
        Self {
            service: service.to_owned(),
            available: Available::default(),
        }
    }

    fn entry(&self, id: &str) -> Result<Entry, KeyringError> {
        os_store()?.build(&self.service, id, None)
    }
}

/// The credential store of this system. A new one for every use: on Linux it holds the connection to
/// the Secret Service, which would be dead for the rest of the run once the keyring restarts.
fn os_store() -> Result<Arc<CredentialStore>, KeyringError> {
    #[cfg(target_os = "macos")]
    let store = apple_native_keyring_store::keychain::Store::new()?;
    #[cfg(target_os = "windows")]
    let store = windows_native_keyring_store::Store::new()?;
    #[cfg(target_os = "linux")]
    let store = dbus_secret_service_keyring_store::Store::new()?;
    Ok(store)
}

/// Whether the Secret Service has a default collection. Without one (a keyring that was never set up)
/// reading only finds nothing, but saving fails.
#[cfg(target_os = "linux")]
fn can_add_items() -> bool {
    use dbus_secret_service::{EncryptionType, SecretService};
    SecretService::connect(EncryptionType::Dh)
        .is_ok_and(|service| service.get_default_collection().is_ok())
}

#[cfg(not(target_os = "linux"))]
fn can_add_items() -> bool {
    true
}

fn backend(e: KeyringError) -> SecretError {
    SecretError::Backend(e.to_string())
}

impl SecretStore for KeyringStore {
    /// False when the keyring backend errors on a read probe (no Secret Service, locked and refused...)
    /// or has no place for new passwords.
    fn available(&self) -> bool {
        self.available.get(|| {
            matches!(
                self.entry(PROBE_ACCOUNT).and_then(|e| e.get_password()),
                Ok(_) | Err(KeyringError::NoEntry)
            ) && can_add_items()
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
            Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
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

    /// A keyring that was locked or slow at the start of the app is found once it answers.
    #[test]
    fn an_unavailable_keyring_is_probed_again() {
        let known = Available::default();
        assert!(!known.get(|| false));
        assert!(known.get(|| true));
        assert!(known.get(|| panic!("a working keyring is not probed again")));
    }

    // The tests below touch the real OS keyring, so they only run on request:
    // `cargo test --lib -- --ignored keyring_`, on Linux through `scripts/test-keyring.sh`.

    #[test]
    #[ignore]
    fn keyring_keeps_changes_and_deletes_a_password() {
        let k = KeyringStore::new("app.remotessh.RemoteSSH.test");
        assert!(k.available());
        for password in ["pw", "pä$$ wörd 日本語 🔑"] {
            k.set("SMOKE-TEST-ID", password).unwrap();
            assert_eq!(k.get("SMOKE-TEST-ID").as_deref(), Some(password));
        }
        k.delete("SMOKE-TEST-ID").unwrap();
        assert_eq!(k.get("SMOKE-TEST-ID"), None);
        k.delete("SMOKE-TEST-ID").unwrap();
    }

    /// Needs a Secret Service without a default collection.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn new_keyring_without_a_default_collection_is_unavailable() {
        let k = KeyringStore::new("app.remotessh.RemoteSSH.test");
        assert!(!k.available());
        assert!(matches!(k.set("ID", "pw"), Err(SecretError::Unavailable)));
    }

    /// Needs an unlocked keyring in this session; ends it and starts it again.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn restarted_keyring_is_used_again() {
        let sh = |script: &str| {
            let ok = std::process::Command::new("sh")
                .args(["-c", script])
                .status();
            assert!(ok.unwrap().success(), "{script}");
        };
        let k = KeyringStore::new("app.remotessh.RemoteSSH.test");
        k.set("RESTART-TEST-ID", "pw").unwrap();
        sh("pkill -u \"$(id -u)\" gnome-keyring-d; sleep 1");
        sh("printf test | gnome-keyring-daemon --unlock --components=secrets >/dev/null; sleep 1");
        assert_eq!(k.get("RESTART-TEST-ID").as_deref(), Some("pw"));
        k.delete("RESTART-TEST-ID").unwrap();
    }
}
