//! PuTTY private key files (`.ppk`, format versions 2 and 3).

use russh::keys::ssh_key::{self, PrivateKey};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PpkError {
    /// The key is encrypted and no passphrase was given.
    #[error("The key is protected by a passphrase.")]
    Encrypted,
    #[error("Wrong passphrase.")]
    WrongPassphrase,
    #[error("Unsupported key file: {0}")]
    Invalid(String),
}

pub fn is_ppk(text: &str) -> bool {
    text.trim_start().starts_with("PuTTY-User-Key-File-")
}

/// Reads a PuTTY key (RSA, ECDSA, Ed25519; v3 with an Argon2 key derivation). The format
/// itself is decoded by `ssh-key` (MAC checked, Argon2 cost capped at 1 GiB); this maps its
/// errors to what the login flow needs: ask for a passphrase, ask again, or give up.
pub fn parse(text: &str, passphrase: Option<&str>) -> Result<PrivateKey, PpkError> {
    PrivateKey::from_ppk(text, passphrase.map(str::to_owned)).map_err(|e| {
        // `ssh-key` keeps its PPK error type private, so its messages are matched (the tests
        // above catch a change).
        let message = match &e {
            ssh_key::Error::Ppk(inner) => inner.to_string(),
            other => other.to_string(),
        };
        match (message.as_str(), passphrase) {
            ("private key is encrypted", _) => PpkError::Encrypted,
            ("incorrect MAC", Some(_)) => PpkError::WrongPassphrase,
            _ => PpkError::Invalid(message),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::ssh_key::PublicKey;

    const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/ppk/");

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{DIR}{name}")).unwrap()
    }

    fn same_public_key(key: &PrivateKey, pub_file: &str) {
        let expected = PublicKey::from_openssh(fixture(pub_file).trim()).unwrap();
        assert_eq!(
            key.public_key().key_data(),
            expected.key_data(),
            "{pub_file}"
        );
    }

    #[test]
    fn reads_unencrypted_v3_ed25519() {
        let key = parse(&fixture("ed25519-v3.ppk"), None).unwrap();
        same_public_key(&key, "ed25519-v3.pub");
    }

    #[test]
    fn reads_unencrypted_v2_rsa() {
        let key = parse(&fixture("rsa-v2.ppk"), None).unwrap();
        same_public_key(&key, "rsa-v2.pub");
    }

    #[test]
    fn reads_argon2_encrypted_v3_ecdsa() {
        let text = fixture("ecdsa-v3-enc.ppk");
        assert_eq!(parse(&text, None), Err(PpkError::Encrypted));
        assert_eq!(parse(&text, Some("wrong")), Err(PpkError::WrongPassphrase));
        let key = parse(&text, Some("test")).unwrap();
        same_public_key(&key, "ecdsa-v3-enc.pub");
    }

    #[test]
    fn reads_encrypted_v2_ed25519() {
        let text = fixture("ed25519-v2-enc.ppk");
        assert_eq!(parse(&text, None), Err(PpkError::Encrypted));
        assert_eq!(parse(&text, Some("nope")), Err(PpkError::WrongPassphrase));
        let key = parse(&text, Some("test")).unwrap();
        same_public_key(&key, "ed25519-v2-enc.pub");
    }

    #[test]
    fn accepts_windows_line_endings() {
        // As PuTTYgen writes it on Windows. Normalised first, in case a checkout already has CRLF.
        let text = fixture("ed25519-v3.ppk")
            .replace("\r\n", "\n")
            .replace('\n', "\r\n");
        assert!(text.contains("\r\n") && !text.contains("\r\r"));
        assert!(is_ppk(&text));
        same_public_key(&parse(&text, None).unwrap(), "ed25519-v3.pub");
    }

    #[test]
    fn rejects_damaged_files() {
        let text = fixture("rsa-v2.ppk");
        // A changed comment breaks the MAC.
        let tampered = text.replace("Comment: remotessh-test", "Comment: remotessh-tost");
        assert!(matches!(parse(&tampered, None), Err(PpkError::Invalid(_))));
        assert!(matches!(
            parse("PuTTY-User-Key-File-9: ssh-rsa\n", None),
            Err(PpkError::Invalid(_))
        ));
        assert!(!is_ppk("-----BEGIN OPENSSH PRIVATE KEY-----"));
    }
}
