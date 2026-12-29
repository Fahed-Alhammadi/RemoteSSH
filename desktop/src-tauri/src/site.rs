//! Site defaults, normalisation of foreign JSON, and quickconnect parsing (port of `shared/site.ts`).

use crate::types::*;
use percent_encoding::percent_decode_str;
use serde_json::{Map, Value};

/// Wrong user input (shown to the user as is).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputError(pub String);

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InputError {}

/// The fields `make_site` can override (TypeScript: `Partial<Site>`). `None` keeps the default.
#[derive(Debug, Clone, Default)]
pub struct SiteFields {
    pub id: Option<String>,
    pub name: Option<String>,
    pub folder: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub server_protocol: Option<ServerProtocol>,
    pub encryption: Option<FtpEncryption>,
    pub logon_type: Option<LogonType>,
    pub user: Option<String>,
    pub key_file_path: Option<String>,
    pub transfer_mode: Option<TransferMode>,
    pub default_local_directory: Option<String>,
    pub default_remote_directory: Option<String>,
    pub comments: Option<String>,
    pub trust_invalid_certificate: Option<bool>,
}

/// Allowed values of the site's enum fields (the same raw values as the Swift enums), in the order
/// `invalid_site_fields` reports them.
const SITE_ENUMS: &[(&str, &[&str])] = &[
    ("serverProtocol", &["ftp", "sftp"]),
    (
        "encryption",
        &[
            "explicitIfAvailable",
            "requireExplicit",
            "requireImplicit",
            "plain",
        ],
    ),
    (
        "logonType",
        &["anonymous", "normal", "askForPassword", "keyFile"],
    ),
    ("transferMode", &["passive", "active"]),
];

/// A port in the file: an integer value from 0 to 65535 (`21.0` counts, like `Number.isInteger`).
fn is_port(v: &Value) -> bool {
    v.as_f64()
        .is_some_and(|n| n.fract() == 0.0 && (0.0..=65535.0).contains(&n))
}

/// Names of fields of `raw` whose value is not allowed (missing fields are fine): the enum fields,
/// then `port`.
pub fn invalid_site_fields(raw: &Value) -> Vec<String> {
    let empty = Map::new();
    let fields = raw.as_object().unwrap_or(&empty);
    let mut bad: Vec<String> = SITE_ENUMS
        .iter()
        .filter(|(key, allowed)| {
            fields
                .get(*key)
                .is_some_and(|v| !v.as_str().is_some_and(|s| allowed.contains(&s)))
        })
        .map(|(key, _)| key.to_string())
        .collect();
    if fields.get("port").is_some_and(|v| !is_port(v)) {
        bad.push("port".into());
    }
    bad
}

/// A new site id: an upper-case UUID v4.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string().to_uppercase()
}

/// A site with the defaults, except the fields given in `fields`.
pub fn make_site(fields: SiteFields) -> Site {
    Site {
        id: fields.id.unwrap_or_else(new_id),
        name: fields.name.unwrap_or_else(|| "New site".into()),
        folder: fields.folder.unwrap_or_default(),
        host: fields.host.unwrap_or_default(),
        port: fields.port.unwrap_or(0),
        server_protocol: fields.server_protocol.unwrap_or(ServerProtocol::Sftp),
        encryption: fields
            .encryption
            .unwrap_or(FtpEncryption::ExplicitIfAvailable),
        logon_type: fields.logon_type.unwrap_or(LogonType::Normal),
        user: fields.user.unwrap_or_default(),
        key_file_path: fields.key_file_path.unwrap_or_default(),
        transfer_mode: fields.transfer_mode.unwrap_or(TransferMode::Passive),
        default_local_directory: fields.default_local_directory.unwrap_or_default(),
        default_remote_directory: fields.default_remote_directory.unwrap_or_default(),
        comments: fields.comments.unwrap_or_default(),
        trust_invalid_certificate: fields.trust_invalid_certificate.unwrap_or(false),
    }
}

/// Fills in fields missing from older or foreign site JSON. Fields of the wrong type (e.g. `"host": null`
/// or `"port": "22"` in a hand-edited `.remotessh` file) and unknown enum values get their defaults
/// instead of crashing a connect; unknown keys are dropped. The id is upper-cased.
pub fn normalize_site(raw: &Value) -> Site {
    let empty = Map::new();
    let fields = raw.as_object().unwrap_or(&empty);
    let bad = invalid_site_fields(raw);
    let text = |key: &str| fields.get(key).and_then(Value::as_str).map(str::to_owned);
    // Enum fields: a string that is one of the allowed values, otherwise the default.
    let parse = |key: &str| -> Option<Value> {
        if bad.iter().any(|b| b == key) {
            return None;
        }
        fields.get(key).filter(|v| v.is_string()).cloned()
    };
    fn from<T: serde::de::DeserializeOwned>(v: Option<Value>) -> Option<T> {
        v.and_then(|v| serde_json::from_value(v).ok())
    }
    make_site(SiteFields {
        id: text("id").map(|s| s.to_uppercase()),
        name: text("name"),
        folder: text("folder"),
        host: text("host"),
        port: if bad.iter().any(|b| b == "port") {
            None
        } else {
            fields.get("port").and_then(Value::as_f64).map(|n| n as u16)
        },
        server_protocol: from(parse("serverProtocol")),
        encryption: from(parse("encryption")),
        logon_type: from(parse("logonType")),
        user: text("user"),
        key_file_path: text("keyFilePath"),
        transfer_mode: from(parse("transferMode")),
        default_local_directory: text("defaultLocalDirectory"),
        default_remote_directory: text("defaultRemoteDirectory"),
        comments: text("comments"),
        trust_invalid_certificate: fields
            .get("trustInvalidCertificate")
            .and_then(Value::as_bool),
    })
}

pub fn effective_port(site: &Site) -> u16 {
    if site.port > 0 {
        site.port
    } else if site.server_protocol == ServerProtocol::Ftp
        && site.encryption == FtpEncryption::RequireImplicit
    {
        990
    } else if site.server_protocol == ServerProtocol::Sftp {
        22
    } else {
        21
    }
}

pub fn effective_user(site: &Site) -> String {
    if site.logon_type == LogonType::Anonymous {
        "anonymous".into()
    } else {
        site.user.clone()
    }
}

pub fn display_address(site: &Site) -> String {
    let scheme = if site.server_protocol == ServerProtocol::Sftp {
        "sftp"
    } else if site.encryption == FtpEncryption::RequireImplicit {
        "ftps"
    } else if site.encryption == FtpEncryption::RequireExplicit {
        "ftpes"
    } else {
        "ftp"
    };
    let user = effective_user(site);
    let at = if user.is_empty() {
        String::new()
    } else {
        format!("{user}@")
    };
    let host = if site.host.contains(':') && !site.host.starts_with('[') {
        format!("[{}]", site.host)
    } else {
        site.host.clone()
    };
    format!("{scheme}://{at}{host}:{}", effective_port(site))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickConnect {
    pub site: Site,
    pub password: String,
    pub initial_path: Option<String>,
}

/// Percent-decoding that leaves the text alone when it is not valid (like a guarded `decodeURIComponent`).
fn decode(s: &str) -> String {
    percent_decode_str(s)
        .decode_utf8()
        .map_or_else(|_| s.to_string(), |c| c.into_owned())
}

/// `^\d+$` as a number; absurdly long digit strings saturate (and then fail the port range check).
fn digits(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(s.parse().unwrap_or(u64::MAX))
}

/// Parses quickconnect input. The host field may carry a scheme and credentials,
/// e.g. `sftp://user:pass@example.com:2222/var/www`.
pub fn parse_quick_connect(
    raw_host: &str,
    user: &str,
    password: &str,
    port: &str,
) -> Result<QuickConnect, InputError> {
    let mut host = raw_host.trim().to_string();
    if host.is_empty() {
        return Err(InputError("You have to enter a hostname.".into()));
    }
    let mut site = make_site(SiteFields {
        name: Some(host.clone()),
        server_protocol: Some(ServerProtocol::Ftp),
        logon_type: Some(LogonType::Normal),
        user: Some(user.to_string()),
        ..Default::default()
    });
    let mut pass = password.to_string();
    let mut initial_path = None;
    let mut port_number: u64 = 0;

    let scheme_at = host.find("://");
    if let Some(at) = scheme_at {
        let scheme = host[..at].to_lowercase();
        host = host[at + 3..].to_string();
        match scheme.as_str() {
            "ftp" => {
                site.server_protocol = ServerProtocol::Ftp;
                site.encryption = FtpEncryption::ExplicitIfAvailable;
            }
            "ftpes" => {
                site.server_protocol = ServerProtocol::Ftp;
                site.encryption = FtpEncryption::RequireExplicit;
            }
            "ftps" => {
                site.server_protocol = ServerProtocol::Ftp;
                site.encryption = FtpEncryption::RequireImplicit;
            }
            "sftp" | "ssh" => site.server_protocol = ServerProtocol::Sftp,
            _ => {
                return Err(InputError(
                    "Invalid protocol specified. Valid protocols are: ftp://, ftps://, ftpes://, sftp://"
                        .into(),
                ))
            }
        }
    }

    if let Some(slash) = host.find('/') {
        initial_path = Some(decode(&host[slash..]));
        host.truncate(slash);
    }
    if let Some(at) = host.rfind('@') {
        let credentials = host[..at].to_string();
        host = host[at + 1..].to_string();
        match credentials.find(':') {
            Some(colon) => {
                site.user = decode(&credentials[..colon]);
                pass = decode(&credentials[colon + 1..]);
            }
            None => site.user = decode(&credentials),
        }
    }
    // host:port, with IPv6 literals in brackets
    match host.find(']').filter(|_| host.starts_with('[')) {
        Some(close) => {
            if let Some(n) = host[close + 1..].strip_prefix(':').and_then(digits) {
                port_number = n;
            }
            host = host[1..close].to_string();
        }
        None => {
            if let Some(colon) = host.rfind(':') {
                if let Some(n) = digits(&host[colon + 1..]) {
                    port_number = n;
                    host.truncate(colon);
                }
            }
        }
    }

    // The port field wins when it is a positive whole number (`Number()` also takes "1e3" or "+22").
    let field = port.trim();
    if !field.is_empty() {
        if let Ok(n) = field.parse::<f64>() {
            if n.is_finite() && n.fract() == 0.0 && n > 0.0 {
                port_number = n as u64;
            }
        }
    }
    if port_number > 65535 {
        return Err(InputError("Invalid port given.".into()));
    }
    site.port = port_number as u16;
    if site.port == 22 && scheme_at.is_none() {
        site.server_protocol = ServerProtocol::Sftp;
    }

    site.host = host.clone();
    site.name = host;
    if site.user.is_empty() || site.user == "anonymous" {
        site.logon_type = if site.user.is_empty()
            && pass.is_empty()
            && site.server_protocol == ServerProtocol::Ftp
        {
            LogonType::Anonymous
        } else {
            LogonType::Normal
        };
    }
    Ok(QuickConnect {
        site,
        password: pass,
        initial_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn user_site(host: &str, user: &str) -> Site {
        make_site(SiteFields {
            host: Some(host.into()),
            user: Some(user.into()),
            ..Default::default()
        })
    }

    #[test]
    fn parses_scheme_credentials_port_and_path() {
        let q =
            parse_quick_connect("sftp://me:p%40ss@example.com:2222/var/www", "", "", "").unwrap();
        assert_eq!(q.site.server_protocol, ServerProtocol::Sftp);
        assert_eq!(q.site.user, "me");
        assert_eq!(q.password, "p@ss");
        assert_eq!(q.site.host, "example.com");
        assert_eq!(q.site.port, 2222);
        assert_eq!(q.initial_path.as_deref(), Some("/var/www"));
    }

    #[test]
    fn maps_ftps_to_implicit_tls_on_port_990() {
        let q = parse_quick_connect("ftps://files.example.com", "u", "p", "").unwrap();
        assert_eq!(q.site.encryption, FtpEncryption::RequireImplicit);
        assert_eq!(effective_port(&q.site), 990);
        let q = parse_quick_connect("ftpes://h", "u", "p", "").unwrap();
        assert_eq!(q.site.encryption, FtpEncryption::RequireExplicit);
        assert_eq!(q.site.server_protocol, ServerProtocol::Ftp);
        assert_eq!(
            parse_quick_connect("ssh://h", "u", "p", "")
                .unwrap()
                .site
                .server_protocol,
            ServerProtocol::Sftp
        );
    }

    #[test]
    fn uses_sftp_for_port_22_without_a_scheme_and_anonymous_ftp_without_credentials() {
        assert_eq!(
            parse_quick_connect("host", "u", "p", "22")
                .unwrap()
                .site
                .server_protocol,
            ServerProtocol::Sftp
        );
        assert_eq!(
            parse_quick_connect("host", "", "", "")
                .unwrap()
                .site
                .logon_type,
            LogonType::Anonymous
        );
        // an explicit scheme wins over port 22
        assert_eq!(
            parse_quick_connect("ftp://host:22", "u", "p", "")
                .unwrap()
                .site
                .server_protocol,
            ServerProtocol::Ftp
        );
    }

    #[test]
    fn handles_ipv6_literals_and_rejects_bad_input() {
        let q = parse_quick_connect("[::1]:2121", "u", "", "").unwrap();
        assert_eq!(q.site.host, "::1");
        assert_eq!(q.site.port, 2121);
        let err = |h: &str, p: &str| parse_quick_connect(h, "", "", p).unwrap_err().to_string();
        assert!(err("  ", "").contains("hostname"));
        assert!(err("gopher://x", "").contains("Invalid protocol"));
        assert!(err("host", "70000").contains("Invalid port"));
        assert!(err("host:99999", "").contains("Invalid port"));
        assert!(err("host:99999999999999999999999", "").contains("Invalid port"));
    }

    #[test]
    fn explicit_port_field_overrides_the_one_in_the_address() {
        let q = parse_quick_connect("h:2200", "u", "p", " 2300 ").unwrap();
        assert_eq!(q.site.port, 2300);
        // an unusable port field is ignored
        assert_eq!(
            parse_quick_connect("h:2200", "u", "p", "abc")
                .unwrap()
                .site
                .port,
            2200
        );
    }

    #[test]
    fn formats_addresses() {
        assert_eq!(display_address(&user_site("h", "u")), "sftp://u@h:22");
        let mut s = user_site("h", "");
        s.server_protocol = ServerProtocol::Ftp;
        assert_eq!(display_address(&s), "ftp://h:21");
        s.encryption = FtpEncryption::RequireImplicit;
        assert_eq!(display_address(&s), "ftps://h:990");
        s.encryption = FtpEncryption::RequireExplicit;
        assert_eq!(display_address(&s), "ftpes://h:21");
        assert_eq!(
            display_address(&user_site("2001:db8::1", "u")),
            "sftp://u@[2001:db8::1]:22"
        );
        s.logon_type = LogonType::Anonymous;
        assert_eq!(effective_user(&s), "anonymous");
        s.port = 2121;
        assert_eq!(effective_port(&s), 2121);
    }

    #[test]
    fn makes_sites_with_defaults_and_overrides() {
        let a = make_site(SiteFields::default());
        let b = make_site(SiteFields::default());
        assert_ne!(a.id, b.id);
        assert_eq!(a.id, a.id.to_uppercase());
        assert_eq!(a.id.len(), 36);
        assert_eq!(a.name, "New site");
        assert_eq!(a.server_protocol, ServerProtocol::Sftp);
        assert_eq!(a.logon_type, LogonType::Normal);
        let c = make_site(SiteFields {
            name: Some("Prod".into()),
            port: Some(2222),
            ..Default::default()
        });
        assert_eq!((c.name.as_str(), c.port), ("Prod", 2222));
    }

    #[test]
    fn normalize_replaces_wrongly_typed_fields_with_defaults() {
        let site = normalize_site(
            &json!({"id":"abc","host":null,"port":"22","name":"N","trustInvalidCertificate":"yes"}),
        );
        assert_eq!(site.id, "ABC");
        assert_eq!(site.host, "");
        assert_eq!(site.port, 0);
        assert_eq!(site.name, "N");
        assert!(!site.trust_invalid_certificate);
        assert_eq!(normalize_site(&Value::Null).host, "");
        let v = serde_json::to_value(normalize_site(&json!({"extra":1}))).unwrap();
        assert!(v.get("extra").is_none());
        // a missing or non-string id gets a fresh one
        assert_eq!(normalize_site(&json!({"id": 5})).id.len(), 36);
        let ok = normalize_site(
            &json!({"host":"h","port":2222,"trustInvalidCertificate":true,"logonType":"keyFile"}),
        );
        assert_eq!(
            (ok.host.as_str(), ok.port, ok.trust_invalid_certificate),
            ("h", 2222, true)
        );
        assert_eq!(ok.logon_type, LogonType::KeyFile);
    }

    #[test]
    fn normalize_validates_enum_values_and_ports() {
        let site = normalize_site(
            &json!({"serverProtocol":"gopher","encryption":"none","logonType":"root","port":-5}),
        );
        assert_eq!(site.server_protocol, ServerProtocol::Sftp);
        assert_eq!(site.encryption, FtpEncryption::ExplicitIfAvailable);
        assert_eq!(site.logon_type, LogonType::Normal);
        assert_eq!(site.port, 0);
        assert_eq!(normalize_site(&json!({"port": 22.5})).port, 0);
        assert_eq!(normalize_site(&json!({"port": 70000})).port, 0);
        assert_eq!(normalize_site(&json!({"port": 21.0})).port, 21);
        assert_eq!(
            normalize_site(&json!({"serverProtocol":"SFTP"})).server_protocol,
            ServerProtocol::Sftp
        );
    }

    #[test]
    fn lists_invalid_site_fields() {
        assert_eq!(
            invalid_site_fields(&json!({"serverProtocol":"SFTP"})),
            vec!["serverProtocol"]
        );
        assert_eq!(
            invalid_site_fields(
                &json!({"encryption":"requireimplicit","transferMode":"x","port":99999})
            ),
            vec!["encryption", "transferMode", "port"]
        );
        assert_eq!(
            invalid_site_fields(&json!({"host":"h"})),
            Vec::<String>::new()
        );
        assert_eq!(
            invalid_site_fields(&json!({"logonType":null})),
            vec!["logonType"]
        );
        assert_eq!(invalid_site_fields(&Value::Null), Vec::<String>::new());
        assert_eq!(invalid_site_fields(&json!({"port":"22"})), vec!["port"]);
    }
}
