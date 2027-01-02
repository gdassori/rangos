//! A PNG writer with its own deflate, so that the bytes depend on nothing but this file:
//! 8-bit RGB, every row with the filter Up, one block with dynamic Huffman codes.

const WINDOW: usize = 32768;
const MAX_MATCH: usize = 258;
const CHAIN: usize = 24;

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
const CLEN_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

#[derive(Clone, Copy)]
enum Token {
    Literal(u8),
    Match(u16, u16),
}

fn tokens(data: &[u8]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut head = vec![usize::MAX; 1 << 15];
    let mut prev = vec![usize::MAX; WINDOW];
    let hash = |i: usize| -> usize {
        ((data[i] as usize) << 10 ^ (data[i + 1] as usize) << 5 ^ data[i + 2] as usize) & 0x7fff
    };
    let mut i = 0;
    while i < data.len() {
        let (mut best_len, mut best_dist) = (0usize, 0usize);
        if i + 3 <= data.len() {
            let limit = MAX_MATCH.min(data.len() - i);
            let mut at = head[hash(i)];
            let mut tries = CHAIN;
            while at != usize::MAX && i - at <= WINDOW && tries > 0 {
                let mut n = 0;
                while n < limit && data[at + n] == data[i + n] {
                    n += 1;
                }
                if n > best_len {
                    best_len = n;
                    best_dist = i - at;
                    if n == limit {
                        break;
                    }
                }
                at = prev[at % WINDOW];
                tries -= 1;
            }
        }
        let step = if best_len >= 3 {
            out.push(Token::Match(best_len as u16, best_dist as u16));
            best_len
        } else {
            out.push(Token::Literal(data[i]));
            1
        };
        for j in i..i + step {
            if j + 3 <= data.len() {
                let h = hash(j);
                prev[j % WINDOW] = head[h];
                head[h] = j;
            }
        }
        i += step;
    }
    out
}

/// Code lengths of a Huffman code for the counts, none longer than `limit`. A symbol that
/// does not occur gets 0; there are always at least two codes, so that the code is complete.
fn lengths(counts: &[u32], limit: usize) -> Vec<u8> {
    let mut counts = counts.to_vec();
    let mut used = counts.iter().filter(|&&c| c > 0).count();
    let mut i = 0;
    while used < 2 {
        if counts[i] == 0 {
            counts[i] = 1;
            used += 1;
        }
        i += 1;
    }
    // (count, symbol) sorted: ties are settled by the symbol, so the result is one.
    let mut order: Vec<usize> = (0..counts.len()).filter(|&s| counts[s] > 0).collect();
    order.sort_by_key(|&s| (counts[s], s));
    // Two queues: the leaves in order, and the inner nodes, which come out in order too.
    let n = order.len();
    let mut weight: Vec<u64> = order.iter().map(|&s| counts[s] as u64).collect();
    let mut parent = vec![usize::MAX; 2 * n - 1];
    let (mut leaf, mut inner) = (0, n);
    for node in n..2 * n - 1 {
        let mut take = || {
            let from_leaf = leaf < n && (inner >= weight.len() || weight[leaf] <= weight[inner]);
            if from_leaf {
                leaf += 1;
                leaf - 1
            } else {
                inner += 1;
                inner - 1
            }
        };
        let a = take();
        let b = take();
        weight.push(weight[a] + weight[b]);
        parent[a] = node;
        parent[b] = node;
    }
    let mut depth = vec![0usize; 2 * n - 1];
    for node in (0..2 * n - 2).rev() {
        depth[node] = depth[parent[node]] + 1;
    }
    // How many codes of each length; what is too long is folded in and the sum repaired.
    let mut per = vec![0u32; limit + 1];
    for d in &depth[..n] {
        per[(*d).min(limit)] += 1;
    }
    let mut total: u64 = (1..=limit).map(|l| (per[l] as u64) << (limit - l)).sum();
    while total > 1u64 << limit {
        per[limit] -= 1;
        for l in (1..limit).rev() {
            if per[l] > 0 {
                per[l] -= 1;
                per[l + 1] += 2;
                break;
            }
        }
        total -= 1;
    }
    // The rarest symbols get the longest codes.
    let mut out = vec![0u8; counts.len()];
    let mut at = 0;
    for l in (1..=limit).rev() {
        for _ in 0..per[l] {
            out[order[at]] = l as u8;
            at += 1;
        }
    }
    out
}

fn codes(lengths: &[u8]) -> Vec<u16> {
    let mut per = [0u16; 16];
    for &l in lengths {
        per[l as usize] += 1;
    }
    per[0] = 0;
    let mut next = [0u16; 16];
    let mut code = 0u16;
    for l in 1..16 {
        code = (code + per[l - 1]) << 1;
        next[l] = code;
    }
    lengths
        .iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next[l as usize];
            next[l as usize] += 1;
            c.reverse_bits() >> (16 - l)
        })
        .collect()
}

struct Bits {
    out: Vec<u8>,
    hold: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, value: u32, bits: u32) {
        self.hold |= (value as u64) << self.n;
        self.n += bits;
        while self.n >= 8 {
            self.out.push(self.hold as u8);
            self.hold >>= 8;
            self.n -= 8;
        }
    }
}

fn symbol(base: &[u16], value: u16) -> usize {
    base.iter().rposition(|&b| b <= value).unwrap()
}

pub fn deflate(data: &[u8]) -> Vec<u8> {
    let toks = tokens(data);
    let mut lit = [0u32; 286];
    let mut dist = [0u32; 30];
    lit[256] = 1;
    for t in &toks {
        match *t {
            Token::Literal(b) => lit[b as usize] += 1,
            Token::Match(l, d) => {
                lit[257 + symbol(&LEN_BASE, l)] += 1;
                dist[symbol(&DIST_BASE, d)] += 1;
            }
        }
    }
    let (lit_len, dist_len) = (lengths(&lit, 15), lengths(&dist, 15));
    let (lit_code, dist_code) = (codes(&lit_len), codes(&dist_len));
    let all: Vec<u8> = lit_len.iter().chain(dist_len.iter()).copied().collect();
    let mut clen = [0u32; 19];
    for &l in &all {
        clen[l as usize] += 1;
    }
    let clen_len = lengths(&clen, 7);
    let clen_code = codes(&clen_len);

    let mut b = Bits { out: Vec::new(), hold: 0, n: 0 };
    b.put(1, 1); // the last block
    b.put(2, 2); // dynamic codes
    b.put(286 - 257, 5);
    b.put(30 - 1, 5);
    b.put(19 - 4, 4);
    for &s in &CLEN_ORDER {
        b.put(clen_len[s] as u32, 3);
    }
    for &l in &all {
        b.put(clen_code[l as usize] as u32, clen_len[l as usize] as u32);
    }
    for t in &toks {
        match *t {
            Token::Literal(v) => b.put(lit_code[v as usize] as u32, lit_len[v as usize] as u32),
            Token::Match(l, d) => {
                let s = symbol(&LEN_BASE, l);
                b.put(lit_code[257 + s] as u32, lit_len[257 + s] as u32);
                b.put((l - LEN_BASE[s]) as u32, LEN_EXTRA[s] as u32);
                let s = symbol(&DIST_BASE, d);
                b.put(dist_code[s] as u32, dist_len[s] as u32);
                b.put((d - DIST_BASE[s]) as u32, DIST_EXTRA[s] as u32);
            }
        }
    }
    b.put(lit_code[256] as u32, lit_len[256] as u32);
    if b.n > 0 {
        b.put(0, 8 - b.n);
    }
    b.out
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5000) {
        for &v in chunk {
            a += v as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &v in data {
        crc ^= v as u32;
        for _ in 0..8 {
            crc = if crc & 1 == 1 { crc >> 1 ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend((body.len() as u32).to_be_bytes());
    let from = out.len();
    out.extend(kind);
    out.extend(body);
    let crc = crc32(&out[from..]);
    out.extend(crc.to_be_bytes());
}

/// An opaque 8-bit RGB picture as a PNG file.
pub fn encode(width: usize, height: usize, rgb: &[u8]) -> Vec<u8> {
    let row = width * 3;
    let mut raw = Vec::with_capacity((row + 1) * height);
    for y in 0..height {
        raw.push(2); // Up
        for x in 0..row {
            let above = if y == 0 { 0 } else { rgb[(y - 1) * row + x] };
            raw.push(rgb[y * row + x].wrapping_sub(above));
        }
    }
    let mut z = vec![0x78, 0xda];
    z.extend(deflate(&raw));
    z.extend(adler32(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    head.extend((width as u32).to_be_bytes());
    head.extend((height as u32).to_be_bytes());
    head.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &head);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small inflate, for the tests only: what deflate wrote is read back.
    fn inflate(data: &[u8]) -> Vec<u8> {
        struct In<'a>(&'a [u8], usize);
        impl In<'_> {
            fn bits(&mut self, n: u32) -> u32 {
                let mut v = 0;
                for i in 0..n {
                    v |= ((self.0[self.1 / 8] >> (self.1 % 8) & 1) as u32) << i;
                    self.1 += 1;
                }
                v
            }
            fn symbol(&mut self, lengths: &[u8]) -> usize {
                let codes = codes(lengths);
                let (mut code, mut len) = (0u16, 0u8);
                loop {
                    code |= (self.bits(1) as u16) << len;
                    len += 1;
                    if let Some(s) = (0..lengths.len()).find(|&s| lengths[s] == len && codes[s] == code) {
                        return s;
                    }
                    assert!(len < 16, "no such code");
                }
            }
        }
        let mut r = In(data, 0);
        assert_eq!((r.bits(1), r.bits(2)), (1, 2));
        let (hlit, hdist, hclen) = (r.bits(5) as usize + 257, r.bits(5) as usize + 1, r.bits(4) as usize + 4);
        let mut clen = [0u8; 19];
        for &s in &CLEN_ORDER[..hclen] {
            clen[s] = r.bits(3) as u8;
        }
        let all: Vec<u8> = (0..hlit + hdist).map(|_| r.symbol(&clen) as u8).collect();
        let (lit, dist) = all.split_at(hlit);
        let mut out = Vec::new();
        loop {
            let s = r.symbol(lit);
            if s < 256 {
                out.push(s as u8);
            } else if s == 256 {
                return out;
            } else {
                let len = LEN_BASE[s - 257] as usize + r.bits(LEN_EXTRA[s - 257] as u32) as usize;
                let d = r.symbol(dist);
                let back = DIST_BASE[d] as usize + r.bits(DIST_EXTRA[d] as u32) as usize;
                for _ in 0..len {
                    out.push(out[out.len() - back]);
                }
            }
        }
    }

    #[test]
    fn what_is_deflated_comes_back() {
        let mut data = vec![0u8; 3000];
        let mut a = 1u32;
        for i in 0..4000 {
            a = a.wrapping_mul(1664525).wrapping_add(1013904223);
            data.push(if i % 7 < 3 { (a >> 24) as u8 } else { (i % 5) as u8 });
        }
        data.extend(vec![7u8; 1000]);
        for d in [&data[..], &[][..], &[5][..], &[0; 70000][..]] {
            assert_eq!(inflate(&deflate(d)), d);
        }
    }

    #[test]
    fn the_checksums_are_the_known_ones() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn no_code_is_longer_than_its_limit_and_the_code_is_complete() {
        let counts: Vec<u32> = (0..40).map(|i| 1u32 << (i % 30)).collect();
        for limit in [7, 15] {
            let l = lengths(&counts[..if limit == 7 { 19 } else { 40 }], limit);
            assert!(l.iter().all(|&v| v as usize <= limit && v > 0));
            let kraft: u64 = l.iter().map(|&v| 1u64 << (limit - v as usize)).sum();
            assert_eq!(kraft, 1 << limit);
        }
        assert_eq!(lengths(&[0, 0, 9, 0], 15).iter().filter(|&&v| v == 1).count(), 2);
    }
}
