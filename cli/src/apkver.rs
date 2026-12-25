//! apk's package version ordering, for `rang audit` (T09.6, D09.10): "is the installed
//! version below the version that fixes it" must be answered exactly as apk would.
//!
//! This is our own implementation, not a call to `apk version -t`: the same comparison
//! also runs in CI on a machine without apk (the scan of the SBOMs). It is checked against
//! the real thing: the test `matches_apk_version_t` runs `apk version -t` on every pair of
//! `CASES` and requires the same answer, and it must run wherever the build does
//! (`./build.sh cli` runs `cargo test` in the Alpine build container). `TABLE` holds answers
//! recorded from apk-tools 3.0.12, for machines without apk.
//!
//! A version is `digits{.digits}[letter]{_suffix[digits]}[~hash][-r<digits>]`. Tokens are
//! compared left to right:
//!   - the first number, a suffix number and the revision: as numbers;
//!   - a later number: as a number, unless either side starts with `0`, then as text;
//!   - a letter: by its byte; a commit hash: as text;
//!   - a suffix: alpha < beta < pre < rc < (none) < cvs < svn < git < hg < p.
//!
//! When one version ends first, the longer one is greater, unless what it has more is a
//! pre-release suffix (`_alpha`, `_beta`, `_pre`, `_rc`); when the two continue with tokens
//! of different kinds, the kind decides (number > letter > suffix > ... > revision).
//!
//! A string that is not a version compares with nothing (`None`), as `apk version -t`
//! prints nothing and exits 1.
use std::cmp::Ordering;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind {
    InitialDigit,
    Digit,
    Letter,
    Suffix,
    SuffixNo,
    CommitHash,
    RevisionNo,
    End,
    Invalid,
}

/// Suffix ranks; `NONE` is where a version without a suffix sits.
const SUFFIXES: [&str; 10] = ["alpha", "beta", "pre", "rc", "", "cvs", "svn", "git", "hg", "p"];
const SUFFIX_NONE: u64 = 4;

struct Tokens<'a> {
    rest: &'a [u8],
    kind: Kind,
    /// Number of a digit token, rank of a suffix.
    number: u64,
    /// The token's own text (digits, the letter, the hash).
    text: &'a [u8],
}

impl<'a> Tokens<'a> {
    fn first(v: &'a str) -> Self {
        let mut t = Tokens { rest: v.as_bytes(), kind: Kind::InitialDigit, number: 0, text: b"" };
        t.digits();
        t
    }

    /// Takes the digits at the front of `rest`. No digit, or a number that does not fit in
    /// 64 bits, makes the version invalid.
    fn digits(&mut self) {
        let n = self.rest.iter().take_while(|c| c.is_ascii_digit()).count();
        let (d, rest) = self.rest.split_at(n);
        self.text = d;
        self.rest = rest;
        let mut v: Option<u64> = if n == 0 { None } else { Some(0) };
        for &c in d {
            v = v.and_then(|v| v.checked_mul(10)).and_then(|v| v.checked_add(u64::from(c - b'0')));
        }
        match v {
            Some(v) => self.number = v,
            None => self.kind = Kind::Invalid,
        }
    }

    fn next(&mut self) {
        let Some(&c) = self.rest.first() else {
            self.kind = Kind::End;
            return;
        };
        let prev = self.kind;
        self.kind = Kind::Invalid;
        match c {
            b'a'..=b'z' if prev <= Kind::Digit => {
                self.text = &self.rest[..1];
                self.rest = &self.rest[1..];
                self.kind = Kind::Letter;
            }
            b'.' if prev <= Kind::Digit => {
                self.rest = &self.rest[1..];
                self.kind = Kind::Digit;
                self.digits();
            }
            b'0'..=b'9' if prev <= Kind::Digit => {
                self.kind = Kind::Digit;
                self.digits();
            }
            b'0'..=b'9' if prev == Kind::Suffix => {
                self.kind = Kind::SuffixNo;
                self.digits();
            }
            b'_' if prev <= Kind::SuffixNo => {
                let body = &self.rest[1..];
                let n = body.iter().take_while(|c| c.is_ascii_lowercase()).count();
                let name = &body[..n];
                // "" is the rank of "no suffix", not a suffix one can write.
                if let Some(rank) = SUFFIXES.iter().position(|s| !s.is_empty() && s.as_bytes() == name) {
                    self.number = rank as u64;
                    self.text = name;
                    self.rest = &body[n..];
                    self.kind = Kind::Suffix;
                }
            }
            b'~' if prev < Kind::CommitHash => {
                let body = &self.rest[1..];
                let n = body.iter().take_while(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')).count();
                if n > 0 {
                    self.text = &body[..n];
                    self.rest = &body[n..];
                    self.kind = Kind::CommitHash;
                }
            }
            b'-' if prev < Kind::RevisionNo && self.rest.starts_with(b"-r") => {
                self.rest = &self.rest[2..];
                self.kind = Kind::RevisionNo;
                self.digits();
            }
            _ => {}
        }
    }

    fn pre_release(&self) -> bool {
        self.kind == Kind::Suffix && self.number < SUFFIX_NONE
    }
}

fn token_cmp(a: &Tokens, b: &Tokens) -> Ordering {
    match a.kind {
        Kind::Digit if a.text.first() == Some(&b'0') || b.text.first() == Some(&b'0') => a.text.cmp(b.text),
        Kind::InitialDigit | Kind::Digit | Kind::SuffixNo | Kind::RevisionNo | Kind::Suffix => a.number.cmp(&b.number),
        _ => a.text.cmp(b.text),
    }
}

/// True if `v` is a version apk accepts.
pub fn valid(v: &str) -> bool {
    let mut t = Tokens::first(v);
    while t.kind < Kind::End {
        t.next();
    }
    t.kind == Kind::End
}

/// Orders two versions as `apk version -t <a> <b>` does; `None` if either is not a version.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    if !valid(a) || !valid(b) {
        return None;
    }
    let (mut ta, mut tb) = (Tokens::first(a), Tokens::first(b));
    while ta.kind == tb.kind && ta.kind < Kind::End {
        let r = token_cmp(&ta, &tb);
        if r != Ordering::Equal {
            return Some(r);
        }
        ta.next();
        tb.next();
    }
    Some(if ta.kind == tb.kind {
        Ordering::Equal
    } else if ta.pre_release() {
        Ordering::Less
    } else if tb.pre_release() {
        Ordering::Greater
    } else {
        // The kind that comes earlier in a version is the greater one: 1.0.1 > 1.0a > 1.0-r1 > 1.0.
        tb.kind.cmp(&ta.kind)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// Answers recorded from `apk version -t <a> <b>` of apk-tools 3.0.12 ("!": it prints
    /// nothing and exits 1). The cross-check below needs apk; this table does not.
    const TABLE: &[(&str, &str, char)] = &[
        ("1.0", "1.0-r0", '<'),
        ("1.0-r0", "1.0-r1", '<'),
        ("1.0-r9", "1.0-r10", '<'),
        ("1.0_rc1", "1.0", '<'),
        ("1.0_p1", "1.0", '>'),
        ("1.0a", "1.0", '>'),
        ("1.0", "1.0.0", '<'),
        ("1.01", "1.1", '<'),
        ("1.10", "1.9", '>'),
        ("1.0_alpha", "1.0_beta", '<'),
        ("1.0_pre1", "1.0_rc1", '<'),
        ("1.0_git20200101", "1.0", '>'),
        ("1.0_p1", "1.0-r5", '>'),
        ("1.0~abc", "1.0", '>'),
        ("0", "0.1", '<'),
        ("0", "0", '='),
        ("1.0", "bogus", '!'),
        ("bogus", "1.0", '!'),
        ("1.0_foo", "1.0", '!'),
        ("1.0-r1", "1.0.1", '<'),
        ("1.0b", "1.0a", '>'),
        ("1.0_rc1_p1", "1.0_rc1", '>'),
        ("1.0_rc", "1.0_rc0", '<'),
        ("3.5.10-r0", "3.5.9-r0", '>'),
        ("1.2.3", "1.2.3_p0", '<'),
        ("1", "1.0", '<'),
        ("1.0.0", "1.0a", '>'),
        ("1.0_p1-r0", "1.0_p1", '>'),
        ("1a", "1.1", '<'),
        ("1.002", "1.2", '<'),
        ("1.02", "1.1", '<'),
        ("1.02", "1.010", '>'),
        ("1.0_cvs", "1.0_svn", '<'),
        ("1.0_hg", "1.0_p", '<'),
        ("1.0~abc", "1.0~abd", '<'),
        ("1.0~abc-r1", "1.0-r1", '>'),
        ("1.0-r01", "1.0-r1", '='),
        ("01.0", "1.0", '='),
        ("1..0", "1.0", '!'),
        ("1.0-", "1.0", '!'),
        ("1.0-r", "1.0-r0", '!'),
        ("1.0-1", "1.0", '!'),
        ("1.0_", "1.0", '!'),
        ("1.0~ABC", "1.0", '!'),
        ("1.0~abg", "1.0", '!'),
        ("1.0a1", "1.0", '!'),
        ("1.0ab", "1.0", '!'),
        ("1.0_rc1.2", "1.0", '!'),
        ("1.0_rc_p1", "1.0_rc", '>'),
        ("1.0-r1_p1", "1.0", '!'),
        ("1.0~abc_p1", "1.0", '!'),
        ("1.0_p1~abc", "1.0_p1", '>'),
        ("1.0a_rc1", "1.0a", '<'),
        ("1.0-r1~abc", "1.0", '!'),
        ("1.0A", "1.0", '!'),
        ("1.0_P1", "1.0", '!'),
        ("1.0_p", "1.0_p0", '<'),
        ("1.0_p01", "1.0_p1", '='),
        ("99999999999999999999", "1", '!'),
        ("18446744073709551616", "0", '!'),
        ("1.0-r99999999999999999999", "1.0-r1", '!'),
        ("a", "1", '!'),
        (".1", "1", '!'),
        ("1.", "1", '!'),
        ("1.0~", "1.0", '!'),
        ("1.0_pre", "1.0_p", '<'),
        ("1.0_alpha_beta", "1.0_alpha", '<'),
        ("1.0_alpha1", "1.0_alpha01", '='),
        ("1.0~0a", "1.0~a", '<'),
        ("1.0", "1.0~abc-r0", '<'),
        ("v1.0", "1.0", '!'),
        ("1.0+1", "1.0", '!'),
        ("1.0.a", "1.0", '!'),
        ("1.0_git", "1.0_git0", '<'),
        ("1.0z", "1.0.1", '<'),
        ("1.0a-r1", "1.0-r2", '>'),
        ("1.00", "1.0", '>'),
        ("1.0.00", "1.0.0", '>'),
        ("", "1.0", '!'),
    ];

    /// Versions for the cross-check with apk. Every pair of the valid ones is asked, each
    /// with itself too, one way round: the build runs this, apk is started once per pair, and
    /// `an_order_and_its_reverse_agree` holds our answers the other way round to the same.
    /// Every invalid one is asked against two valid ones, both ways round (an invalid version
    /// has one answer whatever it is compared with).
    const CASES: &[&str] = &[
        "0", "1", "01", "1.0", "1.00", "1.0.0", "1.1", "1.01", "1.010", "1.02", "1.9", "1.10", "1.0a", "1.0z",
        "1.0_alpha", "1.0_alpha_beta", "1.0_beta", "1.0_pre", "1.0_rc", "1.0_rc1", "1.0_rc1_p1", "1.0_rc_p1",
        "1.0_cvs", "1.0_git", "1.0_git20200101", "1.0_hg", "1.0_p", "1.0_p1", "1.0_p01", "1.0_p1-r0", "1.0a_rc1",
        "1.0a-r1", "1.0~abc", "1.0~abd", "1.0~0a", "1.0~abc-r1", "1.0_p1~abc", "1.0-r0", "1.0-r1", "1.0-r01",
        "1.0-r10", "1.38.0-r13", "1.38.0-r14", "3.5.9-r0", "3.5.10-r0", "1.1.1j-r0", "2.9.4_p20210505-r0",
        "20261020-r0", "18446744073709551615",
        "18446744073709551616", "", "bogus", "v1.0", "1..0", "1.", ".1", "1.0-", "1.0-r", "1.0-1", "1.0_", "1.0_foo",
        "1.0_P1", "1.0A", "1.0ab", "1.0a1", "1.0.a", "1.0+1", "1.0~", "1.0~ABC", "1.0~abg", "1.0_rc1.2",
        "1.0-r1_p1", "1.0~abc_p1", "1.0-r1~abc", "1.0 ", "1.0-r1-r2", "1.0~abc~abd",
    ];
    /// The two valid versions every invalid one is paired with.
    const PARTNERS: [&str; 2] = ["1.0", "1.0_rc1-r1"];

    fn sign(o: Option<Ordering>) -> char {
        match o {
            Some(Ordering::Less) => '<',
            Some(Ordering::Equal) => '=',
            Some(Ordering::Greater) => '>',
            None => '!',
        }
    }

    #[test]
    fn recorded_answers() {
        for &(a, b, want) in TABLE {
            assert_eq!(sign(compare(a, b)), want, "{a:?} against {b:?}");
        }
    }

    #[test]
    fn an_order_and_its_reverse_agree() {
        for a in CASES {
            for b in CASES {
                assert_eq!(compare(a, b), compare(b, a).map(Ordering::reverse), "{a:?} against {b:?}");
            }
            if valid(a) {
                assert_eq!(compare(a, a), Some(Ordering::Equal), "{a:?}");
            }
        }
    }

    /// What `apk version -t <a> <b>` says: its one character, or '!' when it prints nothing
    /// and exits non-zero. `None` when apk cannot be started at all.
    fn apk_says(apk: &str, a: &str, b: &str) -> Option<char> {
        let out = Command::new(apk).args(["version", "-t", "--", a, b]).output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        Some(match (out.status.success(), text.trim()) {
            (true, "<") => '<',
            (true, "=") => '=',
            (true, ">") => '>',
            (false, "") => '!',
            (ok, other) => panic!("apk version -t {a:?} {b:?}: exit ok={ok}, printed {other:?}"),
        })
    }

    /// The cross-check against the real apk ($APK_BIN, else `apk` on PATH). On Alpine (the
    /// build container, where `./build.sh cli` runs these tests) apk must be there; on
    /// another machine without apk the check is skipped, loudly.
    #[test]
    fn matches_apk_version_t() {
        let apk = std::env::var("APK_BIN").unwrap_or_else(|_| "apk".to_string());
        if apk_says(&apk, "1.0", "1.1").is_none() {
            let must = std::path::Path::new("/etc/alpine-release").exists() || std::env::var("APK_BIN").is_ok();
            assert!(!must, "cannot run {apk}: the comparison with apk's own ordering is required here");
            eprintln!("note: no apk on this machine: the comparison with `apk version -t` was not run");
            return;
        }
        let mut asked: Vec<(&str, &str)> = Vec::new();
        for (i, a) in CASES.iter().enumerate().filter(|(_, a)| !a.is_empty()) {
            if valid(a) {
                asked.extend(CASES[i..].iter().filter(|b| valid(b)).map(|b| (*a, *b)));
            } else {
                // An empty argument is not something apk can be asked on a command line.
                asked.extend(PARTNERS.iter().flat_map(|p| [(*a, *p), (*p, *a)]));
            }
        }
        let pairs = asked.len();
        let mut wrong = Vec::new();
        for (a, b) in asked {
            let theirs = apk_says(&apk, a, b).expect("apk ran a moment ago");
            let ours = sign(compare(a, b));
            if theirs != ours {
                wrong.push(format!("{a:?} against {b:?}: apk {theirs}, ours {ours}"));
            }
        }
        assert!(wrong.is_empty(), "{} of {pairs} pairs differ from apk:\n{}", wrong.len(), wrong.join("\n"));
        eprintln!("apk version -t agrees on {pairs} pairs");
    }
}
