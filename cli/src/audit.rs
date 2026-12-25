//! `rang audit` (T09.6, D09.10 layer 3): which installed packages are below a version that
//! fixes a known vulnerability, according to the Alpine security database (secdb) of the
//! installed branch.
//!
//! The database is one JSON file per repository (`main.json`, `community.json`):
//! `{"distroversion": "v3.25", "packages": [{"pkg": {"name": <origin>, "secfixes":
//! {<fixed version>: [<CVE id>...]}}}...]}`. It lists fixed versions only, under the name
//! of the origin package (the one a package is built from: `libcrypto3` comes from
//! `openssl`). A package is affected by an entry when its installed version is lower than
//! the entry's fixed version, in apk's own version ordering (`apkver`).
//!
//! The packages come from the apk database of this system, or with `--sbom` from a
//! CycloneDX document (what CI scans: test/secdb-scan.sh); the comparison is the same code.
//!
//! No verdict is never "clean": a database or a package list that cannot be read, fetched
//! or understood, or that is of another branch, is exit `EXIT_NO_VERDICT` with nothing on
//! stdout and one line on stderr. That includes a package list with a name or a version
//! that is not one (nothing could be compared with it), a member the text has twice (one
//! of the two would be ignored), a database file that does not say its branch, and a
//! database that lists no package at all. One fixed version *of the database* that is not
//! a version is different: it is a warning on stderr and a count in the summary, not a
//! failure, because it says nothing about the other entries.
use crate::{apkver, json};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const EXIT_CLEAN: u8 = 0;
pub const EXIT_AFFECTED: u8 = 1;
pub const EXIT_USAGE: u8 = 2;
/// Not 3: the dispatcher's man page gives 3 to "denied".
pub const EXIT_NO_VERDICT: u8 = 4;

/// Where the database is published (D09.10); the branch and the file name are appended.
pub const DEFAULT_DB_URL: &str = "https://secdb.alpinelinux.org";
/// The repositories of a branch, one database file each.
pub const DB_FILES: [&str; 2] = ["main.json", "community.json"];
/// Largest file read or downloaded (a database file is a few hundred KiB).
const MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Seconds without data before wget gives a download up (its own `-T`).
const FETCH_TIMEOUT: &str = "20";

/// The bounds of one download: what is kept of it, and how long it may take in all.
pub struct FetchLimits {
    /// Largest answer; one byte more and the download is stopped.
    pub bytes: u64,
    /// How much of wget's stderr is kept (its first line goes into the error message).
    pub stderr_bytes: u64,
    /// From the start of wget to its end, whatever it is doing.
    pub total: Duration,
}
const LIVE_LIMITS: FetchLimits = FetchLimits { bytes: MAX_BYTES, stderr_bytes: 4096, total: Duration::from_secs(120) };
/// The download never runs as root: when the verb does, wget runs as this uid and gid
/// (`nobody`), with no supplementary groups.
const UNPRIVILEGED_ID: u32 = 65534;

pub const HELP: &str = "\
usage: rang audit [--json] [--db <dir|file|https-url>] [--sbom <file>]
                  [--branch <vX.Y|edge>]
Lists the installed packages that are below a version with security fixes,
according to the Alpine security database of the installed branch.
  --db      the database: a directory with main.json and community.json, one
            such file, or the https URL of such a directory
            (default: https://secdb.alpinelinux.org/<branch>)
  --sbom    check the packages of a CycloneDX SBOM instead of this system's
  --branch  the Alpine branch of the packages, where the system or the SBOM
            does not say it; without a known branch there is no verdict
  --json    one JSON object on stdout instead of text
exit: 0 none affected, 1 affected, 2 usage error,
      4 no verdict (the database or the package list could not be read)
";

/// One package to check.
#[derive(Debug, Clone, PartialEq)]
pub struct Pkg {
    pub name: String,
    pub version: String,
    /// The package it is built from; the database is keyed by this.
    pub origin: String,
}

/// The database: origin package -> (fixed version, identifiers), in the order read.
#[derive(Debug, Default)]
pub struct SecDb {
    /// `distroversion` of the files read (they must agree), if they say.
    pub branch: Option<String>,
    pub fixes: BTreeMap<String, Vec<(String, Vec<String>)>>,
}

/// One affected package: every fixed version above the installed one, lowest first.
#[derive(Debug, PartialEq)]
pub struct Finding {
    pub pkg: Pkg,
    pub fixes: Vec<(String, Vec<String>)>,
}

/// A listed version that cannot be compared with the installed one.
#[derive(Debug, PartialEq)]
pub struct Uncomparable {
    pub pkg: Pkg,
    pub listed: String,
    pub ids: Vec<String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    /// Packages checked.
    pub packages: usize,
    /// Of those, how many have an entry in the database at all.
    pub listed: usize,
    pub affected: Vec<Finding>,
    pub uncomparable: Vec<Uncomparable>,
}

#[derive(Debug, PartialEq)]
pub struct Args {
    pub json: bool,
    pub db: Option<String>,
    pub sbom: Option<String>,
    /// The branch of the packages as the caller names it (`--branch`).
    pub branch: Option<String>,
    pub help: bool,
}

/// Parses the arguments after `audit`. `--db`, `--sbom` and `--branch` take a value, as the
/// next argument or after `=`. Anything else but `--json` and `--help` is a usage error.
pub fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut a = Args { json: false, db: None, sbom: None, branch: None, help: false };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (arg.as_str(), None),
        };
        match flag {
            "--json" | "--help" if inline.is_some() => return Err(format!("{flag} takes no value")),
            "--json" => a.json = true,
            "--help" => a.help = true,
            "--db" | "--sbom" | "--branch" => {
                let v = match inline {
                    Some(v) => v,
                    None => it.next().cloned().ok_or_else(|| format!("{flag} needs a value"))?,
                };
                if v.is_empty() {
                    return Err(format!("{flag} needs a value"));
                }
                if flag == "--branch" && !valid_branch(&v) {
                    return Err(format!("--branch: not an Alpine branch name (v<number>.<number> or edge): {v}"));
                }
                let slot = match flag {
                    "--db" => &mut a.db,
                    "--sbom" => &mut a.sbom,
                    _ => &mut a.branch,
                };
                if slot.replace(v).is_some() {
                    return Err(format!("{flag} given twice"));
                }
            }
            _ if flag.starts_with('-') => return Err(format!("unknown flag: {arg}")),
            _ => return Err(format!("unexpected argument: {arg}")),
        }
    }
    Ok(a)
}

/// True for a branch name that may go into a URL: `v<number>.<number>` or `edge`.
pub fn valid_branch(b: &str) -> bool {
    if b == "edge" {
        return true;
    }
    let Some((major, minor)) = b.strip_prefix('v').and_then(|r| r.split_once('.')) else {
        return false;
    };
    let number = |s: &str| !s.is_empty() && s.len() <= 4 && s.bytes().all(|c| c.is_ascii_digit());
    number(major) && number(minor)
}

/// The Alpine branch in an apk `repositories` file: the path segment before `main` or
/// `community` in the first line that has one (`.../alpine/v3.25/main`).
pub fn branch_from_repositories(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let segs: Vec<&str> = line.trim_end_matches('/').split('/').collect();
        if let [.., branch, repo] = segs.as_slice() {
            if DB_FILES.iter().any(|f| f.strip_suffix(".json") == Some(*repo)) && valid_branch(branch) {
                return Some(branch.to_string());
            }
        }
    }
    None
}

/// `ALPINE_BRANCH=` in the file build.sh renders from the recipe (`/etc/os/apps-sysroot.conf`):
/// what the live image has in place of a `repositories` file.
pub fn branch_from_conf(text: &str) -> Option<String> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("ALPINE_BRANCH="))
        .map(|v| v.trim_matches('"').to_string())
        .find(|v| valid_branch(v))
}

/// The packages of an apk `installed` database: `P:` name, `V:` version, `o:` origin, a
/// blank line between packages.
pub fn parse_installed(text: &str) -> Result<Vec<Pkg>, String> {
    let mut pkgs = Vec::new();
    let (mut name, mut version, mut origin): (Option<String>, Option<String>, Option<String>) = (None, None, None);
    for line in text.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            match (name.take(), version.take()) {
                (Some(n), Some(v)) => {
                    let o = origin.take().unwrap_or_else(|| String::clone(&n));
                    pkgs.push(Pkg { name: n, version: v, origin: o });
                }
                (None, None) => {}
                (n, _) => return Err(format!("a package without a name or a version ({})", n.unwrap_or_default())),
            }
            origin = None;
            continue;
        }
        // A field given twice: one of the two would be ignored.
        let slot = match line.get(..2) {
            Some("P:") => &mut name,
            Some("V:") => &mut version,
            Some("o:") => &mut origin,
            _ => continue,
        };
        if slot.replace(line[2..].to_string()).is_some() {
            return Err(format!("a package with two {} lines ({})", &line[..2], &line[2..]));
        }
    }
    if pkgs.is_empty() {
        return Err("no package in it".to_string());
    }
    Ok(pkgs)
}

/// The member `key` of the object `v`, None if it has none or is not an object. An error if
/// the text has the member twice: one of the two would be ignored, and which one is the
/// reader's choice.
fn member<'a>(v: &'a json::Value, key: &str) -> Result<Option<&'a json::Value>, String> {
    let mut found = v.as_obj().unwrap_or(&[]).iter().filter(|(k, _)| k == key).map(|(_, v)| v);
    let first = found.next();
    if found.next().is_some() {
        return Err(format!("\"{key}\" is there twice"));
    }
    Ok(first)
}

/// The value of the property of `props` whose name ends with `suffix` (the names start with
/// the product id, which is not spelled here); an error if two properties do.
fn property<'a>(props: Option<&'a json::Value>, suffix: &str) -> Result<Option<&'a str>, String> {
    let mut found = None;
    for p in props.and_then(json::Value::as_arr).unwrap_or(&[]) {
        let name = member(p, "name")?.and_then(json::Value::as_str).unwrap_or("");
        if name.ends_with(suffix) {
            let value = member(p, "value")?.and_then(json::Value::as_str).ok_or(format!("the property {name} has no value"))?;
            if found.replace(value).is_some() {
                return Err(format!("two properties *{suffix}"));
            }
        }
    }
    Ok(found)
}

/// True for a package name as apk writes them: letters, digits and `+ _ . -`.
pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'_' | b'.' | b'-'))
}

/// Refuses a package list that cannot be compared: a name that is not a package name, or
/// a version that is not a version (apk's ordering has no answer for it, and "no answer"
/// must not read as "not below any fixed version"). The error names the package.
pub fn check_inventory(pkgs: &[Pkg]) -> Result<(), String> {
    for p in pkgs {
        if !valid_name(&p.name) {
            return Err(format!("not a package name: {}", json::quote(&p.name)));
        }
        if !valid_name(&p.origin) {
            return Err(format!("package {}: not a package name for its origin: {}", p.name, json::quote(&p.origin)));
        }
        if !apkver::valid(&p.version) {
            return Err(format!("package {}: not a version: {}", p.name, json::quote(&p.version)));
        }
    }
    Ok(())
}

/// The apk packages of a CycloneDX document (scripts/sbom): the components whose purl is
/// `pkg:apk/...`, with the origin from their `...:apk:origin` property, and the Alpine
/// branch from the `...:alpine-branch` property of the metadata, if it is there.
pub fn parse_sbom(text: &str) -> Result<(Vec<Pkg>, Option<String>), String> {
    let doc = json::parse(text)?;
    if member(&doc, "bomFormat")?.and_then(json::Value::as_str) != Some("CycloneDX") {
        return Err("not a CycloneDX document".to_string());
    }
    let comps = member(&doc, "components")?.and_then(json::Value::as_arr).ok_or("no components")?;
    let mut pkgs = Vec::new();
    for c in comps {
        let purl = member(c, "purl")?.and_then(json::Value::as_str).unwrap_or("");
        if !purl.starts_with("pkg:apk/") {
            continue;
        }
        let field = |k: &str| -> Result<&str, String> {
            member(c, k).map_err(|e| format!("{purl}: {e}"))?.and_then(json::Value::as_str).ok_or(format!("{purl}: no {k}"))
        };
        let (name, version) = (field("name")?, field("version")?);
        let origin = property(member(c, "properties")?, ":apk:origin").map_err(|e| format!("{purl}: {e}"))?.unwrap_or(name);
        pkgs.push(Pkg { name: name.to_string(), version: version.to_string(), origin: origin.to_string() });
    }
    if pkgs.is_empty() {
        return Err("no apk package in it".to_string());
    }
    let meta = member(&doc, "metadata")?;
    let branch = property(meta.map(|m| member(m, "properties")).transpose()?.flatten(), ":alpine-branch")?;
    Ok((pkgs, branch.map(str::to_string)))
}

impl SecDb {
    /// Adds one database file. The shape must be the database's: an object with its
    /// branch in `distroversion` and a `packages` array of `{"pkg": {"name": ...,
    /// "secfixes": {...}}}`. A package without `secfixes` has none. An identifier that is
    /// not a string is left out: the fixed version it stands under still counts, so no
    /// finding is lost. The same fixed version twice under one package is merged.
    pub fn add(&mut self, text: &str) -> Result<(), String> {
        let doc = json::parse(text)?;
        if doc.as_obj().is_none() {
            return Err("not a JSON object".to_string());
        }
        match member(&doc, "distroversion")? {
            // Without it nothing says the file is of the branch the packages are of.
            None => return Err("it does not say its branch (no distroversion)".to_string()),
            Some(json::Value::Str(b)) => match &self.branch {
                Some(have) if have != b => return Err(format!("it is for {b}, another file for {have}")),
                _ => self.branch = Some(b.clone()),
            },
            Some(_) => return Err("its distroversion is not a string".to_string()),
        }
        let packages = member(&doc, "packages")?.and_then(json::Value::as_arr).ok_or("no packages array")?;
        for (i, p) in packages.iter().enumerate() {
            let at = |e: String| format!("packages[{i}]: {e}");
            let pkg = member(p, "pkg").map_err(at)?.ok_or(format!("packages[{i}] has no pkg"))?;
            let name =
                member(pkg, "name").map_err(at)?.and_then(json::Value::as_str).ok_or(format!("packages[{i}] has no name"))?;
            let fixes = match member(pkg, "secfixes").map_err(at)? {
                None | Some(json::Value::Null) => continue,
                Some(json::Value::Obj(m)) => m,
                Some(_) => return Err(format!("the secfixes of {name} are not an object")),
            };
            let entry = self.fixes.entry(name.to_string()).or_default();
            for (fixed, ids) in fixes {
                let ids = ids.as_arr().unwrap_or(&[]).iter().filter_map(json::Value::as_str).map(str::to_string);
                match entry.iter_mut().find(|(v, _)| v == fixed) {
                    Some((_, have)) => have.extend(ids),
                    None => entry.push((fixed.clone(), ids.collect())),
                }
            }
        }
        Ok(())
    }
}

/// The comparison (D09.10): a package is affected by every entry of its origin whose fixed
/// version is above the installed one. Packages are reported in name order.
pub fn evaluate(pkgs: &[Pkg], db: &SecDb) -> Report {
    let mut r = Report { packages: pkgs.len(), ..Report::default() };
    let mut sorted: Vec<&Pkg> = pkgs.iter().collect();
    sorted.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    for p in sorted {
        let Some(entries) = db.fixes.get(&p.origin) else { continue };
        r.listed += 1;
        let mut fixes: Vec<(String, Vec<String>)> = Vec::new();
        for (fixed, ids) in entries {
            match apkver::compare(&p.version, fixed) {
                Some(Ordering::Less) => fixes.push((fixed.clone(), ids.clone())),
                Some(_) => {}
                // The package's own version is a version (check_inventory): the listed one is not.
                None => r.uncomparable.push(Uncomparable { pkg: p.clone(), listed: fixed.clone(), ids: ids.clone() }),
            }
        }
        if !fixes.is_empty() {
            // Every version here compared with the installed one, so each is a version.
            fixes.sort_by(|a, b| apkver::compare(&a.0, &b.0).unwrap_or(Ordering::Equal));
            r.affected.push(Finding { pkg: p.clone(), fixes });
        }
    }
    r
}

fn ids_text(ids: &[String]) -> String {
    if ids.is_empty() {
        "(no identifier listed)".to_string()
    } else {
        ids.join(" ")
    }
}

/// The text report: one line per affected package and fixed version, then one summary line.
pub fn render_text(r: &Report, what: &str, db: &str) -> String {
    let mut s = String::new();
    for f in &r.affected {
        let from = if f.pkg.origin == f.pkg.name { String::new() } else { format!(" (from {})", f.pkg.origin) };
        for (fixed, ids) in &f.fixes {
            s += &format!("{} {}{from}: fixed in {fixed}: {}\n", f.pkg.name, f.pkg.version, ids_text(ids));
        }
    }
    let odd = match r.uncomparable.len() {
        0 => String::new(),
        n => format!("; {n} listed version(s) could not be compared, see the warnings"),
    };
    let verdict = match r.affected.len() {
        0 => format!("none of the {} packages of {what} is", r.packages),
        n => format!("{n} of the {} packages of {what} are", r.packages),
    };
    s += &format!(
        "rang audit: {verdict} below a version with security fixes ({db}; it lists {} of them){odd}\n",
        r.listed
    );
    s
}

fn json_list(items: &[String]) -> String {
    let q: Vec<String> = items.iter().map(|s| json::quote(s)).collect();
    format!("[{}]", q.join(","))
}

/// The `--json` report: one object on one line.
pub fn render_json(r: &Report, branch: Option<&str>, source: &str) -> String {
    let affected: Vec<String> = r
        .affected
        .iter()
        .map(|f| {
            let fixes: Vec<String> = f
                .fixes
                .iter()
                .map(|(v, ids)| format!("{{\"version\":{},\"ids\":{}}}", json::quote(v), json_list(ids)))
                .collect();
            format!(
                "{{\"package\":{},\"installed\":{},\"origin\":{},\"fixes\":[{}]}}",
                json::quote(&f.pkg.name),
                json::quote(&f.pkg.version),
                json::quote(&f.pkg.origin),
                fixes.join(",")
            )
        })
        .collect();
    let odd: Vec<String> = r
        .uncomparable
        .iter()
        .map(|u| {
            format!(
                "{{\"package\":{},\"installed\":{},\"listed\":{},\"ids\":{}}}",
                json::quote(&u.pkg.name),
                json::quote(&u.pkg.version),
                json::quote(&u.listed),
                json_list(&u.ids)
            )
        })
        .collect();
    format!(
        "{{\"branch\":{},\"source\":{},\"packages\":{},\"listed\":{},\"affected\":[{}],\"uncomparable\":[{}]}}\n",
        branch.map_or("null".to_string(), json::quote),
        json::quote(source),
        r.packages,
        r.listed,
        affected.join(","),
        odd.join(",")
    )
}

/// What the verb reads from the system; the tests give their own.
pub struct Sys<'a> {
    /// apk's database of installed packages.
    pub installed: PathBuf,
    /// apk's repositories file (an installed system), then the recipe's branch file (the
    /// live image): where the installed branch is read from.
    pub repositories: PathBuf,
    pub branch_conf: PathBuf,
    /// Downloads one URL.
    pub fetch: &'a dyn Fn(&str) -> Result<Vec<u8>, String>,
}

fn read_text(path: &Path) -> Result<String, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    f.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("{} is larger than {MAX_BYTES} bytes", path.display()));
    }
    String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8 text", path.display()))
}

/// The first line of `bytes` as text, trimmed.
fn first_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).lines().next().unwrap_or("").trim().to_string()
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    // After the kill this returns at once, and the child is no zombie.
    let _ = child.wait();
}

/// Runs `cmd` to its end and returns what it wrote on stdout, within `limits`: never more
/// than `limits.bytes` are read (one byte more and the child is killed), stderr is read to
/// its end but only its first `limits.stderr_bytes` are kept, and a child still running
/// after `limits.total` is killed. On every way out the child has been waited for.
/// `what` names the thing in the error messages.
///
/// Not `sub::capture`, which bounds a run in the same way: that one leaves stderr where the
/// command says and answers a start that failed, a run over its time and nothing else with
/// the same `None`. Here the one line of a "no verdict" carries wget's own reason (no such
/// host, a certificate, a 404), so stderr is kept, bounded, and each failure has its words.
pub fn fetch_with(cmd: &mut Command, what: &str, limits: &FetchLimits) -> Result<Vec<u8>, String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot download {what}: cannot run {}: {e}", cmd.get_program().to_string_lossy()))?;
    let (mut stdout, mut stderr) = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
    // Two readers, so that neither pipe fills while the other is read. The stdout reader
    // stops at the limit and closes its end; the stderr reader keeps the first bytes and
    // reads the rest away. Each hands over what it has through a channel: this thread
    // never waits for a reader longer than the deadline, whoever still holds the pipe.
    let (max, max_err) = (limits.bytes, limits.stderr_bytes);
    let (out_tx, out_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out_tx.send((&mut stdout).take(max + 1).read_to_end(&mut buf).map(|_| buf));
    });
    let (err_tx, err_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stderr).take(max_err).read_to_end(&mut buf);
        let _ = err_tx.send(buf);
        let _ = std::io::copy(&mut stderr, &mut std::io::sink());
    });
    let deadline = Instant::now() + limits.total;
    let slow = || format!("cannot download {what}: it took longer than {} s", limits.total.as_secs_f32());
    let answer = match out_rx.recv_timeout(limits.total) {
        Ok(Ok(bytes)) if bytes.len() as u64 > max => {
            stop(&mut child);
            return Err(format!("cannot download {what}: it is larger than {max} bytes"));
        }
        Ok(Ok(bytes)) => bytes,
        Ok(Err(e)) => {
            stop(&mut child);
            return Err(format!("cannot download {what}: {e}"));
        }
        Err(_) => {
            stop(&mut child);
            return Err(slow());
        }
    };
    // stdout is at its end: the child is about to exit. It still has only until the deadline.
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                stop(&mut child);
                return Err(slow());
            }
            Err(e) => {
                stop(&mut child);
                return Err(format!("cannot download {what}: {e}"));
            }
        }
    };
    if !status.success() {
        // wget's own first line, without the "wget: " busybox puts before it.
        let why = first_line(&err_rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default());
        let why = why.strip_prefix("wget: ").unwrap_or(&why);
        return Err(format!("cannot download {what}: wget: {}", if why.is_empty() { "failed" } else { why }));
    }
    if answer.is_empty() {
        return Err(format!("cannot download {what}: empty answer"));
    }
    Ok(answer)
}

/// Downloads `url` with the system's own `wget` (busybox's in the image), never as root:
/// started by root it runs as `nobody`. Any failure, an empty answer, one larger than
/// `MAX_BYTES` or one that takes too long is an error.
pub fn fetch_with_wget(url: &str) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("wget");
    cmd.args(["-q", "-T", FETCH_TIMEOUT, "-O", "-", url]);
    if std::fs::metadata("/proc/self").map(|m| m.uid() == 0).unwrap_or(false) {
        // As root, std also drops the supplementary groups when a uid is given.
        cmd.uid(UNPRIVILEGED_ID).gid(UNPRIVILEGED_ID);
    }
    fetch_with(&mut cmd, url, &LIVE_LIMITS)
}

/// Reads the database from `source` (`--db`, or None for the published one of `branch`),
/// for packages of `branch`: a database that states another branch is refused. Returns it
/// with a description of where it came from.
fn load_db(source: Option<&str>, branch: &str, sys: &Sys) -> Result<(SecDb, String), (u8, String)> {
    let no = |m: String| (EXIT_NO_VERDICT, m);
    let mut db = SecDb::default();
    let url_base = match source {
        Some(s) if s.starts_with("https://") => Some(s.trim_end_matches('/').to_string()),
        Some(s) if s.contains("://") => {
            return Err((EXIT_USAGE, format!("--db: only an https URL, a directory or a file: {s}")))
        }
        Some(_) => None,
        None => Some(format!("{DEFAULT_DB_URL}/{branch}")),
    };
    let described = match (&url_base, source) {
        (Some(base), _) => {
            for f in DB_FILES {
                let url = format!("{base}/{f}");
                let bytes = (sys.fetch)(&url).map_err(no)?;
                let text = String::from_utf8(bytes).map_err(|_| no(format!("{url} is not UTF-8 text")))?;
                db.add(&text).map_err(|e| no(format!("{url}: {e}")))?;
            }
            base.clone()
        }
        (None, Some(path)) => {
            let p = Path::new(path);
            let files: Vec<PathBuf> =
                if p.is_dir() { DB_FILES.iter().map(|f| p.join(f)).collect() } else { vec![p.to_path_buf()] };
            for f in &files {
                let text = read_text(f).map_err(no)?;
                db.add(&text).map_err(|e| no(format!("{}: {e}", f.display())))?;
            }
            path.to_string()
        }
        (None, None) => unreachable!("no source means the default URL"),
    };
    // Every file read states its branch (`SecDb::add` refuses one that does not), and the
    // packages' branch is known here: the two are compared, always.
    match db.branch.as_deref() {
        Some(have) if have == branch => {}
        Some(have) => {
            return Err(no(format!("the database at {described} is for {have}, the packages are of {branch}")))
        }
        None => return Err(no(format!("the database at {described} does not say which branch it is for"))),
    }
    // The real one lists hundreds of packages: an empty one is not it, and against it
    // everything would look clean.
    if db.fixes.is_empty() {
        return Err(no(format!("the database at {described} lists no package")));
    }
    Ok((db, described))
}

/// The verb, against `sys`. Returns the exit code.
pub fn run(args: &[String], sys: &Sys, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let a = match parse_args(args) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(err, "rang audit: {e}");
            return EXIT_USAGE;
        }
    };
    if a.help {
        let _ = write!(out, "{HELP}");
        return 0;
    }
    match audit(&a, sys) {
        Ok((code, stdout, warnings)) => {
            let _ = write!(err, "{warnings}");
            let _ = write!(out, "{stdout}");
            code
        }
        // One line, and nothing on stdout.
        Err((code, msg)) => {
            let label = if code == EXIT_NO_VERDICT { "no verdict: " } else { "" };
            let _ = writeln!(err, "rang audit: {label}{msg}");
            code
        }
    }
}

/// Does the audit; Ok is (exit code, stdout text, stderr warnings).
fn audit(a: &Args, sys: &Sys) -> Result<(u8, String, String), (u8, String)> {
    let no = |m: String| (EXIT_NO_VERDICT, m);
    let (pkgs, branch, what) = match &a.sbom {
        Some(path) => {
            let text = read_text(Path::new(path)).map_err(no)?;
            let (pkgs, branch) = parse_sbom(&text).map_err(|e| no(format!("{path}: {e}")))?;
            (pkgs, branch, path.clone())
        }
        None => {
            let text = read_text(&sys.installed).map_err(no)?;
            let pkgs = parse_installed(&text).map_err(|e| no(format!("{}: {e}", sys.installed.display())))?;
            let branch = std::fs::read_to_string(&sys.repositories)
                .ok()
                .and_then(|t| branch_from_repositories(&t))
                .or_else(|| std::fs::read_to_string(&sys.branch_conf).ok().and_then(|t| branch_from_conf(&t)));
            (pkgs, branch, "this system".to_string())
        }
    };
    let list = a.sbom.clone().unwrap_or_else(|| sys.installed.display().to_string());
    check_inventory(&pkgs).map_err(|e| no(format!("{list}: {e}")))?;
    if let Some(b) = &branch {
        if !valid_branch(b) {
            return Err(no(format!("{what}: not an Alpine branch name: {b}")));
        }
    }
    // The branch of the packages has to be known, with --db too: a database of another
    // branch lists other versions, and against it packages can look clean that are not.
    // Without it nothing says whether the database applies, and that is no verdict.
    let branch = match (&a.branch, branch) {
        (Some(named), Some(found)) if *named != found => {
            return Err(no(format!("--branch names {named}, {what} says {found}")));
        }
        (Some(named), _) => named.clone(),
        (None, Some(found)) => found,
        (None, None) => {
            return Err(no(format!(
                "cannot tell the Alpine branch of the packages of {what}: name it with --branch <vX.Y|edge>"
            )));
        }
    };
    let (db, source) = load_db(a.db.as_deref(), &branch, sys)?;
    let report = evaluate(&pkgs, &db);
    let mut warnings = String::new();
    for u in &report.uncomparable {
        warnings += &format!(
            "rang audit: warning: {} {}: cannot compare with the listed version \"{}\" ({})\n",
            u.pkg.name,
            u.pkg.version,
            u.listed,
            ids_text(&u.ids)
        );
    }
    let stdout = if a.json {
        render_json(&report, Some(&branch), &source)
    } else {
        render_text(&report, &what, &format!("security database of {branch}: {source}"))
    };
    let code = if report.affected.is_empty() { EXIT_CLEAN } else { EXIT_AFFECTED };
    Ok((code, stdout, warnings))
}

/// Entry point from the dispatcher: the running system.
pub fn run_live(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let sys = Sys {
        installed: PathBuf::from("/lib/apk/db/installed"),
        repositories: PathBuf::from("/etc/apk/repositories"),
        branch_conf: PathBuf::from("/etc/os/apps-sysroot.conf"),
        fetch: &fetch_with_wget,
    };
    run(args, &sys, out, err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const INSTALLED: &str = "\
C:Q1abc=
P:busybox
V:1.38.0-r13
A:x86_64
o:busybox

P:ssl_client
V:1.38.0-r13
o:busybox

P:libcrypto3
V:3.5.10-r0
o:openssl

P:musl
V:1.2.6-r7
o:musl

P:tmux
V:3.6a-r0
";

    fn db_json(branch: &str, packages: &str) -> String {
        format!(
            "{{\"apkurl\":\"x\",\"archs\":[\"x86_64\"],\"reponame\":\"main\",\"urlprefix\":\"x\",\
             \"distroversion\":\"{branch}\",\"packages\":[{packages}]}}"
        )
    }

    fn pkg_json(name: &str, secfixes: &str) -> String {
        format!("{{\"pkg\":{{\"name\":\"{name}\",\"secfixes\":{secfixes}}}}}")
    }

    /// A database with busybox fixed in -r14 (above the installed -r13) and in older ones.
    fn vulnerable_db() -> String {
        db_json(
            "v3.25",
            &[
                pkg_json(
                    "busybox",
                    r#"{"1.38.0-r14":["CVE-2099-0002","CVE-2099-0003"],"1.36.1-r2":["CVE-2022-0001"],"1.38.1-r0":["CVE-2099-0004"],"0":["CVE-2017-0001"]}"#,
                ),
                pkg_json("openssl", r#"{"3.5.10-r0":["CVE-2099-0005"],"3.5.9-r0":["CVE-2099-0006"]}"#),
                pkg_json("zlib", r#"{"9.9-r0":["CVE-2099-0007"]}"#),
            ]
            .join(","),
        )
    }

    /// The same packages with nothing above what is installed.
    fn clean_db() -> String {
        db_json(
            "v3.25",
            &[
                pkg_json("busybox", r#"{"1.38.0-r13":["CVE-2099-0002"],"1.36.1-r2":["CVE-2022-0001"],"0":["CVE-2017-0001"]}"#),
                pkg_json("openssl", r#"{"3.5.10-r0":["CVE-2099-0005"]}"#),
                pkg_json("zlib", r#"{"9.9-r0":["CVE-2099-0007"]}"#),
            ]
            .join(","),
        )
    }

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// A scratch directory with an `installed` database, a `repositories` file for v3.25
    /// and the files given; removed when dropped.
    struct Scratch(PathBuf);
    impl Scratch {
        fn new(tag: &str, files: &[(&str, &str)]) -> Self {
            let d = std::env::temp_dir().join(format!("rang-audit-test-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("installed"), INSTALLED).unwrap();
            std::fs::write(d.join("repositories"), "https://mirror.example/alpine/v3.25/main\n").unwrap();
            for (name, text) in files {
                let p = d.join(name);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
            Scratch(d)
        }
        fn path(&self, name: &str) -> String {
            self.0.join(name).to_str().unwrap().to_string()
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn no_fetch(url: &str) -> Result<Vec<u8>, String> {
        panic!("unexpected download of {url}")
    }

    /// Runs the verb in `scratch` with `fetch` for the downloads.
    fn run_in(
        scratch: &Scratch,
        args: &[&str],
        fetch: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    ) -> (u8, String, String) {
        let sys = Sys {
            installed: scratch.0.join("installed"),
            repositories: scratch.0.join("repositories"),
            branch_conf: scratch.0.join("branch.conf"),
            fetch,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&strs(args), &sys, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    #[test]
    fn args() {
        let a = parse_args(&strs(&["--json", "--db", "/x", "--sbom=/y"])).unwrap();
        assert_eq!(a, Args { json: true, db: Some("/x".into()), sbom: Some("/y".into()), branch: None, help: false });
        assert_eq!(parse_args(&strs(&["--branch", "v3.25"])).unwrap().branch.as_deref(), Some("v3.25"));
        assert_eq!(parse_args(&strs(&["--branch=edge"])).unwrap().branch.as_deref(), Some("edge"));
        assert!(parse_args(&strs(&["--help"])).unwrap().help);
        for bad in [
            &["--db"][..],
            &["--db="],
            &["--db", "a", "--db", "b"],
            &["--bogus"],
            &["extra"],
            &["--json=1"],
            &["-j"],
            &["--sbom"],
            &["--branch"],
            &["--branch", "3.25"],
            &["--branch", "v3.25/../x"],
            &["--branch", "v3.25", "--branch", "v3.25"],
        ] {
            assert!(parse_args(&strs(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn branch_sources() {
        assert_eq!(
            branch_from_repositories("# c\nhttps://dl-cdn.alpinelinux.org/alpine/v3.25/main\nhttps://x/v3.24/community\n"),
            Some("v3.25".to_string())
        );
        assert_eq!(branch_from_repositories("@tag https://x/alpine/edge/community/\n"), Some("edge".to_string()));
        // A repository that is not one of the branch's own (another layout) is not a branch.
        assert_eq!(branch_from_repositories("https://repo.example/stable/v0.1\n/media/usb/apks\n"), None);
        assert_eq!(branch_from_repositories(""), None);
        assert_eq!(branch_from_conf("# c\nALPINE_MIRROR=https://x\nALPINE_BRANCH=v3.25\n"), Some("v3.25".to_string()));
        assert_eq!(branch_from_conf("ALPINE_BRANCH=../etc\n"), None);
        for ok in ["v3.25", "v10.0", "edge"] {
            assert!(valid_branch(ok), "{ok}");
        }
        for bad in ["", "3.25", "v3", "v3.", "v.5", "v3.25/..", "v3.25.1", "Edge", "v3.x", "v33333.1"] {
            assert!(!valid_branch(bad), "{bad}");
        }
    }

    #[test]
    fn installed_database() {
        let pkgs = parse_installed(INSTALLED).unwrap();
        assert_eq!(pkgs.len(), 5);
        assert_eq!(pkgs[1], Pkg { name: "ssl_client".into(), version: "1.38.0-r13".into(), origin: "busybox".into() });
        // No o: line: the package is its own origin.
        assert_eq!(pkgs[4].origin, "tmux");
        assert!(parse_installed("").is_err());
        assert!(parse_installed("\n\n").is_err());
        assert!(parse_installed("P:x\n\nP:y\nV:1\n").is_err());
        assert!(parse_installed("V:1\n").is_err());
    }

    #[test]
    fn sbom_packages() {
        let bom = r#"{"bomFormat":"CycloneDX","specVersion":"1.5",
          "metadata":{"properties":[{"name":"someid:codename","value":"x"},{"name":"someid:alpine-branch","value":"v3.25"}]},
          "components":[
            {"type":"library","name":"ssl_client","version":"1.38.0-r13","purl":"pkg:apk/alpine/ssl_client@1.38.0-r13?arch=x86_64",
             "properties":[{"name":"someid:apk:origin","value":"busybox"}]},
            {"type":"library","name":"plain","version":"1.0-r0","purl":"pkg:apk/someid/plain@1.0-r0"},
            {"type":"library","name":"rang-cli","version":"0.1.0","purl":"pkg:cargo/rang-cli@0.1.0"}]}"#;
        let (pkgs, branch) = parse_sbom(bom).unwrap();
        assert_eq!(branch.as_deref(), Some("v3.25"));
        assert_eq!(
            pkgs,
            [
                Pkg { name: "ssl_client".into(), version: "1.38.0-r13".into(), origin: "busybox".into() },
                Pkg { name: "plain".into(), version: "1.0-r0".into(), origin: "plain".into() },
            ]
        );
        assert!(parse_sbom("{}").is_err());
        assert!(parse_sbom(r#"{"bomFormat":"CycloneDX"}"#).is_err());
        assert!(parse_sbom(r#"{"bomFormat":"CycloneDX","components":[]}"#).is_err());
        assert!(parse_sbom(r#"{"bomFormat":"CycloneDX","components":[{"purl":"pkg:cargo/a@1"}]}"#).is_err());
        assert!(parse_sbom(r#"{"bomFormat":"CycloneDX","components":[{"purl":"pkg:apk/a/b@1","name":"b"}]}"#).is_err());
    }

    #[test]
    fn database_shape() {
        let mut db = SecDb::default();
        db.add(&vulnerable_db()).unwrap();
        assert_eq!(db.branch.as_deref(), Some("v3.25"));
        assert_eq!(db.fixes["busybox"].len(), 4);
        // A second file of the same branch adds to it; the same fixed version is merged.
        db.add(&db_json("v3.25", &pkg_json("busybox", r#"{"1.38.0-r14":["CVE-2099-0009"],"2.0-r0":null}"#))).unwrap();
        assert_eq!(db.fixes["busybox"].len(), 5);
        assert_eq!(db.fixes["busybox"][0].1, ["CVE-2099-0002", "CVE-2099-0003", "CVE-2099-0009"]);
        assert!(db.fixes["busybox"][4].1.is_empty());
        // Another branch in the same database is refused.
        assert!(db.add(&db_json("v3.24", "")).unwrap_err().contains("v3.24"));
        // A package without secfixes, or with null, has none; identifiers that are not strings
        // are left out, the fixed version stays.
        let mut db = SecDb::default();
        db.add(r#"{"distroversion":"edge","packages":[{"pkg":{"name":"a"}},{"pkg":{"name":"b","secfixes":null}},
                 {"pkg":{"name":"c","secfixes":{"1.0-r1":["CVE-1",7,{"x":1}],"1.0-r1":["CVE-2"]}}}]}"#)
            .unwrap();
        assert_eq!(db.branch.as_deref(), Some("edge"));
        assert_eq!(db.fixes.len(), 1);
        // The same fixed version twice under one package: both lists count.
        assert_eq!(db.fixes["c"], [("1.0-r1".to_string(), vec!["CVE-1".to_string(), "CVE-2".to_string()])]);
        // Each of these is refused for the one thing wrong with it (the message says which).
        for (bad, why) in [
            ("", "unexpected end"),
            ("[]", "not a JSON object"),
            ("{}", "does not say its branch"),
            (r#"{"packages":[]}"#, "does not say its branch"),
            (r#"{"distroversion":3,"packages":[]}"#, "distroversion is not a string"),
            (r#"{"distroversion":"v3.25"}"#, "no packages array"),
            (r#"{"distroversion":"v3.25","packages":{}}"#, "no packages array"),
            (r#"{"distroversion":"v3.25","packages":[{}]}"#, "has no pkg"),
            (r#"{"distroversion":"v3.25","packages":[{"pkg":{}}]}"#, "has no name"),
            (r#"{"distroversion":"v3.25","packages":[{"pkg":{"name":"a","secfixes":[]}}]}"#, "not an object"),
            (r#"{"distroversion":"v3.25","packages":[]} trailing"#, "after the end"),
            ("<html>not found</html>", "unexpected character"),
            // A member the text has twice: one of the two would be ignored.
            (r#"{"distroversion":"v3.25","distroversion":"v3.24","packages":[]}"#, "\"distroversion\" is there twice"),
            (r#"{"distroversion":"v3.25","packages":[],"packages":[]}"#, "\"packages\" is there twice"),
            (r#"{"distroversion":"v3.25","packages":[{"pkg":{"name":"a"},"pkg":{"name":"b"}}]}"#, "\"pkg\" is there twice"),
            (r#"{"distroversion":"v3.25","packages":[{"pkg":{"name":"a","name":"b"}}]}"#, "\"name\" is there twice"),
            (
                r#"{"distroversion":"v3.25","packages":[{"pkg":{"name":"a","secfixes":{},"secfixes":{"9-r0":["CVE-1"]}}}]}"#,
                "\"secfixes\" is there twice",
            ),
        ] {
            let e = SecDb::default().add(bad).expect_err(bad);
            assert!(e.contains(why), "{bad:?}: {e}");
        }
    }

    #[test]
    fn inventory_names_and_versions() {
        let pkg = |n: &str, v: &str, o: &str| Pkg { name: n.into(), version: v.into(), origin: o.into() };
        assert!(check_inventory(&parse_installed(INSTALLED).unwrap()).is_ok());
        assert!(check_inventory(&[pkg(".build-deps", "20261225.153000", ".build-deps"), pkg("gtk+3.0", "3.24.51-r0", "gtk+3.0")]).is_ok());
        for (bad, why) in [
            (pkg("busybox", "", "busybox"), "package busybox: not a version: \"\""),
            (pkg("busybox", "1.38.0-r13 ", "busybox"), "package busybox: not a version: \"1.38.0-r13 \""),
            (pkg("busybox", "1.38.0_bogus", "busybox"), "package busybox: not a version: \"1.38.0_bogus\""),
            (pkg("", "1.0-r0", "x"), "not a package name: \"\""),
            (pkg("bad name", "1.0-r0", "x"), "not a package name: \"bad name\""),
            (pkg("a\nb", "1.0-r0", "x"), "not a package name: \"a\\nb\""),
            (pkg("x", "1.0-r0", ""), "package x: not a package name for its origin: \"\""),
        ] {
            assert_eq!(check_inventory(&[pkg("ok", "1.0-r0", "ok"), bad]).unwrap_err(), why);
        }
    }

    /// The case the check is for: busybox is below the fixed version, but its own version
    /// cannot be read. Without the check every comparison of it has no answer, nothing is
    /// "affected", and the verdict would be clean.
    #[test]
    fn a_package_list_that_cannot_be_compared_is_no_verdict() {
        let s = Scratch::new("badlist", &[("db.json", &vulnerable_db())]);
        let bom = |version: &str| {
            format!(
                r#"{{"bomFormat":"CycloneDX","metadata":{{"properties":[{{"name":"someid:alpine-branch","value":"v3.25"}}]}},
                "components":[
                 {{"name":"musl","version":"1.2.6-r7","purl":"pkg:apk/alpine/musl@1.2.6-r7"}},
                 {{"name":"busybox","version":"{version}","purl":"pkg:apk/alpine/busybox@x"}}]}}"#
            )
        };
        let (db, bom_path) = (s.path("db.json"), s.path("bom.json"));
        for (version, shown) in [("", "\"\""), ("1.38.0-r13x", "\"1.38.0-r13x\""), ("v1.38.0", "\"v1.38.0\"")] {
            std::fs::write(s.0.join("installed"), INSTALLED.replacen("V:1.38.0-r13", &format!("V:{version}"), 1)).unwrap();
            std::fs::write(s.0.join("bom.json"), bom(version)).unwrap();
            for mode in [&[][..], &["--sbom", &bom_path]] {
                let list = if mode.is_empty() { s.path("installed") } else { s.path("bom.json") };
                for json in [&[][..], &["--json"]] {
                    let args = [&["--db", &db], mode, json].concat();
                    let (code, out, err) = run_in(&s, &args, &no_fetch);
                    assert_eq!(code, EXIT_NO_VERDICT, "{args:?}: {out}{err}");
                    assert!(out.is_empty(), "{args:?}: stdout: {out}");
                    assert_eq!(err, format!("rang audit: no verdict: {list}: package busybox: not a version: {shown}\n"));
                }
            }
        }
        // With the version as it should be, the same data gives the finding.
        std::fs::write(s.0.join("installed"), INSTALLED).unwrap();
        std::fs::write(s.0.join("bom.json"), bom("1.38.0-r13")).unwrap();
        assert_eq!(run_in(&s, &["--db", &s.path("db.json")], &no_fetch).0, EXIT_AFFECTED);
        assert_eq!(run_in(&s, &["--db", &s.path("db.json"), "--sbom", &s.path("bom.json")], &no_fetch).0, EXIT_AFFECTED);
        // A field or a member given twice, in either kind of list.
        std::fs::write(s.0.join("installed"), INSTALLED.replacen("V:1.38.0-r13", "V:1.38.0-r13\nV:9.9-r0", 1)).unwrap();
        let (code, out, err) = run_in(&s, &["--db", &s.path("db.json")], &no_fetch);
        assert_eq!((code, out.as_str()), (EXIT_NO_VERDICT, ""));
        assert!(err.contains("a package with two V: lines (9.9-r0)"), "{err}");
        let twice = bom("1.38.0-r13").replace(r#""version":"1.38.0-r13","#, r#""version":"1.38.0-r13","version":"9.9-r0","#);
        std::fs::write(s.0.join("bom.json"), twice).unwrap();
        let (code, out, err) = run_in(&s, &["--db", &s.path("db.json"), "--sbom", &s.path("bom.json")], &no_fetch);
        assert_eq!((code, out.as_str()), (EXIT_NO_VERDICT, ""));
        assert!(err.contains("\"version\" is there twice"), "{err}");
    }

    #[test]
    fn comparison() {
        let pkgs = parse_installed(INSTALLED).unwrap();
        let mut db = SecDb::default();
        db.add(&vulnerable_db()).unwrap();
        let r = evaluate(&pkgs, &db);
        assert_eq!((r.packages, r.listed), (5, 3));
        // busybox and ssl_client (both from busybox) are below -r14 and 1.38.1-r0, lowest
        // first; libcrypto3 is at the fixed version of openssl, so it is not affected.
        let names: Vec<&str> = r.affected.iter().map(|f| f.pkg.name.as_str()).collect();
        assert_eq!(names, ["busybox", "ssl_client"]);
        let versions: Vec<&str> = r.affected[0].fixes.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(versions, ["1.38.0-r14", "1.38.1-r0"]);
        assert!(r.uncomparable.is_empty());

        let mut clean = SecDb::default();
        clean.add(&clean_db()).unwrap();
        let r = evaluate(&pkgs, &clean);
        assert!(r.affected.is_empty() && r.uncomparable.is_empty());
        assert_eq!(r.listed, 3);
    }

    #[test]
    fn a_listed_version_that_is_not_one_is_reported_not_dropped() {
        let pkgs = parse_installed(INSTALLED).unwrap();
        let mut db = SecDb::default();
        db.add(&db_json("v3.25", &pkg_json("musl", r#"{"1.2.7_bogus-r0":["CVE-2099-0010"],"1.2.9-r0":["CVE-2099-0011"]}"#)))
            .unwrap();
        let r = evaluate(&pkgs, &db);
        assert_eq!(r.affected.len(), 1);
        assert_eq!(r.affected[0].fixes, [("1.2.9-r0".to_string(), vec!["CVE-2099-0011".to_string()])]);
        assert_eq!(r.uncomparable.len(), 1);
        assert_eq!(r.uncomparable[0].listed, "1.2.7_bogus-r0");
    }

    #[test]
    fn vulnerable_fixture_exits_1_with_the_cve_and_the_fix() {
        let s = Scratch::new("vuln", &[("db.json", &vulnerable_db())]);
        let (code, out, err) = run_in(&s, &["--db", &s.path("db.json")], &no_fetch);
        assert_eq!(code, EXIT_AFFECTED, "{out}{err}");
        assert!(out.contains("busybox 1.38.0-r13: fixed in 1.38.0-r14: CVE-2099-0002 CVE-2099-0003\n"), "{out}");
        assert!(out.contains("busybox 1.38.0-r13: fixed in 1.38.1-r0: CVE-2099-0004\n"), "{out}");
        assert!(out.contains("ssl_client 1.38.0-r13 (from busybox): fixed in 1.38.0-r14: CVE-2099-0002 CVE-2099-0003\n"));
        // Fixed at or below the installed version, the "0" entry, a package that is not
        // installed: none of them is reported.
        for absent in ["CVE-2022-0001", "CVE-2017-0001", "CVE-2099-0005", "CVE-2099-0006", "CVE-2099-0007", "zlib"] {
            assert!(!out.contains(absent), "{absent} in: {out}");
        }
        assert!(out.ends_with(&format!(
            "rang audit: 2 of the 5 packages of this system are below a version with security fixes \
             (security database of v3.25: {}; it lists 3 of them)\n",
            s.path("db.json")
        )));
        assert_eq!(out.lines().count(), 5);
        assert!(err.is_empty(), "{err}");
    }

    #[test]
    fn clean_fixture_exits_0() {
        let s = Scratch::new("clean", &[("db.json", &clean_db())]);
        let (code, out, err) = run_in(&s, &["--db", &s.path("db.json")], &no_fetch);
        assert_eq!(code, EXIT_CLEAN, "{out}{err}");
        assert_eq!(
            out,
            format!(
                "rang audit: none of the 5 packages of this system is below a version with security fixes \
                 (security database of v3.25: {}; it lists 3 of them)\n",
                s.path("db.json")
            )
        );
        assert!(err.is_empty());
    }

    #[test]
    fn json_output() {
        let s = Scratch::new("json", &[("db.json", &vulnerable_db()), ("clean.json", &clean_db())]);
        let (code, out, _) = run_in(&s, &["--json", "--db", &s.path("db.json")], &no_fetch);
        assert_eq!(code, EXIT_AFFECTED);
        assert_eq!(out.lines().count(), 1);
        let v = json::parse(&out).unwrap();
        assert_eq!(v.get("branch").unwrap().as_str(), Some("v3.25"));
        assert_eq!(v.get("packages"), Some(&json::Value::Num("5".into())));
        let affected = v.get("affected").unwrap().as_arr().unwrap();
        assert_eq!(affected.len(), 2);
        assert_eq!(affected[1].get("package").unwrap().as_str(), Some("ssl_client"));
        assert_eq!(affected[1].get("origin").unwrap().as_str(), Some("busybox"));
        assert_eq!(affected[1].get("installed").unwrap().as_str(), Some("1.38.0-r13"));
        let fix = &affected[1].get("fixes").unwrap().as_arr().unwrap()[0];
        assert_eq!(fix.get("version").unwrap().as_str(), Some("1.38.0-r14"));
        assert_eq!(fix.get("ids").unwrap().as_arr().unwrap()[0].as_str(), Some("CVE-2099-0002"));

        let (code, out, _) = run_in(&s, &["--json", "--db", &s.path("clean.json")], &no_fetch);
        assert_eq!(code, EXIT_CLEAN);
        let v = json::parse(&out).unwrap();
        assert!(v.get("affected").unwrap().as_arr().unwrap().is_empty());
        assert!(v.get("uncomparable").unwrap().as_arr().unwrap().is_empty());
    }

    #[test]
    fn no_verdict_is_never_clean() {
        let s = Scratch::new(
            "bad",
            &[
                ("truncated.json", &vulnerable_db()[..200]),
                ("html.json", "<html>404</html>"),
                ("other-branch.json", &db_json("v3.24", "")),
                ("empty.json", ""),
                ("half/main.json", &clean_db()),
                ("binary.json", "\u{0}"),
                // Of the right branch, well formed, and listing nothing: not the database.
                ("nothing.json", &db_json("v3.25", "")),
                ("nothing/main.json", &db_json("v3.25", "")),
                ("nothing/community.json", &db_json("v3.25", &pkg_json("x", "null"))),
                ("no-branch.json", r#"{"packages":[{"pkg":{"name":"busybox","secfixes":{"9-r0":["CVE-1"]}}}]}"#),
            ],
        );
        for db in [
            "truncated.json",
            "html.json",
            "other-branch.json",
            "empty.json",
            "nosuch.json",
            "half",
            "binary.json",
            "nothing.json",
            "nothing",
            "no-branch.json",
        ] {
            for json in [false, true] {
                let mut args = vec!["--db".to_string(), s.path(db)];
                if json {
                    args.push("--json".to_string());
                }
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                let (code, out, err) = run_in(&s, &args, &no_fetch);
                assert_eq!(code, EXIT_NO_VERDICT, "{db}: {out}{err}");
                assert!(out.is_empty(), "{db}: stdout: {out}");
                assert!(err.starts_with("rang audit: no verdict: ") && err.lines().count() == 1, "{db}: {err}");
            }
        }
        // The package list: missing, or empty.
        let s2 = Scratch::new("nopkgs", &[("db.json", &clean_db())]);
        std::fs::write(s2.0.join("installed"), "").unwrap();
        assert_eq!(run_in(&s2, &["--db", &s2.path("db.json")], &no_fetch).0, EXIT_NO_VERDICT);
        std::fs::remove_file(s2.0.join("installed")).unwrap();
        assert_eq!(run_in(&s2, &["--db", &s2.path("db.json")], &no_fetch).0, EXIT_NO_VERDICT);
    }

    #[test]
    fn default_source_is_the_published_database_of_the_installed_branch() {
        let s = Scratch::new("url", &[]);
        let asked = RefCell::new(Vec::new());
        let fetch = |url: &str| {
            asked.borrow_mut().push(url.to_string());
            Ok(if url.ends_with("/main.json") { vulnerable_db() } else { db_json("v3.25", "") }.into_bytes())
        };
        let (code, out, _) = run_in(&s, &[], &fetch);
        assert_eq!(code, EXIT_AFFECTED);
        assert_eq!(
            *asked.borrow(),
            ["https://secdb.alpinelinux.org/v3.25/main.json", "https://secdb.alpinelinux.org/v3.25/community.json"]
        );
        assert!(out.contains("(security database of v3.25: https://secdb.alpinelinux.org/v3.25; it lists 3 of them)"), "{out}");

        // An https URL given with --db is a directory of the two files.
        asked.borrow_mut().clear();
        let (code, _, _) = run_in(&s, &["--db", "https://mirror.example/secdb/v3.25/"], &fetch);
        assert_eq!(code, EXIT_AFFECTED);
        assert_eq!(asked.borrow()[1], "https://mirror.example/secdb/v3.25/community.json");

        // The live image has no repositories file: the branch comes from the recipe's file.
        std::fs::remove_file(s.0.join("repositories")).unwrap();
        std::fs::write(s.0.join("branch.conf"), "ALPINE_BRANCH=v3.25\n").unwrap();
        asked.borrow_mut().clear();
        assert_eq!(run_in(&s, &[], &fetch).0, EXIT_AFFECTED);
        assert_eq!(asked.borrow()[0], "https://secdb.alpinelinux.org/v3.25/main.json");
    }

    #[test]
    fn a_failed_download_is_no_verdict() {
        let s = Scratch::new("offline", &[]);
        let offline = |url: &str| Err(format!("cannot download {url}: wget: bad address"));
        let (code, out, err) = run_in(&s, &[], &offline);
        assert_eq!(code, EXIT_NO_VERDICT);
        assert!(out.is_empty());
        assert!(err.contains("bad address") && err.contains("no verdict"), "{err}");
        // The second file fails: half a database is no verdict either.
        let half = |url: &str| {
            if url.ends_with("/main.json") {
                Ok(clean_db().into_bytes())
            } else {
                Err("cannot download".to_string())
            }
        };
        assert_eq!(run_in(&s, &[], &half).0, EXIT_NO_VERDICT);
        // A page that is not the database (a captive portal, an error page).
        let page = |_: &str| Ok(b"<html>login</html>".to_vec());
        assert_eq!(run_in(&s, &[], &page).0, EXIT_NO_VERDICT);
        // No branch to be found and no --db: nothing to ask for.
        std::fs::remove_file(s.0.join("repositories")).unwrap();
        let (code, _, err) = run_in(&s, &[], &no_fetch);
        assert_eq!(code, EXIT_NO_VERDICT);
        assert!(err.contains("name it with --branch"), "{err}");
    }

    #[test]
    fn packages_of_an_unknown_branch_are_no_verdict_with_a_database_given_too() {
        // Neither a repositories file nor the recipe's file: nothing says which branch the
        // installed packages are of. The database is a good one, and against it they are
        // clean; that is not known to mean anything.
        let s = Scratch::new("nobranch", &[("db.json", &clean_db()), ("hit.json", &vulnerable_db())]);
        std::fs::remove_file(s.0.join("repositories")).unwrap();
        let (clean, hit) = (s.path("db.json"), s.path("hit.json"));
        for db in [&clean, &hit] {
            for json in [false, true] {
                let mut args = vec!["--db", db.as_str()];
                if json {
                    args.push("--json");
                }
                let (code, out, err) = run_in(&s, &args, &no_fetch);
                assert_eq!(code, EXIT_NO_VERDICT, "{db}: {out}{err}");
                assert!(out.is_empty(), "{db}: stdout: {out}");
                assert_eq!(
                    err,
                    "rang audit: no verdict: cannot tell the Alpine branch of the packages of this system: \
                     name it with --branch <vX.Y|edge>\n"
                );
            }
        }
        // Named, the same two databases give their verdicts ...
        assert_eq!(run_in(&s, &["--db", &clean, "--branch", "v3.25"], &no_fetch).0, EXIT_CLEAN);
        let (code, out, _) = run_in(&s, &["--db", &hit, "--branch", "v3.25", "--json"], &no_fetch);
        assert_eq!(code, EXIT_AFFECTED);
        assert!(out.starts_with(r#"{"branch":"v3.25","#), "{out}");
        // ... a database of another branch than the one named is refused ...
        let (code, out, err) = run_in(&s, &["--db", &clean, "--branch", "v3.24"], &no_fetch);
        assert_eq!((code, out.as_str()), (EXIT_NO_VERDICT, ""));
        assert!(err.contains("is for v3.25, the packages are of v3.24") && err.lines().count() == 1, "{err}");
        // ... and without --db the named branch is the one asked for.
        let asked = RefCell::new(Vec::new());
        let fetch = |url: &str| {
            asked.borrow_mut().push(url.to_string());
            Ok(clean_db().into_bytes())
        };
        assert_eq!(run_in(&s, &["--branch", "v3.25"], &fetch).0, EXIT_CLEAN);
        assert_eq!(asked.borrow()[0], "https://secdb.alpinelinux.org/v3.25/main.json");
        // A name that contradicts what the system itself says is no verdict, not a choice.
        std::fs::write(s.0.join("branch.conf"), "ALPINE_BRANCH=v3.25\n").unwrap();
        let (code, out, err) = run_in(&s, &["--db", &clean, "--branch", "v3.24"], &no_fetch);
        assert_eq!((code, out.as_str()), (EXIT_NO_VERDICT, ""));
        assert!(err.contains("--branch names v3.24, this system says v3.25"), "{err}");
        assert_eq!(run_in(&s, &["--db", &clean, "--branch", "v3.25"], &no_fetch).0, EXIT_CLEAN);
        // An SBOM that does not state its branch: the same.
        let bom = r#"{"bomFormat":"CycloneDX","components":[
            {"name":"busybox","version":"1.38.0-r14","purl":"pkg:apk/alpine/busybox@1.38.0-r14"}]}"#;
        std::fs::write(s.0.join("bom.json"), bom).unwrap();
        let bom = s.path("bom.json");
        let (code, out, err) = run_in(&s, &["--sbom", &bom, "--db", &clean], &no_fetch);
        assert_eq!((code, out.as_str()), (EXIT_NO_VERDICT, ""));
        assert!(err.contains("name it with --branch") && err.lines().count() == 1, "{err}");
    }

    /// A stand-in for wget: `sh -c <script>`.
    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", script]);
        c
    }

    fn limits(bytes: u64, total_ms: u64) -> FetchLimits {
        FetchLimits { bytes, stderr_bytes: 64, total: Duration::from_millis(total_ms) }
    }

    /// True once the process `pid` is gone: waited for, so not a zombie either.
    fn gone(pid: &str) -> bool {
        !Path::new("/proc").join(pid.trim()).exists()
    }

    #[test]
    fn a_download_is_read_up_to_the_limit_and_no_further() {
        let s = Scratch::new("fetch", &[("answer", &"x".repeat(5000))]);
        let cat = format!("cat {}", s.path("answer"));
        // At the limit: all of it. One byte over: refused, whatever the rest is.
        assert_eq!(fetch_with(&mut sh(&cat), "URL", &limits(5000, 10_000)).unwrap().len(), 5000);
        let e = fetch_with(&mut sh(&cat), "URL", &limits(4999, 10_000)).unwrap_err();
        assert_eq!(e, "cannot download URL: it is larger than 4999 bytes");
        // An answer without an end: stopped at the limit, at once, and the child is gone.
        let pidfile = s.path("pid");
        let started = Instant::now();
        let e = fetch_with(&mut sh(&format!("echo $$ > {pidfile}; exec yes")), "URL", &limits(1000, 60_000)).unwrap_err();
        assert_eq!(e, "cannot download URL: it is larger than 1000 bytes");
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
        assert!(gone(&std::fs::read_to_string(&pidfile).unwrap()), "the child is still there");
        // The verb: an answer over the limit is no verdict.
        let big = |_: &str| fetch_with(&mut sh(&cat), "URL", &limits(100, 10_000));
        let (code, out, err) = run_in(&s, &[], &big);
        assert_eq!((code, out.as_str()), (EXIT_NO_VERDICT, ""));
        assert_eq!(err, "rang audit: no verdict: cannot download URL: it is larger than 100 bytes\n");
    }

    #[test]
    fn a_download_that_does_not_end_is_killed_and_waited_for() {
        let s = Scratch::new("slow", &[]);
        let pidfile = s.path("pid");
        // Nothing on stdout, ever.
        let started = Instant::now();
        let e = fetch_with(&mut sh(&format!("echo $$ > {pidfile}; exec sleep 600")), "URL", &limits(1000, 300)).unwrap_err();
        assert_eq!(e, "cannot download URL: it took longer than 0.3 s");
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
        assert!(gone(&std::fs::read_to_string(&pidfile).unwrap()), "the child is still there");
        // stdout closed, the process stays: the same end.
        let started = Instant::now();
        let e = fetch_with(&mut sh(&format!("echo $$ > {pidfile}; echo data; exec sleep 600 >&-")), "URL", &limits(1000, 300))
            .unwrap_err();
        assert_eq!(e, "cannot download URL: it took longer than 0.3 s");
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
        assert!(gone(&std::fs::read_to_string(&pidfile).unwrap()), "the child is still there");
    }

    #[test]
    fn a_download_that_fails_says_why_in_one_bounded_line() {
        assert_eq!(fetch_with(&mut sh("printf hello"), "URL", &limits(1000, 10_000)).unwrap(), b"hello");
        let e = fetch_with(&mut sh("echo \"wget: bad address 'x'\" >&2; echo more >&2; exit 1"), "URL", &limits(1000, 10_000));
        assert_eq!(e.unwrap_err(), "cannot download URL: wget: bad address 'x'");
        // Output before the failure is not an answer.
        let e = fetch_with(&mut sh("echo partial; exit 4"), "URL", &limits(1000, 10_000));
        assert_eq!(e.unwrap_err(), "cannot download URL: wget: failed");
        assert_eq!(fetch_with(&mut sh("true"), "URL", &limits(1000, 10_000)).unwrap_err(), "cannot download URL: empty answer");
        // Far more on stderr than is kept (and than a pipe holds): read away, 64 bytes kept.
        let noisy = "i=0; while [ $i -lt 20000 ]; do printf 0123456789 >&2; i=$((i+1)); done; exit 1";
        let e = fetch_with(&mut sh(noisy), "URL", &limits(1000, 60_000)).unwrap_err();
        assert_eq!(e, format!("cannot download URL: wget: {}", &"0123456789".repeat(7)[..64]));
        let e = fetch_with(&mut Command::new("/nonexistent/wget"), "URL", &limits(1000, 10_000)).unwrap_err();
        assert!(e.starts_with("cannot download URL: cannot run /nonexistent/wget: "), "{e}");
    }

    #[test]
    fn usage_errors_and_help() {
        let s = Scratch::new("usage", &[]);
        assert_eq!(run_in(&s, &["--bogus"], &no_fetch).0, EXIT_USAGE);
        assert_eq!(run_in(&s, &["--db"], &no_fetch).0, EXIT_USAGE);
        // Not https: refused before anything is downloaded.
        let (code, _, err) = run_in(&s, &["--db", "http://mirror.example/v3.25"], &no_fetch);
        assert_eq!(code, EXIT_USAGE);
        assert!(err.contains("only an https URL"), "{err}");
        let (code, out, _) = run_in(&s, &["--help"], &no_fetch);
        assert_eq!(code, 0);
        assert_eq!(out, HELP);
        assert!(HELP.lines().count() <= 25);
    }

    #[test]
    fn sbom_mode_checks_the_document_not_the_system() {
        let bom = r#"{"bomFormat":"CycloneDX",
          "metadata":{"properties":[{"name":"someid:alpine-branch","value":"v3.25"}]},
          "components":[
            {"name":"busybox","version":"1.38.0-r14","purl":"pkg:apk/alpine/busybox@1.38.0-r14",
             "properties":[{"name":"someid:apk:origin","value":"busybox"}]},
            {"name":"libssl3","version":"3.5.8-r0","purl":"pkg:apk/alpine/libssl3@3.5.8-r0",
             "properties":[{"name":"someid:apk:origin","value":"openssl"}]}]}"#;
        let s = Scratch::new("sbom", &[("bom.json", bom), ("db.json", &vulnerable_db()), ("old.json", &db_json("v3.24", ""))]);
        let (code, out, _) = run_in(&s, &["--sbom", &s.path("bom.json"), "--db", &s.path("db.json")], &no_fetch);
        assert_eq!(code, EXIT_AFFECTED);
        assert_eq!(
            out,
            format!(
                "busybox 1.38.0-r14: fixed in 1.38.1-r0: CVE-2099-0004\n\
                 libssl3 3.5.8-r0 (from openssl): fixed in 3.5.9-r0: CVE-2099-0006\n\
                 libssl3 3.5.8-r0 (from openssl): fixed in 3.5.10-r0: CVE-2099-0005\n\
                 rang audit: 2 of the 2 packages of {} are below a version with security fixes \
                 (security database of v3.25: {}; it lists 2 of them)\n",
                s.path("bom.json"),
                s.path("db.json")
            )
        );
        // The document's branch is checked against the database's.
        let (code, _, err) = run_in(&s, &["--sbom", &s.path("bom.json"), "--db", &s.path("old.json")], &no_fetch);
        assert_eq!(code, EXIT_NO_VERDICT);
        assert!(err.contains("is for v3.24, the packages are of v3.25"), "{err}");
        assert_eq!(run_in(&s, &["--sbom", &s.path("nosuch.json"), "--db", &s.path("db.json")], &no_fetch).0, EXIT_NO_VERDICT);
        assert_eq!(run_in(&s, &["--sbom", &s.path("db.json"), "--db", &s.path("db.json")], &no_fetch).0, EXIT_NO_VERDICT);
    }
}
