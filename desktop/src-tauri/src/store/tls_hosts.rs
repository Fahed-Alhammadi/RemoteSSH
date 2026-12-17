//! FTP servers (`[host]:port`) where "explicit TLS if available" worked once. Saved across restarts, so
//! a later connection that is downgraded to plain FTP (e.g. by someone stripping AUTH TLS) is refused.

use super::json_file;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct TlsHostsStore {
    file: PathBuf,
    hosts: Mutex<BTreeSet<String>>,
}

fn id(host: &str, port: u16) -> String {
    format!("[{}]:{port}", host.to_lowercase())
}

impl TlsHostsStore {
    pub fn open(dir: &std::path::Path) -> Self {
        let file = dir.join("tls-hosts.json");
        // Anything that is not a string is dropped, like the Electron store.
        let list: Vec<serde_json::Value> = json_file::read(&file, Vec::new());
        let hosts = list
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        Self {
            file,
            hosts: Mutex::new(hosts),
        }
    }

    pub fn requires_tls(&self, host: &str, port: u16) -> bool {
        self.hosts.lock().unwrap().contains(&id(host, port))
    }

    pub fn remember(&self, host: &str, port: u16) -> std::io::Result<()> {
        let mut hosts = self.hosts.lock().unwrap();
        if !hosts.insert(id(host, port)) {
            return Ok(());
        }
        json_file::write(&self.file, &*hosts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_hosts_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let store = TlsHostsStore::open(dir.path());
        assert!(!store.requires_tls("Ftp.example.com", 21));
        store.remember("Ftp.example.com", 21).unwrap();
        store.remember("ftp.example.com", 21).unwrap();
        let again = TlsHostsStore::open(dir.path());
        assert!(again.requires_tls("ftp.example.com", 21));
        assert!(!again.requires_tls("ftp.example.com", 2121));
    }

    #[test]
    fn ignores_entries_that_are_not_strings() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("tls-hosts.json"), r#"["[a]:21", 5, null]"#).unwrap();
        let store = TlsHostsStore::open(dir.path());
        assert!(store.requires_tls("a", 21));
    }
}
