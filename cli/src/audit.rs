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
//! stdout. One listed version that is not a version (so it cannot be compared) is a warning
//! on stderr and a count in the summary, not a failure: it says nothing about the others.
use crate::{apkver, json};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const EXIT_CLEAN: u8 = 0;
pub const EXIT_AFFECTED: u8 = 1;
pub const EXIT_USAGE: u8 = 2;
/// Not 3: the dispatcher's man page gives 3 to "denied".
pub const EXIT_NO_VERDICT: u8 = 4;

/// Where the database is published (D09.10); the branch and the file name are appended.
pub const DEFAULT_DB_URL: &str = "https://secdb.alpinelinux.org";
/// The repositories of a branch, one database file each.
pub const DB_FILES: [&str; 2] = ["main.json", "community.json"];
/// Largest file read or downloaded (a database file is a few MiB).
const MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Seconds without data before a download is given up.
const FETCH_TIMEOUT: &str = "20";
/// The download never runs as root: when the verb does, wget runs as this uid and gid
/// (`nobody`), with no supplementary groups.
const UNPRIVILEGED_ID: u32 = 65534;

pub const HELP: &str = "\
usage: rang audit [--json] [--db <dir|file|https-url>] [--sbom <file>]
Lists the installed packages that are below a version with security fixes,
according to the Alpine security database of the installed branch.
  --db    the database: a directory with main.json and community.json, one
          such file, or the https URL of such a directory
          (default: https://secdb.alpinelinux.org/<branch>)
  --sbom  check the packages of a CycloneDX SBOM instead of this system's
  --json  one JSON object on stdout instead of text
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
    pub help: bool,
}

/// Parses the arguments after `audit`. `--db` and `--sbom` take a value, as the next
/// argument or after `=`. Anything else but `--json` and `--help` is a usage error.
pub fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut a = Args { json: false, db: None, sbom: None, help: false };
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
            "--db" | "--sbom" => {
                let v = match inline {
                    Some(v) => v,
                    None => it.next().cloned().ok_or_else(|| format!("{flag} needs a value"))?,
                };
                if v.is_empty() {
                    return Err(format!("{flag} needs a value"));
                }
                let slot = if flag == "--db" { &mut a.db } else { &mut a.sbom };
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
    let (mut name, mut version, mut origin) = (None, None, None);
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
        } else if let Some(v) = line.strip_prefix("P:") {
            name = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("V:") {
            version = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("o:") {
            origin = Some(v.to_string());
        }
    }
    if pkgs.is_empty() {
        return Err("no package in it".to_string());
    }
    Ok(pkgs)
}

/// The value of the first property of `props` whose name ends with `suffix` (the names
/// start with the product id, which is not spelled here).
fn property<'a>(props: Option<&'a json::Value>, suffix: &str) -> Option<&'a str> {
    props?.as_arr()?.iter().find_map(|p| {
        let name = p.get("name")?.as_str()?;
        if name.ends_with(suffix) {
            p.get("value")?.as_str()
        } else {
            None
        }
    })
}

/// The apk packages of a CycloneDX document (scripts/sbom): the components whose purl is
/// `pkg:apk/...`, with the origin from their `...:apk:origin` property, and the Alpine
/// branch from the `...:alpine-branch` property of the metadata, if it is there.
pub fn parse_sbom(text: &str) -> Result<(Vec<Pkg>, Option<String>), String> {
    let doc = json::parse(text)?;
    if doc.get("bomFormat").and_then(json::Value::as_str) != Some("CycloneDX") {
        return Err("not a CycloneDX document".to_string());
    }
    let comps = doc.get("components").and_then(json::Value::as_arr).ok_or("no components")?;
    let mut pkgs = Vec::new();
    for c in comps {
        let purl = c.get("purl").and_then(json::Value::as_str).unwrap_or("");
        if !purl.starts_with("pkg:apk/") {
            continue;
        }
        let field = |k: &str| {
            c.get(k).and_then(json::Value::as_str).filter(|s| !s.is_empty()).ok_or(format!("{purl}: no {k}"))
        };
        let (name, version) = (field("name")?, field("version")?);
        let origin = property(c.get("properties"), ":apk:origin").unwrap_or(name);
        pkgs.push(Pkg { name: name.to_string(), version: version.to_string(), origin: origin.to_string() });
    }
    if pkgs.is_empty() {
        return Err("no apk package in it".to_string());
    }
    let branch = property(doc.get("metadata").and_then(|m| m.get("properties")), ":alpine-branch");
    Ok((pkgs, branch.map(str::to_string)))
}

impl SecDb {
    /// Adds one database file. The shape must be the database's: an object with a
    /// `packages` array of `{"pkg": {"name": ..., "secfixes": {...}}}`. A package without
    /// `secfixes` has none. An identifier that is not a string is left out: the fixed
    /// version it stands under still counts, so no finding is lost.
    pub fn add(&mut self, text: &str) -> Result<(), String> {
        let doc = json::parse(text)?;
        if doc.as_obj().is_none() {
            return Err("not a JSON object".to_string());
        }
        match doc.get("distroversion") {
            None => {}
            Some(json::Value::Str(b)) => match &self.branch {
                Some(have) if have != b => return Err(format!("it is for {b}, another file for {have}")),
                _ => self.branch = Some(b.clone()),
            },
            Some(_) => return Err("its distroversion is not a string".to_string()),
        }
        let packages = doc.get("packages").and_then(json::Value::as_arr).ok_or("no packages array")?;
        for (i, p) in packages.iter().enumerate() {
            let pkg = p.get("pkg").ok_or(format!("packages[{i}] has no pkg"))?;
            let name = pkg.get("name").and_then(json::Value::as_str).ok_or(format!("packages[{i}] has no name"))?;
            let fixes = match pkg.get("secfixes") {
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

/// Downloads `url` with the system's own `wget` (busybox's in the image), never as root:
/// started by root it runs as `nobody`. Any failure, or an empty answer, is an error.
pub fn fetch_with_wget(url: &str) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("wget");
    cmd.args(["-q", "-T", FETCH_TIMEOUT, "-O", "-", url]).stdin(Stdio::null());
    if std::fs::metadata("/proc/self").map(|m| m.uid() == 0).unwrap_or(false) {
        // As root, std also drops the supplementary groups when a uid is given.
        cmd.uid(UNPRIVILEGED_ID).gid(UNPRIVILEGED_ID);
    }
    let out = cmd.output().map_err(|e| format!("cannot run wget: {e}"))?;
    if !out.status.success() {
        // wget's own first line, without the "wget: " busybox puts before it.
        let why = String::from_utf8_lossy(&out.stderr);
        let why = why.lines().next().unwrap_or("").trim();
        let why = why.strip_prefix("wget: ").unwrap_or(why);
        return Err(format!("cannot download {url}: wget: {}", if why.is_empty() { "failed" } else { why }));
    }
    if out.stdout.is_empty() {
        return Err(format!("cannot download {url}: empty answer"));
    }
    if out.stdout.len() as u64 > MAX_BYTES {
        return Err(format!("{url} is larger than {MAX_BYTES} bytes"));
    }
    Ok(out.stdout)
}

/// Reads the database from `source` (`--db`, or None for the published one of `branch`).
/// Returns it with a description of where it came from.
fn load_db(source: Option<&str>, branch: Option<&str>, sys: &Sys) -> Result<(SecDb, String), (u8, String)> {
    let no = |m: String| (EXIT_NO_VERDICT, m);
    let mut db = SecDb::default();
    let url_base = match source {
        Some(s) if s.starts_with("https://") => Some(s.trim_end_matches('/').to_string()),
        Some(s) if s.contains("://") => {
            return Err((EXIT_USAGE, format!("--db: only an https URL, a directory or a file: {s}")))
        }
        Some(_) => None,
        None => {
            let b = branch.ok_or_else(|| no("cannot tell the Alpine branch of this system: give --db".to_string()))?;
            Some(format!("{DEFAULT_DB_URL}/{b}"))
        }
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
    if let (Some(want), Some(have)) = (branch, &db.branch) {
        if want != have {
            return Err(no(format!("the database at {described} is for {have}, the packages are of {want}")));
        }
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
        Err((code, msg)) => {
            let _ = writeln!(err, "rang audit: {msg}");
            if code == EXIT_NO_VERDICT {
                let _ = writeln!(err, "rang audit: no verdict: nothing was checked");
            }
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
    if let Some(b) = &branch {
        if !valid_branch(b) {
            return Err(no(format!("{what}: not an Alpine branch name: {b}")));
        }
    }
    let (db, source) = load_db(a.db.as_deref(), branch.as_deref(), sys)?;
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
    let db_branch = db.branch.as_deref().or(branch.as_deref());
    let stdout = if a.json {
        render_json(&report, db_branch, &source)
    } else {
        let db_text = match db_branch {
            Some(b) => format!("security database of {b}: {source}"),
            None => format!("security database: {source}"),
        };
        render_text(&report, &what, &db_text)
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
        assert_eq!(a, Args { json: true, db: Some("/x".into()), sbom: Some("/y".into()), help: false });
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
        db.add(r#"{"packages":[{"pkg":{"name":"a"}},{"pkg":{"name":"b","secfixes":null}},
                 {"pkg":{"name":"c","secfixes":{"1.0-r1":["CVE-1",7,{"x":1}]}}}]}"#)
            .unwrap();
        assert_eq!(db.branch, None);
        assert_eq!(db.fixes.len(), 1);
        assert_eq!(db.fixes["c"], [("1.0-r1".to_string(), vec!["CVE-1".to_string()])]);
        for bad in [
            "",
            "[]",
            "{}",
            r#"{"packages":{}}"#,
            r#"{"packages":[{}]}"#,
            r#"{"packages":[{"pkg":{}}]}"#,
            r#"{"packages":[{"pkg":{"name":"a","secfixes":[]}}]}"#,
            r#"{"distroversion":3,"packages":[]}"#,
            r#"{"packages":[]} trailing"#,
            "<html>not found</html>",
        ] {
            assert!(SecDb::default().add(bad).is_err(), "accepted: {bad:?}");
        }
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
            ],
        );
        for db in ["truncated.json", "html.json", "other-branch.json", "empty.json", "nosuch.json", "half", "binary.json"] {
            for json in [false, true] {
                let mut args = vec!["--db".to_string(), s.path(db)];
                if json {
                    args.push("--json".to_string());
                }
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                let (code, out, err) = run_in(&s, &args, &no_fetch);
                assert_eq!(code, EXIT_NO_VERDICT, "{db}: {out}{err}");
                assert!(out.is_empty(), "{db}: stdout: {out}");
                assert!(err.contains("no verdict"), "{db}: {err}");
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
        assert!(err.contains("give --db"), "{err}");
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
