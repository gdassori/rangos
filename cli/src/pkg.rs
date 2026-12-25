//! `ao add`, `ao try`, `ao rm` on a classic, persistent root (T05.2; D05.1 and D05.1a of
//! plan/design/05-software.md): every native package is the `core` route, `apk add` on the
//! real root is the persistent action, and `/etc` under git is the record.
//!
//! Two halves, one module:
//! - the caller's half (`run_user`, the `ao` binary): checks the request, prints the route,
//!   resolves it with `apk --simulate`, asks for confirmation, and then hands the same
//!   request to the root half - in this process when it already is root, through `doas`
//!   otherwise (the installer writes one doas rule, for `HELPER` only);
//! - the root half (`run_priv`; the same binary under the name `ao-priv`, a link at
//!   `HELPER`): checks the request again, runs `apk`, and records the change as one commit
//!   in the `/etc` repository, `add: <names>` or `rm: <names>`.
//!
//! A commit holds what the operation itself changed: the line of `/etc/apk/world` for each
//! named package and the paths of `/etc` that were clean before and are not after. A path
//! that was already modified before stays as it was, visible in `git status` (D05.1a), and
//! is never folded into a commit named after a package.
//!
//! `ao try` installs without a commit and writes a record per package under
//! `/var/lib/PRODUCT_ID/try/` (the names are also published in `/run/PRODUCT_ID/try.list`).
//! A record names the session that tried the package. `ao-priv gc` (the OpenRC service
//! `os-try-gc`, run at every boot and on request) removes what is still recorded there,
//! whoever tried it; a watcher started by `ao try` removes what its own session tried, and
//! nothing else, once that session has ended. `ao try --promote`, or a plain `ao <name>`,
//! keeps the package instead and commits it. A package the last commit lists is never
//! removed by either, and neither removes anything when that commit cannot be read.
//!
//! One lock (`Lock`) is held by the root half from before it looks at `/etc` until the
//! change is recorded or undone, the try records included: two requests never work on the
//! `/etc` repository at the same time.
//!
//! A package published in a vendor's own apk repository (`vendor`: Claude Code, T06.1) is
//! the same `core` route with one step before it: the root half adds the repository line
//! and the vendor's signing key, checked against its pinned hash, and both become part of
//! the `add:` commit. If the install fails they are taken out again. Such a package is
//! installed, never tried: a signing key is not something to sample. The repositories file
//! is read and written as bytes and keeps its mode and owner; what cannot be read is an
//! error, never an empty file; the install is refused while that file or the key's path has
//! uncommitted changes, so that every such commit holds the line, the key and the world
//! lines; a rollback restores the exact file (or its absence) and reports its own failure.
//! What the vendor's program needs and its package does not depend on (bash, for Claude
//! Code) is added to the names of the request: the same transaction, commit and rollback.
//!
//! Every external program is started with an argument vector; no shell is involved, and a
//! package name is accepted only if it is made of the characters package names are made of.
use crate::sub;
use crate::vendor::{self, KeyState, Vendor};
use std::collections::BTreeSet;
use std::io::{IsTerminal, Write};
use std::os::unix::process::CommandExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The root half: a link to the `ao` binary, and the only command the installed system's
/// doas rule permits.
pub const HELPER: &str = "/usr/libexec/os/ao-priv";
const ETC: &str = "/etc";
const WORLD: &str = "/etc/apk/world";
/// `WORLD` as the `/etc` repository names it.
const WORLD_REL: &str = "apk/world";
/// How long a request waits for the one that holds the lock before it gives up.
const LOCK_WAIT_SECS: u64 = 120;

/// Packages `ao rm` refuses to remove (D05.1): without them the system does not boot, cannot
/// install anything, or cannot record what it installs.
const PROTECTED: &[&str] = &[
    "alpine-base",
    "alpine-baselayout",
    "alpine-keys",
    "apk-tools",
    "busybox",
    "claude-code",
    "cryptsetup",
    "doas",
    "e2fsprogs",
    "efi-mkuki",
    "git",
    "linux-lts",
    "mkinitfs",
    "musl",
    "openrc",
    "systemd-boot",
    "systemd-efistub",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Add,
    Try,
    Rm,
}

impl Verb {
    pub fn word(self) -> &'static str {
        match self {
            Verb::Add => "add",
            Verb::Try => "try",
            Verb::Rm => "rm",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub verb: Verb,
    pub names: Vec<String>,
    pub yes: bool,
    pub json: bool,
    pub promote: bool,
}

/// A package name as apk knows it, and nothing else: no option (a leading `-`), no version
/// constraint (`=`, `<`, `>`, `~`), no repository tag (`@`), no path and no `.apk` file.
/// apk takes a word with `.apk` in it for a package file to read from the current
/// directory, where anybody may have put an old, genuinely signed one: such a word is
/// refused too.
pub fn valid_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 128
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-'))
        && !s.to_ascii_lowercase().contains(".apk")
}

/// `s` made safe to print in an error message: control characters escaped, cut at 60.
fn printable(s: &str) -> String {
    s.chars().take(60).flat_map(char::escape_default).collect()
}

/// Parses what follows the verb. Flags: `--yes`/`-y`, `--json`, `--core` (the only route
/// there is, accepted for scripts that name it), `--promote` (with `try`), and `--` to end
/// the flags. Every other word must be a package name.
pub fn parse(verb: Verb, args: &[String]) -> Result<Request, String> {
    let mut r = Request { verb, names: Vec::new(), yes: false, json: false, promote: false };
    let mut flags = true;
    for a in args {
        if flags && a.starts_with('-') {
            match a.as_str() {
                "--" => flags = false,
                "--yes" | "-y" => r.yes = true,
                "--json" => r.json = true,
                "--core" => {}
                "--promote" if verb == Verb::Try => r.promote = true,
                _ => return Err(format!("unknown flag: {}", printable(a))),
            }
            continue;
        }
        if !valid_name(a) {
            return Err(format!("not a package name: {}", printable(a)));
        }
        if !r.names.contains(a) {
            r.names.push(a.clone());
        }
    }
    if r.names.is_empty() {
        return Err("missing package name".to_string());
    }
    Ok(r)
}

/// The first of `names` that `ao rm` must not remove.
pub fn first_protected(names: &[String]) -> Option<&str> {
    names.iter().map(String::as_str).find(|n| PROTECTED.contains(n))
}

/// The package name of one line of `/etc/apk/world`: the line up to a version constraint or
/// a repository tag (`htop`, `htop>3`, `htop@edge`).
pub fn world_name(line: &str) -> &str {
    let line = line.trim();
    let end = line.find(|c| matches!(c, '=' | '<' | '>' | '~' | '@')).unwrap_or(line.len());
    &line[..end]
}

/// The package names a world file lists.
pub fn names_in(world: &str) -> Vec<&str> {
    world.lines().map(world_name).filter(|n| !n.is_empty()).collect()
}

fn world_lines(world: &str) -> Vec<&str> {
    world.lines().map(str::trim).filter(|l| !l.is_empty()).collect()
}

/// The content to commit for a set of world lines. When it is the set the file on disk
/// (`after`) already holds, the file's own bytes are used, so that the index and the working
/// tree agree byte for byte. Otherwise the lines are written the way apk writes them, sorted.
fn world_content(mut lines: Vec<&str>, after: &str) -> String {
    lines.sort_unstable();
    lines.dedup();
    let mut have = world_lines(after);
    have.sort_unstable();
    have.dedup();
    if lines == have {
        return after.to_string();
    }
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// The world file to commit after `apk add names`: what the last commit has (`head`), plus
/// the lines apk wrote for `names` (found in `after`). A line that is in the file on disk
/// but neither committed nor named here - a package being tried, a change made by hand -
/// stays out of the commit.
pub fn world_for_add(head: &str, after: &str, names: &[String]) -> String {
    let named = |l: &&str| names.iter().any(|n| n == world_name(l));
    let mut lines: Vec<&str> = world_lines(head).into_iter().filter(|l| !named(l)).collect();
    lines.extend(world_lines(after).into_iter().filter(named));
    world_content(lines, after)
}

/// The world file to commit after `apk del names`: what the last commit has, less `names`.
pub fn world_for_rm(head: &str, after: &str, names: &[String]) -> String {
    let lines = world_lines(head).into_iter().filter(|l| !names.iter().any(|n| n == world_name(l))).collect();
    world_content(lines, after)
}

/// The paths `git status --porcelain=v1 -z --no-renames` reports, without the two status
/// letters. Bytes, not text: a file name need not be UTF-8.
pub fn parse_status(z: &[u8]) -> BTreeSet<Vec<u8>> {
    z.split(|b| *b == 0).filter(|e| e.len() > 3).map(|e| e[3..].to_vec()).collect()
}

/// One line about what `apk --simulate` planned: how many packages, and apk's own total.
pub fn plan_summary(verb: Verb, apk_output: &str) -> String {
    let (word, mark) = if verb == Verb::Rm { ("remove", " Purging ") } else { ("install", " Installing ") };
    let n = apk_output.lines().filter(|l| l.starts_with('(') && l.contains(mark)).count();
    let total = apk_output.lines().rev().find_map(|l| l.strip_prefix("OK: ")).unwrap_or("size unknown");
    match n {
        0 => format!("ao: plan: nothing to {word}"),
        1 => format!("ao: plan: {word} 1 package (afterwards: {total})"),
        _ => format!("ao: plan: {word} {n} packages (afterwards: {total})"),
    }
}

/// True if apk said it could not get a repository index: there is no network, or the mirror
/// does not answer.
pub fn index_unreachable(apk_output: &str) -> bool {
    apk_output.lines().any(|l| l.starts_with("WARNING:") && l.contains("APKINDEX"))
}

/// What to tell the user when apk could not resolve or carry out a request. Offline gets one
/// plain line; anything else keeps apk's own explanation.
pub fn apk_failure(apk_output: &str, what: &str) -> String {
    if index_unreachable(apk_output) {
        return "ao: offline: the package repositories cannot be reached; nothing was changed".to_string();
    }
    let detail = apk_output.trim_end();
    if detail.is_empty() {
        format!("ao: {what} failed; nothing was changed")
    } else {
        format!("{detail}\nao: {what} failed; nothing was changed")
    }
}

/// The effective uid in the content of `/proc/self/status`.
pub fn euid_from_status(status: &str) -> Option<u32> {
    status.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().nth(1)?.parse().ok()
}

/// Field `n` of a `/proc/<pid>/stat` line, numbered as in proc(5), for `n` >= 3. Field 2,
/// the command name, is in parentheses and may itself hold blanks and parentheses.
pub fn stat_field(stat: &str, n: usize) -> Option<&str> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(n.checked_sub(3)?)
}

/// A try record: the session that tried the package, and the `/etc` paths the try changed
/// (for a later promotion).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TryRecord {
    /// `<pid of the session leader> <its start time>` (fields 6 and 22 of proc(5) stat): the
    /// start time makes a later process with the same pid a different owner. `None` when
    /// the try had no session to belong to; only a collection of everything removes it.
    pub owner: Option<String>,
    pub paths: Vec<Vec<u8>>,
}

/// The owner of a session's tries, as the records name it; `None` unless both are numbers.
pub fn owner_of(pid: &str, start: &str) -> Option<String> {
    let digits = |s: &str| !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit());
    (digits(pid) && digits(start)).then(|| format!("{pid} {start}"))
}

/// A record as it is stored: NUL-terminated fields, the owner (`-` for none) and then the
/// paths.
pub fn encode_record(owner: Option<&str>, paths: &BTreeSet<Vec<u8>>) -> Vec<u8> {
    let mut v = owner.unwrap_or("-").as_bytes().to_vec();
    v.push(0);
    for p in paths {
        v.extend_from_slice(p);
        v.push(0);
    }
    v
}

/// Reads a stored record. A first field that is neither an owner nor `-` is a path: a
/// record written without an owner field has none.
pub fn decode_record(bytes: &[u8]) -> TryRecord {
    let mut rec = TryRecord::default();
    for (i, f) in bytes.split(|c| *c == 0).filter(|f| !f.is_empty()).enumerate() {
        if i == 0 {
            if f == b"-" {
                continue;
            }
            let owner = std::str::from_utf8(f).ok().and_then(|o| o.split_once(' ')).and_then(|(p, t)| owner_of(p, t));
            if owner.is_some() {
                rec.owner = owner;
                continue;
            }
        }
        rec.paths.push(f.to_vec());
    }
    rec
}

/// The names a collection covers: every recorded one, or with `owner` only those that
/// session tried.
pub fn records_of(records: &[(String, TryRecord)], owner: Option<&str>) -> Vec<String> {
    records.iter().filter(|(_, r)| owner.is_none() || r.owner.as_deref() == owner).map(|(n, _)| n.clone()).collect()
}

/// Of `names`, those a collection removes: installed by name and not in the last commit.
/// A name the last commit lists stays, whatever a try record says about it.
pub fn uncommitted(names: &[String], installed: &[&str], recorded: &[&str]) -> Vec<String> {
    names.iter().filter(|n| installed.contains(&n.as_str()) && !recorded.contains(&n.as_str())).cloned().collect()
}

/// The one lock of a package transaction and its record in `/etc`: an exclusive flock(2)
/// on a file only root can open. The kernel drops it when the file is closed, and so on
/// every way out of the process that holds it, a kill included; no program started by the
/// holder inherits the file (it is opened close-on-exec).
#[derive(Debug)]
pub struct Lock {
    _file: std::fs::File,
}

/// Why `Lock::take` did not return a lock.
#[derive(Debug, PartialEq, Eq)]
pub enum LockError {
    /// Somebody else still held it when the wait was over.
    Busy,
    Failed(String),
}

impl Lock {
    /// Takes the lock at `path`, creating the file (mode 0600) and its directory if needed.
    /// If somebody else holds it: calls `notice` once, then waits up to `wait` for it.
    pub fn take(path: &Path, wait: Duration, notice: &mut dyn FnMut()) -> Result<Lock, LockError> {
        let failed = |e: std::io::Error| LockError::Failed(format!("{}: {e}", path.display()));
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(failed)?;
        }
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(path).map_err(failed)?;
        let end = Instant::now() + wait;
        let mut told = false;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Lock { _file: file }),
                Err(std::fs::TryLockError::WouldBlock) => {}
                Err(std::fs::TryLockError::Error(e)) => return Err(failed(e)),
            }
            if !told {
                notice();
                told = true;
            }
            if Instant::now() >= end {
                return Err(LockError::Busy);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn valid_product_id(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && b[0].is_ascii_lowercase() && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
}

/// The product id: `PRODUCT_ID` of recipe.conf as build.sh hands it to the compiler (the
/// installed system's own os-release does not carry it), else `ID` of /etc/os-release.
pub fn product_id() -> String {
    if let Some(id) = option_env!("PRODUCT_ID") {
        if valid_product_id(id) {
            return id.to_string();
        }
    }
    for l in read("/etc/os-release").lines() {
        if let Some(v) = l.strip_prefix("ID=") {
            let v = v.trim_matches('"');
            if valid_product_id(v) {
                return v.to_string();
            }
        }
    }
    "os".to_string()
}

fn read(path: impl AsRef<Path>) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn is_root() -> bool {
    euid_from_status(&read("/proc/self/status")) == Some(0)
}

/// Where the messages of one invocation go. With `--json`, stdout carries only the final
/// JSON line; everything a person reads goes to stderr.
struct Io<'a> {
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    json: bool,
}

impl Io<'_> {
    fn say(&mut self, msg: &str) {
        let _ = if self.json { writeln!(self.err, "{msg}") } else { writeln!(self.out, "{msg}") };
    }
    fn fail(&mut self, msg: &str) {
        let _ = writeln!(self.err, "{msg}");
    }
}

// ---------------------------------------------------------------------------
// the caller's half
// ---------------------------------------------------------------------------

/// `ao add|try|rm ...` as typed by the user (or by root). Exit codes: D03.14.
pub fn run_user(verb: Verb, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let req = match parse(verb, args) {
        Ok(r) => with_companions(r),
        Err(e) => {
            let _ = writeln!(err, "ao {}: {e}", verb.word());
            return 2;
        }
    };
    let mut io = Io { out, err, json: req.json };
    if verb == Verb::Rm {
        if let Some(p) = first_protected(&req.names) {
            io.fail(&format!("ao rm: {p} is protected (the system needs it to boot, to install or to record changes); nothing was changed"));
            return 1;
        }
    }
    let vendors = vendor::of_packages(&req.names);
    if let Err(msg) = vendors_allowed(verb, &vendors) {
        io.fail(&msg);
        return 1;
    }
    // D05.1: the route is printed before anything happens. Every native package is `core`.
    io.say(&format!("ao: route core: {}", req.names.join(" ")));
    // What is installed with a vendor's package without having been named is said, once:
    // it is in the route line above and in the commit, and the reason is not obvious.
    if verb == Verb::Add {
        let world = read(WORLD);
        for v in &vendors {
            let new: Vec<&str> = v.with.iter().copied().filter(|w| !names_in(&world).contains(w)).collect();
            if !new.is_empty() {
                io.say(&format!("ao: {} is installed together with {}: it needs it to do its work, and its package does not say so", v.package, new.join(" ")));
            }
        }
    }
    // D05.7: what a vendor repository adds to the system's trust is shown before the question.
    for v in &vendors {
        match vendor_ready(v) {
            Ok(true) => {}
            Ok(false) => io.say(&format!(
                "ao: {} is published in its vendor's own repository; installing it adds to /etc/apk the repository {} and its signing key {} (sha256 {})",
                v.package,
                v.repository,
                v.key_name,
                v.key_sha256()
            )),
            Err(msg) => {
                io.fail(&msg);
                return 1;
            }
        }
    }
    if !req.promote {
        match preflight(&req) {
            Ok(summary) => io.say(&summary),
            Err(msg) => {
                io.fail(&msg);
                return 1;
            }
        }
    }
    if !req.yes {
        if req.json || !std::io::stdin().is_terminal() {
            io.fail("ao: not confirmed: pass --yes where there is no terminal to ask on; nothing was changed");
            return 2;
        }
        let _ = write!(io.err, "ao: proceed? [y/N] ");
        let _ = io.err.flush();
        let mut answer = String::new();
        let _ = std::io::stdin().read_line(&mut answer);
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            io.fail("ao: cancelled; nothing was changed");
            return 1;
        }
    }
    if is_root() {
        return run_request(&req, &mut io);
    }
    elevate(&req, &mut io)
}

/// Resolves the request without changing anything: `apk add --simulate` (`del` for `rm`).
/// `--no-cache` because a simulation never refreshes the index cache, and without it apk
/// run as root looks only there.
fn preflight(req: &Request) -> Result<String, String> {
    let mut c = Command::new("apk");
    let mut scratch = None;
    if req.verb == Verb::Rm {
        let world = read(WORLD);
        let listed = names_in(&world);
        if let Some(n) = req.names.iter().find(|n| !listed.contains(&n.as_str())) {
            return Err(format!("ao rm: {n} is not in {WORLD} (not installed by name); nothing was changed"));
        }
        c.args(["del", "--simulate"]);
    } else {
        c.arg("--no-cache");
        scratch = vendor_preflight(&vendor::of_packages(&req.names), &mut c)?;
        c.args(["add", "--simulate"]);
    }
    let o = c.args(&req.names).stdin(Stdio::null()).output();
    drop(scratch);
    let o = o.map_err(|e| format!("ao: cannot run apk: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if !o.status.success() {
        return Err(apk_failure(&text, &format!("resolving {}", req.names.join(" "))));
    }
    Ok(plan_summary(req.verb, &text))
}

/// An install of a vendor's package is an install of what that package is installed with
/// as well (`Vendor::with`): one transaction, one commit, one rollback. Both halves do this
/// to the request they parsed, so the names are the same wherever they are shown or used.
fn with_companions(mut req: Request) -> Request {
    if req.verb == Verb::Add {
        req.names = vendor::with_companions(&req.names);
    }
    req
}

/// A request that names a vendor's package is refused when it is a try: the repository's
/// signing key would join the system's trust for something nobody decided to keep.
fn vendors_allowed(verb: Verb, vendors: &[&Vendor]) -> Result<(), String> {
    match (verb, vendors.first()) {
        (Verb::Try, Some(v)) => Err(format!(
            "ao try: {0} comes from its vendor's repository, whose signing key becomes part of what the system trusts: install it with `ao {0}`; nothing was changed",
            v.package
        )),
        _ => Ok(()),
    }
}

/// True if the repository line and the pinned key of `v` are already on this system. An
/// error if the repositories file is there and cannot be read: it is not taken for empty.
fn vendor_ready(v: &Vendor) -> Result<bool, String> {
    Ok(vendor::has_line(&vendor::repositories()?, v.repository) && v.key_state() == KeyState::Pinned)
}

/// A directory of this process alone, removed with everything in it when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        use std::os::unix::fs::DirBuilderExt;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let path = std::env::temp_dir().join(format!("ao-{}-{nanos}", std::process::id()));
        // Created, never reused: an existing path of that name, a link included, is an error.
        std::fs::DirBuilder::new().mode(0o700).create(&path).map_err(|e| format!("ao: cannot create {}: {e}; nothing was changed", path.display()))?;
        Ok(Scratch(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Lets a simulation see the vendor repositories the request needs before the root half has
/// added them: the repository is named on apk's command line, and where the key is not
/// installed yet apk is given a keys directory of this process - the system's keys plus the
/// vendor's, downloaded and checked against its pin here as it will be again by the root
/// half. Nothing on the system is changed.
fn vendor_preflight(vendors: &[&Vendor], apk: &mut Command) -> Result<Option<Scratch>, String> {
    let mut fetched = Vec::new();
    let repositories = vendor::repositories()?;
    for v in vendors {
        match v.key_state() {
            KeyState::Other(msg) => return Err(msg),
            KeyState::Missing => fetched.push((v.key_name, v.fetch_key(false)?)),
            KeyState::Pinned => {}
        }
        if !vendor::has_line(&repositories, v.repository) {
            apk.arg("--repository").arg(v.repository);
        }
    }
    if fetched.is_empty() {
        return Ok(None);
    }
    let scratch = Scratch::new()?;
    let copied = (|| -> std::io::Result<()> {
        for entry in std::fs::read_dir(vendor::KEYS_DIR)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                std::fs::copy(entry.path(), scratch.0.join(entry.file_name()))?;
            }
        }
        for (name, key) in &fetched {
            std::fs::write(scratch.0.join(name), key)?;
        }
        Ok(())
    })();
    copied.map_err(|e| format!("ao: cannot prepare the keys for the simulation in {}: {e}; nothing was changed", scratch.0.display()))?;
    apk.arg("--keys-dir").arg(&scratch.0);
    Ok(Some(scratch))
}

/// Hands the request to the root half through doas, which asks for the account password
/// on the terminal. doas takes this process's place (exec), so the exit status is the root
/// half's own, and doas sees the caller's shell as its parent: that is what its `persist`
/// keys on, so a password typed for one `ao` holds for the next one in the same shell.
fn elevate(req: &Request, io: &mut Io) -> u8 {
    if !Path::new(HELPER).exists() {
        io.fail(&format!("ao: cannot become root: {HELPER} is not on this system; nothing was changed"));
        return 3;
    }
    let mut c = Command::new("doas");
    c.arg(HELPER).arg(req.verb.word());
    if req.json {
        c.arg("--json");
    }
    if req.promote {
        c.arg("--promote");
    }
    c.arg("--").args(&req.names);
    let _ = io.out.flush();
    let e = c.exec();
    io.fail(&format!("ao: cannot become root: doas: {e}; nothing was changed"));
    3
}

// ---------------------------------------------------------------------------
// the root half
// ---------------------------------------------------------------------------

/// `ao-priv <add|try|rm> [--json] [--promote] [--] <name>...`, `ao-priv gc`, and the
/// internal `ao-priv watch <pid> <starttime>`. Root only.
pub fn run_priv(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let verb = match args.first().map(String::as_str) {
        Some("add") => Some(Verb::Add),
        Some("try") => Some(Verb::Try),
        Some("rm") => Some(Verb::Rm),
        Some("gc") | Some("watch") => None,
        _ => {
            let _ = writeln!(err, "usage: ao-priv {{add|try|rm}} [--json] [--promote] [--] <package>... | ao-priv gc");
            return 2;
        }
    };
    if !is_root() {
        let _ = writeln!(err, "ao-priv: must be run as root; use ao");
        return 3;
    }
    // Nothing the root half runs may depend on the directory the caller stands in.
    if std::env::set_current_dir("/").is_err() {
        let _ = writeln!(err, "ao-priv: cannot change to /; nothing was changed");
        return 3;
    }
    let Some(verb) = verb else {
        let mut io = Io { out, err, json: false };
        return if args[0] == "gc" && args.len() == 1 {
            gc(None, &mut io)
        } else if args[0] == "watch" && args.len() == 3 {
            watch(&args[1], &args[2], &mut io)
        } else {
            io.fail("usage: ao-priv gc");
            2
        };
    };
    let req = match parse(verb, &args[1..]) {
        // Here too: the root half can be called without the caller's half.
        Ok(r) => with_companions(r),
        Err(e) => {
            let _ = writeln!(err, "ao-priv {}: {e}", verb.word());
            return 2;
        }
    };
    let mut io = Io { out, err, json: req.json };
    run_request(&req, &mut io)
}

/// The lock file. `/run` is root's, and so is the directory made in it.
fn lock_path() -> PathBuf {
    Path::new("/run").join(product_id()).join("ao.lock")
}

/// Takes the lock for one request, or says in one line why not. A request that finds it
/// held says so and waits, `LOCK_WAIT_SECS` at most, then gives up without having changed
/// anything.
fn lock(io: &mut Io) -> Result<Lock, String> {
    let path = lock_path();
    let taken = Lock::take(&path, Duration::from_secs(LOCK_WAIT_SECS), &mut || {
        io.fail(&format!("ao: another package operation is running; waiting for it (up to {LOCK_WAIT_SECS} s)"));
    });
    match taken {
        Ok(l) => match l._file.metadata() {
            Ok(m) if m.uid() == 0 && m.is_file() => Ok(l),
            _ => Err(format!("ao: the package lock {} is not a file of root; nothing was changed", path.display())),
        },
        Err(LockError::Busy) => Err(format!("ao: another package operation is still running after {LOCK_WAIT_SECS} s; nothing was changed")),
        Err(LockError::Failed(e)) => Err(format!("ao: cannot take the package lock: {e}; nothing was changed")),
    }
}

/// Carries a checked request out, as root, and prints the result. The lock is held from
/// here to the end: the snapshot of `/etc`, apk, the commit or the rollback, and the try
/// records all happen under it.
fn run_request(req: &Request, io: &mut Io) -> u8 {
    let _lock = match lock(io) {
        Ok(l) => l,
        Err(msg) => {
            io.fail(&msg);
            return 1;
        }
    };
    let result = match req.verb {
        Verb::Add => do_add(&req.names, io),
        Verb::Try if req.promote => do_promote(&req.names, io),
        Verb::Try => do_try(&req.names, io),
        Verb::Rm => do_rm(&req.names, io),
    };
    match result {
        Ok(commit) => {
            if req.json {
                let pkgs: Vec<String> = req.names.iter().map(|n| format!("\"{n}\"")).collect();
                let commit = commit.map_or("null".to_string(), |c| format!("\"{c}\""));
                let _ = writeln!(
                    io.out,
                    "{{\"ok\":true,\"verb\":\"{}\",\"route\":\"core\",\"packages\":[{}],\"commit\":{commit}}}",
                    req.verb.word(),
                    pkgs.join(",")
                );
            }
            0
        }
        Err(msg) => {
            io.fail(&msg);
            1
        }
    }
}

/// git on the `/etc` repository. Neither the system's nor a user's git configuration is
/// read, only the repository's own (the installer keeps the commit identity there), and a
/// path given to git is that path, never a pattern.
fn git() -> Command {
    let mut c = Command::new("git");
    c.env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("HOME", "/root")
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .args(["-C", ETC]);
    c
}

/// Runs git, feeding `input` to it; its stdout if it succeeded, its stderr as the error.
fn git_io(args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    let mut child = git()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input);
    }
    let o = child.wait_with_output().map_err(|e| format!("git {}: {e}", args[0]))?;
    if o.status.success() {
        Ok(o.stdout)
    } else {
        // One line, whatever git wrote: the callers put it into one-line messages.
        let said = String::from_utf8_lossy(&o.stderr);
        Err(format!("git {}: {}", args[0], said.split_whitespace().collect::<Vec<_>>().join(" ")))
    }
}

fn git_out(args: &[&str]) -> Result<Vec<u8>, String> {
    git_io(args, b"")
}

/// True if `/etc` is the git repository the installer seeds (T04.13). The live medium has
/// none: there a change is made and not recorded.
fn has_repo() -> bool {
    Path::new(ETC).join(".git").is_dir()
}

/// The paths of `/etc` that differ from the last commit, untracked files one by one.
fn dirty_paths() -> Result<BTreeSet<Vec<u8>>, String> {
    git_out(&["status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=all"]).map(|o| parse_status(&o))
}

/// The world file of the last commit; empty if that commit has none. An error if the
/// commit cannot be read: "nothing is recorded" must never be concluded from a failure.
fn head_world() -> Result<String, String> {
    if git_out(&["ls-tree", "-z", "HEAD", "--", WORLD_REL])?.is_empty() {
        return Ok(String::new());
    }
    git_out(&["show", &format!("HEAD:{WORLD_REL}")]).map(|o| String::from_utf8_lossy(&o).into_owned())
}

/// The world file as it is on disk; an error if it cannot be read.
fn read_world() -> Result<String, String> {
    std::fs::read_to_string(WORLD).map_err(|e| format!("cannot read {WORLD}: {e}"))
}

/// What `/etc` looked like before an operation, to tell its changes from older ones.
struct Before {
    repo: bool,
    dirty: BTreeSet<Vec<u8>>,
    world: String,
    /// The world file of the last commit (empty without a repository).
    head: String,
}

/// Taken before anything is changed. Refuses when somebody has staged changes in the `/etc`
/// repository without committing them: they would end up in a commit named after a package.
fn before() -> Result<Before, String> {
    let world = read_world().map_err(|e| format!("ao: {e}; nothing was changed"))?;
    if !has_repo() {
        return Ok(Before { repo: false, dirty: BTreeSet::new(), world, head: String::new() });
    }
    let staged = git().args(["diff", "--cached", "--quiet"]).status().map_err(|e| format!("ao: cannot run git: {e}"))?;
    match staged.code() {
        Some(0) => {}
        Some(1) => return Err(format!("ao: {ETC} has staged changes that are not committed (git -C {ETC} status); commit or unstage them first; nothing was changed")),
        _ => return Err(format!("ao: {ETC} is not a usable git repository (git -C {ETC} status); nothing was changed")),
    }
    let dirty = dirty_paths().map_err(|e| format!("ao: {e}; nothing was changed"))?;
    let head = head_world().map_err(|e| format!("ao: cannot read the package record of {ETC} ({e}); nothing was changed"))?;
    Ok(Before { repo: true, dirty, world, head })
}

/// The paths the operation made dirty: dirty now, clean before. The world file is left
/// out; it is committed by content (world_for_add, world_for_rm).
fn changed_since(b: &Before) -> Result<BTreeSet<Vec<u8>>, String> {
    let mut now = dirty_paths()?;
    now.retain(|p| !b.dirty.contains(p) && p.as_slice() != WORLD_REL.as_bytes());
    Ok(now)
}

/// Stages `paths` as they are on disk and `world` as given, and commits. `Ok(None)` when
/// that changes nothing against the last commit.
fn commit(paths: &BTreeSet<Vec<u8>>, world: &str, message: &str) -> Result<Option<String>, String> {
    if !paths.is_empty() {
        let list: Vec<u8> = paths.iter().flat_map(|p| p.iter().copied().chain(std::iter::once(0))).collect();
        git_io(&["add", "-A", "--pathspec-from-file=-", "--pathspec-file-nul"], &list)?;
    }
    let blob = git_io(&["hash-object", "-w", "--stdin"], world.as_bytes())?;
    let blob = String::from_utf8_lossy(&blob).trim().to_string();
    git_out(&["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{WORLD_REL}")])?;
    let staged = git().args(["diff", "--cached", "--quiet"]).status().map_err(|e| format!("cannot run git: {e}"))?;
    if staged.code() == Some(0) {
        return Ok(None);
    }
    git_out(&["commit", "-q", "-m", message])?;
    let sha = git_out(&["rev-parse", "--short", "HEAD"])?;
    Ok(Some(String::from_utf8_lossy(&sha).trim().to_string()))
}

/// Runs `apk <args> <names>` as root, its output shown as it comes (on stderr with
/// `--json`): one line per package, no progress bar. `--wait`: another apk may hold the
/// database lock for a moment.
fn apk(io: &Io, args: &[&str], names: &[String]) -> bool {
    let mut c = Command::new("apk");
    c.args(["--wait", "60"]).args(args).args(names).stdin(Stdio::null());
    if io.json {
        c.stdout(Stdio::from(std::io::stderr()));
    }
    c.status().map(|s| s.success()).unwrap_or(false)
}

/// After a failed `apk add`: removes again whichever of `names` it still put into the
/// world file, so that nothing half-installed is left behind (D05.1 step 4). False if that
/// could not be done, or could not be known: the world file unreadable, or apk failing.
fn undo_add(io: &Io, before_world: &str, names: &[String]) -> bool {
    let was = names_in(before_world);
    let Ok(world) = read_world() else { return false };
    let now = names_in(&world);
    let added: Vec<String> = names.iter().filter(|n| !was.contains(&n.as_str()) && now.contains(&n.as_str())).cloned().collect();
    added.is_empty() || apk(io, &["--quiet", "del"], &added)
}

/// A file as it was before a change to it: not there, or its exact bytes with its mode and
/// its owner. What is put back after a failed install is this, not a reading of it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kept {
    Absent,
    File { bytes: Vec<u8>, mode: u32, uid: u32, gid: u32 },
}

/// The file at `path` as it is now. An error, never a guess, when something is there that
/// is not a regular file or cannot be read.
fn keep(path: &Path) -> Result<Kept, String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Kept::Absent),
        Err(e) => return Err(format!("{} cannot be examined ({e})", path.display())),
    };
    if !meta.file_type().is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
    Ok(Kept::File { bytes, mode: meta.mode() & 0o7777, uid: meta.uid(), gid: meta.gid() })
}

/// Makes the file at `path` what `kept` says: gone, or those bytes with that mode and owner.
fn restore(path: &Path, kept: &Kept) -> Result<(), String> {
    match kept {
        Kept::Absent => match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("{} could not be removed ({e})", path.display())),
        },
        Kept::File { bytes, mode, uid, gid } => write_atomic(path, bytes, *mode, Some((*uid, *gid))),
    }
}

/// Writes `content` to `path` through a file beside it and a rename: a reader, apk
/// included, sees the old file or the new one, never half of one. The new file gets `mode`
/// and, when given, `owner` (a file that replaces one keeps that one's; a file that was not
/// there is the writer's own).
fn write_atomic(path: &Path, content: &[u8], mode: u32, owner: Option<(u32, u32)>) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.ao-tmp"));
    let written = (|| {
        // Left by a run that was killed: the lock makes it nobody else's.
        let _ = std::fs::remove_file(&tmp);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        f.write_all(content)?;
        if let Some((uid, gid)) = owner {
            std::os::unix::fs::fchown(&f, Some(uid), Some(gid))?;
        }
        f.set_permissions(std::fs::Permissions::from_mode(mode))?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    written.map_err(|e: std::io::Error| {
        let _ = std::fs::remove_file(&tmp);
        format!("{} could not be written ({e})", path.display())
    })
}

/// What `add_vendors` put on the system, to take out again if the install does not succeed.
struct AddedVendors {
    /// Key files it created; none of them was there before.
    keys: Vec<PathBuf>,
    /// The repositories file as it was before a line was added to it.
    repositories: Option<Kept>,
}

impl AddedVendors {
    /// Takes it all out again. An error names every file that could not be put back.
    fn undo(&self) -> Result<(), String> {
        let mut failed = Vec::new();
        for k in &self.keys {
            failed.extend(restore(k, &Kept::Absent).err());
        }
        if let Some(old) = &self.repositories {
            failed.extend(restore(Path::new(vendor::REPOSITORIES), old).err());
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(failed.join("; "))
        }
    }
}

/// The message of a failed operation, once what it had changed has been taken back: `msg`
/// as it is when that worked; when it did not, `msg` without its claim that nothing was
/// changed (or that it was removed again), and what was left behind instead.
fn after_undo(msg: String, left: &[String]) -> String {
    if left.is_empty() {
        return msg;
    }
    let cut = msg.rfind(';').map_or(msg.as_str(), |i| &msg[..i]);
    format!("{cut}; undoing it failed, the system was left changed: {}", left.join("; "))
}

/// `path` as the `/etc` repository names it.
fn etc_rel(path: &Path) -> String {
    path.strip_prefix(ETC).unwrap_or(path).to_string_lossy().into_owned()
}

/// The first of `paths` that has a change the last commit does not have.
fn first_pending<'a>(dirty: &BTreeSet<Vec<u8>>, paths: &'a [String]) -> Option<&'a str> {
    paths.iter().map(String::as_str).find(|p| dirty.contains(p.as_bytes()))
}

/// Refuses an install from a vendor's repository while a file it has to record - the
/// repositories file, the vendor's key - differs from the last commit, or would be kept
/// out of a commit by an ignore rule. `ao` leaves out of its commit whatever was changed
/// before it ran, so such an install would be recorded without its repository line or its
/// key; and committing the file would record an edit nobody asked `ao` to record.
fn nothing_pending(b: &Before, vendors: &[&Vendor]) -> Result<(), String> {
    if !b.repo {
        return Ok(());
    }
    let mut paths = vec![etc_rel(Path::new(vendor::REPOSITORIES))];
    paths.extend(vendors.iter().map(|v| etc_rel(&v.key_path())));
    if let Some(p) = first_pending(&b.dirty, &paths) {
        return Err(format!(
            "ao: {ETC}/{p} has changes that are not committed (git -C {ETC} status): commit them or take them back first, the install records that file as it is; nothing was changed"
        ));
    }
    // Status 0: at least one of the paths is ignored; 1: none is. Its --quiet takes one path
    // only, and it does not work with literal pathspecs: these paths are fixed names of
    // this program, with nothing in them a pattern could be made of.
    let ignored = git()
        .env_remove("GIT_LITERAL_PATHSPECS")
        .args(["check-ignore", "--"])
        .args(&paths)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map_err(|e| format!("ao: cannot run git: {e}; nothing was changed"))?;
    match ignored.code() {
        Some(1) => Ok(()),
        Some(0) => Err(format!("ao: an ignore rule of {ETC} keeps {} out of its commits (git -C {ETC} check-ignore -v {}): the install could not be recorded; nothing was changed", paths.join(" or "), paths.join(" "))),
        _ => Err(format!("ao: {ETC} is not a usable git repository (git -C {ETC} status); nothing was changed")),
    }
}

/// Makes the vendor repositories of a request usable by apk (T06.1, D06.1): for each, the
/// signing key under `/etc/apk/keys` and the line in `/etc/apk/repositories`. The key is
/// the pinned one or nothing is written: a key already there must hash to the pin, a
/// missing one is downloaded without privileges and written only if it does. Both files
/// are in `/etc`, so the commit of the install holds them.
///
/// Everything that can refuse comes before the first write: the repositories file is read
/// as it is (bytes, mode, owner; an unreadable one is an error, not an empty one), the keys
/// are looked at, pending changes are refused, and the keys are downloaded. The line is
/// added to the bytes that were read; the file keeps its mode and its owner.
fn add_vendors(b: &Before, vendors: &[&Vendor]) -> Result<AddedVendors, String> {
    let mut added = AddedVendors { keys: Vec::new(), repositories: None };
    if vendors.is_empty() {
        return Ok(added);
    }
    let repositories = Path::new(vendor::REPOSITORIES);
    let was = keep(repositories).map_err(|e| format!("ao: {e}; nothing was changed"))?;
    let mut missing = Vec::new();
    for v in vendors {
        match v.key_state() {
            KeyState::Other(msg) => return Err(msg),
            KeyState::Pinned => {}
            // Nothing readable is there; neither may be anything else (a link to nowhere).
            KeyState::Missing => match keep(&v.key_path()) {
                Ok(Kept::Absent) => missing.push(*v),
                Ok(Kept::File { .. }) => return Err(format!("ao: {} changed while it was looked at; nothing was changed", v.key_path().display())),
                Err(e) => return Err(format!("ao: {e}; nothing was changed")),
            },
        }
    }
    nothing_pending(b, vendors)?;
    let mut keys = Vec::new();
    for v in missing {
        keys.push((v.key_path(), v.fetch_key(true)?));
    }
    let (old, mode, owner) = match &was {
        Kept::File { bytes, mode, uid, gid } => (bytes.as_slice(), *mode, Some((*uid, *gid))),
        Kept::Absent => (&[][..], 0o644, None),
    };
    let mut new = old.to_vec();
    for v in vendors {
        if !vendor::has_line(&new, v.repository) {
            new = vendor::with_line(&new, v.repository);
        }
    }
    let done: Result<(), String> = (|| {
        for (path, key) in &keys {
            write_atomic(path, key, 0o644, None)?;
            added.keys.push(path.clone());
        }
        if new != old {
            write_atomic(repositories, &new, mode, owner)?;
            added.repositories = Some(was.clone());
        }
        Ok(())
    })();
    match done {
        Ok(()) => Ok(added),
        Err(e) => {
            let left: Vec<String> = added.undo().err().into_iter().collect();
            Err(after_undo(format!("ao: {e}; nothing was changed"), &left))
        }
    }
}

/// True if the program a vendor's package installs starts (D06.1: `claude --version` after
/// the install). It has only just been unpacked: it is run without privileges, with nothing
/// of root's environment, and not for longer than a minute. What it says on stderr is shown.
fn starts(v: &Vendor) -> bool {
    let (uid, gid) = vendor::nobody_in(&read("/etc/passwd")).unwrap_or((65534, 65534));
    let mut c = Command::new(v.check[0]);
    c.args(&v.check[1..]).env_clear().env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").env("HOME", "/nonexistent").current_dir("/").uid(uid).gid(gid);
    matches!(sub::capture(&mut c, 4096, Duration::from_secs(60)), Some((true, _)))
}

/// `ao <names>`: install, then commit `add: <names>`. A name that is being tried is kept
/// (promoted) by the same commit.
fn do_add(names: &[String], io: &mut Io) -> Result<Option<String>, String> {
    let b = before()?;
    let tried: Vec<String> = try_names().into_iter().filter(|n| names.contains(n)).collect();
    let list = names.join(" ");
    let vendors = vendor::of_packages(names);
    let added = add_vendors(&b, &vendors)?;
    // What this install put on the system, taken back; what could not be taken back.
    let undo = |io: &Io| -> Vec<String> {
        let mut left = Vec::new();
        if !undo_add(io, &b.world, names) {
            left.push(format!("{list} could not be removed again (apk info -e {list})"));
        }
        left.extend(added.undo().err());
        left
    };
    let mut installed = apk(io, &["--no-progress", "add"], names);
    if !installed && !vendors.is_empty() {
        // D06.1: a download of this size was seen to fail once and succeed when repeated.
        io.say(&format!("ao: installing {list} failed; trying once more"));
        installed = apk(io, &["--no-progress", "add"], names);
    }
    if !installed {
        return Err(after_undo(format!("ao: installing {list} failed (apk's own messages are above); nothing was changed"), &undo(io)));
    }
    if let Some(v) = vendors.iter().find(|v| !starts(v)) {
        let msg = format!("ao: {}: `{}` does not run after the install; what this install added was removed again", v.package, v.check.join(" "));
        return Err(after_undo(msg, &undo(io)));
    }
    if !b.repo {
        io.say(&format!("ao: installed {list} (not recorded: {ETC} is not a git repository on this system)"));
        return Ok(None);
    }
    let recorded = (|| {
        let mut paths = changed_since(&b)?;
        if !tried.is_empty() {
            // What the try itself changed in /etc was dirty before this operation; it
            // belongs to the package now being kept.
            let now = dirty_paths()?;
            for n in &tried {
                paths.extend(try_paths(n).into_iter().filter(|p| now.contains(p)));
            }
        }
        commit(&paths, &world_for_add(&b.head, &read_world()?, names), &format!("add: {list}"))
    })();
    match recorded {
        Ok(sha) => {
            forget(&tried, io);
            try_publish();
            match &sha {
                Some(sha) => io.say(&format!("ao: installed {list}; recorded in {ETC} as {sha} add: {list}")),
                None => io.say(&format!("ao: {list}: already installed and recorded; nothing to do")),
            }
            Ok(sha)
        }
        Err(e) => {
            // D05.1 step 4: the record never lists something that is not installed, and the
            // system never keeps something the record could not take.
            let _ = git_out(&["reset", "-q"]);
            Err(after_undo(format!("ao: could not record the change in {ETC}: {e}; {list} was removed again"), &undo(io)))
        }
    }
}

/// `ao rm <names>`: remove, then commit `rm: <names>`. Removing a package that was only
/// being tried changes nothing against the last commit, and so makes none.
fn do_rm(names: &[String], io: &mut Io) -> Result<Option<String>, String> {
    if let Some(p) = first_protected(names) {
        return Err(format!("ao rm: {p} is protected (the system needs it to boot, to install or to record changes); nothing was changed"));
    }
    let b = before()?;
    let listed = names_in(&b.world);
    if let Some(n) = names.iter().find(|n| !listed.contains(&n.as_str())) {
        return Err(format!("ao rm: {n} is not in {WORLD} (not installed by name); nothing was changed"));
    }
    if !apk(io, &["--no-progress", "del"], names) {
        return Err(format!("ao: removing {} failed", names.join(" ")));
    }
    let list = names.join(" ");
    forget(names, io);
    try_publish();
    if !b.repo {
        io.say(&format!("ao: removed {list} (not recorded: {ETC} is not a git repository on this system)"));
        return Ok(None);
    }
    let recorded = changed_since(&b).and_then(|paths| commit(&paths, &world_for_rm(&b.head, &read_world()?, names), &format!("rm: {list}")));
    match recorded {
        Ok(Some(sha)) => {
            io.say(&format!("ao: removed {list}; recorded in {ETC} as {sha} rm: {list}"));
            Ok(Some(sha))
        }
        Ok(None) => {
            io.say(&format!("ao: removed {list} (it was never recorded in {ETC}; nothing to record)"));
            Ok(None)
        }
        Err(e) => {
            let _ = git_out(&["reset", "-q"]);
            Err(format!("ao: {list} was removed, but the change could not be recorded in {ETC}: {e} (git -C {ETC} status shows it)"))
        }
    }
}

// ---------------------------------------------------------------------------
// try: install without a record, remove when the session ends or at the next boot
// ---------------------------------------------------------------------------

/// One file per package being tried, named after it; its content is a `TryRecord`. On
/// disk, not in /run: a try must still be found, and removed, at the boot after a crash or
/// a power loss.
fn try_dir() -> PathBuf {
    Path::new("/var/lib").join(product_id()).join("try")
}

/// The names being tried, one per line, for other tools to read (D05.1, D05.6).
fn try_list() -> PathBuf {
    Path::new("/run").join(product_id()).join("try.list")
}

/// Every record, sorted by name. No directory means no record; any other failure to read
/// the directory or one of its records is an error, never "nothing is being tried".
fn try_records() -> Result<Vec<(String, TryRecord)>, String> {
    let dir = try_dir();
    let unreadable = |e: std::io::Error| format!("cannot read the try records in {}: {e}", dir.display());
    let entries = match std::fs::read_dir(&dir) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(unreadable(e)),
    };
    let mut records = Vec::new();
    for entry in entries {
        let entry = entry.map_err(unreadable)?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        if valid_name(&name) {
            records.push((name, decode_record(&std::fs::read(entry.path()).map_err(unreadable)?)));
        }
    }
    records.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(records)
}

/// The names being tried, as far as the records can be read.
fn try_names() -> Vec<String> {
    try_records().map(|r| records_of(&r, None)).unwrap_or_default()
}

fn try_paths(name: &str) -> Vec<Vec<u8>> {
    std::fs::read(try_dir().join(name)).map(|b| decode_record(&b).paths).unwrap_or_default()
}

fn try_record(name: &str, owner: Option<&str>, paths: &BTreeSet<Vec<u8>>) -> Result<(), String> {
    let dir = try_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("ao: cannot create {}: {e}", dir.display()))?;
    std::fs::write(dir.join(name), encode_record(owner, paths)).map_err(|e| format!("ao: cannot write {}: {e}", dir.join(name).display()))
}

/// Deletes the record of `name`. A record that is not there is not an error.
fn try_forget(name: &str) -> Result<(), String> {
    match std::fs::remove_file(try_dir().join(name)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{name} ({e})")),
        _ => Ok(()),
    }
}

/// Deletes the records of `names` after an add or a remove that has already taken effect.
/// A record that cannot be deleted is reported and otherwise harmless: a collection leaves
/// a package the last commit lists alone, and finds nothing to remove for one that is gone.
fn forget(names: &[String], io: &mut Io) {
    for n in names {
        if let Err(e) = try_forget(n) {
            io.fail(&format!("ao: note: could not delete the try record of {e}"));
        }
    }
}

/// Rewrites `/run/PRODUCT_ID/try.list` from the records; removes it when nothing is tried.
fn try_publish() {
    let names = try_names();
    let list = try_list();
    if names.is_empty() {
        let _ = std::fs::remove_file(&list);
        return;
    }
    if let Some(dir) = list.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&list, names.iter().map(|n| format!("{n}\n")).collect::<String>());
}

/// `ao try <names>`: install, no commit. The record, which names this session as the owner
/// of the try, is written before apk runs, so that a try interrupted half-way is still
/// removed later.
fn do_try(names: &[String], io: &mut Io) -> Result<Option<String>, String> {
    vendors_allowed(Verb::Try, &vendor::of_packages(names))?;
    let b = before()?;
    let session = own_session();
    let owner = session.as_ref().and_then(|(pid, start)| owner_of(pid, start));
    let listed = names_in(&b.world);
    let new: Vec<String> = names.iter().filter(|n| !listed.contains(&n.as_str())).cloned().collect();
    for n in names.iter().filter(|n| !new.contains(n)) {
        io.say(&format!("ao: {n} is already installed; nothing to try"));
    }
    if new.is_empty() {
        return Ok(None);
    }
    let abandon = |io: &Io, new: &[String]| {
        let _ = undo_add(io, &b.world, new);
        for n in new {
            let _ = try_forget(n);
        }
        try_publish();
    };
    for n in &new {
        if let Err(e) = try_record(n, owner.as_deref(), &BTreeSet::new()) {
            abandon(io, &new);
            return Err(e);
        }
    }
    try_publish();
    if !apk(io, &["--no-progress", "add"], &new) {
        abandon(io, &new);
        return Err(format!("ao: installing {} failed (apk's own messages are above); nothing was changed", new.join(" ")));
    }
    if b.repo {
        if let Ok(paths) = changed_since(&b) {
            for n in &new {
                let _ = try_record(n, owner.as_deref(), &paths);
            }
        }
    }
    if let (Some((pid, start)), Some(_)) = (&session, &owner) {
        watch_session(pid, start);
    }
    let list = new.join(" ");
    io.say(&format!("ao: trying {list}: not recorded; removed when this session ends or at the next boot (keep it with: ao try --promote {list})"));
    Ok(None)
}

/// `ao try --promote <names>`: keeps packages that are being tried, by `add`'s commit.
fn do_promote(names: &[String], io: &mut Io) -> Result<Option<String>, String> {
    let tried = try_names();
    if let Some(n) = names.iter().find(|n| !tried.contains(n)) {
        return Err(format!("ao try --promote: {n} is not being tried; nothing was changed"));
    }
    do_add(names, io)
}

/// A collection of tried packages, under the lock. With `owner`, what that session tried
/// (its watcher, when the session has ended); without, everything still being tried
/// (`ao-priv gc`: the service `os-try-gc`, at boot and on request).
fn gc(owner: Option<&str>, io: &mut Io) -> u8 {
    let collected = lock(io).and_then(|_lock| collect(owner, io));
    match collected {
        Ok(()) => 0,
        Err(msg) => {
            io.fail(&msg);
            1
        }
    }
}

/// Removes the packages of the covered records that are installed and not in the last
/// commit, then deletes those records. A name the last commit lists is left installed,
/// whatever a record says: something recorded in `/etc` is never removed here. When the
/// records, the world file or the last commit cannot be read, nothing is removed and no
/// record is deleted.
fn collect(owner: Option<&str>, io: &mut Io) -> Result<(), String> {
    const KEPT: &str = "nothing was removed and the try records are kept";
    let records = try_records().map_err(|e| format!("ao: {e}; {KEPT}"))?;
    let names = records_of(&records, owner);
    if names.is_empty() {
        try_publish();
        return Ok(());
    }
    let world = read_world().map_err(|e| format!("ao: {e}; {KEPT}"))?;
    let head = if has_repo() {
        head_world().map_err(|e| format!("ao: cannot read the package record of {ETC} ({e}); {KEPT}"))?
    } else {
        String::new()
    };
    let del = uncommitted(&names, &names_in(&world), &names_in(&head));
    if !del.is_empty() && !apk(io, &["--no-progress", "del"], &del) {
        return Err(format!("ao: could not remove {} after the try; it stays recorded as tried", del.join(" ")));
    }
    let left: Vec<String> = names.iter().filter_map(|n| try_forget(n).err()).collect();
    try_publish();
    if !del.is_empty() {
        io.say(&format!("ao: removed after the try: {}", del.join(" ")));
    }
    if left.is_empty() {
        Ok(())
    } else {
        Err(format!("ao: could not delete the try record of {}", left.join(", ")))
    }
}

/// The session this process belongs to: the pid of its leader (the login shell, usually)
/// and the leader's start time.
fn own_session() -> Option<(String, String)> {
    let own = read("/proc/self/stat");
    let sid = stat_field(&own, 6)?.to_string();
    let leader = read(format!("/proc/{sid}/stat"));
    let start = stat_field(&leader, 22)?.to_string();
    Some((sid, start))
}

/// Starts the watcher for a session, unless it already has one: a detached copy of the
/// root half that waits for the session leader to exit and then collects what that session
/// tried. No hook in the user's shell and no way from the user to root is needed for it.
/// If it cannot be started, the next boot removes the try.
fn watch_session(pid: &str, start: &str) {
    if !Path::new(HELPER).exists() {
        return;
    }
    let marker = watch_marker(pid, start);
    if std::fs::OpenOptions::new().write(true).create_new(true).open(&marker).is_err() {
        return;
    }
    let spawned = Command::new("setsid")
        .arg(HELPER)
        .args(["watch", pid, start])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if spawned.is_err() {
        let _ = std::fs::remove_file(&marker);
    }
}

fn watch_marker(pid: &str, start: &str) -> PathBuf {
    Path::new("/run").join(product_id()).join(format!("try.watch.{pid}.{start}"))
}

/// `ao-priv watch <pid> <starttime>`: waits until process <pid> (a session leader) is gone,
/// or is no longer the process that started at <starttime>, then collects what that session
/// tried: only that, another session's tries stay. Ends when the session has no try left.
fn watch(pid: &str, start: &str, io: &mut Io) -> u8 {
    let Some(owner) = owner_of(pid, start) else {
        io.fail("usage: ao-priv watch <pid> <starttime>");
        return 2;
    };
    let second = Duration::from_secs(1);
    // A record that cannot be read counts as a try of this session: keep waiting.
    let has_tries = |owner: &str| try_records().map(|r| !records_of(&r, Some(owner)).is_empty()).unwrap_or(true);
    let mut rc = 0;
    loop {
        if stat_field(&read(format!("/proc/{pid}/stat")), 22) != Some(start) {
            // The lock or the apk database may be busy: a few attempts, then the next boot.
            for _ in 0..6 {
                rc = gc(Some(&owner), io);
                if rc == 0 {
                    break;
                }
                std::thread::sleep(10 * second);
            }
            break;
        }
        if !has_tries(&owner) {
            // Under the lock: a try of this session that is just being made either has its
            // record seen here, or finds the marker gone and starts a watcher of its own.
            if let Ok(_lock) = lock(io) {
                if !has_tries(&owner) {
                    let _ = std::fs::remove_file(watch_marker(pid, start));
                    return 0;
                }
            }
        }
        std::thread::sleep(second);
    }
    let _ = std::fs::remove_file(watch_marker(pid, start));
    rc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn package_names_are_plain_names_only() {
        for ok in ["htop", "jq", "chromium", "py3-pip", "gtk+3.0", "libstdc++", "R", "7zip", "font-dejavu_x"] {
            assert!(valid_name(ok), "{ok} should be accepted");
        }
        for bad in [
            "", "-htop", "--root=/x", "htop=3", "htop>3", "htop@edge", "htop;id", "a b", "a/b", "./x.apk", "x.apk", "old-1.0-r0.apk", "x.apk.y", "x.APK",
            "$(id)", "`id`", "a|b", "a&b", "a\nb", "htop\0", "..", ".hidden", "+x", "caf\u{e9}", "~x", "a*", "!a",
        ] {
            assert!(!valid_name(bad), "{bad:?} should be refused");
        }
        assert!(!valid_name(&"a".repeat(129)));
        assert!(valid_name(&"a".repeat(128)));
    }

    #[test]
    fn parse_collects_names_and_flags() {
        let r = parse(Verb::Add, &args(&["htop", "--yes", "vim", "--json", "htop"])).unwrap();
        assert_eq!(r.names, ["htop", "vim"]);
        assert!(r.yes && r.json && !r.promote);
        let r = parse(Verb::Add, &args(&["-y", "--core", "htop"])).unwrap();
        assert_eq!(r.names, ["htop"]);
        assert!(r.yes && !r.json);
    }

    #[test]
    fn parse_refuses_what_is_not_a_name_or_a_known_flag() {
        assert_eq!(parse(Verb::Add, &args(&[])).unwrap_err(), "missing package name");
        assert_eq!(parse(Verb::Add, &args(&["--yes"])).unwrap_err(), "missing package name");
        assert!(parse(Verb::Add, &args(&["htop", "--bogus"])).unwrap_err().starts_with("unknown flag"));
        assert!(parse(Verb::Add, &args(&["htop;id"])).unwrap_err().starts_with("not a package name"));
        // after "--" a word is a name, and a name never starts with "-"
        assert!(parse(Verb::Add, &args(&["--", "--allow-untrusted"])).unwrap_err().starts_with("not a package name"));
        assert!(parse(Verb::Add, &args(&["--", "htop"])).is_ok());
        // --promote belongs to try only
        assert!(parse(Verb::Add, &args(&["--promote", "jq"])).is_err());
        assert!(parse(Verb::Rm, &args(&["--promote", "jq"])).is_err());
        assert!(parse(Verb::Try, &args(&["--promote", "jq"])).unwrap().promote);
    }

    #[test]
    fn an_error_message_never_carries_control_characters() {
        let e = parse(Verb::Add, &args(&["a\x1b[31m\nb"])).unwrap_err();
        assert!(!e.contains('\x1b') && !e.contains('\n'), "{e:?}");
    }

    #[test]
    fn protected_packages_are_found() {
        assert_eq!(first_protected(&args(&["htop", "busybox"])), Some("busybox"));
        assert_eq!(first_protected(&args(&["git"])), Some("git"));
        assert_eq!(first_protected(&args(&["htop", "jq"])), None);
    }

    #[test]
    fn world_names_drop_constraints_and_tags() {
        assert_eq!(world_name("htop"), "htop");
        assert_eq!(world_name("htop>3.0"), "htop");
        assert_eq!(world_name("htop=3.5.3-r0"), "htop");
        assert_eq!(world_name("htop@edge"), "htop");
        assert_eq!(world_name(" htop~3 "), "htop");
        assert_eq!(names_in("alpine-base\n\ndoas\ngit>2\n"), ["alpine-base", "doas", "git"]);
    }

    #[test]
    fn add_on_a_clean_world_commits_the_file_as_it_is() {
        let head = "alpine-base\ndoas\ngit\n";
        let after = "alpine-base\ndoas\ngit\nhtop\n";
        assert_eq!(world_for_add(head, after, &args(&["htop"])), after);
    }

    #[test]
    fn add_leaves_a_tried_package_out_of_the_commit() {
        let head = "alpine-base\ngit\n";
        let after = "alpine-base\ngit\nhtop\njq\n";
        assert_eq!(world_for_add(head, after, &args(&["htop"])), "alpine-base\ngit\nhtop\n");
        // keeping the tried package later commits its line too
        assert_eq!(world_for_add("alpine-base\ngit\nhtop\n", after, &args(&["jq"])), after);
    }

    #[test]
    fn add_keeps_a_committed_line_that_a_hand_edit_removed() {
        let head = "alpine-base\ngit\nvim\n";
        let after = "alpine-base\ngit\nhtop\n";
        assert_eq!(world_for_add(head, after, &args(&["htop"])), "alpine-base\ngit\nhtop\nvim\n");
    }

    #[test]
    fn add_of_an_already_recorded_name_changes_nothing() {
        let head = "alpine-base\ngit\nhtop\n";
        assert_eq!(world_for_add(head, head, &args(&["htop"])), head);
    }

    #[test]
    fn rm_drops_the_named_lines_only() {
        let head = "alpine-base\ngit\nhtop\n";
        let after = "alpine-base\ngit\n";
        assert_eq!(world_for_rm(head, after, &args(&["htop"])), after);
        // a tried package still in the file on disk is not committed by an unrelated rm
        assert_eq!(world_for_rm(head, "alpine-base\ngit\njq\n", &args(&["htop"])), "alpine-base\ngit\n");
        // removing a package that was only tried leaves the committed world as it is
        assert_eq!(world_for_rm(head, head, &args(&["jq"])), head);
    }

    #[test]
    fn status_paths_are_split_on_nul() {
        let z = b" M apk/world\0?? fonts/conf.d/10-x.conf\0 D old name\0";
        let got = parse_status(z);
        let want: BTreeSet<Vec<u8>> = [&b"apk/world"[..], b"fonts/conf.d/10-x.conf", b"old name"].iter().map(|p| p.to_vec()).collect();
        assert_eq!(got, want);
        assert!(parse_status(b"").is_empty());
    }

    #[test]
    fn plan_summary_counts_the_planned_packages() {
        let out = "(1/4) Installing lsof (4.99.7-r0)\n(2/4) Installing ncurses-terminfo-base (6.6-r0)\n\
                   (3/4) Installing libncursesw (6.6-r0)\n(4/4) Installing htop (3.5.3-r0)\nOK: 23.6 MiB in 44 packages\n";
        assert_eq!(plan_summary(Verb::Add, out), "ao: plan: install 4 packages (afterwards: 23.6 MiB in 44 packages)");
        assert_eq!(plan_summary(Verb::Try, "OK: 22.6 MiB in 40 packages\n"), "ao: plan: nothing to install");
        assert_eq!(
            plan_summary(Verb::Rm, "(1/1) Purging htop (3.5.3-r0)\nOK: 22.6 MiB in 40 packages\n"),
            "ao: plan: remove 1 package (afterwards: 22.6 MiB in 40 packages)"
        );
    }

    #[test]
    fn an_unreachable_index_is_reported_as_offline() {
        let out = "WARNING: fetching https://mirror.example/alpine/v3.25/main/x86_64/APKINDEX.tar.gz: network error\n\
                   ERROR: unable to select packages:\n  htop (no such package):\n    required by: world[htop]\n";
        assert!(index_unreachable(out));
        assert_eq!(apk_failure(out, "resolving htop"), "ao: offline: the package repositories cannot be reached; nothing was changed");
    }

    #[test]
    fn an_unknown_package_keeps_the_reason_apk_gave() {
        let out = "ERROR: unable to select packages:\n  nosuch (no such package):\n    required by: world[nosuch]\n";
        assert!(!index_unreachable(out));
        let msg = apk_failure(out, "resolving nosuch");
        assert!(msg.contains("nosuch (no such package)"));
        assert!(msg.ends_with("ao: resolving nosuch failed; nothing was changed"));
        assert_eq!(apk_failure("", "resolving x"), "ao: resolving x failed; nothing was changed");
    }

    #[test]
    fn effective_uid_is_the_second_number() {
        assert_eq!(euid_from_status("Name:\tao\nUid:\t1000\t0\t0\t0\nGid:\t1000\t1000\t1000\t1000\n"), Some(0));
        assert_eq!(euid_from_status("Uid:\t1000\t1000\t1000\t1000\n"), Some(1000));
        assert_eq!(euid_from_status("Name:\tao\n"), None);
    }

    #[test]
    fn stat_fields_survive_a_command_name_with_blanks() {
        // pid (comm) state ppid pgrp session tty_nr tpgid flags minflt cminflt majflt cmajflt
        // utime stime cutime cstime priority nice num_threads itrealvalue starttime ...
        let stat = "4242 (a b) c) S 1 4242 4200 34816 4242 4194304 1 2 3 4 5 6 7 8 20 0 1 0 987654 1000 2";
        assert_eq!(stat_field(stat, 4), Some("1"));
        assert_eq!(stat_field(stat, 6), Some("4200"));
        assert_eq!(stat_field(stat, 22), Some("987654"));
        assert_eq!(stat_field(stat, 2), None);
        assert_eq!(stat_field("", 6), None);
    }

    #[test]
    fn a_try_record_keeps_its_owner_and_its_paths() {
        let paths: BTreeSet<Vec<u8>> = [b"chrony/chrony.conf".to_vec(), b"passwd".to_vec()].into();
        let owner = owner_of("1234", "567890").unwrap();
        assert_eq!(owner, "1234 567890");
        let rec = decode_record(&encode_record(Some(&owner), &paths));
        assert_eq!(rec.owner.as_deref(), Some("1234 567890"));
        assert_eq!(rec.paths, vec![b"chrony/chrony.conf".to_vec(), b"passwd".to_vec()]);
        let rec = decode_record(&encode_record(None, &paths));
        assert_eq!(rec.owner, None);
        assert_eq!(rec.paths.len(), 2);
        assert_eq!(decode_record(&encode_record(Some(&owner), &BTreeSet::new())), TryRecord { owner: Some(owner), paths: vec![] });
        assert_eq!(decode_record(b""), TryRecord::default());
    }

    #[test]
    fn a_record_without_an_owner_field_has_no_owner() {
        let rec = decode_record(b"chrony/chrony.conf\0passwd\0");
        assert_eq!(rec.owner, None);
        assert_eq!(rec.paths, vec![b"chrony/chrony.conf".to_vec(), b"passwd".to_vec()]);
        for bad in [("", "1"), ("1", ""), ("1x", "2"), ("-1", "2"), ("1 2", "3"), ("1", "2\n")] {
            assert_eq!(owner_of(bad.0, bad.1), None, "{bad:?}");
        }
    }

    #[test]
    fn a_session_collects_its_own_tries_only() {
        let rec = |owner: Option<&str>| TryRecord { owner: owner.map(str::to_string), paths: vec![] };
        let records = vec![
            ("htop".to_string(), rec(Some("100 5000"))),
            ("jq".to_string(), rec(Some("200 6000"))),
            ("less".to_string(), rec(None)),
            ("tree".to_string(), rec(Some("100 7000"))),
        ];
        assert_eq!(records_of(&records, Some("200 6000")), ["jq"]);
        assert_eq!(records_of(&records, Some("100 5000")), ["htop"]);
        // The same pid started at another time is another session.
        assert_eq!(records_of(&records, Some("100 7000")), ["tree"]);
        assert!(records_of(&records, Some("300 1")).is_empty());
        // Boot, and the service: everything, the tries without an owner included.
        assert_eq!(records_of(&records, None), ["htop", "jq", "less", "tree"]);
    }

    #[test]
    fn a_collection_never_removes_what_the_last_commit_lists() {
        let names = args(&["htop", "jq", "tree"]);
        // tree is committed and has a stale record; htop is not installed any more.
        assert_eq!(uncommitted(&names, &["alpine-base", "jq", "tree"], &["alpine-base", "tree"]), ["jq"]);
        assert!(uncommitted(&names, &["htop", "jq", "tree"], &["htop", "jq", "tree"]).is_empty());
        assert_eq!(uncommitted(&names, &["htop", "jq", "tree"], &[]), ["htop", "jq", "tree"]);
    }

    #[test]
    fn the_lock_has_one_holder_at_a_time() {
        let dir = std::env::temp_dir().join(format!("ao-lock-test-{}", std::process::id()));
        let path = dir.join("made").join("ao.lock");
        let mut notices = 0;
        let first = Lock::take(&path, Duration::ZERO, &mut || notices += 1).expect("a free lock is taken at once");
        assert_eq!(notices, 0);
        assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        // A second request is told once, waits, and gives up.
        let waited = Instant::now();
        assert_eq!(Lock::take(&path, Duration::from_millis(300), &mut || notices += 1).err(), Some(LockError::Busy));
        assert_eq!(notices, 1);
        assert!(waited.elapsed() >= Duration::from_millis(300));
        // A request that is waiting gets the lock when the holder lets go of it.
        let waiter = std::thread::spawn({
            let path = path.clone();
            move || Lock::take(&path, Duration::from_secs(30), &mut || ()).is_ok()
        });
        std::thread::sleep(Duration::from_millis(300));
        drop(first);
        assert!(waiter.join().unwrap());
        // ... and it is free again once that one is done. Not asked with a zero wait: the
        // tests are threads of one process, and a child that another test is starting holds
        // a copy of every open file, this lock's included, from its fork to its exec (the
        // file is close-on-exec, so it is closed only there). For that instant the lock is
        // still held although nobody here has it, and a zero-wait request would be refused.
        // A short bounded wait, with a notice of its own that is not counted.
        assert!(Lock::take(&path, Duration::from_secs(5), &mut || ()).is_ok());
        assert_eq!(notices, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_product_id_is_a_plain_word() {
        assert!(valid_product_id(&product_id()));
        assert!(!valid_product_id("") && !valid_product_id("Os") && !valid_product_id("a/b") && !valid_product_id("1a"));
    }

    /// A directory of one test, removed when the value is dropped.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> TestDir {
            let dir = std::env::temp_dir().join(format!("ao-{name}-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TestDir(dir)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn mode_of(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().mode() & 0o7777
    }

    #[test]
    fn a_repositories_file_that_is_not_utf8_gets_the_line_and_keeps_bytes_mode_and_owner() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new("bytes");
        let path = dir.0.join("repositories");
        let url = "https://repo.example/apk/stable";
        let old: &[u8] = b"# caf\xe9 \xff\nhttps://mirror.example/v3/main\n";
        assert!(String::from_utf8(old.to_vec()).is_err());
        std::fs::write(&path, old).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        // Read as it is: an unreadable or lossy reading would be an error here, not "".
        let was = keep(&path).unwrap();
        let Kept::File { bytes, mode, uid, gid } = &was else { panic!("the file is there") };
        assert_eq!((bytes.as_slice(), *mode), (old, 0o640));
        // The line is added to those bytes; the file keeps its mode and its owner.
        write_atomic(&path, &vendor::with_line(bytes, url), *mode, Some((*uid, *gid))).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), [old, url.as_bytes(), b"\n"].concat());
        assert_eq!(mode_of(&path), 0o640);
        let now = std::fs::metadata(&path).unwrap();
        assert_eq!((now.uid(), now.gid()), (*uid, *gid));
        assert!(!dir.0.join(".repositories.ao-tmp").exists());
        // The rollback puts back exactly what was there.
        restore(&path, &was).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), old);
        assert_eq!(mode_of(&path), 0o640);
        assert_eq!(keep(&path).unwrap(), was);
    }

    #[test]
    fn a_repositories_file_that_was_not_there_is_not_there_after_the_rollback() {
        let dir = TestDir::new("absent");
        let path = dir.0.join("repositories");
        let was = keep(&path).unwrap();
        assert_eq!(was, Kept::Absent);
        write_atomic(&path, &vendor::with_line(b"", "https://repo.example/apk/stable"), 0o644, None).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"https://repo.example/apk/stable\n");
        assert_eq!(mode_of(&path), 0o644);
        restore(&path, &was).unwrap();
        assert!(!path.exists(), "an absent file comes back absent, not empty");
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
        // Taking away what is already gone is not a failure.
        restore(&path, &Kept::Absent).unwrap();
    }

    #[test]
    fn what_is_not_a_readable_regular_file_is_an_error_not_an_empty_file() {
        let dir = TestDir::new("kinds");
        let sub = dir.0.join("a-directory");
        std::fs::create_dir(&sub).unwrap();
        assert!(keep(&sub).unwrap_err().ends_with("is not a regular file"));
        let link = dir.0.join("a-link");
        std::os::unix::fs::symlink("nowhere", &link).unwrap();
        assert!(keep(&link).unwrap_err().ends_with("is not a regular file"));
        // A write that cannot be made says so, and leaves nothing beside the target.
        let err = write_atomic(&dir.0.join("missing").join("file"), b"x", 0o644, None).unwrap_err();
        assert!(err.contains("could not be written"), "{err}");
    }

    #[test]
    fn a_rollback_that_fails_is_reported_and_never_called_nothing_changed() {
        let dir = TestDir::new("undo");
        // A key path that cannot be removed as a file, and a repositories file that can be
        // put back.
        let key = dir.0.join("vendor.rsa.pub");
        std::fs::create_dir(&key).unwrap();
        let added = AddedVendors { keys: vec![key.clone()], repositories: None };
        let failed = added.undo().unwrap_err();
        assert!(failed.starts_with(&format!("{} could not be removed (", key.display())), "{failed}");
        let msg = after_undo("ao: installing demo failed (apk's own messages are above); nothing was changed".to_string(), &[failed.clone()]);
        assert!(!msg.contains("nothing was changed"), "{msg}");
        assert_eq!(msg, format!("ao: installing demo failed (apk's own messages are above); undoing it failed, the system was left changed: {failed}"));
        let msg = after_undo("ao: demo: `/usr/bin/demo --version` does not run after the install; what this install added was removed again".to_string(), &[failed]);
        assert!(!msg.contains("removed again") && msg.contains("the system was left changed"), "{msg}");
        // A rollback that worked leaves the message as it is.
        let ok = AddedVendors { keys: vec![dir.0.join("never-written.rsa.pub")], repositories: None };
        assert_eq!(ok.undo(), Ok(()));
        assert_eq!(after_undo("ao: x failed; nothing was changed".to_string(), &[]), "ao: x failed; nothing was changed");
    }

    #[test]
    fn a_pending_change_in_a_file_the_vendor_route_records_is_found() {
        let paths = vec![etc_rel(Path::new(vendor::REPOSITORIES)), etc_rel(&Path::new(vendor::KEYS_DIR).join("demo.rsa.pub"))];
        assert_eq!(paths, ["apk/repositories", "apk/keys/demo.rsa.pub"]);
        let dirty = |l: &[&str]| l.iter().map(|p| p.as_bytes().to_vec()).collect::<BTreeSet<Vec<u8>>>();
        assert_eq!(first_pending(&dirty(&[]), &paths), None);
        assert_eq!(first_pending(&dirty(&["hostname", "apk/world", "apk/keys/other.rsa.pub"]), &paths), None);
        assert_eq!(first_pending(&dirty(&["hostname", "apk/repositories"]), &paths), Some("apk/repositories"));
        assert_eq!(first_pending(&dirty(&["apk/keys/demo.rsa.pub"]), &paths), Some("apk/keys/demo.rsa.pub"));
    }
}
