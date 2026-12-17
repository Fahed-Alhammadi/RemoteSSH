//! FTPS certificates the user accepted although they could not be verified: `[host]:port` ->
//! SHA-256 fingerprint. "Always trust" pins the exact certificate the user saw (saved here, used only
//! while the site's "trust" checkbox is on); "accept once" lasts for this run. Another certificate is
//! asked about again.

use super::json_file;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateStatus {
    Trusted,
    Unknown,
    Changed,
}

pub struct CertificateStore {
    file: PathBuf,
    state: Mutex<State>,
}

struct State {
    pins: HashMap<String, String>,
    accepted: HashMap<String, String>,
}

fn id(host: &str, port: u16) -> String {
    format!("[{}]:{port}", host.to_lowercase())
}

impl CertificateStore {
    pub fn open(dir: &std::path::Path) -> Self {
        let file = dir.join("certificates.json");
        let pins = json_file::read(&file, HashMap::new());
        Self {
            file,
            state: Mutex::new(State {
                pins,
                accepted: HashMap::new(),
            }),
        }
    }

    pub fn has_pin(&self, host: &str, port: u16) -> bool {
        self.state
            .lock()
            .unwrap()
            .pins
            .contains_key(&id(host, port))
    }

    /// `use_pin`: the site's "trust this certificate" setting is on.
    pub fn check(
        &self,
        host: &str,
        port: u16,
        fingerprint: &str,
        use_pin: bool,
    ) -> CertificateStatus {
        if fingerprint.is_empty() {
            return CertificateStatus::Unknown;
        }
        let key = id(host, port);
        let state = self.state.lock().unwrap();
        let pin = if use_pin { state.pins.get(&key) } else { None };
        let once = state.accepted.get(&key);
        if pin.is_some_and(|p| p == fingerprint) || once.is_some_and(|o| o == fingerprint) {
            CertificateStatus::Trusted
        } else if pin.is_some() || once.is_some() {
            CertificateStatus::Changed
        } else {
            CertificateStatus::Unknown
        }
    }

    pub fn trust(
        &self,
        host: &str,
        port: u16,
        fingerprint: &str,
        persist: bool,
    ) -> std::io::Result<()> {
        let key = id(host, port);
        let mut state = self.state.lock().unwrap();
        state.accepted.insert(key.clone(), fingerprint.to_owned());
        if !persist {
            return Ok(());
        }
        state.pins.insert(key, fingerprint.to_owned());
        json_file::write(&self.file, &state.pins)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_survive_a_restart_but_once_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let store = CertificateStore::open(dir.path());
        assert_eq!(
            store.check("Ftp.example.com", 21, "AA", true),
            CertificateStatus::Unknown
        );
        store.trust("ftp.example.com", 21, "AA", true).unwrap();
        store.trust("once.example.com", 21, "BB", false).unwrap();
        assert_eq!(
            store.check("ftp.example.com", 21, "AA", true),
            CertificateStatus::Trusted
        );
        assert_eq!(
            store.check("ftp.example.com", 21, "CC", true),
            CertificateStatus::Changed
        );
        assert_eq!(
            store.check("once.example.com", 21, "BB", false),
            CertificateStatus::Trusted
        );
        assert!(store.has_pin("FTP.example.com", 21));
        assert!(!store.has_pin("once.example.com", 21));
        let again = CertificateStore::open(dir.path());
        assert!(again.has_pin("ftp.example.com", 21));
        assert_eq!(
            again.check("ftp.example.com", 21, "AA", true),
            CertificateStatus::Trusted
        );
        assert_eq!(
            again.check("once.example.com", 21, "BB", false),
            CertificateStatus::Unknown
        );
    }

    #[test]
    fn a_pin_is_ignored_when_the_site_does_not_trust_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = CertificateStore::open(dir.path());
        store.trust("h", 21, "AA", true).unwrap();
        let fresh = CertificateStore::open(dir.path());
        assert_eq!(
            fresh.check("h", 21, "AA", false),
            CertificateStatus::Unknown
        );
        assert_eq!(fresh.check("h", 21, "", true), CertificateStatus::Unknown);
    }
}
