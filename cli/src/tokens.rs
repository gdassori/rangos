//! Private keys and tokens of a known form, in the files of a git repository (T09.17, D09.17):
//! what `rang remote` never sends. A password has no form and is not found.
//!
//! What was found is named by its kind, its file and its line. The secret itself is never part of
//! what is returned, so nobody can print it by mistake.
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

/// What follows the first characters of a token.
type Of = fn(u8) -> bool;
const WORD: Of = |b| b.is_ascii_alphanumeric();
const WORD_: Of = |b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
const CAPITAL: Of = |b| b.is_ascii_uppercase() || b.is_ascii_digit();
const BASE64: Of = |b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/';

/// The tokens: how each starts, how many characters follow at least, which ones, and whose it is.
const TOKENS: &[(&str, usize, Of, &str)] = &[
    ("ghp_", 36, WORD, "a GitHub token"),
    ("gho_", 36, WORD, "a GitHub token"),
    ("ghu_", 36, WORD, "a GitHub token"),
    ("ghs_", 36, WORD_, "a GitHub token"),
    ("ghr_", 36, WORD, "a GitHub token"),
    ("github_pat_", 60, WORD_, "a GitHub token"),
    ("glpat-", 20, WORD_, "a GitLab token"),
    ("sk-ant-", 24, WORD_, "an Anthropic key"),
    ("sk-proj-", 24, WORD_, "an OpenAI key"),
    ("sk-", 40, WORD, "an OpenAI key"),
    ("AKIA", 16, CAPITAL, "an AWS key"),
    ("ASIA", 16, CAPITAL, "an AWS key"),
    ("AIza", 35, WORD_, "a Google key"),
    ("xoxb-", 20, WORD_, "a Slack token"),
    ("xoxp-", 20, WORD_, "a Slack token"),
    ("xapp-", 20, WORD_, "a Slack token"),
    ("npm_", 36, WORD, "an npm token"),
    ("pypi-", 80, WORD_, "a PyPI token"),
    ("hf_", 30, WORD, "a Hugging Face token"),
    ("sk_live_", 20, WORD, "a Stripe key"),
    ("AGE-SECRET-KEY-", 50, WORD_, "a private key of age"),
];

/// The kind of secret a line holds.
fn in_line(line: &[u8]) -> Option<&'static str> {
    let at = |what: &str| line.windows(what.len()).position(|w| w == what.as_bytes());
    if at("-----BEGIN ").is_some_and(|n| line[n..].windows(11).any(|w| w == b"PRIVATE KEY")) || line.starts_with(b"PuTTY-User-Key-File-") {
        return Some("a private key");
    }
    // WireGuard: `PrivateKey = ` and 32 bytes in base64.
    if let Some((name, value)) = line.iter().position(|b| *b == b'=').map(|n| (line[..n].trim_ascii(), line[n + 1..].trim_ascii())) {
        let is = |what: &str| name.eq_ignore_ascii_case(what.as_bytes());
        if (is("PrivateKey") || is("PresharedKey")) && value.len() == 44 && value[43] == b'=' && value[..43].iter().all(|b| BASE64(*b)) {
            return Some("a WireGuard key");
        }
    }
    TOKENS.iter().find(|(start, least, of, _)| {
        line.windows(start.len()).enumerate().any(|(n, w)| {
            // `task-...` has no key of OpenAI in it.
            w == start.as_bytes() && !(n > 0 && WORD_(line[n - 1])) && line[n + start.len()..].iter().take_while(|b| of(**b)).count() >= *least
        })
    }).map(|t| t.3)
}

/// The first secret of a file: its line, counted from 1, and its kind.
pub fn find(bytes: &[u8]) -> Option<(usize, &'static str)> {
    bytes.split(|b| *b == b'\n').enumerate().find_map(|(n, line)| Some((n + 1, in_line(line)?)))
}

/// The secrets in `commit` and every one it has behind it, the messages included: a sentence for
/// each, without the secret. `git` makes a git for the repository, one that shows no replacement
/// for an object (`git replace`): what is sent is the object. An error if not all was looked at.
pub fn in_history(git: &dyn Fn() -> Command, commit: &str) -> Result<Vec<String>, String> {
    let out = |args: &[&str]| -> Result<String, String> {
        let o = git().args(args).stdin(Stdio::null()).output().map_err(|e| format!("git: {e}"))?;
        if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).into_owned()) } else { Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&o.stderr).trim())) }
    };
    // `<id>`, or `<id> <path>` of a directory or a file. The same content is there once.
    let objects = out(&["rev-list", "--objects", commit])?;
    let paths: BTreeMap<&str, &str> = objects.lines().map(|l| l.split_once(' ').unwrap_or((l, ""))).collect();
    let ids: String = paths.keys().flat_map(|id| [*id, "\n"]).collect();
    let mut cat = git().args(["cat-file", "--batch"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("git: {e}"))?;
    let (Some(mut to), Some(from)) = (cat.stdin.take(), cat.stdout.take()) else { return Err("git cat-file has no pipe".into()) };
    let feed = std::thread::spawn(move || to.write_all(ids.as_bytes()));
    let (mut from, mut found, mut seen) = (BufReader::new(from), Vec::new(), 0);
    loop {
        // `<id> <type> <size>`, the content, a line end.
        let mut head = String::new();
        if from.read_line(&mut head).map_err(|e| format!("git cat-file: {e}"))? == 0 {
            break;
        }
        let [id, kind, size] = head.split_whitespace().collect::<Vec<_>>()[..] else { return Err("git does not have all of its history".into()) };
        let mut bytes = vec![0; size.parse::<usize>().map_err(|_| "git cat-file says no size")? + 1];
        from.read_exact(&mut bytes).map_err(|e| format!("git cat-file: {e}"))?;
        seen += 1;
        if kind == "tree" {
            continue;
        }
        if let Some((line, what)) = find(&bytes) {
            found.push(if kind == "blob" {
                let of = out(&["log", "--format=%h", "--max-count=1", &format!("--find-object={id}"), commit])?;
                format!("{} has {what} in line {line} (commit {})", paths.get(id).unwrap_or(&"").replace(char::is_control, "?"), of.trim())
            } else {
                format!("the message of commit {} has {what}", &id[..10])
            });
        }
    }
    let _ = feed.join();
    if !cat.wait().is_ok_and(|s| s.success()) || seen != paths.len() {
        return Err("git cat-file did not show all of the history".into());
    }
    Ok(found)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A token of that kind. Put together here, so that no file of this repository has one.
    pub(crate) fn made(start: &str, n: usize) -> String {
        format!("{start}{}", "A1B2C3D4E5".repeat(9)[..n].to_string())
    }

    #[test]
    fn each_kind_is_found_and_what_is_shorter_or_part_of_a_word_is_not() {
        for (start, least, _, what) in TOKENS {
            let token = made(start, *least);
            for line in [format!("a\nkey = \"{token}\"\n"), format!("\nhttps://me:{token}@example.org"), format!("x\n{token}")] {
                assert_eq!(find(line.as_bytes()), Some((2, *what)), "{start}");
            }
            assert_eq!(find(made(start, least - 1).as_bytes()), None, "{start}");
            assert_eq!(find(format!("ta{token}").as_bytes()), None, "{start}");
        }
        for kind in ["", "RSA ", "EC ", "OPENSSH ", "ENCRYPTED "] {
            assert_eq!(find(format!("-----BEGIN {kind}PRIVATE {}-----", "KEY").as_bytes()), Some((1, "a private key")));
        }
        assert_eq!(find(format!("-----BEGIN PGP PRIVATE {} BLOCK-----", "KEY").as_bytes()), Some((1, "a private key")));
        assert_eq!(find(b"PuTTY-User-Key-File-3: ssh-ed25519"), Some((1, "a private key")));
        let wg = format!("{}=", "aB3/".repeat(11)[..43].to_string());
        for (line, is) in [(format!("PrivateKey = {wg}"), true), (format!("  presharedkey={wg} "), true), (format!("PublicKey = {wg}"), false), ("PrivateKey = /etc/key".into(), false)] {
            assert_eq!(find(line.as_bytes()), is.then_some((1, "a WireGuard key")), "{line}");
        }
        for fine in ["-----BEGIN CERTIFICATE-----", "-----BEGIN PUBLIC KEY-----", "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA me", "task-".repeat(20).as_str(), "password = hunter2", ""] {
            assert_eq!(find(fine.as_bytes()), None, "{fine}");
        }
    }
}
