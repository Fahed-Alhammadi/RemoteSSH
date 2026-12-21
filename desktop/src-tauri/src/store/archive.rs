//! Portable site list (`.remotessh` JSON), identical to the macOS app's `SiteArchive`:
//! `{ exportedAt, format, passwords?, sites, version }` with passwords keyed by site id.

use crate::site::{invalid_site_fields, new_id, normalize_site};
use crate::types::Site;
use serde_json::{Map, Value};
use std::collections::HashMap;

pub const ARCHIVE_EXTENSION: &str = "remotessh";
const FORMAT: &str = "remotessh.sites";
const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ArchiveError(pub String);

fn not_an_export() -> ArchiveError {
    ArchiveError("This file is not a RemoteSSH site export.".into())
}

/// The archive text for `sites`. `exportedAt` has no fractional seconds (Swift's `.iso8601` rejects them).
pub fn encode(sites: &[Site], passwords: Option<&HashMap<String, String>>) -> String {
    let mut archive = Map::new();
    archive.insert(
        "exportedAt".into(),
        chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string()
            .into(),
    );
    archive.insert("format".into(), FORMAT.into());
    if let Some(passwords) = passwords {
        let sorted: std::collections::BTreeMap<_, _> = passwords.iter().collect();
        archive.insert(
            "passwords".into(),
            Value::Object(
                sorted
                    .into_iter()
                    .map(|(k, v)| (k.clone(), v.clone().into()))
                    .collect(),
            ),
        );
    }
    archive.insert(
        "sites".into(),
        serde_json::to_value(sites).expect("sites serialize"),
    );
    archive.insert("version".into(), VERSION.into());
    serde_json::to_string_pretty(&Value::Object(archive)).expect("archive serializes")
}

/// Sites ready to merge into an existing list: fresh ids, so importing twice never collides, and
/// passwords keyed by the new ids.
pub fn decode(text: &str) -> Result<(Vec<Site>, HashMap<String, String>), ArchiveError> {
    let parsed: Value = serde_json::from_str(text).map_err(|_| not_an_export())?;
    let sites_raw = match (parsed.get("format"), parsed.get("sites")) {
        (Some(Value::String(f)), Some(Value::Array(sites))) if f == FORMAT => sites,
        _ => return Err(not_an_export()),
    };
    match parsed.get("version").and_then(Value::as_f64) {
        Some(v) if v <= VERSION as f64 => {}
        _ => {
            return Err(ArchiveError(
                "This file was exported by a newer version of RemoteSSH.".into(),
            ))
        }
    }
    let old_passwords: HashMap<String, String> = parsed
        .get("passwords")
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.to_uppercase(), v.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let mut sites = Vec::new();
    let mut passwords = HashMap::new();
    for raw in sites_raw {
        // As the old Mac app did, an unknown protocol or encryption is an error: guessing could turn
        // "requireImplicit" into plain FTP that sends the password unencrypted.
        let bad = invalid_site_fields(raw);
        if !bad.is_empty() {
            let name = raw.get("name").and_then(Value::as_str).unwrap_or("a site");
            return Err(ArchiveError(format!(
                "This file can't be imported: {name} has an invalid {}.",
                bad.join(", ")
            )));
        }
        let mut site = normalize_site(raw);
        // Certificate trust is a decision made on this computer; an imported file can't make it.
        site.trust_invalid_certificate = false;
        let pw = old_passwords.get(&site.id).cloned();
        site.id = new_id();
        if let Some(pw) = pw.filter(|p| !p.is_empty()) {
            passwords.insert(site.id.clone(), pw);
        }
        sites.push(site);
    }
    Ok((sites, passwords))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::{make_site, SiteFields};
    use crate::types::ServerProtocol;
    use std::collections::HashMap;

    fn site(name: &str, host: &str) -> crate::types::Site {
        make_site(SiteFields {
            name: Some(name.into()),
            host: Some(host.into()),
            ..Default::default()
        })
    }

    fn is_iso_seconds(s: &str) -> bool {
        let b = s.as_bytes();
        b.len() == 20
            && b[4] == b'-'
            && b[7] == b'-'
            && b[10] == b'T'
            && b[13] == b':'
            && b[16] == b':'
            && b[19] == b'Z'
            && s.chars()
                .enumerate()
                .all(|(i, c)| [4, 7, 10, 13, 16, 19].contains(&i) || c.is_ascii_digit())
    }

    #[test]
    fn round_trips_sites_and_passwords_with_fresh_ids() {
        let a = site("A", "a.example.com");
        let mut b = site("B", "b.example.com");
        b.server_protocol = ServerProtocol::Ftp;
        let pw = HashMap::from([(a.id.clone(), "secret".to_string())]);
        let text = encode(&[a.clone(), b], Some(&pw));
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["passwords"][&a.id], "secret");
        assert!(is_iso_seconds(v["exportedAt"].as_str().unwrap()));
        assert_eq!(v["format"], "remotessh.sites");
        assert_eq!(v["version"], 1);
        let (sites, passwords) = decode(&text).unwrap();
        assert_eq!(
            sites.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["A", "B"]
        );
        assert_ne!(sites[0].id, a.id);
        assert_eq!(
            passwords,
            HashMap::from([(sites[0].id.clone(), "secret".into())])
        );
    }

    #[test]
    fn omits_passwords_when_none_given() {
        let text = encode(&[site("A", "a.example.com")], None);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(v.get("passwords").is_none());
    }

    #[test]
    fn reads_the_mac_fixture() {
        let text = include_str!("../../tests/fixtures/mac-export.remotessh");
        let (sites, passwords) = decode(text).unwrap();
        assert_eq!(sites.len(), 2);
        assert_eq!(sites[0].name, "Demo SFTP");
        assert_eq!(sites[0].folder, "Work");
        assert_eq!(sites[0].default_remote_directory, "/srv/www");
        assert_eq!(sites[1].port, 990);
        assert_eq!(passwords.len(), 1);
        assert_eq!(passwords[&sites[0].id], "demo-password");
        // Trust is a decision made on this computer.
        assert!(!sites[1].trust_invalid_certificate);
    }

    #[test]
    fn output_has_the_mac_shape() {
        let text = encode(&[site("A", "a.example.com")], None);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["exportedAt", "format", "sites", "version"]);
        let mut site_keys: Vec<&str> = v["sites"][0]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        site_keys.sort_unstable();
        assert_eq!(
            site_keys,
            [
                "comments",
                "defaultLocalDirectory",
                "defaultRemoteDirectory",
                "encryption",
                "folder",
                "host",
                "id",
                "keyFilePath",
                "logonType",
                "name",
                "port",
                "serverProtocol",
                "transferMode",
                "trustInvalidCertificate",
                "user"
            ]
        );
    }

    #[test]
    fn rejects_foreign_and_newer_files() {
        assert!(decode("[]").is_err());
        let e = decode(r#"{"format":"other","version":1,"sites":[]}"#).unwrap_err();
        assert!(e.to_string().contains("not a RemoteSSH"));
        let e = decode(r#"{"format":"remotessh.sites","version":2,"sites":[]}"#).unwrap_err();
        assert!(e.to_string().contains("newer version"));
        assert!(decode("not json").is_err());
    }

    #[test]
    fn rejects_invalid_enum_values() {
        let text = r#"{"format":"remotessh.sites","version":1,"sites":[
            {"name":"Bad","host":"h","encryption":"requireImplicitt"}]}"#;
        let e = decode(text).unwrap_err();
        assert!(e.to_string().contains("Bad"));
        assert!(e.to_string().contains("encryption"));
    }

    #[test]
    fn imported_sites_never_trust_certificates() {
        let mut s = site("A", "a.example.com");
        s.trust_invalid_certificate = true;
        let (sites, _) = decode(&encode(&[s], None)).unwrap();
        assert!(!sites[0].trust_invalid_certificate);
    }
}
