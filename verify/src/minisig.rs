//! minisign public keys and detached signatures (D09.2: Ed25519, minisign format).
//!
//! The cryptography is `minisign-verify`'s. This module is the gate in front of it: it
//! bounds and checks the shape of the two text files before anything else looks at them,
//! accepts only what the design uses (an Ed25519 key, a pre-hashed signature) and exposes
//! the key id, which the trust bundle needs to name and revoke keys.
//!
//! A signature file is four lines:
//! ```text
//! untrusted comment: <anything, not signed>
//! base64("ED" + key id (8 bytes) + Ed25519 signature of the BLAKE2b-512 of the file)
//! trusted comment: <text, signed>
//! base64(Ed25519 signature of the signature above followed by the trusted comment)
//! ```
//! A public key file is a comment line and base64("Ed" + key id + key); the base64 line
//! alone is accepted as well.

use std::fmt;

/// Largest signature file read. minisign allows a trusted comment of 8192 bytes.
pub const MAX_SIG_BYTES: usize = 16 * 1024;
/// Largest public key file read.
pub const MAX_KEY_BYTES: usize = 4 * 1024;

/// The 8-byte id minisign gives a key pair, shown the way `minisign` prints it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyId(pub [u8; 8]);

impl fmt::Display for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // minisign prints the id as one little-endian 64-bit number in upper-case hex.
        write!(f, "{:016X}", u64::from_le_bytes(self.0))
    }
}

impl KeyId {
    /// Parses the 16 upper-case hex digits `minisign` prints.
    pub fn parse(s: &str) -> Option<KeyId> {
        if s.len() != 16 || !s.bytes().all(|c| c.is_ascii_digit() || (b'A'..=b'F').contains(&c)) {
            return None;
        }
        u64::from_str_radix(s, 16).ok().map(|n| KeyId(n.to_le_bytes()))
    }
}

/// Strict base64 (RFC 4648 with padding, no white space, no stray bits), for inputs of at
/// most `max_out` decoded bytes.
fn base64_decode(s: &str, max_out: usize) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.is_empty() || b.len() % 4 != 0 || b.len() / 4 * 3 > max_out + 2 {
        return None;
    }
    let pad = b.iter().rev().take_while(|&&c| c == b'=').count();
    if pad > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    let mut acc = 0u32;
    for (i, &c) in b[..b.len() - pad].iter().enumerate() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        if i % 4 == 3 {
            out.extend_from_slice(&acc.to_be_bytes()[1..]);
            acc = 0;
        }
    }
    match pad {
        0 => {}
        1 if acc & 0x3 == 0 => out.extend_from_slice(&(acc >> 2).to_be_bytes()[2..]),
        2 if acc & 0xF == 0 => out.push((acc >> 4) as u8),
        _ => return None,
    }
    (out.len() <= max_out).then_some(out)
}

#[derive(Clone, Debug)]
pub struct PublicKey {
    id: KeyId,
    base64: String,
    inner: minisign_verify::PublicKey,
}

impl PublicKey {
    /// From the base64 line of a minisign public key.
    pub fn from_base64(line: &str) -> Result<PublicKey, String> {
        let bin = base64_decode(line, 42).filter(|b| b.len() == 42).ok_or("not a minisign public key")?;
        if &bin[..2] != b"Ed" {
            return Err("not an Ed25519 minisign public key".into());
        }
        let mut id = [0u8; 8];
        id.copy_from_slice(&bin[2..10]);
        let inner = minisign_verify::PublicKey::from_base64(line).map_err(|_| "not a minisign public key")?;
        Ok(PublicKey { id: KeyId(id), base64: line.to_string(), inner })
    }

    /// From the content of a public key file: an optional comment line, then the key.
    pub fn from_file_bytes(bytes: &[u8]) -> Result<PublicKey, String> {
        if bytes.len() > MAX_KEY_BYTES {
            return Err("public key file too large".into());
        }
        let text = std::str::from_utf8(bytes).map_err(|_| "public key file is not text")?;
        let lines: Vec<&str> = text.lines().collect();
        match lines[..] {
            [key] | [_, key] => PublicKey::from_base64(key),
            _ => Err("public key file is not a comment line and a key line".into()),
        }
    }

    pub fn id(&self) -> KeyId {
        self.id
    }

    pub fn base64(&self) -> &str {
        &self.base64
    }
}

pub struct Signature {
    key_id: KeyId,
    inner: minisign_verify::Signature,
}

impl fmt::Debug for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Signature(key {})", self.key_id)
    }
}

impl Signature {
    /// Checks the shape of a signature file. Nothing here says the signature is good.
    pub fn parse(bytes: &[u8]) -> Result<Signature, String> {
        if bytes.len() > MAX_SIG_BYTES {
            return Err("signature file too large".into());
        }
        let text = std::str::from_utf8(bytes).map_err(|_| "signature file is not text")?;
        let lines: Vec<&str> = text.lines().collect();
        let [untrusted, sig, trusted, global] = lines[..] else {
            return Err("signature file is not the four lines of a minisign signature".into());
        };
        if !untrusted.starts_with("untrusted comment: ") || !trusted.starts_with("trusted comment: ") {
            return Err("signature file lacks the minisign comment lines".into());
        }
        let sig = base64_decode(sig, 74).filter(|b| b.len() == 74).ok_or("signature line is not a minisign Ed25519 signature")?;
        match &sig[..2] {
            b"ED" => {}
            b"Ed" => return Err("legacy (not pre-hashed) minisign signature: not accepted".into()),
            _ => return Err("signature algorithm is not Ed25519".into()),
        }
        if base64_decode(global, 64).filter(|b| b.len() == 64).is_none() {
            return Err("signature file has a malformed global signature line".into());
        }
        let mut id = [0u8; 8];
        id.copy_from_slice(&sig[2..10]);
        let inner = minisign_verify::Signature::decode(text).map_err(|_| "signature file is not a minisign signature")?;
        Ok(Signature { key_id: KeyId(id), inner })
    }

    /// The id of the key the signature claims to be from (not authenticated by itself).
    pub fn key_id(&self) -> KeyId {
        self.key_id
    }

    /// True when `self` is `key`'s signature of exactly `data`, trusted comment included.
    pub fn verifies(&self, key: &PublicKey, data: &[u8]) -> bool {
        self.key_id == key.id && key.inner.verify(data, &self.inner, false).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TestKey;

    #[test]
    fn base64_is_strict() {
        assert_eq!(base64_decode("Zm9vYmFy", 6), Some(b"foobar".to_vec()));
        assert_eq!(base64_decode("Zm9vYg==", 6), Some(b"foob".to_vec()));
        assert_eq!(base64_decode("Zm9vYmE=", 6), Some(b"fooba".to_vec()));
        for bad in ["", "Zm9v\n", "Zm9", "Zm9vYh==", "Zm9vYmF=", "Zm9=Ym==", "Zm9vY===", "Zm9v Ym9v", "Zm9vYmFy"] {
            assert_eq!(base64_decode(bad, 5), None, "{bad:?}");
        }
    }

    #[test]
    fn key_id_is_printed_like_minisign() {
        let id = KeyId([0x1F, 0xE8, 0xB4, 0x42, 0x18, 0x0F, 0x62, 0xE7]);
        assert_eq!(id.to_string(), "E7620F1842B4E81F");
        assert_eq!(KeyId::parse("E7620F1842B4E81F"), Some(id));
        assert_eq!(KeyId::parse("e7620f1842b4e81f"), None);
        assert_eq!(KeyId::parse("E7620F1842B4E81"), None);
    }

    #[test]
    fn good_signature_and_each_way_it_can_be_wrong() {
        let key = TestKey::generate();
        let other = TestKey::generate();
        let pk = PublicKey::from_file_bytes(key.public_file().as_bytes()).unwrap();
        assert_eq!(pk.id().to_string(), key.id_hex());
        let sig_text = key.sign(b"hello", "a comment");
        let sig = Signature::parse(sig_text.as_bytes()).unwrap();
        assert_eq!(sig.key_id(), pk.id());
        assert!(sig.verifies(&pk, b"hello"));
        assert!(!sig.verifies(&pk, b"hellp"));
        assert!(!sig.verifies(&PublicKey::from_base64(&other.public_base64()).unwrap(), b"hello"));
        // Another key that claims the same id: the id match alone must not be enough.
        let imposter = TestKey::generate_with_id(key.id);
        assert!(!sig.verifies(&PublicKey::from_base64(&imposter.public_base64()).unwrap(), b"hello"));
        // The trusted comment is signed.
        let edited = sig_text.replace("a comment", "b comment");
        assert!(!Signature::parse(edited.as_bytes()).unwrap().verifies(&pk, b"hello"));
        // The untrusted comment is not.
        let relabelled = sig_text.replace("untrusted comment: ", "untrusted comment: x");
        assert!(Signature::parse(relabelled.as_bytes()).unwrap().verifies(&pk, b"hello"));
        // A legacy signature is refused by name.
        let legacy = key.sign_legacy(b"hello", "a comment");
        assert!(Signature::parse(legacy.as_bytes()).unwrap_err().contains("legacy"));
    }

    #[test]
    fn malformed_files_are_errors_not_panics() {
        let key = TestKey::generate();
        let good = key.sign(b"hello", "c");
        for bad in [
            &b""[..],
            b"\xff\xfe",
            b"untrusted comment: x\n",
            b"untrusted comment: x\nAAAA\ntrusted comment: y\nAAAA\n",
            b"a\nb\nc\nd\n",
            b"a\nb\nc\nd\ne\n",
        ] {
            assert!(Signature::parse(bad).is_err());
        }
        assert!(Signature::parse(&vec![b'a'; MAX_SIG_BYTES + 1]).is_err());
        for cut in 0..good.len() {
            let _ = Signature::parse(&good.as_bytes()[..cut]);
        }
        for bad in [&b""[..], b"\xff", b"c\nAAAA\n", b"a\nb\nc\n", b"RWQ=\n"] {
            assert!(PublicKey::from_file_bytes(bad).is_err());
        }
        assert!(PublicKey::from_file_bytes(&vec![b'a'; MAX_KEY_BYTES + 1]).is_err());
        // A key of another algorithm ("SL" here) is refused.
        let mut raw = vec![b'S', b'L'];
        raw.extend_from_slice(&[7u8; 40]);
        assert!(PublicKey::from_base64(&crate::testkit::base64_encode(&raw)).unwrap_err().contains("Ed25519"));
    }
}
