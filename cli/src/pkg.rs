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
//! `ao-priv gc` (the OpenRC service `os-try-gc`, run at every boot and on request) removes
//! what is still recorded there; a watcher started by `ao try` runs the same removal once
//! the session that tried the package has ended. `ao try --promote`, or a plain `ao <name>`,
//! keeps the package instead and commits it.
//!
//! A package published in a vendor's own apk repository (`vendor`: Claude Code, T06.1) is
//! the same `core` route with one step before it: the root half adds the repository line
//! and the vendor's signing key, checked against its pinned hash, and both become part of
//! the `add:` commit. If the install fails they are taken out again. Such a package is
//! installed, never tried: a signing key is not something to sample. What the vendor's
//! program needs and its package does not depend on (bash, for Claude Code) is added to
//! the names of the request: the same transaction, the same commit, the same rollback.
//!
//! Every external program is started with an argument vector; no shell is involved, and a
//! package name is accepted only if it is made of the characters package names are made of.
use crate::sub;
use crate::vendor::{self, KeyState, Vendor};
use std::collections::BTreeSet;
use std::io::{IsTerminal, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The root half: a link to the `ao` binary, and the only command the installed system's
/// doas rule permits.
pub const HELPER: &str = "/usr/libexec/os/ao-priv";
const ETC: &str = "/etc";
const WORLD: &str = "/etc/apk/world";
/// `WORLD` as the `/etc` repository names it.
const WORLD_REL: &str = "apk/world";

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
    for v in vendors.iter().filter(|v| !vendor_ready(v)) {
        io.say(&format!(
            "ao: {} is published in its vendor's own repository; installing it adds to /etc/apk the repository {} and its signing key {} (sha256 {})",
            v.package,
            v.repository,
            v.key_name,
            v.key_sha256()
        ));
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

/// True if the repository line and the pinned key of `v` are already on this system.
fn vendor_ready(v: &Vendor) -> bool {
    v.key_state() == KeyState::Pinned && vendor::has_line(&read(vendor::REPOSITORIES), v.repository)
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
    let repositories = read(vendor::REPOSITORIES);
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
            gc(&mut io)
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

/// Carries a checked request out, as root, and prints the result.
fn run_request(req: &Request, io: &mut Io) -> u8 {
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
        Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&o.stderr).trim()))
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

/// The world file of the last commit; empty if that commit has none.
fn head_world() -> String {
    git_out(&["show", &format!("HEAD:{WORLD_REL}")]).map(|o| String::from_utf8_lossy(&o).into_owned()).unwrap_or_default()
}

/// What `/etc` looked like before an operation, to tell its changes from older ones.
struct Before {
    repo: bool,
    dirty: BTreeSet<Vec<u8>>,
    world: String,
}

/// Taken before anything is changed. Refuses when somebody has staged changes in the `/etc`
/// repository without committing them: they would end up in a commit named after a package.
fn before() -> Result<Before, String> {
    let world = read(WORLD);
    if !has_repo() {
        return Ok(Before { repo: false, dirty: BTreeSet::new(), world });
    }
    let staged = git().args(["diff", "--cached", "--quiet"]).status().map_err(|e| format!("ao: cannot run git: {e}"))?;
    match staged.code() {
        Some(0) => {}
        Some(1) => return Err(format!("ao: {ETC} has staged changes that are not committed (git -C {ETC} status); commit or unstage them first; nothing was changed")),
        _ => return Err(format!("ao: {ETC} is not a usable git repository (git -C {ETC} status); nothing was changed")),
    }
    let dirty = dirty_paths().map_err(|e| format!("ao: {e}; nothing was changed"))?;
    Ok(Before { repo: true, dirty, world })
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
/// world file, so that nothing half-installed is left behind (D05.1 step 4).
fn undo_add(io: &Io, before_world: &str, names: &[String]) {
    let was = names_in(before_world);
    let world = read(WORLD);
    let now = names_in(&world);
    let added: Vec<String> = names.iter().filter(|n| !was.contains(&n.as_str()) && now.contains(&n.as_str())).cloned().collect();
    if !added.is_empty() {
        let _ = apk(io, &["--quiet", "del"], &added);
    }
}

/// What `add_vendors` put on the system, to take out again if the install does not succeed.
struct AddedVendors {
    keys: Vec<PathBuf>,
    /// The content of the repositories file before a line was added to it.
    repositories: Option<String>,
}

impl AddedVendors {
    fn undo(&self) {
        for k in &self.keys {
            let _ = std::fs::remove_file(k);
        }
        if let Some(old) = &self.repositories {
            let _ = write_atomic(Path::new(vendor::REPOSITORIES), old.as_bytes());
        }
    }
}

/// Writes `content` to `path` through a file beside it and a rename, mode 0644: a reader,
/// apk included, sees the old file or the new one, never half of one.
fn write_atomic(path: &Path, content: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.ao-tmp"));
    let written = (|| {
        std::fs::write(&tmp, content)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))?;
        std::fs::rename(&tmp, path)
    })();
    written.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("ao: cannot write {}: {e}", path.display())
    })
}

/// Makes the vendor repositories of a request usable by apk (T06.1, D06.1): for each, the
/// signing key under `/etc/apk/keys` and the line in `/etc/apk/repositories`. The key is
/// the pinned one or nothing is written: a key already there must hash to the pin, a
/// missing one is downloaded without privileges and written only if it does. Both files
/// are in `/etc`, so the commit of the install holds them.
fn add_vendors(vendors: &[&Vendor]) -> Result<AddedVendors, String> {
    let mut added = AddedVendors { keys: Vec::new(), repositories: None };
    let done = (|| {
        for v in vendors {
            match v.key_state() {
                KeyState::Other(msg) => return Err(msg),
                KeyState::Pinned => {}
                KeyState::Missing => {
                    let key = v.fetch_key(true)?;
                    write_atomic(&v.key_path(), &key).map_err(|e| format!("{e}; nothing was changed"))?;
                    added.keys.push(v.key_path());
                }
            }
            let now = read(vendor::REPOSITORIES);
            if !vendor::has_line(&now, v.repository) {
                write_atomic(Path::new(vendor::REPOSITORIES), vendor::with_line(&now, v.repository).as_bytes())
                    .map_err(|e| format!("{e}; nothing was changed"))?;
                added.repositories.get_or_insert(now);
            }
        }
        Ok(())
    })();
    match done {
        Ok(()) => Ok(added),
        Err(msg) => {
            added.undo();
            Err(msg)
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
    let added = add_vendors(&vendors)?;
    let mut installed = apk(io, &["--no-progress", "add"], names);
    if !installed && !vendors.is_empty() {
        // D06.1: a download of this size was seen to fail once and succeed when repeated.
        io.say(&format!("ao: installing {list} failed; trying once more"));
        installed = apk(io, &["--no-progress", "add"], names);
    }
    if !installed {
        undo_add(io, &b.world, names);
        added.undo();
        return Err(format!("ao: installing {list} failed (apk's own messages are above); nothing was changed"));
    }
    if let Some(v) = vendors.iter().find(|v| !starts(v)) {
        undo_add(io, &b.world, names);
        added.undo();
        return Err(format!("ao: {}: `{}` does not run after the install; what this install added was removed again", v.package, v.check.join(" ")));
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
        commit(&paths, &world_for_add(&head_world(), &read(WORLD), names), &format!("add: {list}"))
    })();
    match recorded {
        Ok(sha) => {
            for n in &tried {
                try_forget(n);
            }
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
            undo_add(io, &b.world, names);
            added.undo();
            Err(format!("ao: could not record the change in {ETC}: {e}; {list} was removed again"))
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
    for n in names {
        try_forget(n);
    }
    try_publish();
    if !b.repo {
        io.say(&format!("ao: removed {list} (not recorded: {ETC} is not a git repository on this system)"));
        return Ok(None);
    }
    let recorded = changed_since(&b).and_then(|paths| commit(&paths, &world_for_rm(&head_world(), &read(WORLD), names), &format!("rm: {list}")));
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

/// One file per package being tried, named after it; its content is the list of `/etc`
/// paths the try changed (NUL-separated), for a later promotion. On disk, not in /run: a
/// try must still be found, and removed, at the boot after a crash or a power loss.
fn try_dir() -> PathBuf {
    Path::new("/var/lib").join(product_id()).join("try")
}

/// The names being tried, one per line, for other tools to read (D05.1, D05.6).
fn try_list() -> PathBuf {
    Path::new("/run").join(product_id()).join("try.list")
}

fn try_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(try_dir())
        .map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| valid_name(n)).collect())
        .unwrap_or_default();
    names.sort_unstable();
    names
}

fn try_paths(name: &str) -> Vec<Vec<u8>> {
    std::fs::read(try_dir().join(name))
        .map(|b| b.split(|c| *c == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect())
        .unwrap_or_default()
}

fn try_record(name: &str, paths: &BTreeSet<Vec<u8>>) -> Result<(), String> {
    let dir = try_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("ao: cannot create {}: {e}", dir.display()))?;
    let content: Vec<u8> = paths.iter().flat_map(|p| p.iter().copied().chain(std::iter::once(0))).collect();
    std::fs::write(dir.join(name), content).map_err(|e| format!("ao: cannot write {}: {e}", dir.join(name).display()))
}

fn try_forget(name: &str) {
    let _ = std::fs::remove_file(try_dir().join(name));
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

/// `ao try <names>`: install, no commit. The record is written before apk runs, so that a
/// try interrupted half-way is still removed later.
fn do_try(names: &[String], io: &mut Io) -> Result<Option<String>, String> {
    vendors_allowed(Verb::Try, &vendor::of_packages(names))?;
    let b = before()?;
    let listed = names_in(&b.world);
    let new: Vec<String> = names.iter().filter(|n| !listed.contains(&n.as_str())).cloned().collect();
    for n in names.iter().filter(|n| !new.contains(n)) {
        io.say(&format!("ao: {n} is already installed; nothing to try"));
    }
    if new.is_empty() {
        return Ok(None);
    }
    let abandon = |io: &Io, new: &[String]| {
        undo_add(io, &b.world, new);
        for n in new {
            try_forget(n);
        }
        try_publish();
    };
    for n in &new {
        if let Err(e) = try_record(n, &BTreeSet::new()) {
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
                let _ = try_record(n, &paths);
            }
        }
    }
    watch_session();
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

/// `ao-priv gc` (the service `os-try-gc`): removes every package still being tried. A name
/// the last commit lists is left installed, whatever the record says: something recorded in
/// `/etc` is never removed here.
fn gc(io: &mut Io) -> u8 {
    let tried = try_names();
    if tried.is_empty() {
        try_publish();
        return 0;
    }
    let world = read(WORLD);
    let installed = names_in(&world);
    let head = if has_repo() { head_world() } else { String::new() };
    let recorded = names_in(&head);
    let del: Vec<String> = tried.iter().filter(|n| installed.contains(&n.as_str()) && !recorded.contains(&n.as_str())).cloned().collect();
    if !del.is_empty() && !apk(io, &["--no-progress", "del"], &del) {
        io.fail(&format!("ao: could not remove {} after the try; it stays recorded as tried", del.join(" ")));
        return 1;
    }
    for n in &tried {
        try_forget(n);
    }
    try_publish();
    if !del.is_empty() {
        io.say(&format!("ao: removed after the try: {}", del.join(" ")));
    }
    0
}

/// Starts the watcher for the session this process belongs to, unless it already has one:
/// a detached copy of the root half that waits for the session leader (the login shell,
/// usually) to exit and then runs `gc`. No hook in the user's shell and no way from the
/// user to root is needed for it. If it cannot be started, the next boot removes the try.
fn watch_session() {
    if !Path::new(HELPER).exists() {
        return;
    }
    let own = read("/proc/self/stat");
    let Some(sid) = stat_field(&own, 6) else { return };
    let leader = read(format!("/proc/{sid}/stat"));
    let Some(start) = stat_field(&leader, 22) else { return };
    let marker = watch_marker(sid);
    if std::fs::OpenOptions::new().write(true).create_new(true).open(&marker).is_err() {
        return;
    }
    let spawned = Command::new("setsid")
        .arg(HELPER)
        .args(["watch", sid, start])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if spawned.is_err() {
        let _ = std::fs::remove_file(&marker);
    }
}

fn watch_marker(sid: &str) -> PathBuf {
    Path::new("/run").join(product_id()).join(format!("try.watch.{sid}"))
}

/// `ao-priv watch <pid> <starttime>`: waits until process <pid> (a session leader) is gone,
/// or is no longer the process that started at <starttime>, then runs `gc`. Ends at once
/// when nothing is being tried any more.
fn watch(pid: &str, start: &str, io: &mut Io) -> u8 {
    let digits = |s: &str| !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit());
    if !digits(pid) || !digits(start) {
        io.fail("usage: ao-priv watch <pid> <starttime>");
        return 2;
    }
    let second = std::time::Duration::from_secs(1);
    let mut rc = 0;
    while !try_names().is_empty() {
        if stat_field(&read(format!("/proc/{pid}/stat")), 22) != Some(start) {
            // The apk database may be busy for a moment: a few attempts, then the next boot.
            for _ in 0..6 {
                rc = gc(io);
                if rc == 0 {
                    break;
                }
                std::thread::sleep(10 * second);
            }
            break;
        }
        std::thread::sleep(second);
    }
    let _ = std::fs::remove_file(watch_marker(pid));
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
    fn the_product_id_is_a_plain_word() {
        assert!(valid_product_id(&product_id()));
        assert!(!valid_product_id("") && !valid_product_id("Os") && !valid_product_id("a/b") && !valid_product_id("1a"));
    }
}
