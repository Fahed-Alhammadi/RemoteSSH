#!/usr/bin/env python3
"""Writes the PuTTY .ppk test fixtures for `engine::ppk` (test-only keys, never real ones).

puttygen is not needed: ssh-keygen makes fresh keys, this script writes them in the PuTTY
private key format (PuTTY manual, appendix C "PPK file format"), versions 2 and 3:
  - v2: HMAC-SHA-1; encrypted with AES-256-CBC, key = SHA-1(0,0,0,0 || pass) || SHA-1(0,0,0,1 || pass),
    zero IV, MAC key = SHA-1("putty-private-key-file-mac-key" || pass).
  - v3: HMAC-SHA-256 (empty key when unencrypted); encrypted with AES-256-CBC, key, IV and MAC key
    from Argon2id (80 bytes: 32 key, 16 IV, 32 MAC key).
Python's standard library has neither AES nor Argon2, so both come from the OpenSSL command line
(OpenSSL 3.2 or later for Argon2; set OPENSSL to its path if the default one is older).

Usage:
  make-fixtures.py <out-dir>                       writes the fixture set
  make-fixtures.py --convert <openssh-key> <v> [passphrase]   prints one .ppk (for checking)
"""
import base64
import hashlib
import hmac
import os
import shutil
import subprocess
import sys
import tempfile

OPENSSL = os.environ.get("OPENSSL", "openssl")
PASSPHRASE = "test"


def ssh_string(b):
    return len(b).to_bytes(4, "big") + b


class Reader:
    def __init__(self, data):
        self.data, self.pos = data, 0

    def u32(self):
        v = int.from_bytes(self.data[self.pos:self.pos + 4], "big")
        self.pos += 4
        return v

    def string(self):
        n = self.u32()
        v = self.data[self.pos:self.pos + n]
        self.pos += n
        return v


def read_openssh_private(path):
    """Unencrypted "openssh-key-v1" file -> (algorithm, public blob, PPK private blob, comment)."""
    lines = open(path).read().strip().splitlines()
    raw = base64.b64decode("".join(lines[1:-1]))
    magic = b"openssh-key-v1\0"
    assert raw.startswith(magic), "not an OpenSSH private key"
    r = Reader(raw[len(magic):])
    assert r.string() == b"none" and r.string() == b"none", "key must be unencrypted"
    r.string()  # kdf options
    assert r.u32() == 1
    public = r.string()
    p = Reader(r.string())
    assert p.u32() == p.u32()
    alg = p.string()
    if alg == b"ssh-ed25519":
        p.string()  # public point
        private = ssh_string(p.string()[:32])  # the 32-byte seed
    elif alg == b"ssh-rsa":
        _n, _e, d, iqmp, prime_p, prime_q = (p.string() for _ in range(6))
        private = b"".join(ssh_string(x) for x in (d, prime_p, prime_q, iqmp))
    elif alg.startswith(b"ecdsa-sha2-"):
        p.string()  # curve name
        p.string()  # public point
        private = ssh_string(p.string())  # scalar as mpint
    else:
        raise SystemExit(f"unsupported key type {alg!r}")
    comment = p.string()
    return alg.decode(), public, private, comment.decode()


def openssl(args, data=None):
    return subprocess.run([OPENSSL, *args], input=data, capture_output=True, check=True).stdout


def aes256cbc(key, iv, data):
    return openssl(["enc", "-aes-256-cbc", "-nopad", "-K", key.hex(), "-iv", iv.hex()], data)


def argon2id(passphrase, salt, memory, passes, lanes):
    return openssl([
        "kdf", "-binary", "-keylen", "80", "-kdfopt", f"pass:{passphrase}",
        "-kdfopt", f"hexsalt:{salt.hex()}", "-kdfopt", f"iter:{passes}",
        "-kdfopt", f"memcost:{memory}", "-kdfopt", f"lanes:{lanes}", "ARGON2ID",
    ])


def lines64(b):
    text = base64.b64encode(b).decode()
    return [text[i:i + 64] for i in range(0, len(text), 64)]


def to_ppk(path, version, passphrase=None):
    alg, public, private, comment = read_openssh_private(path)
    encryption = "aes256-cbc" if passphrase else "none"
    header = []
    if passphrase:
        # Padding to the cipher block: the start of SHA-1 of the blob, as PuTTY does.
        pad = (-len(private)) % 16
        private += hashlib.sha1(private).digest()[:pad]
    if version == 2:
        if passphrase:
            pw = passphrase.encode()
            key = (hashlib.sha1(b"\0\0\0\0" + pw).digest() + hashlib.sha1(b"\0\0\0\1" + pw).digest())[:32]
            iv = bytes(16)
            mac_key = hashlib.sha1(b"putty-private-key-file-mac-key" + pw).digest()
        else:
            mac_key = hashlib.sha1(b"putty-private-key-file-mac-key").digest()
        digest = hashlib.sha1
    else:
        if passphrase:
            salt = os.urandom(16)
            memory, passes, lanes = 8192, 8, 1
            out = argon2id(passphrase, salt, memory, passes, lanes)
            key, iv, mac_key = out[:32], out[32:48], out[48:80]
            header = [
                "Key-Derivation: Argon2id",
                f"Argon2-Memory: {memory}",
                f"Argon2-Passes: {passes}",
                f"Argon2-Parallelism: {lanes}",
                f"Argon2-Salt: {salt.hex()}",
            ]
        else:
            mac_key = b""
        digest = hashlib.sha256
    mac_data = b"".join(ssh_string(x) for x in (alg.encode(), encryption.encode(), comment.encode(), public, private))
    mac = hmac.new(mac_key, mac_data, digest).hexdigest()
    stored = aes256cbc(key, iv, private) if passphrase else private
    pub, priv = lines64(public), lines64(stored)
    out = [f"PuTTY-User-Key-File-{version}: {alg}", f"Encryption: {encryption}", f"Comment: {comment}",
           f"Public-Lines: {len(pub)}", *pub, *header, f"Private-Lines: {len(priv)}", *priv, f"Private-MAC: {mac}"]
    return "\n".join(out) + "\n"


# name, ssh-keygen arguments, PPK version, passphrase
FIXTURES = [
    ("ed25519-v3", ["-t", "ed25519"], 3, None),
    ("rsa-v2", ["-t", "rsa", "-b", "2048"], 2, None),
    ("ecdsa-v3-enc", ["-t", "ecdsa", "-b", "256"], 3, PASSPHRASE),
    ("ed25519-v2-enc", ["-t", "ed25519"], 2, PASSPHRASE),
]


def main():
    if len(sys.argv) >= 4 and sys.argv[1] == "--convert":
        sys.stdout.write(to_ppk(sys.argv[2], int(sys.argv[3]), sys.argv[4] if len(sys.argv) > 4 else None))
        return
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    out = sys.argv[1]
    work = tempfile.mkdtemp()
    try:
        for name, args, version, passphrase in FIXTURES:
            key = os.path.join(work, name)
            subprocess.run(["ssh-keygen", "-q", *args, "-N", "", "-C", f"remotessh-test-{name}", "-f", key], check=True)
            with open(os.path.join(out, f"{name}.ppk"), "w") as f:
                f.write(to_ppk(key, version, passphrase))
            shutil.copy(key + ".pub", os.path.join(out, f"{name}.pub"))
    finally:
        shutil.rmtree(work)


if __name__ == "__main__":
    main()
