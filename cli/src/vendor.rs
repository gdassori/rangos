//! Vendor apk repositories `ao` may add to the installed system (T06.1; D06.1 of
//! plan/design/06-agent.md, D05.7 of plan/design/05-software.md).
//!
//! A vendor repository puts a signing key into the trust of the whole system, so the set is
//! closed and compiled in: one entry today, the repository Claude Code is published in. An
//! entry names the package it is added for, the line for `/etc/apk/repositories`, and the
//! key: its file name, where it is downloaded from, and the SHA-256 it must have. The key is
//! never trusted for where it came from. It is downloaded by a process without privileges,
//! into memory; only bytes that hash to the pin are written under `/etc/apk/keys`, and a
//! file already there under that name must hash to the pin too. The pin is a line of
//! `keys/<name>/SHA256SUMS` in the source repository, read at build time.
use crate::{sha256, sub};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

pub const KEYS_DIR: &str = "/etc/apk/keys";
pub const REPOSITORIES: &str = "/etc/apk/repositories";

/// A signing key is a few hundred bytes; more than this is not one.
const KEY_MAX: usize = 16 * 1024;
/// The whole download of a key, name lookup included, may take this long.
const FETCH_TIMEOUT: Duration = Duration::from_secs(45);

pub struct Vendor {
    /// The package the repository is added for; `ao <package>` is what adds it.
    pub package: &'static str,
    /// The line of `/etc/apk/repositories`.
    pub repository: &'static str,
    /// The key's file name under `/etc/apk/keys`: apk finds the key of a signature by it.
    pub key_name: &'static str,
    pub key_url: &'static str,
    /// `keys/<name>/SHA256SUMS` of the source repository: "<sha256>  <key file name>".
    pin_file: &'static str,
    /// Run after the install, without privileges: the installed program must start.
    pub check: &'static [&'static str],
    /// Packages of the system's own repositories that are installed with it, in the same
    /// transaction and the same commit: what the program needs to do its work and its
    /// package does not name as a dependency.
    pub with: &'static [&'static str],
}

pub const VENDORS: &[Vendor] = &[Vendor {
    package: "claude-code",
    repository: "https://downloads.claude.ai/claude-code/apk/stable",
    key_name: "claude-code.rsa.pub",
    key_url: "https://downloads.claude.ai/keys/claude-code.rsa.pub",
    pin_file: include_str!("../../keys/claude-code/SHA256SUMS"),
    check: &["/usr/bin/claude", "--version"],
    // D06.1 (F54): the agent runs commands with bash, and starts without it.
    with: &["bash"],
}];

/// The vendor repository `name` comes from, if it comes from one.
pub fn of_package(name: &str) -> Option<&'static Vendor> {
    VENDORS.iter().find(|v| v.package == name)
}

/// The vendor repositories a list of package names needs, each once.
pub fn of_packages(names: &[String]) -> Vec<&'static Vendor> {
    VENDORS.iter().filter(|v| names.iter().any(|n| n == v.package)).collect()
}

/// `names` as an install takes them: after them, the packages their vendors say they are
/// installed with (`with`), each once. A name that is no vendor's package adds nothing.
pub fn with_companions(names: &[String]) -> Vec<String> {
    let mut all = names.to_vec();
    for v in of_packages(names) {
        for w in v.with {
            if !all.iter().any(|n| n == w) {
                all.push(w.to_string());
            }
        }
    }
    all
}

/// The SHA-256 of `name` in the text of a SHA256SUMS file, if it is listed there with a
/// well-formed one.
pub fn pin_in<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().find_map(|l| {
        let mut f = l.split_whitespace();
        let hash = f.next()?;
        let ok = hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c));
        (ok && f.next() == Some(name) && f.next().is_none()).then_some(hash)
    })
}

/// True if `repositories` (the bytes of `/etc/apk/repositories`) has `url` as a line of its
/// own. A commented-out line, or the URL with a tag in front, is not that. Bytes, not text:
/// the file is apk's, and apk does not ask it to be UTF-8.
pub fn has_line(repositories: &[u8], url: &str) -> bool {
    repositories.split(|b| *b == b'\n').any(|l| l.trim_ascii() == url.as_bytes())
}

/// `repositories` with `url` added as its last line. Every byte that was there stays.
pub fn with_line(repositories: &[u8], url: &str) -> Vec<u8> {
    let mut s = repositories.to_vec();
    if !s.is_empty() && !s.ends_with(b"\n") {
        s.push(b'\n');
    }
    s.extend_from_slice(url.as_bytes());
    s.push(b'\n');
    s
}

/// The bytes of `/etc/apk/repositories` for a look at them (the caller's half): empty when
/// the file is not there, an error when it is there and cannot be read. Never a guess.
pub fn repositories() -> Result<Vec<u8>, String> {
    match std::fs::read(REPOSITORIES) {
        Ok(bytes) => Ok(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("ao: {REPOSITORIES} cannot be read ({e}); nothing was changed")),
    }
}

/// The uid and gid of the account `nobody` in the text of `/etc/passwd`.
pub fn nobody_in(passwd: &str) -> Option<(u32, u32)> {
    passwd.lines().find_map(|l| {
        let mut f = l.split(':');
        if f.next()? != "nobody" {
            return None;
        }
        let uid = f.nth(1)?.parse().ok()?;
        let gid = f.next()?.parse().ok()?;
        (uid != 0).then_some((uid, gid))
    })
}

/// What is at the key's path on this system.
#[derive(Debug, PartialEq, Eq)]
pub enum KeyState {
    Missing,
    /// The file there hashes to the pin.
    Pinned,
    /// Something else is there: what to tell the user.
    Other(String),
}

impl Vendor {
    /// The pinned SHA-256 of the key. Empty only if the pin file of the source repository
    /// was broken at build time (a unit test refuses that); no key matches an empty pin.
    pub fn key_sha256(&self) -> &'static str {
        pin_in(self.pin_file, self.key_name).unwrap_or("")
    }

    pub fn key_path(&self) -> PathBuf {
        PathBuf::from(KEYS_DIR).join(self.key_name)
    }

    /// The host the repository and its key are fetched from, for messages.
    pub fn host(&self) -> &'static str {
        let rest = self.repository.split("://").nth(1).unwrap_or(self.repository);
        rest.split('/').next().unwrap_or(rest)
    }

    /// `Ok` if `key` is the pinned key, else what to tell the user.
    pub fn verify(&self, key: &[u8], from: &str) -> Result<(), String> {
        let got = sha256::hex(key);
        let want = self.key_sha256();
        if !want.is_empty() && got == want {
            return Ok(());
        }
        Err(format!(
            "ao: {from} is not the signing key pinned for the {} repository (sha256 {got}, pinned {want}); refused, nothing was changed",
            self.package
        ))
    }

    pub fn key_state(&self) -> KeyState {
        let path = self.key_path();
        match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => KeyState::Missing,
            // A path that is there and cannot be read as a file is not the pinned key.
            Err(e) => KeyState::Other(format!(
                "ao: {} cannot be read ({e}), so it is not known to be the signing key pinned for the {} repository; refused, nothing was changed",
                path.display(),
                self.package
            )),
            Ok(bytes) => match self.verify(&bytes, &path.display().to_string()) {
                Ok(()) => KeyState::Pinned,
                Err(msg) => KeyState::Other(msg),
            },
        }
    }

    /// Downloads the key and checks it against the pin; the bytes of the pinned key, or
    /// what to tell the user. With `unprivileged` (the root half) the download runs as
    /// `nobody`: root only reads what that process writes to a pipe, and hashes it.
    pub fn fetch_key(&self, unprivileged: bool) -> Result<Vec<u8>, String> {
        let offline = || format!("ao: offline: {} cannot be reached for the key of the {} repository; nothing was changed", self.host(), self.package);
        let mut c = Command::new("wget");
        c.args(["-q", "-T", "20", "-O", "-", self.key_url]).env_clear().env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").current_dir("/").stderr(Stdio::null());
        if unprivileged {
            let (uid, gid) = nobody_in(&std::fs::read_to_string("/etc/passwd").unwrap_or_default()).unwrap_or((65534, 65534));
            c.uid(uid).gid(gid);
        }
        let key = match sub::capture(&mut c, KEY_MAX, FETCH_TIMEOUT) {
            Some((true, key)) if !key.is_empty() => key,
            _ => return Err(offline()),
        };
        if key.len() > KEY_MAX {
            return Err(format!("ao: what {} answered for the key of the {} repository is not a key (too large); refused, nothing was changed", self.host(), self.package));
        }
        self.verify(&key, &format!("the key downloaded from {}", self.host()))?;
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_vendor_has_a_well_formed_pin_and_plain_names() {
        for v in VENDORS {
            let pin = v.key_sha256();
            assert_eq!(pin.len(), 64, "{}: no pin for {} in its SHA256SUMS", v.package, v.key_name);
            assert!(crate::pkg::valid_name(v.package));
            assert!(v.with.iter().all(|w| crate::pkg::valid_name(w) && of_package(w).is_none()));
            assert!(v.repository.starts_with("https://") && v.key_url.starts_with("https://"));
            assert!(!v.repository.contains(char::is_whitespace) && !v.repository.contains('#'));
            assert!(!v.key_name.contains('/') && v.key_name.ends_with(".rsa.pub"));
            assert!(v.key_url.ends_with(v.key_name) && v.key_url.contains(v.host()));
            assert!(v.check[0].starts_with('/'));
        }
        assert_eq!(VENDORS[0].host(), "downloads.claude.ai");
    }

    #[test]
    fn the_pin_is_read_from_a_sums_file() {
        let h = "a".repeat(64);
        assert_eq!(pin_in(&format!("{h}  k.rsa.pub\n"), "k.rsa.pub"), Some(h.as_str()));
        assert_eq!(pin_in(&format!("# note\n{h}  other.rsa.pub\n{h}  k.rsa.pub\n"), "k.rsa.pub"), Some(h.as_str()));
        assert_eq!(pin_in(&format!("{h}  other.rsa.pub\n"), "k.rsa.pub"), None);
        // not a SHA-256: too short, upper case, not hexadecimal; or more than one name
        assert_eq!(pin_in(&format!("{}  k.rsa.pub\n", "a".repeat(63)), "k.rsa.pub"), None);
        assert_eq!(pin_in(&format!("{}  k.rsa.pub\n", "A".repeat(64)), "k.rsa.pub"), None);
        assert_eq!(pin_in(&format!("{}  k.rsa.pub\n", "g".repeat(64)), "k.rsa.pub"), None);
        assert_eq!(pin_in(&format!("{h}  k.rsa.pub  x\n"), "k.rsa.pub"), None);
        assert_eq!(pin_in("", "k.rsa.pub"), None);
    }

    #[test]
    fn only_the_pinned_bytes_are_the_key() {
        // A vendor whose pin is the SHA-256 of "abc".
        let v = Vendor {
            package: "demo",
            repository: "https://repo.example/apk/stable",
            key_name: "demo.rsa.pub",
            key_url: "https://repo.example/keys/demo.rsa.pub",
            pin_file: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  demo.rsa.pub\n",
            check: &["/usr/bin/demo", "--version"],
            with: &[],
        };
        assert!(v.verify(b"abc", "the key").is_ok());
        for wrong in [&b"abd"[..], b"", b"abc\n", b" abc"] {
            let e = v.verify(wrong, "the key downloaded from repo.example").unwrap_err();
            assert!(e.starts_with("ao: the key downloaded from repo.example is not the signing key pinned for the demo repository"), "{e}");
            assert!(e.ends_with("refused, nothing was changed") && !e.contains('\n'), "{e}");
        }
        // A broken pin file matches nothing, not everything.
        let broken = Vendor { pin_file: "", ..v };
        assert_eq!(broken.key_sha256(), "");
        assert!(broken.verify(b"abc", "the key").is_err());
        assert!(broken.verify(b"", "the key").is_err());
    }

    #[test]
    fn the_repository_line_is_found_and_added_once() {
        let url = "https://repo.example/apk/stable";
        let line = format!("{url}\n");
        let base = b"https://mirror.example/v3/main\nhttps://mirror.example/v3/community\n";
        assert!(!has_line(base, url));
        let added = with_line(base, url);
        assert_eq!(added, [&base[..], line.as_bytes()].concat());
        assert!(has_line(&added, url));
        // a file without a final newline, and an empty one
        assert_eq!(with_line(b"https://mirror.example/v3/main", url), format!("https://mirror.example/v3/main\n{url}\n").into_bytes());
        assert_eq!(with_line(b"", url), line.as_bytes());
        // neither a comment, a tagged line nor a longer URL is the line
        assert!(!has_line(format!("#{url}\n").as_bytes(), url));
        assert!(!has_line(format!("@vendor {url}\n").as_bytes(), url));
        assert!(!has_line(format!("{url}/extra\n").as_bytes(), url));
        assert!(has_line(format!("  {url}  \r\n").as_bytes(), url));
    }

    #[test]
    fn a_repositories_file_that_is_not_utf8_keeps_every_byte() {
        // apk reads the file as bytes: a comment in another encoding is a valid file.
        let url = "https://repo.example/apk/stable";
        let base = b"# caf\xe9 \xff\xfe\nhttps://mirror.example/v3/main";
        assert!(String::from_utf8(base.to_vec()).is_err());
        assert!(!has_line(base, url));
        let added = with_line(base, url);
        assert!(added.starts_with(base));
        assert_eq!(&added[base.len()..], format!("\n{url}\n").as_bytes());
        assert!(has_line(&added, url) && has_line(&added, "https://mirror.example/v3/main"));
    }

    #[test]
    fn nobody_is_looked_up_and_is_never_root() {
        let passwd = "root:x:0:0:root:/root:/bin/sh\nnobody:x:65534:65534:nobody:/:/sbin/nologin\n";
        assert_eq!(nobody_in(passwd), Some((65534, 65534)));
        assert_eq!(nobody_in("nobody:x:0:0::/:/bin/sh\n"), None);
        assert_eq!(nobody_in("root:x:0:0:root:/root:/bin/sh\n"), None);
        assert_eq!(nobody_in("nobody:x:abc:1::/:/bin/sh\n"), None);
    }

    #[test]
    fn packages_are_matched_to_their_vendor() {
        let names: Vec<String> = ["htop", "claude-code"].iter().map(|s| s.to_string()).collect();
        assert_eq!(of_packages(&names).len(), 1);
        assert_eq!(of_packages(&names[..1]).len(), 0);
        assert!(of_package("claude-code").is_some() && of_package("claude").is_none());
    }

    #[test]
    fn a_vendor_package_brings_what_it_is_installed_with_once() {
        let names = |l: &[&str]| l.iter().map(|n| n.to_string()).collect::<Vec<String>>();
        assert_eq!(with_companions(&names(&["claude-code"])), names(&["claude-code", "bash"]));
        assert_eq!(with_companions(&names(&["bash", "claude-code"])), names(&["bash", "claude-code"]));
        assert_eq!(with_companions(&names(&["htop", "claude-code", "jq"])), names(&["htop", "claude-code", "jq", "bash"]));
        assert_eq!(with_companions(&names(&["htop", "bash"])), names(&["htop", "bash"]));
        assert_eq!(with_companions(&names(&["claude-code", "bash"])), with_companions(&with_companions(&names(&["claude-code"]))));
    }
}
