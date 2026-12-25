//! The `os-verify` command line: argument parsing, the files, the clock, `--help` and the
//! man page. Every decision about a file is the library's (`verify_bundle`,
//! `verify_manifest`, `check_file`).
//!
//! Exit status: 0 verified, 1 not verified (one line `os-verify: FAIL: <reason>: <detail>`
//! on stderr), 2 usage error or a file that cannot be read or written. Nothing is written
//! to standard output unless the status is 0: with `--record`, not before the state is
//! stored.

use crate::manifest::{self, token};
use crate::minisig::{self, PublicKey};
use crate::{time, trust, Policy, State};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const OS_RELEASE: &str = "/etc/os-release";

const USAGE: &str = "os-verify [options] <manifest> <manifest.minisig>\n       os-verify [options] --bundle-only";

const SUMMARY: &str = "Verifies a release manifest: the root key signs the trust bundle, a key the bundle lists signs the manifest. \
Checks both signatures, the expiry dates, the trust epoch and the rollback index against the state stored on this machine, \
and the size and SHA-256 of each file given with --file. Each signature is checked before its file is parsed.";

/// One row per option: the flag with its argument, and what it does. `<id>` is the `ID`
/// of /etc/os-release. The help text and the man page are both made from this table.
const OPTIONS: &[(&str, &str)] = &[
    ("--root-key FILE", "root public key (minisign); default /etc/<id>/trust/root.pub"),
    ("--trust FILE", "trust bundle; default /etc/<id>/trust/trust.json"),
    ("--trust-sig FILE", "signature of the trust bundle; default <trust bundle>.minisig"),
    ("--state-dir DIR", "stored rollback-floor and trust-epoch; default /var/lib/<id>/os-verify"),
    ("--now TIME", "the time to check against, as 2027-01-31T00:00:00Z or seconds since 1970; default the clock"),
    ("--product ID", "product the files must be for; default <id>"),
    ("--channel NAME", "channel the manifest must be for; default any"),
    ("--installed-index N", "also refuse a rollback_index below N"),
    ("--file PATH", "check PATH against the artifact of the same name (size, SHA-256); may be repeated"),
    ("--print", "on success print the manifest as key=value lines instead of the ok line"),
    ("--record", "on success store the trust epoch and rollback floor if higher; if that fails: exit 2, no output"),
    ("--bundle-only", "verify the trust bundle alone; takes no manifest"),
    ("--man", "print the man page source"),
    ("-h, --help", "print this text"),
];

const REASONS: &str = "malformed, bad-signature, untrusted-key, revoked-key, expired, rollback, trust-epoch, hash-mismatch, \
not-listed, revoked-version, wrong-product, wrong-channel, unreadable";

pub fn help_text() -> String {
    let mut s = format!("usage: {USAGE}\n");
    for (flag, what) in OPTIONS {
        s += &format!("  {flag:<20} {what}\n");
    }
    s += "<id> is the ID of /etc/os-release. Exit: 0 verified, 1 not verified, 2 usage or file error.\n";
    s
}

/// The man page (`docs/man/os-verify.1` is this text; a unit test keeps the two equal).
pub fn man_page() -> String {
    let esc = |t: &str| t.replace('\\', "\\e").replace('-', "\\-");
    let mut s = String::from(".TH OS-VERIFY 1 \"\" \"Rang OS\" \"Rang OS Manual\"\n.SH NAME\n");
    s += "os\\-verify \\- verify a release manifest and its trust bundle\n.SH SYNOPSIS\n.nf\n";
    s += &esc(USAGE).replace("       ", "");
    s += "\n.fi\n.SH DESCRIPTION\n";
    s += &esc(SUMMARY);
    s += "\n.SH OPTIONS\n";
    for (flag, what) in OPTIONS {
        s += &format!(".TP\n.B {}\n{}.\n", esc(flag), esc(what));
    }
    s += ".PP\n<id> is the ID of /etc/os\\-release.\n";
    s += ".SH FILES\n";
    s += "The manifest and the trust bundle are JSON (at most 1 MiB and 256 KiB); each has a detached minisign signature \
(Ed25519, pre\\-hashed). The state directory holds two files, rollback\\-floor and trust\\-epoch, each a decimal number; \
a missing file counts as 0. Writers (\\-\\-record) take an exclusive lock on the file lock in that directory, so that concurrent runs never lower a number.\n";
    s += ".SH OUTPUT\n";
    s += "On success one line starting with \\(lqok:\\(rq on standard output, or with \\-\\-print the manifest as key=value lines: \
schema, product, channel, version, released, rollback_index, min_rollback_index, valid_until, trust_epoch, then the optional \
min_from, alpine_branch, lockfile_sha256, source_date_epoch and notes_url, then per artifact \
\\(lqartifact=<variant> <role> <name> <size> <sha256> <verity root hash>\\(rq (\\- for an absent size or hash) and \
\\(lqurl=<name> <url>\\(rq, then revoked= and revoked_pe_hash= lines. No value contains white space.\n";
    s += "On failure one line \\(lqos\\-verify: FAIL: <reason>: <detail>\\(rq on standard error; <reason> is one of: ";
    s += &esc(REASONS);
    s += ".\n.SH EXIT STATUS\n0 verified, 1 not verified, 2 usage error or a file that cannot be read or written. Standard output is empty unless the status is 0.\n";
    s += ".SH NOTES\nThe signature check itself is the minisign\\-verify library, unchanged. This tool is covered by unit tests, \
by an end\\-to\\-end test against the minisign program and by a functional review; it has not had a cryptographic audit.\n";
    s
}

/// The `ID` of an os-release text, if it has one that is a plain name.
pub fn os_release_id(text: &str) -> Option<String> {
    let v = text.lines().find_map(|l| l.strip_prefix("ID="))?;
    let v = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v);
    token(v, "ID").ok().map(str::to_string)
}

#[derive(Default)]
struct Opts {
    root_key: Option<String>,
    trust: Option<String>,
    trust_sig: Option<String>,
    state_dir: Option<String>,
    now: Option<String>,
    product: Option<String>,
    channel: Option<String>,
    installed_index: Option<String>,
    files: Vec<String>,
    print: bool,
    record: bool,
    bundle_only: bool,
    positional: Vec<String>,
}

enum Parsed {
    Run(Box<Opts>),
    Help,
    Man,
}

fn parse_args(args: &[String]) -> Result<Parsed, String> {
    let mut o = Opts::default();
    let mut it = args.iter();
    let mut only_positional = false;
    while let Some(a) = it.next() {
        if only_positional || !a.starts_with('-') || a == "-" {
            o.positional.push(a.clone());
            continue;
        }
        let slot = match a.as_str() {
            "--" => {
                only_positional = true;
                continue;
            }
            "-h" | "--help" => return Ok(Parsed::Help),
            "--man" => return Ok(Parsed::Man),
            "--print" => {
                o.print = true;
                continue;
            }
            "--record" => {
                o.record = true;
                continue;
            }
            "--bundle-only" => {
                o.bundle_only = true;
                continue;
            }
            "--file" => {
                o.files.push(it.next().ok_or("--file needs a value")?.clone());
                continue;
            }
            "--root-key" => &mut o.root_key,
            "--trust" => &mut o.trust,
            "--trust-sig" => &mut o.trust_sig,
            "--state-dir" => &mut o.state_dir,
            "--now" => &mut o.now,
            "--product" => &mut o.product,
            "--channel" => &mut o.channel,
            "--installed-index" => &mut o.installed_index,
            _ => return Err(format!("unknown option {a}")),
        };
        if slot.is_some() {
            return Err(format!("{a} given twice"));
        }
        *slot = Some(it.next().ok_or(format!("{a} needs a value"))?.clone());
    }
    Ok(Parsed::Run(Box::new(o)))
}

/// Reads a whole file of at most `max` bytes. `Ok(None)` when it is larger.
fn read_capped(path: &str, max: usize) -> Result<Option<Vec<u8>>, String> {
    let mut buf = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(max as u64 + 1).read_to_end(&mut buf))
        .map_err(|e| format!("cannot read {path}: {e}"))?;
    Ok((buf.len() <= max).then_some(buf))
}

fn parse_now(s: &str) -> Result<u64, String> {
    if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) {
        s.parse().map_err(|_| format!("--now: {s} is too large"))
    } else {
        time::parse_utc(s).map_err(|e| format!("--now: {e}"))
    }
}

enum Stop {
    /// Exit 2: the command line is wrong (the usage follows the message).
    Usage(String),
    /// Exit 2: a file cannot be read or written.
    Io(String),
    /// Exit 1: `<reason>: <detail>`.
    Fail(String),
}

impl From<crate::Failure> for Stop {
    fn from(f: crate::Failure) -> Stop {
        Stop::Fail(f.to_string())
    }
}

fn too_large(what: &str, max: usize) -> Stop {
    Stop::Fail(format!("malformed: {what} is larger than {max} bytes"))
}

fn verify(o: &Opts, out: &mut dyn Write) -> Result<(), Stop> {
    match (o.bundle_only, o.positional.len()) {
        (false, 2) | (true, 0) => {}
        (false, _) => return Err(Stop::Usage("expected <manifest> <manifest.minisig>".into())),
        (true, _) => return Err(Stop::Usage("--bundle-only takes no manifest".into())),
    }
    if o.bundle_only && (!o.files.is_empty() || o.print || o.channel.is_some() || o.installed_index.is_some()) {
        return Err(Stop::Usage("--bundle-only does not go with --file, --print, --channel or --installed-index".into()));
    }
    // The product id is never built in: it is the ID of /etc/os-release, read only when an
    // option leaves a default to fill in.
    let mut cached: Option<String> = None;
    let mut id = |needed_for: &str| -> Result<String, Stop> {
        if cached.is_none() {
            let text = std::fs::read_to_string(OS_RELEASE).unwrap_or_default();
            cached = Some(os_release_id(&text).ok_or_else(|| Stop::Usage(format!("no ID in {OS_RELEASE}: pass {needed_for}")))?);
        }
        Ok(cached.clone().unwrap_or_default())
    };
    let root_key = match &o.root_key {
        Some(p) => p.clone(),
        None => format!("/etc/{}/trust/root.pub", id("--root-key")?),
    };
    let trust_path = match &o.trust {
        Some(p) => p.clone(),
        None => format!("/etc/{}/trust/trust.json", id("--trust")?),
    };
    let trust_sig = o.trust_sig.clone().unwrap_or_else(|| format!("{trust_path}.minisig"));
    let state_dir = match &o.state_dir {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(format!("/var/lib/{}/os-verify", id("--state-dir")?)),
    };
    let product = match &o.product {
        Some(p) => p.clone(),
        None => id("--product")?,
    };
    let now = match &o.now {
        Some(s) => parse_now(s).map_err(Stop::Usage)?,
        None => std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Stop::Usage("the clock is before 1970: pass --now".into()))?
            .as_secs(),
    };
    let installed_index = match &o.installed_index {
        Some(s) if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) => {
            Some(s.parse::<u64>().map_err(|_| Stop::Usage("--installed-index: too large".into()))?)
        }
        Some(_) => return Err(Stop::Usage("--installed-index: not a number".into())),
        None => None,
    };

    let root_bytes = read_capped(&root_key, minisig::MAX_KEY_BYTES).map_err(Stop::Io)?;
    let root = root_bytes
        .ok_or_else(|| "public key file too large".to_string())
        .and_then(|b| PublicKey::from_file_bytes(&b))
        .map_err(|e| Stop::Io(format!("root key {root_key}: {e}")))?;
    let state = State::load(&state_dir).map_err(|e| Stop::Io(format!("stored state: {e}")))?;
    let policy = Policy { now, state, product, channel: o.channel.clone(), installed_index };

    let bundle_bytes = read_capped(&trust_path, trust::MAX_BYTES).map_err(Stop::Io)?.ok_or_else(|| too_large("trust bundle", trust::MAX_BYTES))?;
    let bundle_sig = read_capped(&trust_sig, minisig::MAX_SIG_BYTES)
        .map_err(Stop::Io)?
        .ok_or_else(|| too_large("trust bundle signature", minisig::MAX_SIG_BYTES))?;
    let bundle = crate::verify_bundle(&root, &bundle_bytes, &bundle_sig, &policy)?;
    let mut new_state = State { rollback_floor: 0, trust_epoch: bundle.epoch };

    // The success output is held back until a requested --record has succeeded: a caller
    // must never read "ok" (or the --print lines) for a run that then fails.
    let output = if o.bundle_only {
        format!(
            "ok: trust bundle of {}: epoch {}, {} key(s), valid until {}\n",
            bundle.product,
            bundle.epoch,
            bundle.keys.len(),
            time::format_utc(bundle.valid_until)
        )
    } else {
        let data = read_capped(&o.positional[0], manifest::MAX_BYTES).map_err(Stop::Io)?.ok_or_else(|| too_large("manifest", manifest::MAX_BYTES))?;
        let sig = read_capped(&o.positional[1], minisig::MAX_SIG_BYTES)
            .map_err(Stop::Io)?
            .ok_or_else(|| too_large("manifest signature", minisig::MAX_SIG_BYTES))?;
        let v = crate::verify_manifest(&bundle, &data, &sig, &policy)?;
        for path in &o.files {
            let name = Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or("");
            let mut f = std::fs::File::open(path).map_err(|e| Stop::Io(format!("cannot read {path}: {e}")))?;
            crate::check_file(&v.manifest, name, &mut f)?;
        }
        new_state.rollback_floor = v.manifest.min_rollback_index;
        let m = &v.manifest;
        if o.print {
            m.lines()
        } else {
            format!(
                "ok: {} {} {}: rollback_index {}, signed by key {}, trust bundle epoch {}, valid until {}, {} file(s) match\n",
                m.product,
                m.channel,
                m.version,
                m.rollback_index,
                v.key_id,
                bundle.epoch,
                time::format_utc(m.valid_until),
                o.files.len()
            )
        }
    };
    if o.record {
        new_state.record(&state_dir).map_err(|e| Stop::Io(format!("cannot record the state: {e}")))?;
    }
    out.write_all(output.as_bytes()).and_then(|()| out.flush()).map_err(|e| Stop::Io(format!("cannot write the result: {e}")))?;
    Ok(())
}

/// Runs `os-verify` with `args` (without the program name). Returns the exit status.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let result = match parse_args(args) {
        Ok(Parsed::Help) => {
            let _ = out.write_all(help_text().as_bytes());
            return 0;
        }
        Ok(Parsed::Man) => {
            let _ = out.write_all(man_page().as_bytes());
            return 0;
        }
        Ok(Parsed::Run(o)) => verify(&o, out),
        Err(e) => Err(Stop::Usage(e)),
    };
    match result {
        Ok(()) => 0,
        Err(Stop::Fail(why)) => {
            let _ = writeln!(err, "os-verify: FAIL: {why}");
            1
        }
        Err(Stop::Io(why)) => {
            let _ = writeln!(err, "os-verify: {why}");
            2
        }
        Err(Stop::Usage(why)) => {
            let _ = writeln!(err, "os-verify: {why}\nusage: {USAGE}\n       os-verify --help");
            2
        }
    }
}
