//! Trusted SSH host keys: `[host]:port` -> OpenSSH public key line ("type base64").

use super::json_file;
use base64::{
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
    Engine,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKeyStatus {
    Trusted,
    Unknown,
    Changed,
}

pub struct KnownHostsStore {
    file: PathBuf,
    keys: Mutex<HashMap<String, String>>,
}

fn id(host: &str, port: u16) -> String {
    format!("[{}]:{port}", host.to_lowercase())
}

impl KnownHostsStore {
    pub fn open(dir: &std::path::Path) -> Self {
        let file = dir.join("known_hosts.json");
        Self {
            keys: Mutex::new(json_file::read(&file, HashMap::new())),
            file,
        }
    }

    pub fn check(&self, host: &str, port: u16, key_blob: &[u8]) -> HostKeyStatus {
        match self.keys.lock().unwrap().get(&id(host, port)) {
            None => HostKeyStatus::Unknown,
            Some(known) if *known == describe_host_key(key_blob).line => HostKeyStatus::Trusted,
            Some(_) => HostKeyStatus::Changed,
        }
    }

    pub fn trust(&self, host: &str, port: u16, key_blob: &[u8]) -> std::io::Result<()> {
        let mut keys = self.keys.lock().unwrap();
        keys.insert(id(host, port), describe_host_key(key_blob).line);
        json_file::write(&self.file, &*keys)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyInfo {
    pub key_type: String,
    /// "type base64"
    pub line: String,
    pub fingerprint: String,
}

/// Raw SSH public key blob -> type, "type base64" line and fingerprint.
pub fn describe_host_key(blob: &[u8]) -> HostKeyInfo {
    let len = blob
        .get(..4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .unwrap_or(0);
    let key_type = if len > 0 && len < 64 && blob.len() >= 4 + len {
        String::from_utf8_lossy(&blob[4..4 + len]).into_owned()
    } else {
        "unknown".into()
    };
    HostKeyInfo {
        line: format!("{key_type} {}", STANDARD.encode(blob)),
        key_type,
        fingerprint: fingerprint(blob),
    }
}

/// "SHA256:base64" fingerprint (no padding), the same format as `ssh-keygen -lf`.
pub fn fingerprint(blob: &[u8]) -> String {
    format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(blob)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(b64: &str) -> Vec<u8> {
        STANDARD.decode(b64).unwrap()
    }

    const ED25519: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIPUbS24Qa1ge84W6FhPjOR3LpXZfNmS6iDXnK3uZ7j2s";

    #[test]
    fn tracks_host_keys() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (blob(ED25519), b"\0\0\0\x0bssh-ed25519other".to_vec());
        let hosts = KnownHostsStore::open(dir.path());
        assert_eq!(hosts.check("Example.com", 22, &a), HostKeyStatus::Unknown);
        hosts.trust("Example.com", 22, &a).unwrap();
        let reloaded = KnownHostsStore::open(dir.path());
        assert_eq!(
            reloaded.check("example.com", 22, &a),
            HostKeyStatus::Trusted
        );
        assert_eq!(
            reloaded.check("example.com", 22, &b),
            HostKeyStatus::Changed
        );
        // Ports are kept apart.
        assert_eq!(
            reloaded.check("example.com", 2222, &a),
            HostKeyStatus::Unknown
        );
    }

    #[test]
    fn fingerprint_matches_ssh_keygen() {
        assert_eq!(
            fingerprint(&blob(ED25519)),
            "SHA256:2TXDMHQhye2muUSbjICrbegLLW0EHBcZ/2tPmOpCoN8"
        );
        let info = describe_host_key(&blob(ED25519));
        assert_eq!(info.key_type, "ssh-ed25519");
        assert_eq!(info.line, format!("ssh-ed25519 {ED25519}"));
        assert_eq!(describe_host_key(b"xx").key_type, "unknown");
    }
}
