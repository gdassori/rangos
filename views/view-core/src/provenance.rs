// SPDX-License-Identifier: Apache-2.0
//! Provenance header of an installed view (D07.11): `#! from <url> sha256=<hex>` among the
//! first comment lines. Its presence makes the view untrusted (`crate::imported`); `vw trust`
//! takes the line out after the person has read the file.
use std::io;

// The one of `rang`: neither has a dependency for it.
#[allow(dead_code)]
#[path = "../../../cli/src/sha256.rs"]
mod sha256;

/// The SHA-256 of `data`, as 64 lower-case hexadecimal digits.
pub fn sha256_hex(data: &[u8]) -> String {
    sha256::hex(data)
}

/// The provenance header for a view whose source has this SHA-256.
pub fn header(origin: &str, digest: &str) -> String {
    format!("#! from {origin} sha256={digest}\n")
}

/// The stored text of an installed view: the header first, then the source exactly as read.
pub fn add(src: &str, origin: &str, digest: &str) -> String {
    let mut out = header(origin, digest);
    out.push_str(src);
    out
}

/// Remove every `#! from ` line among the leading comment and blank lines. Returns the text
/// left and whether a line was removed; a `from` line after the view starts is left alone.
pub fn strip(src: &str) -> (String, bool) {
    fn is_from(line: &str) -> bool {
        line.trim_start().starts_with("#! from ")
    }
    let mut out = String::with_capacity(src.len());
    let mut removed = false;
    let mut leading = true;
    for line in src.split_inclusive('\n') {
        if leading {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                if is_from(line) {
                    removed = true;
                    continue;
                }
            } else {
                leading = false;
            }
        }
        out.push_str(line);
    }
    (out, removed)
}

/// Reads `from` to its end; the digest is the same as `sha256_hex` of the whole.
pub fn sha256_hex_of(from: &mut dyn io::Read) -> io::Result<String> {
    Ok(sha256::hex_of(from)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_known_hash() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let h = header("https://example.org/x.view", &sha256_hex(b"view \"X\"\n"));
        assert_eq!(h, "#! from https://example.org/x.view sha256=36de6e67f3afd7d434f94c37da0b1ba38d594af2b7ee498c4cfc5b154a5bd514\n");
        let src = "view \"X\"\n";
        let stored = add(src, "https://example.org/x.view", &sha256_hex(src.as_bytes()));
        assert_eq!(stored, format!("{h}{src}"));
        assert!(crate::imported(&stored));
    }

    #[test]
    fn strip_removes_only_a_leading_provenance_header() {
        let stored = "#! from https://example.org/x.view sha256=11\n# a note\n#! from https://example.org/x.view sha256=00\nview \"X\"\n";
        let (stripped, removed) = strip(&stored);
        assert!(removed);
        assert_eq!(stripped, "# a note\nview \"X\"\n");
        assert!(!crate::imported(&stripped));
        // A provenance-looking comment after the view line is not a header.
        let late = "view \"X\"\n#! from https://example.org/x sha256=00\n";
        assert_eq!(strip(late), (late.to_string(), false));
        let plain = "view \"X\"\n";
        assert_eq!(strip(plain), (plain.to_string(), false));
    }

    #[test]
    fn strip_keeps_a_file_without_final_newline() {
        let stored = "#! from file:///tmp/x.view sha256=00\nview \"X\"";
        assert_eq!(strip(stored), ("view \"X\"".to_string(), true));
    }
}
