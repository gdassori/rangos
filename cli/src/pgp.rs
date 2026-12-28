//! The fingerprints of an OpenPGP public key file (RFC 9580), for `rang repo add` (T05.8):
//! the crate has no dependencies, the system no OpenPGP program, and the question about a key
//! comes before there is a box that has one.
//!
//! It is strict, because what it shows is what a person approves: a file is read to its last
//! byte or refused, so that no other program finds a key in it that was not shown. It checks no
//! signature: a name in a key is what the key says of itself, and which subkeys belong to a key
//! is checked by the program that uses them (`sqv`, for apt).

/// Larger than any key file of a repository.
pub const MAX: usize = 256 << 10;

const BEGIN: &str = "-----BEGIN PGP PUBLIC KEY BLOCK-----";

#[derive(Debug, PartialEq, Eq)]
pub struct Key {
    /// 40 hexadecimal digits, in capitals.
    pub fingerprint: String,
    /// Its user ids, as the file has them.
    pub names: Vec<String>,
}

/// The key file as bytes: itself, or what its text blocks (`BEGIN`) hold, one after the other.
pub fn binary(file: &[u8]) -> Result<Vec<u8>, String> {
    if file.first().is_some_and(|b| b & 0x80 != 0) {
        return Ok(file.to_vec());
    }
    let text = std::str::from_utf8(file).map_err(|_| "it holds no OpenPGP key")?;
    let mut lines = text.lines().map(str::trim);
    let mut out = Vec::new();
    while lines.any(|l| l == BEGIN) {
        // The headers of the block end with an empty line.
        if !lines.any(str::is_empty) {
            return Err("its text is damaged".to_string());
        }
        let mut body = String::new();
        loop {
            match lines.next() {
                // The end, or the checksum before it: a damaged key has another fingerprint.
                Some(l) if l.starts_with("-----END PGP PUBLIC") || l.starts_with('=') => break,
                Some(l) => body += l,
                None => return Err("its end is missing".to_string()),
            }
        }
        out.extend(base64(&body).ok_or("its text is damaged")?);
    }
    if out.is_empty() {
        return Err("it holds no OpenPGP key".to_string());
    }
    Ok(out)
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let digits = text.trim_end_matches('=');
    if text.len() % 4 != 0 || text.len() - digits.len() > 2 {
        return None;
    }
    let mut out = Vec::new();
    let (mut have, mut bits) = (0u32, 0);
    for c in digits.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        have = have << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((have >> bits) as u8);
        }
    }
    Some(out)
}

/// The first packet of `b`: its kind, its content, and what follows it. A length that is not
/// said at once (partial, indeterminate) is for messages, never for a key.
fn packet(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&head, b) = b.split_first().filter(|(h, _)| **h & 0x80 != 0)?;
    let (kind, octets) = match head & 0x40 {
        0 => (head >> 2 & 15, *[1, 2, 4].get(usize::from(head & 3))?),
        _ => match *b.first()? {
            0..=191 => (head & 63, 1),
            192..=223 => {
                let len = (usize::from(b[0]) - 192 << 8) + usize::from(*b.get(1)?) + 192;
                return Some((head & 63, b.get(2..2 + len)?, &b[2 + len..]));
            }
            255 => return four(head & 63, &b[1..]),
            _ => return None,
        },
    };
    if octets == 4 {
        return four(kind, b);
    }
    let len = b.get(..octets)?.iter().fold(0, |n, o| n << 8 | usize::from(*o));
    Some((kind, b.get(octets..octets + len)?, &b[octets + len..]))
}

fn four(kind: u8, b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let len = b.get(..4)?.iter().fold(0u64, |n, o| n << 8 | u64::from(*o));
    let end = 4 + usize::try_from(len).ok().filter(|l| *l <= MAX)?;
    Some((kind, b.get(4..end)?, &b[end..]))
}

/// The keys of a file (`binary`), in its order.
pub fn keys(mut b: &[u8]) -> Result<Vec<Key>, String> {
    let mut keys: Vec<Key> = Vec::new();
    while !b.is_empty() {
        let (kind, body, rest) = packet(b).ok_or("it is damaged, or not an OpenPGP key")?;
        b = rest;
        match (kind, keys.last_mut()) {
            (5 | 7, _) => return Err("it holds a secret key: a repository gives out its public key only".to_string()),
            (6, _) if body.first() != Some(&4) => return Err("it holds a key that is not of version 4, the only one read here".to_string()),
            (6, _) => {
                let len = u16::try_from(body.len()).map_err(|_| "it is damaged")?;
                keys.push(Key { fingerprint: sha1(&[&[0x99], &len.to_be_bytes()[..], body].concat()), names: Vec::new() });
            }
            (13, Some(key)) => key.names.push(String::from_utf8_lossy(body).into_owned()),
            // A signature, a subkey, a picture: each belongs to the key before it.
            (2 | 14 | 17, Some(_)) => {}
            _ => return Err("it holds something else than public keys".to_string()),
        }
    }
    if keys.is_empty() {
        return Err("it holds no OpenPGP key".to_string());
    }
    Ok(keys)
}

/// SHA-1 (FIPS 180-4) in capitals: what the fingerprint of a version 4 key is made with. For
/// nothing else.
fn sha1(data: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let mut all = data.to_vec();
    all.push(0x80);
    while all.len() % 64 != 56 {
        all.push(0);
    }
    all.extend((data.len() as u64 * 8).to_be_bytes());
    for block in all.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, c) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => (b & c | !b & d, 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => (b & c | b & d | c & d, 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6u32),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*w);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (h, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *h = h.wrapping_add(v);
        }
    }
    h.iter().map(|v| format!("{v:08X}")).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Two keys made for these tests; what gpg says their fingerprints are.
    pub(crate) const ONE: &str = "-----BEGIN PGP PUBLIC KEY BLOCK-----\nComment: a header\n\nmDMEazGrvxYJKwYBBAHaRw8BAQdAZtwKSqRsYDJTT8nET4hVQYz+oxYDTe+lY4eg\np+IsK1C0CFZlbmRvciAxiJMEExYKADsWIQRoLAwCXCbs8GA34oZ7sUldHbiKKQUC\nazGrvwIbAwULCQgHAgIiAgYVCgkICwIEFgIDAQIeBwIXgAAKCRB7sUldHbiKKadB\nAPwMThJvd0FjwnCm/pgu75tL9yFFVKbHe8xvsLTHvFHBCAEAuRiqETHSzDBty8Dj\nA4UkM9s7KsVNi+8B2FeRW8svYAM=\n=7o8Q\n-----END PGP PUBLIC KEY BLOCK-----\n";
    pub(crate) const TWO: &str = "-----BEGIN PGP PUBLIC KEY BLOCK-----\n\nmDMEazGrvxYJKwYBBAHaRw8BAQdAp9DfbiQY/4NfiyQRm2R0aaB2mSPWcd+obQe0\nr2jwmne0CFZlbmRvciAyiJMEExYKADsWIQT1lUxRws57DoIfAr1negpT94SIGgUC\nazGrvwIbAwULCQgHAgIiAgYVCgkICwIEFgIDAQIeBwIXgAAKCRBnegpT94SIGsuY\nAP9M4ukDEti8Vex4NDoS2GsQmzpitcn+BEEz4RIGamVjWAEA/P0Hyomjk1nehpmD\nGY4JLcO4FyvhjTjByd4ib4U9Dws=\n=LwAs\n-----END PGP PUBLIC KEY BLOCK-----\n";
    pub(crate) const ONE_IS: &str = "682C0C025C26ECF06037E2867BB1495D1DB88A29";
    pub(crate) const TWO_IS: &str = "F5954C51C2CE7B0E821F02BD677A0A53F784881A";

    fn read(file: &[u8]) -> Result<Vec<Key>, String> {
        keys(&binary(file)?)
    }

    #[test]
    fn sha1_is_sha1() {
        assert_eq!(sha1(b"abc"), "A9993E364706816ABA3E25717850C26C9CD0D89D");
        assert_eq!(sha1(b""), "DA39A3EE5E6B4B0D3255BFEF95601890AFD80709");
        assert_eq!(sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "84983E441C3BD26EBAAE4AA1F95129E5E54670F1");
        assert_eq!(sha1(&[b'a'; 1_000_000]), "34AA973CD4C4DAA4F61EEB2BDBAD27316534016F");
    }

    #[test]
    fn every_key_of_a_file_is_shown() {
        let key = |f: &str, n: &str| Key { fingerprint: f.to_string(), names: vec![n.to_string()] };
        assert_eq!(read(ONE.as_bytes()).unwrap(), [key(ONE_IS, "Vendor 1")]);
        let both = format!("a page about keys\r\n{}\nand the next\n{TWO}", ONE.replace('\n', "\r\n"));
        assert_eq!(read(both.as_bytes()).unwrap(), [key(ONE_IS, "Vendor 1"), key(TWO_IS, "Vendor 2")]);
        // The bytes themselves, which start with no text.
        let bytes = binary(both.as_bytes()).unwrap();
        assert_eq!(read(&bytes).unwrap().len(), 2);
        // The new form of the same packets.
        let (_, body, rest) = packet(&bytes).unwrap();
        let new = [&[0xc6, body.len() as u8], body, rest].concat();
        assert_eq!(read(&new).unwrap(), read(&bytes).unwrap());
    }

    #[test]
    fn what_is_not_wholly_public_keys_is_refused() {
        let one = binary(ONE.as_bytes()).unwrap();
        for (file, says) in [
            (&b"<html></html>"[..], "no OpenPGP key"),
            (b"", "no OpenPGP key"),
            (b"\x00\xff", "no OpenPGP key"),
            (BEGIN.as_bytes(), "damaged"),
            (format!("{BEGIN}\n\nmDME").as_bytes(), "its end is missing"),
            (ONE.replace("mDME", "m?ME").as_bytes(), "damaged"),
            (ONE.replace("PUBLIC", "PRIVATE").as_bytes(), "no OpenPGP key"),
            (&one[..one.len() - 1], "damaged"),
            (&[&one[..], b"x"].concat(), "damaged"),
            // A signature with no key before it, a secret key, version 3, a length left open, and
            // a packet that is something else (trust, compressed data).
            (&one[63..], "something else"),
            (&[&one[..], &[0x94, 1, 4]].concat(), "secret key"),
            (&[&one[..], &[0x98, 1, 3]].concat(), "version 4"),
            (&[&one[..], &[0x9b, 4]].concat(), "damaged"),
            (&[&one[..], &[0xc6, 0xe1, 4, 4]].concat(), "damaged"),
            (&[&one[..], &[0xc6, 0xff, 0xff, 0xff, 0xff, 0xff, 4]].concat(), "damaged"),
            (&[&one[..], &[0xb0, 1, 0]].concat(), "something else"),
            (&[&one[..], &[0xa0, 1, 0]].concat(), "something else"),
        ] {
            let e = read(file).unwrap_err();
            assert!(e.contains(says), "{e} for {}", String::from_utf8_lossy(file));
        }
    }
}
