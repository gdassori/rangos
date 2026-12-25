//! Test-only signer: makes minisign key pairs and signatures at run time, so that no key
//! is ever committed. The keys come from /dev/urandom; the Ed25519 signing is the
//! dev-dependency `ed25519-compact`; BLAKE2b-512 (RFC 7693, unkeyed) is below, checked
//! against the RFC's own vector. `test/os-verify.sh` covers the same ground with the real
//! `minisign` tool as the signer.

use ed25519_compact::{KeyPair, Seed};
use std::io::Read;

pub struct TestKey {
    pair: KeyPair,
    pub id: [u8; 8],
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("/dev/urandom");
    b
}

pub fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

pub fn blake2b512(data: &[u8]) -> [u8; 64] {
    const IV: [u64; 8] = [
        0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
        0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
    ];
    const SIGMA: [[usize; 16]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
        [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
        [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
        [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
        [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
        [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
        [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
        [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
        [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    ];
    fn compress(h: &mut [u64; 8], block: &[u8; 128], t: u128, last: bool) {
        let mut m = [0u64; 16];
        for (w, c) in m.iter_mut().zip(block.chunks_exact(8)) {
            *w = u64::from_le_bytes(c.try_into().unwrap());
        }
        let mut v = [0u64; 16];
        v[..8].copy_from_slice(h);
        v[8..].copy_from_slice(&IV);
        v[12] ^= t as u64;
        v[13] ^= (t >> 64) as u64;
        if last {
            v[14] = !v[14];
        }
        for r in 0..12 {
            let s = &SIGMA[r % 10];
            let mut g = |a: usize, b: usize, c: usize, d: usize, x: u64, y: u64| {
                v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
                v[d] = (v[d] ^ v[a]).rotate_right(32);
                v[c] = v[c].wrapping_add(v[d]);
                v[b] = (v[b] ^ v[c]).rotate_right(24);
                v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
                v[d] = (v[d] ^ v[a]).rotate_right(16);
                v[c] = v[c].wrapping_add(v[d]);
                v[b] = (v[b] ^ v[c]).rotate_right(63);
            };
            g(0, 4, 8, 12, m[s[0]], m[s[1]]);
            g(1, 5, 9, 13, m[s[2]], m[s[3]]);
            g(2, 6, 10, 14, m[s[4]], m[s[5]]);
            g(3, 7, 11, 15, m[s[6]], m[s[7]]);
            g(0, 5, 10, 15, m[s[8]], m[s[9]]);
            g(1, 6, 11, 12, m[s[10]], m[s[11]]);
            g(2, 7, 8, 13, m[s[12]], m[s[13]]);
            g(3, 4, 9, 14, m[s[14]], m[s[15]]);
        }
        for i in 0..8 {
            h[i] ^= v[i] ^ v[i + 8];
        }
    }
    let mut h = IV;
    h[0] ^= 0x0101_0040; // 64-byte digest, no key, fanout and depth 1
    let mut done = 0usize;
    // Every block but the last is full; an empty input is one all-zero last block.
    while data.len() - done > 128 {
        let block: &[u8; 128] = data[done..done + 128].try_into().unwrap();
        done += 128;
        compress(&mut h, block, done as u128, false);
    }
    let mut block = [0u8; 128];
    block[..data.len() - done].copy_from_slice(&data[done..]);
    compress(&mut h, &block, data.len() as u128, true);
    let mut out = [0u8; 64];
    for (o, w) in out.chunks_exact_mut(8).zip(h) {
        o.copy_from_slice(&w.to_le_bytes());
    }
    out
}

impl TestKey {
    pub fn generate() -> TestKey {
        TestKey::generate_with_id(random())
    }

    pub fn generate_with_id(id: [u8; 8]) -> TestKey {
        TestKey { pair: KeyPair::from_seed(Seed::new(random())), id }
    }

    pub fn id_hex(&self) -> String {
        format!("{:016X}", u64::from_le_bytes(self.id))
    }

    pub fn public_base64(&self) -> String {
        let mut raw = b"Ed".to_vec();
        raw.extend_from_slice(&self.id);
        raw.extend_from_slice(self.pair.pk.as_ref());
        base64_encode(&raw)
    }

    pub fn public_file(&self) -> String {
        format!("untrusted comment: minisign public key {}\n{}\n", self.id_hex(), self.public_base64())
    }

    fn sign_as(&self, alg: &[u8; 2], signed: &[u8], comment: &str) -> String {
        let sig = self.pair.sk.sign(signed, None);
        let mut raw = alg.to_vec();
        raw.extend_from_slice(&self.id);
        raw.extend_from_slice(sig.as_ref());
        let mut global = sig.as_ref().to_vec();
        global.extend_from_slice(comment.as_bytes());
        let global = self.pair.sk.sign(&global, None);
        format!(
            "untrusted comment: signature from a test key\n{}\ntrusted comment: {}\n{}\n",
            base64_encode(&raw),
            comment,
            base64_encode(global.as_ref())
        )
    }

    /// A detached signature file for `data`, as `minisign -S` writes it.
    pub fn sign(&self, data: &[u8], comment: &str) -> String {
        self.sign_as(b"ED", &blake2b512(data), comment)
    }

    /// The legacy form (the file itself is signed, not its hash), which os-verify refuses.
    pub fn sign_legacy(&self, data: &[u8], comment: &str) -> String {
        self.sign_as(b"Ed", data, comment)
    }
}

#[test]
fn blake2b_matches_the_rfc_vector() {
    let want = "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d1\
                7d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923";
    assert_eq!(crate::sha256::hex(&blake2b512(b"abc")), want);
}

#[test]
fn base64_encode_round_trips_the_rfc_examples() {
    assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
    assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
}
