//! `ao add`, `ao try`, `ao rm` on a classic, persistent root (T05.2; D05.1 and D05.1a of
//! plan/design/05-software.md): every native package is the `core` route, `apk add` on the
//! real root is the persistent action, and `/etc` under git is the record.
//!
//! Two halves, one module:
//! - the caller's half (`run_user`, the `ao` binary): checks the request, prints the route,
//!   resolves it with `apk --simulate`, asks for confirmation, and then hands the same
//!   request to the root half - in this process when it already is root, through `doas`
//!   otherwise (the installer writes a doas rule for `HELPER`);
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
//! `/etc` repository at the same time. The lock goes with a process that is killed, and what it
//! had begun does not: module `request` writes that down, and the next operation finishes it.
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
//! T05.11 (ruling 1.32, X22): every such commit also holds `/etc/apk/world.lock`, the exact
//! installed set (module `worldlock`), written under the same lock and undone with the
//! change when it cannot be recorded. A try never changes it: what is only being tried is
//! left out of it. `rang apply` (`run_apply_user`, and `ao-priv apply` in the root half)
//! makes the installed packages match a world file that was edited by hand or checked out,
//! rewrites the lock file, and commits both.
//!
//! What the commit of an apply holds besides those two files is what is established as the
//! transaction's (`transaction_paths`, by the rules of module `etcown`): the files of the
//! packages it installed, removed or replaced, by apk's file lists, and what their scripts
//! wrote, by its content; never "whatever changed", and never a path somebody staged
//! meanwhile. What changed and is not established is left as it is and named. Every commit
//! is built in an index of this program's own (`commit`), from what each of its paths held
//! when it was read, once (`hold`): the bytes that were judged are the bytes that are
//! committed, and git is never asked to read a path of `/etc` for a commit. The branch and
//! the repository's index then move to the commit together, with the repository's index
//! lock held, which every git command that stages or commits waits for or stops at
//! (`publish`): the branch moves only if its last commit is still the one the new commit
//! was built on, and the index changes for the committed paths only, and not for one that
//! somebody staged meanwhile. So an edit made or staged in `/etc` while this ran is neither
//! committed nor unstaged nor lost, and a commit somebody else made meanwhile is never
//! undone: then nothing is recorded and the change is taken back.
//!
//! Every external program is started with an argument vector; no shell is involved, and a
//! package name is accepted only if it is made of the characters package names are made of.
pub mod update;

use self::request::Begun;
use crate::etcown;
use crate::json::quote;
use crate::sub;
use crate::vendor::{self, KeyState, Vendor};
use crate::worldlock::{self, Pkg, WorldLock};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{IsTerminal, Write};
use std::os::unix::process::CommandExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

mod boot;
mod branch;
mod cache;
mod inputs;
mod loader;
mod request;
pub mod rollback;
mod settle;

/// The root half: a link to the `ao` binary, and the only command the installed system's
/// doas rule permits.
pub const HELPER: &str = "/usr/libexec/os/ao-priv";
const ETC: &str = "/etc";
const WORLD: &str = "/etc/apk/world";
/// `WORLD` as the `/etc` repository names it.
const WORLD_REL: &str = "apk/world";
/// The exact installed set, committed with `WORLD` (module `worldlock`).
const LOCK_FILE: &str = "/etc/apk/world.lock";
const LOCK_REL: &str = "apk/world.lock";
/// How long a request waits for the one that holds the lock before it gives up.
const LOCK_WAIT_SECS: u64 = 120;

/// Packages `ao rm` refuses to remove (D05.1): without them the system does not boot, lets
/// nobody log in (bash is the shell of the account, T08.1), cannot install anything, or
/// cannot record what it installs.
const PROTECTED: &[&str] = &[
    "alpine-base",
    "alpine-baselayout",
    "alpine-keys",
    "apk-tools",
    "bash",
    "busybox",
    "claude-code",
    "cryptsetup",
    "doas",
    "e2fsprogs",
    "efi-mkuki",
    "git",
    "kernel-hooks",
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

/// A path `git status` reports, with its two letters: how the index differs from the last
/// commit, and how the file differs from the index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusEntry {
    pub index: u8,
    pub tree: u8,
    pub path: Vec<u8>,
}

impl StatusEntry {
    pub fn untracked(&self) -> bool {
        self.index == b'?'
    }
    /// The index differs from the last commit.
    pub fn staged(&self) -> bool {
        !matches!(self.index, b' ' | b'?')
    }
    /// The index holds something for this path that the last commit does not (not: its
    /// removal), or a mere intention to add it.
    pub fn puts_in(&self) -> bool {
        (self.staged() && self.index != b'D') || self.tree == b'A'
    }
    pub fn word(&self) -> &'static str {
        match (self.index, self.tree) {
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => "unmerged",
            (b'D', _) | (_, b'D') => "deleted",
            (b'?' | b'A', _) | (_, b'A') => "new",
            _ => "modified",
        }
    }
}

/// What `git status --porcelain=v1 -z --no-renames` reports, in its order. Bytes, not text:
/// a file name need not be UTF-8.
pub fn parse_status_entries(z: &[u8]) -> Vec<StatusEntry> {
    z.split(|b| *b == 0).filter(|e| e.len() > 3).map(|e| StatusEntry { index: e[0], tree: e[1], path: e[3..].to_vec() }).collect()
}

/// The paths alone of `parse_status_entries`.
pub fn parse_status(z: &[u8]) -> BTreeSet<Vec<u8>> {
    parse_status_entries(z).into_iter().map(|e| e.path).collect()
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

/// What follows `rang apply`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ApplyArgs {
    /// Commit an edit of the world file that is not committed yet, together with the result.
    pub commit: bool,
    pub json: bool,
}

/// Parses what follows `apply`: `--commit` and `--json`, and nothing else. No word is a
/// package name here: what to install is what the world file says.
pub fn parse_apply(args: &[String]) -> Result<ApplyArgs, String> {
    let mut a = ApplyArgs::default();
    for arg in args {
        match arg.as_str() {
            "--commit" => a.commit = true,
            "--json" => a.json = true,
            _ if arg.starts_with('-') => return Err(format!("unknown flag: {}", printable(arg))),
            _ => return Err(format!("unexpected argument: {} (the packages are the ones {WORLD} names)", printable(arg))),
        }
    }
    Ok(a)
}

/// The names that are only being tried: in the world file on disk, with a try record, and
/// not in `committed` (a world file as a commit has or will have it).
pub fn tried_extras(tried: &[String], disk: &str, committed: &str) -> Vec<String> {
    let keep = names_in(committed);
    let mut extras: Vec<String> = names_in(disk).into_iter().filter(|n| tried.iter().any(|t| t == n) && !keep.contains(n)).map(str::to_string).collect();
    extras.sort_unstable();
    extras.dedup();
    extras
}

/// The lines of a world file, less those of the packages named in `without`.
pub fn world_without<'a>(world: &'a str, without: &[String]) -> Vec<&'a str> {
    world_lines(world).into_iter().filter(|l| !without.iter().any(|n| n == world_name(l))).collect()
}

/// True if two sets of world lines hold the same lines, whatever their order.
pub fn same_lines(a: &[&str], b: &[&str]) -> bool {
    a.iter().collect::<BTreeSet<_>>() == b.iter().collect::<BTreeSet<_>>()
}

/// The first protected package that was asked for by name (`was`: the names of the world
/// file of the last commit, and of the one the system was last resolved from) and that the
/// world file to apply (`lines`) no longer lists: `rang apply` removes it no more than
/// `ao rm` does.
pub fn dropped_protected<'a>(was: &[&'a str], lines: &[&str]) -> Option<&'a str> {
    let now: Vec<&str> = lines.iter().map(|l| world_name(l)).collect();
    was.iter().copied().find(|n| PROTECTED.contains(n) && !now.contains(n))
}

/// The uncommitted paths of `/etc` that stand in the way of an apply: every path that
/// differs from the last commit (`dirty`), less what the tries in progress changed
/// (`try_paths`, and the world file when the tried names are all that differs in it).
pub fn pending_paths(dirty: &BTreeSet<Vec<u8>>, try_paths: &BTreeSet<Vec<u8>>, world_is_tries_only: bool) -> Vec<Vec<u8>> {
    dirty.iter().filter(|p| !try_paths.contains(*p) && !(world_is_tries_only && p.as_slice() == WORLD_REL.as_bytes())).cloned().collect()
}

/// `pending_paths` for a system as it is: what `git status` reports (`status`), the try
/// records, the world file on disk and the one of the last commit (`head`).
pub(crate) fn pending_now(status: &[StatusEntry], records: &[(String, TryRecord)], world: &str, head: &str) -> Vec<Vec<u8>> {
    let dirty = status.iter().map(|e| e.path.clone()).collect();
    let extras = tried_extras(&records_of(records, None), world, head);
    pending_paths(&dirty, &recorded_paths(records), tries_only(world, head, &extras))
}

/// The paths of `/etc` the tries in progress changed.
fn recorded_paths(records: &[(String, TryRecord)]) -> BTreeSet<Vec<u8>> {
    records.iter().flat_map(|(_, r)| r.paths.iter().cloned()).collect()
}

/// The tried names (`extras`) are all that the world file differs in from the last commit's.
fn tries_only(world: &str, head: &str, extras: &[String]) -> bool {
    !extras.is_empty() && same_lines(&world_without(world, extras), &world_lines(head))
}

/// At most three of `paths`, made safe to print, and how many more there are.
pub fn path_list(paths: &[Vec<u8>]) -> String {
    let mut shown: Vec<String> = paths.iter().take(3).map(|p| printable(&String::from_utf8_lossy(p))).collect();
    if paths.len() > 3 {
        shown.push(format!("and {} more", paths.len() - 3));
    }
    shown.join(", ")
}

/// Paths as words of a command that a person types; None when one cannot be typed.
pub(crate) fn shell_words<P: AsRef<[u8]>>(paths: &[P]) -> Option<String> {
    let one = |p: &P| {
        let p = std::str::from_utf8(p.as_ref()).ok().filter(|p| !p.chars().any(char::is_control))?;
        let plain = p.bytes().all(|b| b.is_ascii_alphanumeric() || b"_@%+=,./-".contains(&b));
        Some(if plain { p.to_string() } else { format!("'{}'", p.replace('\'', "'\\''")) })
    };
    paths.iter().map(one).collect::<Option<Vec<_>>>().map(|w| w.join(" "))
}

/// How somebody settles uncommitted paths of /etc (F70): commands that do it when they are typed
/// as they stand, so each one names its paths. `git restore` gives back only what the last commit
/// has (`held`); a file that is new is named for itself, because nothing keeps a copy of it.
/// Paths that are many, or that no line can show as they are, are left to `git status`.
fn settle(paths: &[Vec<u8>], held: &BTreeSet<Vec<u8>>) -> String {
    let (old, new): (Vec<_>, Vec<_>) = paths.iter().partition(|p| held.contains(*p));
    let all: Vec<&Vec<u8>> = paths.iter().collect();
    let (true, Some(all), Some(old), Some(new)) = (paths.len() <= 8, shell_words(&all), shell_words(&old), shell_words(&new)) else {
        return format!(
            "doas git -C {ETC} status lists them. To record one: doas git -C {ETC} add -- and its path, and at the end doas git -C {ETC} commit. To take back one that was changed or deleted: doas git -C {ETC} restore -- and its path. One that is untracked there is new: no commit has a copy of it"
        );
    };
    // In a path, git takes * and ? and a colon at the start for more than that character.
    let git = if all.contains(['*', '?', '[', ':', '\\']) { format!("doas git --literal-pathspecs -C {ETC}") } else { format!("doas git -C {ETC}") };
    let mut said = format!("To record them: {git} add -- {all} && doas git -C {ETC} commit");
    if !old.is_empty() {
        said += &format!(". To take back what was changed or deleted: {git} restore -- {old}");
    }
    if !new.is_empty() {
        said += &format!(". New, so no commit has a copy: {new}");
    }
    said
}

/// The message of the commit an apply makes: the names the world file gained and lost
/// against the last commit; when it names the same packages as before, how many packages
/// were installed, removed and replaced (`delta`); and the lock file when it is all there
/// is to commit.
pub fn apply_message(head: &str, world: &str, delta: (usize, usize, usize)) -> String {
    let (was, now) = (names_in(head), names_in(world));
    let mut words: Vec<String> = now.iter().filter(|n| !was.contains(n)).map(|n| format!("+{n}")).collect();
    words.extend(was.iter().filter(|n| !now.contains(n)).map(|n| format!("-{n}")));
    match words.len() {
        0 => {
            let parts: Vec<String> = [(delta.0, "installed"), (delta.1, "removed"), (delta.2, "replaced")]
                .iter()
                .filter(|(n, _)| *n > 0)
                .map(|(n, what)| format!("{n} {what}"))
                .collect();
            if parts.is_empty() {
                "apply: world.lock".to_string()
            } else {
                format!("apply: {}", parts.join(", "))
            }
        }
        1..=12 => format!("apply: {}", words.join(" ")),
        n => format!("apply: {n} changes to the world file"),
    }
}

/// A list of names as a JSON array of strings.
pub fn json_names(names: &[String]) -> String {
    let quoted: Vec<String> = names.iter().map(|n| format!("\"{}\"", n.chars().flat_map(char::escape_default).collect::<String>())).collect();
    format!("[{}]", quoted.join(","))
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

pub fn is_root() -> bool {
    euid_from_status(&read("/proc/self/status")) == Some(0)
}

/// Where the messages of one invocation go. With `--json`, stdout carries only the final
/// JSON line; everything a person reads goes to stderr.
pub(crate) struct Io<'a> {
    pub(crate) out: &'a mut dyn Write,
    pub(crate) err: &'a mut dyn Write,
    pub(crate) json: bool,
}

impl Io<'_> {
    pub(crate) fn say(&mut self, msg: &str) {
        let _ = if self.json { writeln!(self.err, "{msg}") } else { writeln!(self.out, "{msg}") };
    }
    pub(crate) fn fail(&mut self, msg: &str) {
        let _ = writeln!(self.err, "{msg}");
    }

    /// The question every `ao` request ends its plan with, unless `yes` (`--yes`) was
    /// given: asked on the terminal, and only "y" goes on. `Err` is the exit status of a
    /// request that was not confirmed, after its one line: 2 where there is nobody to ask
    /// (no terminal, or `--json`), 1 when the answer was not yes.
    pub(crate) fn confirm(&mut self, yes: bool) -> Result<(), u8> {
        self.confirm_as("ao", yes)
    }
    /// The same question under another command's name.
    pub(crate) fn confirm_as(&mut self, who: &str, yes: bool) -> Result<(), u8> {
        if yes {
            return Ok(());
        }
        if self.json || !std::io::stdin().is_terminal() {
            self.fail(&format!("{who}: not confirmed: pass --yes where there is no terminal to ask on; nothing was changed"));
            return Err(2);
        }
        let _ = write!(self.err, "{who}: proceed? [y/N] ");
        let _ = self.err.flush();
        let mut answer = String::new();
        let _ = std::io::stdin().read_line(&mut answer);
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            self.fail(&format!("{who}: cancelled; nothing was changed"));
            return Err(1);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// the caller's half
// ---------------------------------------------------------------------------

/// `ao add|try|rm ...` as typed by the user (or by root). Exit codes: D03.14.
pub fn run_user(verb: Verb, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (typed, req) = match parse(verb, args) {
        Ok(r) => (r.names.clone(), with_companions(r)),
        Err(e) => {
            let _ = writeln!(err, "ao {}: {e}", verb.word());
            return 2;
        }
    };
    let mut io = Io { out, err, json: req.json };
    if verb == Verb::Rm {
        if let Some(p) = first_protected(&req.names) {
            io.fail(&format!("ao rm: {p} is protected (the system needs it to boot, to log in, to install or to record changes); nothing was changed"));
            return 1;
        }
        if let Err(msg) = desktop_free(&req.names, Path::new("/proc")) {
            io.fail(&msg);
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
            Ok(summary) => {
                io.say(&summary);
                if let Some(note) = desktop_note(&req, &typed, &format!("{}-desktop", product_id())) {
                    io.say(&note);
                }
            }
            Err(msg) => {
                io.fail(&msg);
                return 1;
            }
        }
    }
    if let Err(status) = io.confirm(req.yes) {
        return status;
    }
    if is_root() {
        return run_request(&req, &mut io);
    }
    let mut words = vec![req.verb.word()];
    if req.json {
        words.push("--json");
    }
    if req.promote {
        words.push("--promote");
    }
    words.push("--");
    words.extend(req.names.iter().map(String::as_str));
    elevate("ao", &words, &mut io)
}

/// `rang apply [--commit] [--json]` as typed by the user (or by root): makes the installed
/// packages match the world file, in the root half. Nothing is asked: the request is the
/// world file itself, and the root half refuses, before it changes anything, whatever in
/// `/etc` is not committed. Exit codes: D03.14.
pub fn run_apply_user(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let a = match parse_apply(args) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(err, "rang apply: {e}");
            return 2;
        }
    };
    let mut io = Io { out, err, json: a.json };
    if is_root() {
        return apply_request(&a, &mut io);
    }
    let mut words = vec!["apply"];
    if a.commit {
        words.push("--commit");
    }
    if a.json {
        words.push("--json");
    }
    elevate("rang apply", &words, &mut io)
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
/// as well (`Vendor::with`): one transaction, one commit, one rollback; and the desktop is the
/// packages it is made of (`with_desktop`). Both halves do this to the request they parsed, so
/// the names are the same wherever they are shown or used.
fn with_companions(mut req: Request) -> Request {
    let id = product_id();
    if let Ok(set) = std::fs::read_to_string(format!("/usr/share/{id}/desktop.packages")) {
        let world = if req.verb == Verb::Rm { Some(read(WORLD)) } else { None };
        req.names = with_desktop(req.names, &format!("{id}-desktop"), &set, world.as_deref());
    }
    if req.verb == Verb::Add {
        req.names = vendor::with_companions(&req.names);
    }
    req
}

/// The services of the desktop that the desktop variant enables beyond core-hw, from
/// `/usr/share/<id>/desktop.services`, one per line; invalid names are left out.
fn desktop_services_in(root: &Path, id: &str) -> Result<Vec<String>, String> {
    let path = root.join(format!("usr/share/{id}/desktop.services"));
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if !valid_name(line) {
            return Err(format!("bad service name in {}: {}", path.display(), printable(line)));
        }
        if !out.iter().any(|s| s == line) {
            out.push(line.to_string());
        }
    }
    Ok(out)
}

fn desktop_services(id: &str) -> Result<Vec<String>, String> {
    desktop_services_in(Path::new("/"), id)
}

/// Enables the services of the desktop in the target `root` of an installation (F138), from
/// its `desktop.services`, checking each init script there; the installer calls this through
/// `ao-priv desktop-services --root <dir>`.
fn desktop_services_for_installer(root: &Path, id: &str) -> Result<Vec<String>, String> {
    let services = desktop_services_in(root, id)?;
    if services.is_empty() {
        return Ok(Vec::new());
    }
    let links = DesktopServices::of(&root.join("etc"), &services)?;
    let (_, said) = links.apply(&[], &services)?;
    Ok(said)
}

/// The desktop services to have enabled for the set of installed packages `installed`: all
/// of `services` when the desktop is installed (every package of `packages`, if any), else
/// none. A line of `packages` that is not a valid package name is ignored.
fn wanted_services(packages: &str, services: &[String], installed: &BTreeSet<String>) -> Vec<String> {
    let wanted: Vec<&str> = packages.lines().map(str::trim).filter(|p| valid_name(p)).collect();
    if !wanted.is_empty() && wanted.iter().all(|p| installed.contains(*p)) {
        services.to_vec()
    } else {
        Vec::new()
    }
}

/// The services the desktop should have enabled now, from the installed packages.
fn wanted_desktop_services(id: &str) -> Result<Vec<String>, String> {
    let services = desktop_services(id)?;
    if services.is_empty() {
        return Ok(Vec::new());
    }
    let path = format!("/usr/share/{id}/desktop.packages");
    let packages = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {path}: {e}")),
    };
    let installed: BTreeSet<String> = installed_pkgs()?.into_iter().map(|p| p.name).collect();
    Ok(wanted_services(&packages, &services, &installed))
}

/// What a service link of the desktop was before an operation.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ServiceLink {
    Missing,
    Link(PathBuf),
    Other,
}

/// The links `/etc/runlevels/default/<service>` of the desktop's services (F138): snapshot
/// before a package operation, apply the services wanted after it, and put them back if the
/// operation is taken back. A link is only ever a symbolic link; a file or directory in its
/// place is never touched for disabling, and enabling refuses it.
struct DesktopServices {
    root: PathBuf,
    links: Vec<(String, ServiceLink)>,
}

impl DesktopServices {
    fn snapshot(id: &str) -> Result<DesktopServices, String> {
        DesktopServices::of(Path::new(ETC), &desktop_services(id)?)
    }

    fn of(root: &Path, services: &[String]) -> Result<DesktopServices, String> {
        let mut links = Vec::new();
        for s in services {
            let path = root.join("runlevels/default").join(s);
            let state = match std::fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_symlink() => ServiceLink::Link(std::fs::read_link(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?),
                Ok(_) => ServiceLink::Other,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => ServiceLink::Missing,
                Err(e) => return Err(format!("cannot look at {}: {e}", path.display())),
            };
            links.push((s.clone(), state));
        }
        Ok(DesktopServices { root: root.to_path_buf(), links })
    }

    fn target(service: &str) -> PathBuf {
        PathBuf::from(format!("/etc/init.d/{service}"))
    }

    fn rel(service: &str) -> Vec<u8> {
        format!("runlevels/default/{service}").into_bytes()
    }

    /// True if the link of `service` is a link to a script that is not there.
    fn is_dangling(&self, service: &str, target: &Path) -> bool {
        if target == Self::target(service) {
            std::fs::symlink_metadata(self.root.join("init.d").join(service)).is_err()
        } else {
            // A relative link is resolved from the directory the link is in, not from the working directory.
            let at = if target.is_absolute() { target.to_path_buf() } else { self.root.join("runlevels/default").join(target) };
            std::fs::symlink_metadata(at).is_err()
        }
    }

    /// True when `apply` would change a link (or fail on one it cannot touch). The links
    /// follow the desktop coming or going (`before` and `after` differ); otherwise only a
    /// link that points to no init script is healed, and what a person set stays.
    fn would_change(&self, before: &[String], after: &[String]) -> bool {
        let changed = before != after;
        self.links.iter().any(|(s, state)| {
            let want = changed && after.iter().any(|w| w == s);
            if changed {
                match (want, state) {
                    (true, ServiceLink::Link(t)) => t != &Self::target(s),
                    (true, _) => true,
                    (false, ServiceLink::Link(_)) => true,
                    (false, ServiceLink::Missing | ServiceLink::Other) => false,
                }
            } else {
                matches!(state, ServiceLink::Link(t) if self.is_dangling(s, t))
            }
        })
    }

    /// Makes the links match `after` when the desktop came or went (`before` differs); when
    /// it did not, only removes a link whose target has no init script. A link the person set
    /// elsewhere, or removed, is left alone. Returns the paths changed and what to say.
    fn apply(&self, before: &[String], after: &[String]) -> Result<(BTreeSet<Vec<u8>>, Vec<String>), String> {
        let changed_desktop = before != after;
        let mut changed = BTreeSet::new();
        let mut said = Vec::new();
        for (s, before_state) in &self.links {
            let dir = self.root.join("runlevels/default");
            let path = dir.join(s);
            let target = Self::target(s);
            let want = changed_desktop && after.iter().any(|w| w == s);
            let after_state = if changed_desktop {
                if want {
                    if matches!(before_state, ServiceLink::Other) {
                        return Err(format!("{} is not a symbolic link: cannot enable service {s}", path.display()));
                    }
                    let init = self.root.join("init.d").join(s);
                    if std::fs::symlink_metadata(&init).is_err() {
                        return Err(format!("no service {s} in {}/init.d: cannot enable it", self.root.display()));
                    }
                    if matches!(before_state, ServiceLink::Link(t) if t == &target) {
                        before_state.clone()
                    } else {
                        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
                        if matches!(before_state, ServiceLink::Link(_)) {
                            std::fs::remove_file(&path).map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
                        }
                        std::os::unix::fs::symlink(&target, &path).map_err(|e| format!("cannot enable service {s}: {}: {e}", path.display()))?;
                        said.push(format!("enabled service {s} from the next start"));
                        ServiceLink::Link(target)
                    }
                } else {
                    match before_state {
                        ServiceLink::Missing | ServiceLink::Other => before_state.clone(),
                        ServiceLink::Link(_) => {
                            std::fs::remove_file(&path).map_err(|e| format!("cannot disable service {s}: {}: {e}", path.display()))?;
                            said.push(format!("disabled service {s}"));
                            ServiceLink::Missing
                        }
                    }
                }
            } else if let ServiceLink::Link(t) = before_state {
                if self.is_dangling(s, t) {
                    std::fs::remove_file(&path).map_err(|e| format!("cannot remove the dangling link of service {s}: {}: {e}", path.display()))?;
                    said.push(format!("disabled service {s}: its init script is not there"));
                    ServiceLink::Missing
                } else {
                    before_state.clone()
                }
            } else {
                before_state.clone()
            };
            if &after_state != before_state {
                changed.insert(Self::rel(s));
            }
        }
        Ok((changed, said))
    }

    /// Puts each link back as the snapshot found it.
    fn restore(&self) -> Result<(), String> {
        let dir = self.root.join("runlevels/default");
        for (s, before) in &self.links {
            let path = dir.join(s);
            let now = match std::fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_symlink() => ServiceLink::Link(std::fs::read_link(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?),
                Ok(_) => ServiceLink::Other,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => ServiceLink::Missing,
                Err(e) => return Err(format!("cannot look at {}: {e}", path.display())),
            };
            if &now == before {
                continue;
            }
            match before {
                ServiceLink::Missing => {
                    if matches!(now, ServiceLink::Link(_)) {
                        std::fs::remove_file(&path).map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
                    }
                }
                ServiceLink::Link(t) => {
                    if matches!(now, ServiceLink::Other) {
                        return Err(format!("{} is not a symbolic link: cannot put the service link back", path.display()));
                    }
                    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
                    if matches!(now, ServiceLink::Link(_)) {
                        std::fs::remove_file(&path).map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
                    }
                    std::os::unix::fs::symlink(t, &path).map_err(|e| format!("cannot put the link of {s} back: {}: {e}", path.display()))?;
                }
                ServiceLink::Other => {}
            }
        }
        Ok(())
    }
}

/// The desktop has the name of a package, `<product id>-desktop` (X21.4), which stands here for
/// the packages of `set` until the repository of the project has one of that name (T08.22). To
/// remove it (`world`: the world file) is to remove those of them that are installed by name;
/// if none is, the name stays, and is refused as any that is not installed.
fn with_desktop(names: Vec<String>, desktop: &str, set: &str, world: Option<&str>) -> Vec<String> {
    let of_it: Vec<&str> = set.split_whitespace().filter(|p| valid_name(p) && world.is_none_or(|w| names_in(w).contains(p))).collect();
    let mut all: Vec<String> = Vec::new();
    for name in &names {
        let these = if name == desktop && !of_it.is_empty() { of_it.clone() } else { vec![name.as_str()] };
        for n in these {
            if !all.iter().any(|a| a == n) {
                all.push(n.to_string());
            }
        }
    }
    all
}

/// What the plan of an `ao rm` says when the name of the desktop was `typed` and its packages took
/// the place: the world file does not tell which of them somebody had asked for by name, so all go.
fn desktop_note(req: &Request, typed: &[String], desktop: &str) -> Option<String> {
    let stood = |names: &[String]| names.iter().any(|n| n == desktop);
    (req.verb == Verb::Rm && stood(typed) && !stood(&req.names))
        .then(|| format!("ao: {desktop} stands for all the packages of the route line, also one that was once installed by its own name; to keep one, name the others"))
}

/// Refuses to take sway away under a desktop that runs: it would run on, but neither its keys
/// nor its launcher could open a terminal or end the session any more, whose programs are gone.
fn desktop_free(names: &[String], proc: &Path) -> Result<(), String> {
    let runs = || std::fs::read_dir(proc).is_ok_and(|d| d.flatten().any(|p| std::fs::read(p.path().join("comm")).is_ok_and(|c| c == b"sway\n")));
    if names.iter().any(|n| n == "sway") && runs() {
        return Err("ao rm: the desktop is running, and without these packages it could not even be left: log out of it, then log in on a text console (Ctrl+Alt+F2) and do this there; nothing was changed".to_string());
    }
    Ok(())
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

/// Hands the request (`words`, what follows the root half's name) to the root half through
/// doas, which asks for the account password on the terminal. doas takes this process's
/// place (exec), so the exit status is the root half's own, and doas sees the caller's shell
/// as its parent: that is what its `persist` keys on, so a password typed for one `ao` holds
/// for the next one in the same shell. The root half checks every word again.
fn elevate(who: &str, words: &[&str], io: &mut Io) -> u8 {
    if !Path::new(HELPER).exists() {
        io.fail(&format!("{who}: cannot become root: {HELPER} is not on this system; nothing was changed"));
        return 3;
    }
    let mut c = Command::new("doas");
    c.arg(HELPER).args(words);
    let _ = io.out.flush();
    let e = c.exec();
    io.fail(&format!("{who}: cannot become root: doas: {e}; nothing was changed"));
    3
}

// ---------------------------------------------------------------------------
// the root half
// ---------------------------------------------------------------------------

/// `ao-priv <add|try|rm> [--json] [--promote] [--] <name>...`, `ao-priv apply [--commit]
/// [--json]`, `ao-priv diff [--json]` (module `diff`; reads only), `ao-priv generations` and
/// `ao-priv rollback` (module `rollback`), `ao-priv update [--json] <digest>` (module
/// `update`), `ao-priv gc`, `ao-priv boot-loader` and `ao-priv boot-image` (modules `loader` and
/// `boot`; for the hook of apk), `ao-priv boot-esp` and `ao-priv boot-inputs [<tree>]` (for
/// `/usr/libexec/os/boot-image`; they only answer), the
/// `ao-priv etc-commit -- <message>` of `rang priv`,
/// `ao-priv etc-bundle` of `rang remote` (module `remote`; reads only), and the internal
/// `ao-priv watch <pid> <starttime>` and `ao-priv world-lock` (prints the lock file for the
/// system as it is, for the installer's first commit; reads only). Root only.
/// Whatever the caller's half checked is checked again here: the words come through doas
/// from a program the user runs.
pub fn run_priv(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let verb = match args.first().map(String::as_str) {
        Some("add") => Some(Verb::Add),
        Some("try") => Some(Verb::Try),
        Some("rm") => Some(Verb::Rm),
        Some("apply" | "boot-esp" | "boot-image" | "boot-inputs" | "boot-loader" | "desktop-services" | "diff" | "gc" | "generations" | "rollback" | "watch" | "world-lock" | "etc-commit" | "etc-bundle" | "update") => None,
        _ => {
            let _ = writeln!(err, "usage: ao-priv {{add|try|rm}} [--json] [--promote] [--] <package>... | ao-priv apply [--commit] [--json] | ao-priv diff [--json] | ao-priv generations [--all] [--json] | ao-priv rollback [--json] <generation> | ao-priv update [--json] <digest> | ao-priv gc | ao-priv boot-loader | ao-priv boot-image | ao-priv desktop-services --root <dir>");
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
        if args[0] == "diff" {
            return crate::diff::run(&args[1..], out, err);
        }
        if matches!(args[0].as_str(), "generations" | "rollback") {
            return rollback::run_priv(args, out, err);
        }
        if args[0] == "update" {
            return update::run_priv(&args[1..], out, err);
        }
        if args[0] == "etc-bundle" && args.len() == 1 {
            return crate::remote::bundle(out, err);
        }
        if args[0] == "apply" {
            return match parse_apply(&args[1..]) {
                Ok(a) => apply_request(&a, &mut Io { out, err, json: a.json }),
                Err(e) => {
                    let _ = writeln!(err, "ao-priv apply: {e}");
                    2
                }
            };
        }
        let mut io = Io { out, err, json: false };
        return if let ["etc-commit", "--", message] = args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            etc_commit(message, &mut io).map_or_else(|e| { io.fail(&format!("etc-commit: {}", e.trim_start_matches("ao: "))); 1 }, |()| 0)
        } else if args[0] == "world-lock" && args.len() == 1 {
            print_lock(&mut io)
        } else if args[0] == "world-lock" {
            io.fail("usage: ao-priv world-lock");
            2
        } else if args[0] == "boot-loader" && args.len() == 1 {
            // The hook of apk calls this, in the middle of whoever holds the lock of the packages.
            boot_status(loader::renew("boot-loader", &mut io))
        } else if args[0] == "boot-image" && args.len() == 1 {
            boot_status(boot::follow_apk(&mut io))
        } else if args[0] == "boot-esp" && args.len() == 1 {
            answer(loader::is_ours().map(|()| String::new()), &mut io)
        } else if args[0] == "desktop-services" && args.len() == 3 && args[1] == "--root" {
            // For the installer (F138): the services of the desktop in the target root.
            let root = Path::new(&args[2]);
            if !root.is_dir() {
                io.fail(&format!("desktop-services: {} is not a directory", root.display()));
                1
            } else {
                match desktop_services_for_installer(root, &product_id()) {
                    Ok(said) => {
                        for m in said {
                            io.say(&format!("ao: {m}"));
                        }
                        0
                    }
                    Err(e) => {
                        io.fail(&format!("desktop-services: {e}"));
                        1
                    }
                }
            }
        } else if args[0] == "boot-inputs" && args.len() <= 2 {
            answer(args.get(1).map_or_else(inputs::made_with, |tree| inputs::of_image(Path::new(tree))), &mut io)
        } else if args[0] == "gc" && args.len() == 1 {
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

/// The answer to a question of `/usr/libexec/os/boot-image`, or why there is none.
fn answer(said: Result<String, String>, io: &mut Io) -> u8 {
    match said {
        Ok(text) => {
            let _ = write!(io.out, "{text}");
            0
        }
        Err(why) => {
            io.fail(&why);
            1
        }
    }
}

/// The lock file. `/run` is root's, and so is the directory made in it.
pub(crate) fn lock_path() -> PathBuf {
    Path::new("/run").join(product_id()).join("ao.lock")
}

/// Takes the lock for one request, or says in one line why not. A request that finds it
/// held says so and waits, `LOCK_WAIT_SECS` at most, then gives up without having changed
/// anything. What an operation that was stopped left of git's index is put right first
/// (`settle`), or the request ends here with what to type; then a request that was cut off is
/// finished (`request::finish`).
fn lock_settled(who: &str, io: &mut Io) -> Result<Lock, String> {
    let held = lock_for(who, io)?;
    settle::settle(who, io)?;
    request::finish(who, io)?;
    Ok(held)
}

/// `lock_settled`, without a look at what a stopped operation left: for `rang diff`, which
/// changes nothing.
pub(crate) fn lock(io: &mut Io) -> Result<Lock, String> {
    lock_for("ao", io)
}

/// `lock`, for a request of `who`.
fn lock_for(who: &str, io: &mut Io) -> Result<Lock, String> {
    let path = lock_path();
    let taken = Lock::take(&path, Duration::from_secs(LOCK_WAIT_SECS), &mut || {
        io.fail(&format!("{who}: another package operation is running; waiting for it (up to {LOCK_WAIT_SECS} s)"));
    });
    match taken {
        Ok(l) => match l._file.metadata() {
            Ok(m) if m.uid() == 0 && m.is_file() => Ok(l),
            _ => Err(format!("{who}: the package lock {} is not a file of root; nothing was changed", path.display())),
        },
        Err(LockError::Busy) => Err(format!("{who}: another package operation is still running after {LOCK_WAIT_SECS} s; nothing was changed")),
        Err(LockError::Failed(e)) => Err(format!("{who}: cannot take the package lock: {e}; nothing was changed")),
    }
}

/// Carries a checked request out, as root, and prints the result. The lock is held from
/// here to the end: the snapshot of `/etc`, apk, the commit or the rollback, and the try
/// records all happen under it.
fn run_request(req: &Request, io: &mut Io) -> u8 {
    let _lock = match lock_settled("ao", io) {
        Ok(l) => l,
        Err(msg) => {
            io.fail(&msg);
            return 1;
        }
    };
    let (image, was) = (boot::before(), installed_pkgs().unwrap_or_default());
    let result = match req.verb {
        Verb::Add => do_add(&req.names, io),
        Verb::Try if req.promote => do_promote(&req.names, io),
        Verb::Try => do_try(&req.names, io),
        Verb::Rm => do_rm(&req.names, io),
    };
    let not_booted = boot_follows("ao", &image, result.is_ok(), false, io);
    match result {
        Ok(commit) => {
            if has_repo() {
                cache::keep("ao", &was, io);
            }
            if req.json {
                let pkgs: Vec<String> = req.names.iter().map(|n| format!("\"{n}\"")).collect();
                let commit = commit.map_or("null".to_string(), |c| format!("\"{c}\""));
                let _ = writeln!(
                    io.out,
                    "{{\"ok\":true,\"verb\":\"{}\",\"route\":\"core\",\"packages\":[{}],\"commit\":{commit}{}}}",
                    req.verb.word(),
                    pkgs.join(","),
                    boot_json(not_booted)
                );
            }
            boot_status(not_booted)
        }
        Err(msg) => {
            io.fail(&msg);
            1
        }
    }
}

/// At the end of an operation of `who`: the boot image and the boot loader follow what was done.
/// True when this machine still starts with what it had.
fn boot_follows(who: &str, before: &boot::Before, done: bool, insists: bool, io: &mut Io) -> bool {
    if done { boot::follow(who, before, insists, io) | loader::renew(who, io) } else { boot::look(who, before, false, io) }
}

/// The exit status of an operation that is done and recorded.
fn boot_status(not_booted: bool) -> u8 {
    if not_booted {
        boot::EXIT_BOOT_IMAGE
    } else {
        0
    }
}

/// What the JSON line of such an operation says about it: nothing, unless it failed.
fn boot_json(not_booted: bool) -> &'static str {
    if not_booted {
        ",\"boot_image_failed\":true"
    } else {
        ""
    }
}

/// git on the `/etc` repository. Neither the system's nor a user's git configuration is
/// read, only the repository's own (the installer keeps the commit identity there), and a
/// path given to git is that path, never a pattern. A command that only reads takes no lock
/// to refresh the index: stopped, it would leave one that nothing tells from anybody's.
pub(crate) fn git() -> Command {
    let mut c = Command::new("git");
    c.env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("HOME", "/root")
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        // What git writes is on the disk before what refers to it: by itself it leaves that
        // out for the objects of a commit, and a power cut would leave a branch without them.
        .args(["-c", "core.fsync=all"])
        // An object is what it is, not what `git replace` shows in its place.
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .arg("-C")
        .arg(repo_dir());
    c
}

#[cfg(test)]
thread_local! {
    /// A scratch repository that stands in for `/etc` in a unit test of this thread.
    pub(crate) static TEST_REPO: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// A directory that stands in for `/` in a unit test of this thread, for what is kept
    /// between two runs and for apk's database.
    static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The absolute path `path`, or that of the scratch directory of a unit test (`TEST_ROOT`).
fn on_disk(path: impl AsRef<Path>) -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = TEST_ROOT.with(|root| root.borrow().clone()) {
        return dir.join(path.as_ref().strip_prefix("/").unwrap());
    }
    path.as_ref().to_path_buf()
}

/// The repository git works in: `/etc`. (A unit test may put a scratch repository in its
/// place for its own thread; that switch is not compiled into the programs.)
fn repo_dir() -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = TEST_REPO.with(|repo| repo.borrow().clone()) {
        return dir;
    }
    PathBuf::from(ETC)
}

/// Runs git, feeding `input` to it; its stdout if it succeeded, its stderr as the error.
pub(crate) fn git_io(args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    git_index_io(None, args, input)
}

/// `git_io`, on the index file `index` instead of the repository's when one is given.
fn git_index_io(index: Option<&Path>, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    let mut c = git();
    if let Some(index) = index {
        c.env("GIT_INDEX_FILE", index);
    }
    let mut child = c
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
        let command = args.iter().find(|a| !a.starts_with('-')).unwrap_or(&args[0]);
        Err(format!("git {command}: {}", said.split_whitespace().collect::<Vec<_>>().join(" ")))
    }
}

pub(crate) fn git_out(args: &[&str]) -> Result<Vec<u8>, String> {
    git_io(args, b"")
}

/// True if `/etc` is the git repository the installer seeds (T04.13). The live medium has
/// none: there a change is made and not recorded.
pub(crate) fn has_repo() -> bool {
    repo_dir().join(".git").is_dir()
}

/// The paths of `/etc` that differ from the last commit, untracked files one by one.
fn dirty_paths() -> Result<BTreeSet<Vec<u8>>, String> {
    git_out(&["status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=all"]).map(|o| parse_status(&o))
}

/// `dirty_paths` with git's letters, for who only reads (`diff`): without the optional lock
/// `git status` takes to write a refreshed index.
pub(crate) fn status_entries() -> Result<Vec<StatusEntry>, String> {
    git_out(&["--no-optional-locks", "status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=all"]).map(|o| parse_status_entries(&o))
}

/// The paths of the last commit.
pub(crate) fn head_paths() -> Result<BTreeSet<Vec<u8>>, String> {
    git_out(&["ls-tree", "-r", "-z", "--name-only", "HEAD"]).map(|o| nul_paths(&o))
}

/// Those of `places` (files and directories), and of what is in them, that any commit on any
/// branch or tag held. git compares only these places from commit to commit, and names a
/// path in the commit that brought it in; a merge is compared with each of its parents. The
/// commits of `also` are looked at wherever the branches are by now.
pub(crate) fn ever_committed(places: &[String], also: &[&str]) -> Result<BTreeSet<Vec<u8>>, String> {
    let mut args = vec!["--no-optional-locks", "log", "--all", "--full-history", "-m", "--root", "--format=", "--name-only", "-z", "--no-renames"];
    args.extend(also);
    args.push("--");
    args.extend(places.iter().map(String::as_str));
    git_out(&args).map(|o| nul_paths(&o))
}

/// The world file of the last commit; empty if that commit has none. An error if the
/// commit cannot be read: "nothing is recorded" must never be concluded from a failure.
pub(crate) fn head_world() -> Result<String, String> {
    if git_out(&["ls-tree", "-z", "HEAD", "--", WORLD_REL])?.is_empty() {
        return Ok(String::new());
    }
    git_out(&["show", &format!("HEAD:{WORLD_REL}")]).map(|o| String::from_utf8_lossy(&o).into_owned())
}

/// The world file as it is on disk; an error if it cannot be read.
pub(crate) fn read_world() -> Result<String, String> {
    std::fs::read_to_string(on_disk(WORLD)).map_err(|e| format!("cannot read {WORLD}: {e}"))
}

/// The lock file as it is on disk and what it says; `None` when there is none. A lock file
/// that cannot be read, or that is not what `worldlock::render` writes, is an error.
pub(crate) fn read_lock() -> Result<Option<(Vec<u8>, WorldLock)>, String> {
    let bytes = match std::fs::read(LOCK_FILE) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {LOCK_FILE}: {e}")),
    };
    let lock = std::str::from_utf8(&bytes).map_err(|_| "it is not text".to_string()).and_then(worldlock::parse).map_err(|e| {
        format!("{LOCK_FILE} is malformed ({e}): restore it (git -C {ETC} checkout {LOCK_REL}) or delete it, and it is written again")
    })?;
    Ok(Some((bytes, lock)))
}

/// apk's own database of installed packages, as it is now (a file; apk is not run).
fn installed_db() -> Result<String, String> {
    for path in worldlock::DB_PATHS {
        match std::fs::read_to_string(on_disk(path)) {
            Ok(db) => return Ok(db),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot read apk's database of installed packages, {path}: {e}")),
        }
    }
    Err(format!("apk's database of installed packages is not there ({})", worldlock::DB_PATHS[0]))
}

/// The packages a database of installed packages lists.
fn pkgs_of(db: &str) -> Result<Vec<Pkg>, String> {
    worldlock::installed(db).map_err(|e| format!("cannot use apk's database of installed packages ({}): {e}", worldlock::DB_PATHS[0]))
}

/// The installed packages, read from apk's own database of them.
fn installed_pkgs() -> Result<Vec<Pkg>, String> {
    pkgs_of(&installed_db()?)
}

/// The names of the packages that are installed for the tries alone: what `apk del` of the
/// tried names (`extras`) would remove, asked with `--simulate`, which changes nothing.
/// Not run at all when nothing is being tried.
fn try_only(extras: &[String]) -> Result<BTreeSet<String>, String> {
    if extras.is_empty() {
        return Ok(BTreeSet::new());
    }
    let o = Command::new("apk")
        .args(["del", "--simulate"])
        .args(extras)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run apk: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if !o.status.success() {
        let said = text.split_whitespace().collect::<Vec<_>>().join(" ");
        return Err(format!("cannot tell which packages are only being tried (apk del --simulate: {})", printable(&said)));
    }
    Ok(worldlock::purged(&text))
}

/// The packages the lock file lists: the installed ones, less those that are installed for
/// the tries alone (`extras`: the tried names).
pub(crate) fn locked_pkgs(extras: &[String]) -> Result<Vec<Pkg>, String> {
    let mut pkgs = installed_pkgs()?;
    let tried = try_only(extras)?;
    pkgs.retain(|p| !tried.contains(&p.name));
    Ok(pkgs)
}

/// The names the world file on disk (`disk`) holds for a try only, given the world file
/// being committed. An error if the try records cannot be read: a tried package is never
/// written into the lock file because its record could not be seen.
fn extras_now(disk: &str, committed: &str) -> Result<Vec<String>, String> {
    Ok(tried_extras(&records_of(&try_records()?, None), disk, committed))
}

/// The lock file to commit with the world file `committed`, the world file on disk being
/// `disk`: the installed set and the world it was resolved from, both without the tries.
fn lock_text(disk: &str, committed: &str) -> Result<String, String> {
    let extras = extras_now(disk, committed)?;
    Ok(worldlock::render(&worldlock::world_entries(disk, &extras, world_name), &locked_pkgs(&extras)?))
}

/// Writes a file of `/etc/apk` in one step (a new file, renamed over the old one, the way
/// apk itself replaces the world file), mode 0644 whatever the umask.
fn write_file(path: &str, bytes: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let new = format!("{path}.new");
    let written = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o644).open(&new)?;
        f.write_all(bytes)?;
        f.set_permissions(std::fs::Permissions::from_mode(0o644))?;
        f.sync_all()?;
        std::fs::rename(&new, path)
    })();
    written.map_err(|e: std::io::Error| {
        let _ = std::fs::remove_file(&new);
        format!("cannot write {path}: {e}")
    })
}

/// After a change that could not be recorded: the lock file is again what it was before
/// (or absent, if there was none). The index of the repository needs nothing: `commit`
/// changes it only together with the branch, never when the change is not recorded. What
/// could not be put back is returned, one line each, with the path.
fn unrecord(b: &Before) -> Vec<String> {
    let put_back = match &b.lock {
        Some((bytes, _)) if std::fs::read(LOCK_FILE).ok().as_ref() != Some(bytes) => write_file(LOCK_FILE, bytes),
        Some(_) => Ok(()),
        None => match std::fs::remove_file(LOCK_FILE) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("cannot remove {LOCK_FILE}: {e}")),
            _ => Ok(()),
        },
    };
    put_back.err().map(|e| format!("{LOCK_FILE} is not what it was ({e})")).into_iter().collect()
}

/// Why a change could not be recorded, and what the attempt left behind that could not be
/// taken back (nothing, almost always).
struct NotRecorded {
    why: String,
    left: Vec<String>,
}

impl From<String> for NotRecorded {
    fn from(why: String) -> NotRecorded {
        NotRecorded { why, left: Vec::new() }
    }
}

/// What `/etc` looked like before an operation, to tell its changes from older ones.
struct Before {
    repo: bool,
    dirty: BTreeSet<Vec<u8>>,
    world: String,
    /// The world file of the last commit (empty without a repository).
    head: String,
    /// The lock file as it was on disk, to put back when a change cannot be recorded, and
    /// what it says; `None` when there was none (and always without a repository).
    lock: Option<(Vec<u8>, WorldLock)>,
}

/// Taken before anything is changed. Refuses when somebody has staged changes in the `/etc`
/// repository without committing them: they would end up in a commit named after a package.
/// Refuses as well when the lock file is there and cannot be read as one: what it says is
/// never guessed, and it is never taken for an empty one. And refuses when the repository's
/// index lock is there and stays: the change could not be recorded (`publish`), and a lock
/// that a stopped program left behind is better named before a package is touched.
///
/// Refuses as well while a rollback is not finished (`rollback::unfinished`), and while
/// something of an update that was cut off is not recorded (`update::unfinished`): what comes
/// next would take it for its own, or leave it out. `who` is waiting, if an apk of that
/// update is still at work.
fn before(who: &str, io: &mut Io) -> Result<Before, String> {
    if has_repo() {
        rollback::unfinished().and_then(|()| update::unfinished(who, io)).map_err(|e| format!("ao: {e}; nothing was changed"))?;
    }
    look()
}

/// `before`, without the questions whether a rollback or an update is under way.
fn look() -> Result<Before, String> {
    let world = read_world().map_err(|e| format!("ao: {e}; nothing was changed"))?;
    if !has_repo() {
        return Ok(Before { repo: false, dirty: BTreeSet::new(), world, head: String::new(), lock: None });
    }
    let staged = git().args(["diff", "--cached", "--quiet"]).status().map_err(|e| format!("ao: cannot run git: {e}"))?;
    match staged.code() {
        Some(0) => {}
        Some(1) => {
            let secret = crate::diff::staged_secrets(&status_entries().unwrap_or_default());
            if !secret.is_empty() {
                return Err(format!(
                    "ao: {ETC} has staged changes that are not committed, and what is secret among them must not be ({}): unstage it: doas git -C {ETC} restore --staged . ; nothing was changed",
                    path_list(&secret)
                ));
            }
            return Err(format!("ao: {ETC} has staged changes that are not committed. To see them: doas git -C {ETC} status. To unstage them: doas git -C {ETC} restore --staged . To record them: doas git -C {ETC} commit. Nothing was changed"));
        }
        _ => return Err(format!("ao: {ETC} is not a usable git repository (git -C {ETC} status); nothing was changed")),
    }
    if let Some(held) = git_lock_in_the_way() {
        return Err(format!("ao: {held}; nothing was changed"));
    }
    let dirty = dirty_paths().map_err(|e| format!("ao: {e}; nothing was changed"))?;
    let head = head_world().map_err(|e| format!("ao: cannot read the package record of {ETC} ({e}); nothing was changed"))?;
    let lock = read_lock().map_err(|e| format!("ao: {e}; nothing was changed"))?;
    Ok(Before { repo: true, dirty, world, head, lock })
}

/// `before`, for an operation that ends in a commit. Refuses as well when the last commit
/// holds a file no commit may hold (`diff::never_commit`): the new one would hold it too
/// (`build_commit`, which would refuse it when the packages are changed already). What
/// makes no commit (`ao try`, its cleanup, `rang diff`) goes on.
fn before_commit(who: &str, io: &mut Io) -> Result<Before, String> {
    before(who, io)?;
    look_commit()
}

/// `before_commit`, without the questions whether a rollback or an update is under way: for
/// those two, and for who only looks.
fn look_commit() -> Result<Before, String> {
    let b = look()?;
    if b.repo {
        let committed = head_paths().map_err(|e| format!("ao: cannot read the last commit of {ETC} ({e}); nothing was changed"))?;
        let secret = crate::diff::never_commit(&committed);
        if !secret.is_empty() {
            return Err(format!("ao: {}; nothing was changed", crate::diff::no_commit_on_top(&secret)));
        }
    }
    Ok(b)
}

/// The paths the operation made dirty: dirty now, clean before. The world file and the lock
/// file are left out; they are committed by content (world_for_add, world_for_rm, lock_text).
/// An edit somebody else makes in `/etc` while apk runs is among these paths: an operation
/// takes its own only (`transaction_paths`). A file that no commit may hold
/// (`diff::never_commit`: account passwords, keys, the machine id) is never among them,
/// whether the repository tracks it or not; `rang diff` names one that is not ignored.
fn changed_since(b: &Before) -> Result<BTreeSet<Vec<u8>>, String> {
    let mut now = dirty_paths()?;
    let secret = crate::diff::never_commit(&now);
    now.retain(|p| !b.dirty.contains(p) && !secret.contains(p) && p.as_slice() != WORLD_REL.as_bytes() && p.as_slice() != LOCK_REL.as_bytes());
    Ok(now)
}

/// What a path of `/etc` held when it was read for a commit. A path is read once: these
/// bytes are what is judged (`etcown`) and what is committed (`build_commit`), whatever
/// the file holds a moment later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// A file: whether its owner may execute it (all git keeps of its mode), its content.
    File { exec: bool, bytes: Vec<u8> },
    /// A symbolic link: its target.
    Link(Vec<u8>),
    /// Nothing, or a directory: git tracks what stands in one, path by path.
    Gone,
}

/// Reads the path `file` once, without following a link. The file that is read is the
/// file that was looked at: one that was put in its place between the two is an error,
/// as is anything git does not track (a device, a socket, a pipe).
pub fn hold(file: &Path) -> Result<Held, String> {
    use std::io::{ErrorKind, Read};
    use std::os::unix::ffi::OsStrExt;
    let name = || printable(&file.to_string_lossy());
    let seen = match std::fs::symlink_metadata(file) {
        Ok(seen) => seen,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Ok(Held::Gone),
        Err(e) => return Err(format!("cannot look at {}: {e}", name())),
    };
    let kind = seen.file_type();
    if kind.is_symlink() {
        return std::fs::read_link(file).map(|target| Held::Link(target.as_os_str().as_bytes().to_vec())).map_err(|e| format!("cannot read the link {}: {e}", name()));
    }
    if kind.is_dir() {
        return Ok(Held::Gone);
    }
    if !kind.is_file() {
        return Err(format!("{} is neither a file nor a symbolic link", name()));
    }
    let mut opened = std::fs::File::open(file).map_err(|e| format!("cannot read {}: {e}", name()))?;
    let meta = opened.metadata().map_err(|e| format!("cannot read {}: {e}", name()))?;
    if !meta.is_file() || (meta.dev(), meta.ino()) != (seen.dev(), seen.ino()) {
        return Err(format!("{} was replaced while it was read", name()));
    }
    let mut bytes = Vec::new();
    opened.read_to_end(&mut bytes).map_err(|e| format!("cannot read {}: {e}", name()))?;
    Ok(Held::File { exec: meta.mode() & 0o100 != 0, bytes })
}

/// The file a path of the `/etc` repository names.
fn etc_file(path: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    Path::new(ETC).join(std::ffi::OsStr::from_bytes(path))
}

/// Reads each of `paths` once (`hold`), for a commit of all of them.
fn hold_paths(paths: &BTreeSet<Vec<u8>>) -> Result<BTreeMap<Vec<u8>, Held>, String> {
    paths.iter().map(|path| hold(&etc_file(path)).map(|held| (path.clone(), held))).collect()
}

/// One record of the input of `git update-index -z --index-info`: the path gets the
/// object `oid` with the mode `mode`; the mode 0 (with an object id of zeros) takes the
/// path out of the index.
pub fn index_record(mode: &str, oid: &str, path: &[u8]) -> Vec<u8> {
    let mut record = format!("{mode} {oid}\t").into_bytes();
    record.extend_from_slice(path);
    record.push(0);
    record
}

/// apk's store of package scripts: each script (of install, upgrade and removal, and the
/// trigger) by its entry name, which begins with the package's name and version. Empty
/// when the store cannot be read: then no script accounts for anything, and what a script
/// wrote is left uncommitted and named.
fn script_store() -> Vec<(String, String)> {
    let stores = worldlock::DB_PATHS.iter().map(|path| Path::new(path).with_file_name("scripts.tar.gz"));
    stores.into_iter().find(|store| store.is_file()).map(|store| scripts_in(&store)).unwrap_or_default()
}

/// The scripts in the store `store`, or in a copy of it.
fn scripts_in(store: &Path) -> Vec<(String, String)> {
    let unpacked = Command::new("gzip").env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").arg("-dc").arg(store).stdin(Stdio::null()).stderr(Stdio::null()).output();
    match unpacked {
        Ok(o) if o.status.success() => worldlock::tar_entries(&o.stdout).into_iter().map(|(name, text)| (name, String::from_utf8_lossy(&text).into_owned())).collect(),
        _ => Vec::new(),
    }
}

/// The paths git names in a NUL-separated list.
fn nul_paths(list: &[u8]) -> BTreeSet<Vec<u8>> {
    list.split(|c| *c == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect()
}

/// What an apply holds on to before apk runs, for `transaction_paths`: apk's database and
/// its package scripts (a removed package is in neither afterwards), and the three files
/// package scripts edit, as the last commit has them. A path the transaction is asked
/// about was clean then, so that is what it held; nothing of it is ever printed.
#[derive(Default)]
struct Taken {
    db: String,
    pkgs: Vec<Pkg>,
    scripts: Vec<(String, String)>,
    texts: etcown::Texts,
}

/// `shells`, `passwd` and `group` as the last commit of `/etc` has them.
fn head_texts() -> Result<etcown::Texts, String> {
    let mut texts = etcown::Texts::new();
    for file in etcown::Accounts::ALL.iter().map(|kind| kind.file()).chain([etcown::SHELLS]) {
        if !git_out(&["ls-tree", "-z", "HEAD", "--", file])?.is_empty() {
            texts.insert(file.to_string(), git_out(&["show", &format!("HEAD:{file}")])?);
        }
    }
    Ok(texts)
}

/// The symbolic links of the last commit of `/etc`, each with its target: what a link was
/// that a removal script has deleted since.
fn head_links() -> Result<BTreeMap<String, String>, String> {
    let tree = git_out(&["ls-tree", "-r", "-z", "HEAD"])?;
    let mut links: Vec<(String, String)> = Vec::new();
    for entry in tree.split(|c| *c == 0) {
        // <mode> <type> <object>\t<path>
        let Some(tab) = entry.iter().position(|c| *c == b'\t') else { continue };
        let (Ok(meta), Ok(path)) = (std::str::from_utf8(&entry[..tab]), std::str::from_utf8(&entry[tab + 1..])) else { continue };
        let mut fields = meta.split(' ');
        if let (Some("120000"), Some(_), Some(object)) = (fields.next(), fields.next(), fields.next()) {
            links.push((object.to_string(), path.to_string()));
        }
    }
    if links.is_empty() {
        return Ok(BTreeMap::new());
    }
    let asked: String = links.iter().map(|(object, _)| format!("{object}\n")).collect();
    let blobs = git_io(&["cat-file", "--batch"], asked.as_bytes())?;
    // For each object asked for, in order: "<object> blob <size>\n", the content, "\n".
    let mut targets = BTreeMap::new();
    let mut at = 0;
    for (_, path) in links {
        let bad = || format!("git cat-file: unexpected answer for the link {}", printable(&path));
        let header = blobs.get(at..).and_then(|rest| rest.split(|c| *c == b'\n').next()).ok_or_else(bad)?;
        let size: usize = std::str::from_utf8(header).ok().and_then(|h| h.rsplit(' ').next()).and_then(|n| n.parse().ok()).ok_or_else(bad)?;
        let start = at + header.len() + 1;
        let target = start.checked_add(size).and_then(|end| blobs.get(start..end)).ok_or_else(bad)?;
        targets.insert(path, String::from_utf8_lossy(target).into_owned());
        at = start + size + 1;
    }
    Ok(targets)
}

/// Sorts the paths of `/etc` that changed while the transaction of an apply ran (clean
/// when the request looked, `b`; dirty now) into the transaction's own, the conflicts and
/// the ones nothing establishes as anybody's (`etcown`). The transaction began with what
/// `taken` holds; what apk's database and the package scripts say now is read here.
///
/// Each of those paths is read here, once (`hold`). What is judged is what was read, and
/// what was read of the transaction's own paths is returned with them: that, and not the
/// file as it is by then, is what the commit gets. A path that cannot be read is nobody's.
fn transaction_paths(b: &Before, taken: &Taken, serviced: &BTreeSet<Vec<u8>>) -> Result<(etcown::Sorted, BTreeMap<Vec<u8>, Held>), String> {
    let changed = changed_since(b)?;
    if changed.is_empty() {
        return Ok((etcown::Sorted::default(), BTreeMap::new()));
    }
    let now_db = installed_db()?;
    let now = pkgs_of(&now_db)?;
    let (added, removed, replaced) = worldlock::delta(&taken.pkgs, &now);
    let gone: BTreeSet<&str> = removed.iter().chain(&replaced).map(String::as_str).collect();
    let come: BTreeSet<&str> = added.iter().chain(&replaced).map(String::as_str).collect();
    let now_scripts = script_store();
    let mut ev = etcown::Evidence::default();
    for (names, pkgs, db, scripts) in [(&gone, &taken.pkgs, taken.db.as_str(), &taken.scripts), (&come, &now, now_db.as_str(), &now_scripts)] {
        add_evidence(&mut ev, names, pkgs, db, scripts);
    }
    sort_changes(&changed, &ev, &taken.texts, serviced)
}

/// Adds to `ev` what one side of a transaction, before or after it, says of its packages
/// `names`: `pkgs` and `db` are apk's database then, `scripts` its package scripts.
fn add_evidence(ev: &mut etcown::Evidence, names: &BTreeSet<&str>, pkgs: &[Pkg], db: &str, scripts: &[(String, String)]) {
    // The packages by the `name-version` their scripts are stored under.
    let versions: BTreeMap<String, &str> = pkgs.iter().filter(|p| names.contains(p.name.as_str())).map(|p| (format!("{}-{}", p.name, p.version), p.name.as_str())).collect();
    let mut scripted: BTreeSet<&str> = BTreeSet::new();
    for (entry, text) in scripts {
        if let Some(name) = worldlock::script_package(entry).and_then(|package| versions.get(package)) {
            scripted.insert(name);
            ev.words.extend(etcown::words(text).map(str::to_string));
            ev.named.extend(etcown::script_paths(text).map(str::to_string));
        }
    }
    ev.packages.extend(names.iter().map(|n| n.to_string()));
    ev.files.extend(worldlock::owned_paths(db, names));
    ev.dirs.extend(worldlock::etc_owned(db, &scripted).dirs);
}

/// The second half of `transaction_paths`: reads the paths `changed` and sorts them by the
/// evidence `ev`. `before`: the files package scripts edit, as the last commit has them.
fn sort_changes(changed: &BTreeSet<Vec<u8>>, ev: &etcown::Evidence, before: &etcown::Texts, serviced: &BTreeSet<Vec<u8>>) -> Result<(etcown::Sorted, BTreeMap<Vec<u8>, Held>), String> {
    // Not `git diff`: it writes a refreshed index, with git's lock on it, whatever
    // GIT_OPTIONAL_LOCKS says. Stopped in it, this would leave a lock that is not marked ours.
    let entries = status_entries()?;
    let differs = |letter: fn(&StatusEntry) -> u8| entries.iter().filter(|e| !matches!(letter(e), b' ' | b'?')).map(|e| e.path.clone()).collect::<BTreeSet<_>>();
    let (staged, unstaged) = (differs(|e| e.index), differs(|e| e.tree));
    let new: BTreeSet<&Vec<u8>> = entries.iter().filter(|e| e.untracked()).map(|e| &e.path).collect();
    let mut held: BTreeMap<Vec<u8>, Held> = changed.iter().filter_map(|path| hold(&etc_file(path)).ok().map(|held| (path.clone(), held))).collect();
    // The files whose content decides, as they were read just now.
    let mut texts = etcown::Texts::new();
    for file in etcown::Accounts::ALL.iter().flat_map(|kind| [kind.file(), kind.backup()]).chain([etcown::SHELLS]) {
        if let Some(Held::File { bytes, .. }) = held.get(file.as_bytes()) {
            texts.insert(file.to_string(), bytes.clone());
        }
    }
    // A link: as it was read just now; one that is gone, or that did not change, as the
    // last commit has it.
    let committed_links = std::cell::OnceCell::new();
    let link = |path: &str| -> Option<String> {
        match held.get(path.as_bytes()) {
            Some(Held::Link(target)) => String::from_utf8(target.clone()).ok(),
            Some(Held::File { .. }) => None,
            Some(Held::Gone) | None => committed_links.get_or_init(|| head_links().unwrap_or_default()).get(path).cloned(),
        }
    };
    let whole = |path: &str| new.contains(&path.as_bytes().to_vec()) || held.get(path.as_bytes()) == Some(&Held::Gone);
    let ours = |path: &str| {
        held.contains_key(path.as_bytes()) && (serviced.contains(path.as_bytes()) || etcown::established(path, ev, before, &texts, &link) || whole(path) && etcown::named_by_script(path, ev))
    };
    let sorted = etcown::sort_out(changed, &staged, &unstaged, &ours, &|path| etcown::may_write(path, ev));
    held.retain(|path, _| sorted.ours.contains(path));
    Ok((sorted, held))
}

/// A path of the commit that differs from it now was changed after it was read: the commit
/// holds what was read, the later change is nobody's that is known. (A path somebody staged
/// meanwhile is named for that, by `say_staged`.)
fn changed_later(sorted: &mut etcown::Sorted, recorded: Option<&Recorded>) {
    if let Ok(dirty) = dirty_paths() {
        let staged = recorded.map_or(&[][..], |r| &r.staged);
        sorted.left.extend(dirty.into_iter().filter(|path| sorted.ours.contains(path) && !staged.contains(path)));
        sorted.left.sort();
    }
}

/// After an operation (`who`): one line for the conflicts, and one for whatever else changed in `/etc`
/// while it ran and is not established as its own. Neither is committed; all of it is as
/// it was made. Paths only: never a line of a file.
fn say_left(who: &str, sorted: &etcown::Sorted, io: &mut Io) {
    if !sorted.conflicts.is_empty() {
        io.say(&format!(
            "{who}: conflict: somebody staged changes to {} while this ran, and a package script may have changed the same file after that; not committed, the staged changes are as they were (git -C {ETC} status)",
            path_list(&sorted.conflicts)
        ));
    }
    if !sorted.left.is_empty() {
        io.say(&format!(
            "{who}: left uncommitted, cannot tell whose change: {}: changed in {ETC} while this ran, and neither apk's database nor a package script accounts for the change; nothing of it was touched. As root, commit it or take it back (git -C {ETC} status): rang apply refuses until then",
            path_list(&sorted.left)
        ));
    }
}

/// A name for a file that a program we start writes: `<stem>.<process>.<random>`, never used
/// again. Such a program can outlive this one when this one is killed, and would write, late,
/// over the file of the next operation if that had the same name. Like this it writes a file
/// nobody reads, which goes some time later (`sweep`).
fn one_time(stem: &str) -> Result<String, String> {
    use std::io::Read;
    let mut random = [0u8; 8];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut random)).map_err(|e| format!("cannot read /dev/urandom: {e}"))?;
    Ok(format!("{stem}.{}.{:016x}", std::process::id(), u64::from_ne_bytes(random)))
}

/// Removes what stopped operations left under such names, git's locks on them too. The lock
/// of the package operations is held: none of them is in use.
fn sweep(dir: &Path, stem: &str) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if name.to_str().and_then(|n| n.strip_prefix(stem)).is_some_and(|rest| rest.is_empty() || rest.starts_with('.')) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Where the index files are that commits are built in (`COMMIT_INDEX`): this program's own,
/// under its lock, never the repository's.
fn run_dir() -> PathBuf {
    Path::new("/run").join(product_id())
}
const COMMIT_INDEX: &str = "ao.index";

/// Builds, without touching the repository's index or its branch, the commit that is the
/// last one plus the paths of `held` as they were read and `world` and `lock` as given.
/// Nothing is read from `/etc` here: every content is handed to git on its standard input
/// and entered in the index by the name of the object git made of it, so that the commit
/// holds exactly what was read, and judged, before. The last commit is read once, first:
/// its tree is what the index starts from, what "nothing changes" is compared with, and it
/// is the parent. `Ok(None)` when nothing changes; else that last commit and the new one.
///
/// Every commit this program makes is made here, so this is where the rule of X22 holds
/// whatever the caller has checked: when the tree would have a path no commit may hold
/// (`diff::never_commit`), out of `held` or out of the last commit, it is an error, and
/// nothing is written, not even the object of a file.
fn build_commit(index: &Path, held: &BTreeMap<Vec<u8>, Held>, world: &str, lock: &str, message: &str) -> Result<Option<(String, String)>, String> {
    let run = |args: &[&str], input: &[u8]| git_index_io(Some(index), args, input).map(|o| String::from_utf8_lossy(&o).trim().to_string());
    let store = |content: &[u8]| run(&["hash-object", "-w", "--stdin"], content);
    let old = run(&["rev-parse", "--verify", "HEAD^{commit}"], b"")?;
    let mut paths = nul_paths(&git_out(&["ls-tree", "-r", "-z", "--name-only", &old])?);
    paths.retain(|path| held.get(path) != Some(&Held::Gone));
    paths.extend(held.iter().filter(|(_, held)| **held != Held::Gone).map(|(path, _)| path.clone()));
    let secret = crate::diff::never_commit(&paths);
    if !secret.is_empty() {
        return Err(format!("the commit would hold what no commit may hold ({}; rang diff says more)", path_list(&secret)));
    }
    run(&["read-tree", &old], b"")?;
    // What is gone first, so that a file may stand where a directory was and the reverse.
    let mut records: Vec<u8> = Vec::new();
    for (path, _) in held.iter().filter(|(_, held)| **held == Held::Gone) {
        records.extend(index_record("0", &"0".repeat(old.len()), path));
    }
    for (path, held) in held {
        match held {
            Held::File { exec, bytes } => records.extend(index_record(if *exec { "100755" } else { "100644" }, &store(bytes)?, path)),
            Held::Link(target) => records.extend(index_record("120000", &store(target)?, path)),
            Held::Gone => {}
        }
    }
    for (rel, content) in [(WORLD_REL, world), (LOCK_REL, lock)] {
        records.extend(index_record("100644", &store(content.as_bytes())?, rel.as_bytes()));
    }
    run(&["update-index", "--add", "--replace", "-z", "--index-info"], &records)?;
    let tree = run(&["write-tree"], b"")?;
    if tree == run(&["rev-parse", "--verify", &format!("{old}^{{tree}}")], b"")? {
        return Ok(None);
    }
    let new = run(&["commit-tree", &tree, "-p", &old, "-m", message], b"")?;
    Ok(Some((old, new)))
}

/// Why nothing is recorded when the last commit of `/etc` is no longer `old`: somebody
/// else committed while the operation ran, and its commit is not put on top of theirs
/// (it was built on the one before, and would undo theirs).
fn moved_on(old: &str) -> Option<String> {
    let head = git_out(&["rev-parse", "--verify", "HEAD^{commit}"]).map(|o| String::from_utf8_lossy(&o).trim().to_string());
    match head {
        Ok(head) if head == old => None,
        Ok(head) => Some(format!(
            "somebody else committed to {ETC} while this ran (its last commit was {}, it is {} now), and this change is not put on top of theirs",
            &old[..old.len().min(7)],
            &head[..head.len().min(7)]
        )),
        Err(e) => Some(format!("the last commit of {ETC} cannot be read any more ({e})")),
    }
}

/// A change that was recorded: the commit, and the paths of it that somebody staged while
/// it was made (`publish`), which are left staged.
struct Recorded {
    sha: String,
    staged: Vec<Vec<u8>>,
}

/// Commits the paths of `held` as they were read (`hold`) and `world` and `lock` as given,
/// and nothing else: the world file and the lock file always go into the same commit. The
/// lock file on disk is written first, so that it is what the commit holds. `Ok(None)` when
/// all that changes nothing against the last commit. A file that is changed after it was
/// read keeps that change: the commit does not hold it, and afterwards the path differs
/// from the commit like any uncommitted edit.
///
/// The commit is built in an index of this program's own (`build_commit`), without a look
/// at the repository's. Then the branch and the repository's index move to it together,
/// with the repository's index lock held, so that no git command can stage in between
/// (`publish`): the branch moves only if its last commit is still the one the new commit
/// was built on, and the index takes the commit's paths as the commit has them, except a
/// path somebody staged meanwhile, whose entry stays theirs and which is returned. If
/// somebody else committed meanwhile, nothing is recorded: their commit and the files in
/// it are left alone, and the index was never touched.
fn commit(held: &BTreeMap<Vec<u8>, Held>, world: &str, lock: &str, message: &str) -> Result<Option<Recorded>, NotRecorded> {
    commit_announced(held, world, lock, message, &mut |_| Ok(()))
}

/// `commit`, which hands the id of the new commit to `announce` before the branch moves to
/// it. When that fails nothing is recorded.
fn commit_announced(held: &BTreeMap<Vec<u8>, Held>, world: &str, lock: &str, message: &str, announce: &mut dyn FnMut(&str) -> Result<(), String>) -> Result<Option<Recorded>, NotRecorded> {
    if std::fs::read(LOCK_FILE).ok().as_deref() != Some(lock.as_bytes()) {
        write_file(LOCK_FILE, lock.as_bytes())?;
    }
    record(&run_dir().join(one_time(COMMIT_INDEX)?), held, world, lock, message, announce)
}

/// The part of `commit` that is git's: builds the commit in the index file `index`, then
/// moves the branch and the repository's index to it (`publish`).
fn record(index: &Path, held: &BTreeMap<Vec<u8>, Held>, world: &str, lock: &str, message: &str, announce: &mut dyn FnMut(&str) -> Result<(), String>) -> Result<Option<Recorded>, NotRecorded> {
    let built = build_commit(index, held, world, lock, message);
    let _ = std::fs::remove_file(index);
    let Some((old, new)) = built? else { return Ok(None) };
    announce(&new)?;
    let mut paths: BTreeSet<Vec<u8>> = held.keys().cloned().collect();
    paths.extend([WORLD_REL, LOCK_REL].map(|rel| rel.as_bytes().to_vec()));
    let staged = publish(&old, &new, &paths, message)?;
    let sha = git_out(&["rev-parse", "--short", &new]).map(|o| String::from_utf8_lossy(&o).trim().to_string()).unwrap_or(new);
    Ok(Some(Recorded { sha, staged }))
}

/// How often the repository's index lock is tried, and how long apart, before the change
/// is given up as not recorded: one second in all. A git command holds that lock for the
/// moment it writes the index.
const INDEX_LOCK_TRIES: u32 = 20;
const INDEX_LOCK_PAUSE: Duration = Duration::from_millis(50);

/// The git directory of the repository (`/etc/.git`), as git names it.
fn git_dir() -> Result<PathBuf, String> {
    let out = git_out(&["rev-parse", "--absolute-git-dir"])?;
    let dir = String::from_utf8_lossy(&out).trim_end_matches('\n').to_string();
    if dir.is_empty() {
        return Err(format!("git does not say where the repository of {ETC} is"));
    }
    Ok(PathBuf::from(dir))
}

/// What to say when the repository's index lock is somebody else's and stays.
fn git_lock_held(lock: &Path) -> String {
    format!(
        "{0} exists: another git command is using the repository of {ETC}, or one was stopped and left its lock behind (when no git command runs there any more, as root: rm {0})",
        lock.display()
    )
}

/// Waits a moment for the repository's index lock to go away; what to say if it stays.
/// Asked before anything is changed: a lock a stopped program left behind (git, or this
/// one) is named then, with the way out, and no package is touched.
fn git_lock_in_the_way() -> Option<String> {
    let git_dir = git_dir().ok()?;
    let locks: Vec<PathBuf> = std::iter::once(git_dir.join("index.lock")).chain(branch::lock_paths(&git_dir)).collect();
    let held = || locks.iter().find(|l| std::fs::symlink_metadata(l).is_ok());
    for _ in 0..INDEX_LOCK_TRIES {
        held()?;
        std::thread::sleep(INDEX_LOCK_PAUSE);
    }
    held().map(|l| git_lock_held(l))
}

/// The repository's index lock, held: `<git dir>/index.lock`, created the way git creates
/// it, exclusively. While the file is there every git command that writes the index stops
/// with git's own message about it, so nobody stages or commits meanwhile; commands that
/// only read (`git status`, `git diff`) go on. The lock ends in one of two ways: the file
/// becomes the index (`becomes`), or it is removed when this value is dropped, on every
/// other way out. A process that is killed leaves it; that it is this program's can be told
/// then, because it is a link to `index.ao` next to it (module `settle`).
struct IndexLock {
    git_dir: PathBuf,
    path: PathBuf,
    /// `index.ao`, open.
    file: std::fs::File,
}

impl IndexLock {
    fn take(git_dir: &Path) -> Result<IndexLock, String> {
        let (path, own) = (git_dir.join("index.lock"), settle::own(git_dir));
        let failed = |e: std::io::Error| format!("cannot create {}: {e}", own.display());
        let file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&own).map_err(failed)?;
        let held = IndexLock { git_dir: git_dir.to_path_buf(), path: path.clone(), file };
        for attempt in 0..INDEX_LOCK_TRIES {
            match std::fs::hard_link(&own, &path) {
                Ok(()) => return Ok(held),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if attempt + 1 < INDEX_LOCK_TRIES {
                        std::thread::sleep(INDEX_LOCK_PAUSE);
                    }
                }
                Err(e) => return Err(format!("cannot create {}: {e}", path.display())),
            }
        }
        Err(git_lock_held(&path))
    }

    /// Writes the index that is to be into the lock file, as git does before it renames,
    /// and then the note of the move of `head` from `old` to `new`. Both are on the disk when
    /// this returns: the branch, which moves next, may be so at any time.
    fn fill(&mut self, bytes: &[u8], like: Option<std::fs::Permissions>, head: &str, old: &str, new: &str) -> Result<(), String> {
        let file = &mut self.file;
        let wrote = file.write_all(bytes).and_then(|()| like.map_or(Ok(()), |mode| file.set_permissions(mode))).and_then(|()| file.sync_all());
        wrote.map_err(|e| format!("cannot write {}: {e}", self.path.display()))?;
        let note = settle::note(&self.git_dir);
        write_atomic(&note, settle::encode(head, old, new).as_bytes(), 0o600, None)?;
        std::fs::File::open(&self.git_dir).and_then(|d| d.sync_all()).map_err(|e| format!("cannot write {}: {e}", note.display()))
    }

    /// The lock file becomes the index: one rename, which is the index's update and the
    /// lock's release at once. Moving the branch takes a while, and somebody may have removed
    /// our lock meanwhile: what is there then is another's, and stays. When this fails the
    /// index is as it was.
    fn becomes(&self, index: &Path) -> Result<(), String> {
        if !branch::one_file(&self.path, &settle::own(&self.git_dir)) {
            return Err(format!("the lock on git's index, {}, was removed by somebody while this ran", self.path.display()));
        }
        std::fs::rename(&self.path, index).map_err(|e| format!("cannot rename {} to {}: {e}", self.path.display(), index.display()))?;
        // On the disk before the note goes, whatever order the file system keeps.
        let _ = std::fs::File::open(&self.git_dir).and_then(|d| d.sync_all());
        Ok(())
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        let _ = settle::clear(&self.git_dir);
    }
}

/// The copy of the index that `publish` prepares, removed when this value is dropped (and
/// with it the lock file git makes next to it while it writes it).
struct Pending(PathBuf);

/// What such a copy is called (`one_time`).
const PENDING: &str = "index.pending";

impl Pending {
    fn new(git_dir: &Path) -> Result<Pending, String> {
        one_time(PENDING).map(|name| Pending(git_dir.join(name)))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let mut lock = self.0.clone().into_os_string();
        lock.push(".lock");
        let _ = std::fs::remove_file(lock);
    }
}

/// The mode and the object of an entry, of a tree or of an index.
type Entry = (String, String);

/// The files of a commit, from `git ls-tree -r -z`: path to mode and object.
pub fn tree_entries(listing: &[u8]) -> BTreeMap<Vec<u8>, Entry> {
    let mut entries = BTreeMap::new();
    for record in listing.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let Some(tab) = record.iter().position(|&b| b == b'\t') else { continue };
        let head = String::from_utf8_lossy(&record[..tab]);
        let mut words = head.split(' ');
        if let (Some(mode), Some(_kind), Some(oid)) = (words.next(), words.next(), words.next()) {
            entries.insert(record[tab + 1..].to_vec(), (mode.to_string(), oid.to_string()));
        }
    }
    entries
}

/// The entries of an index, from `git ls-files -s -z`: path to mode and object. A path
/// with an unfinished merge has no entry that could equal a tree's: it is listed with the
/// mode `unmerged`.
pub fn index_entries(listing: &[u8]) -> BTreeMap<Vec<u8>, Entry> {
    let mut entries = BTreeMap::new();
    for record in listing.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let Some(tab) = record.iter().position(|&b| b == b'\t') else { continue };
        let head = String::from_utf8_lossy(&record[..tab]);
        let mut words = head.split(' ');
        if let (Some(mode), Some(oid), Some(stage)) = (words.next(), words.next(), words.next()) {
            let entry = if stage == "0" { (mode.to_string(), oid.to_string()) } else { ("unmerged".to_string(), String::new()) };
            entries.insert(record[tab + 1..].to_vec(), entry);
        }
    }
    entries
}

/// The path of `have` that stands where `add` is to go as a file: a file where `add` needs
/// a directory, or a file below `add`. git would drop such an entry from the index to make
/// room; `publish` stops instead.
pub fn in_the_way<'a>(have: &'a BTreeSet<Vec<u8>>, add: &[u8]) -> Option<&'a [u8]> {
    let above = add.iter().enumerate().filter(|(_, &b)| b == b'/').find_map(|(i, _)| have.get(&add[..i]));
    let mut below = add.to_vec();
    below.push(b'/');
    above.or_else(|| have.range(below.clone()..).next().filter(|path| path.starts_with(&below))).map(|path| path.as_slice())
}

/// What `publish` does to the index entry of one path of the commit.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// The entry is what the commit has already.
    Keep,
    /// The entry is still the last commit's: it becomes the new commit's (`None`: removed).
    Set(Option<Entry>),
    /// Somebody staged the path meanwhile: the entry stays as they made it.
    Staged,
}

/// `Step` for a path whose entry is `is` in the index, `was` in the last commit and
/// `will` be in the new one.
pub fn step(is: Option<&Entry>, was: Option<&Entry>, will: Option<&Entry>) -> Step {
    if is == will {
        Step::Keep
    } else if is == was {
        Step::Set(will.cloned())
    } else {
        Step::Staged
    }
}

/// Moves the branch from the commit `old` to the commit `new`, which was built on it and
/// differs from it in `paths` at most, and the repository's index with it. The paths that
/// somebody staged since the last commit are returned: their index entries are left
/// exactly as they are. The files of `/etc` are neither read nor written.
///
/// All of it happens with the repository's index lock held (`IndexLock`), in this order:
/// 1. the index is copied, next to itself, with its modification time (git tells by that
///    time which entries it must compare by content);
/// 2. on the copy, each path of `paths` whose entry is still the one `old` has gets the
///    entry `new` has, or loses its entry; an entry that is neither was staged by
///    somebody: it is left alone and the path remembered. If a staged entry stands where
///    the commit has a file or a directory of the same name, nothing is recorded;
/// 3. the prepared copy is written into the lock file, and a note of the branch and the two
///    commits next to it;
/// 4. the branch moves (`branch::move_branch`), but not if the last commit is no longer
///    `old`, or HEAD names another branch than it did in 1. Then the lock file is removed, and the index was never touched;
/// 5. the lock file is renamed over the index.
///
/// Nothing slow happens inside: three git commands on the index copy and the branch, no
/// apk, no network, no file of `/etc`. A process that is killed inside leaves the lock
/// file behind; the next run ends what it had begun before it changes anything (`settle`).
fn publish(old: &str, new: &str, paths: &BTreeSet<Vec<u8>>, message: &str) -> Result<Vec<Vec<u8>>, NotRecorded> {
    let git_dir = git_dir()?;
    let index = git_dir.join("index");
    let was = tree_entries(&git_out(&["ls-tree", "-r", "-z", old])?);
    let will = tree_entries(&git_out(&["ls-tree", "-r", "-z", new])?);

    let mut lock = IndexLock::take(&git_dir)?;
    let head = branch::head_is()?;
    let pending = Pending::new(&git_dir)?;
    let like = match std::fs::metadata(&index) {
        Ok(meta) => {
            std::fs::copy(&index, &pending.0)
                .and_then(|_| std::fs::OpenOptions::new().write(true).open(&pending.0))
                .and_then(|copy| meta.modified().and_then(|at| copy.set_modified(at)))
                .map_err(|e| format!("cannot copy {} to {}: {e}", index.display(), pending.0.display()))?;
            Some(meta.permissions())
        }
        // No index yet: git takes a missing one for an empty one.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("cannot read {}: {e}", index.display()).into()),
    };
    let is = index_entries(&git_index_io(Some(&pending.0), &["ls-files", "-s", "-z"], b"")?);

    let mut staged = Vec::new();
    let (mut removals, mut additions) = (Vec::new(), Vec::new());
    let mut have: BTreeSet<Vec<u8>> = is.keys().cloned().collect();
    let mut added = Vec::new();
    for path in paths {
        match step(is.get(path), was.get(path), will.get(path)) {
            Step::Keep => {}
            Step::Staged => staged.push(path.clone()),
            Step::Set(None) => {
                removals.extend(index_record("0", &"0".repeat(old.len()), path));
                have.remove(path);
            }
            Step::Set(Some((mode, oid))) => {
                additions.extend(index_record(&mode, &oid, path));
                added.push(path);
            }
        }
    }
    for path in added {
        if let Some(theirs) = in_the_way(&have, path) {
            return Err(format!(
                "somebody staged {} in {ETC} while this ran, where the change has {}: one name cannot be a file and a directory; what they staged is as it was",
                path_list(&[theirs.to_vec()]),
                path_list(std::slice::from_ref(path))
            )
            .into());
        }
    }
    // What is gone first, so that a file may stand where a directory was and the reverse.
    let records = [removals, additions].concat();
    if !records.is_empty() {
        git_index_io(Some(&pending.0), &["update-index", "--add", "-z", "--index-info"], &records)?;
        let bytes = std::fs::read(&pending.0).map_err(|e| format!("cannot read {}: {e}", pending.0.display()))?;
        lock.fill(&bytes, like, &head, old, new)?;
    }
    drop(pending);

    // The branch moves only if it still ends at `old`: git checks that itself.
    if let Err(e) = branch::move_branch(&git_dir, &format!("commit: {message}"), &head, new, old) {
        return Err(moved_on(old).unwrap_or(e).into());
    }
    if records.is_empty() {
        return Ok(staged);
    }
    if let Err(why) = lock.becomes(&index) {
        // The branch is ahead of an index that could not follow: the branch goes back.
        let back = branch::move_branch(&git_dir, "reset: the index could not be written", &head, old, new);
        let left = back.err().map(|e| format!("the last commit of {ETC} is the new one, and its index is not ({e}): git -C {ETC} reset brings the index to it")).into_iter().collect();
        return Err(NotRecorded { why, left });
    }
    Ok(staged)
}

/// One line for the paths of a commit that somebody staged while it was made: the commit
/// has them as they were read, and what was staged is still staged. Paths only.
fn say_staged(who: &str, staged: &[Vec<u8>], io: &mut Io) {
    if !staged.is_empty() {
        io.say(&format!(
            "{who}: left uncommitted, staged by somebody while this ran and left staged: {}: the commit holds each as it was read before that; what they staged is still staged, and their file was not touched. As root, commit it or unstage it (git -C {ETC} status): ao and rang apply refuse until then",
            path_list(staged)
        ));
    }
}

/// Runs `apk <args> <names>` as root, its output shown as it comes (on stderr with
/// `--json`): one line per package, no progress bar. `--wait`: another apk may hold the
/// database lock for a moment. What it downloads is kept for `rang rollback`
/// (`cache`): the installer's link `/etc/apk/cache` does that, or else the option. The live
/// medium records nothing, and keeps nothing.
fn apk(io: &Io, args: &[&str], names: &[String]) -> bool {
    apk_status(io, args, names) == Some(0)
}

/// `apk`, with its exit status; `None` when it was stopped by a signal, or did not start.
fn apk_status(io: &Io, args: &[&str], names: &[String]) -> Option<i32> {
    let mut c = Command::new("apk");
    c.args(["--wait", "60"]);
    if has_repo() && !Path::new("/etc/apk/cache").exists() {
        c.arg("--cache-packages");
    }
    c.args(args).args(names).stdin(Stdio::null());
    if io.json {
        c.stdout(Stdio::from(std::io::stderr()));
    }
    c.status().ok()?.code()
}

/// Whether apk has all of `names` in its world file and in its database.
fn is_installed(names: &[String]) -> bool {
    let (world, pkgs) = (read_world().unwrap_or_default(), installed_pkgs().unwrap_or_default());
    names.iter().all(|n| names_in(&world).contains(&n.as_str()) && pkgs.iter().any(|p| p.name == *n))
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
        if let Some(old) = self.repositories.as_ref().filter(|old| keep(Path::new(vendor::REPOSITORIES)).as_ref() != Ok(old)) {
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

/// The names the last commit has and the world file on the disk has not, but for `names`.
fn taken_out_by_hand<'a>(b: &'a Before, names: &[String]) -> Vec<&'a str> {
    let listed = names_in(&b.world);
    names_in(&b.head).into_iter().filter(|n| b.repo && !listed.contains(n) && !names.iter().any(|asked| asked == n)).collect()
}

/// Refuses a request of `names` while the world file lacks a name the last commit has
/// (finding F58). apk would remove that package with this request, whose commit is about
/// `names` and would still list it.
fn world_is_whole(b: &Before, names: &[String]) -> Result<(), String> {
    let out = taken_out_by_hand(b, names);
    if out.is_empty() {
        return Ok(());
    }
    Err(format!(
        "ao: {} is no longer in {WORLD}, and no commit says so: apk would remove it now, and this request would not record that. `rang apply --commit` removes and records it; as root, git -C {ETC} restore {WORLD_REL} takes the edit back; nothing was changed",
        printable(&out.join(" "))
    ))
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

/// The repositories file `old` with the lines of `vendors` in it.
fn with_vendors(old: &[u8], vendors: &[&Vendor]) -> Vec<u8> {
    vendors.iter().filter(|v| !vendor::has_line(old, v.repository)).fold(old.to_vec(), |new, v| vendor::with_line(&new, v.repository))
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
    let new = with_vendors(old, vendors);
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
    let b = before_commit("ao", io)?;
    world_is_whole(&b, names)?;
    begin(Verb::Add, names, b, add, io)
}

/// Writes down what is about to be done (`request`), does it with `does`, and takes the note away.
fn begin(verb: Verb, names: &[String], b: Before, does: fn(&Begun, &mut Io) -> Result<Option<String>, String>, io: &mut Io) -> Result<Option<String>, String> {
    let r = Begun::now(verb, names, b).and_then(|r| r.write().map(|()| r)).map_err(|e| format!("ao: {e}; nothing was changed"))?;
    let done = does(&r, io);
    r.over(io);
    done
}

/// The install of a request that has begun. A late one (`request::finish`) may find it done.
fn add(r: &Begun, io: &mut Io) -> Result<Option<String>, String> {
    let (names, b) = (&r.names[..], &r.b);
    let tried: Vec<String> = try_names().into_iter().filter(|n| names.contains(n)).collect();
    let list = names.join(" ");
    let vendors = vendor::of_packages(names);
    // What this install put on the system, taken back; what could not be taken back.
    let undo = |io: &Io| -> Vec<String> {
        let mut left = Vec::new();
        if !undo_add(io, &b.world, names) {
            left.push(format!("{list} could not be removed again (apk info -e {list})"));
        }
        if let Err(e) = r.undo_services() {
            left.push(format!("the service links of the desktop could not be put back: {e}"));
        }
        left.extend(r.undo_vendors().err());
        left
    };
    if let Err(e) = add_vendors(b, &vendors) {
        return Err(if r.late { after_undo(e, &undo(io)) } else { e });
    }
    // apk writes its world file and its database at the end: what both have is installed.
    let mut installed = r.late && is_installed(names) || apk(io, &["--no-progress", "add"], names);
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
    // F138: when the desktop comes, its services are enabled; an unrelated install leaves
    // what a person set alone (only a dangling link is healed). Put back if this is taken back.
    let (serviced, said) = match r.serve() {
        Ok(done) => done,
        Err(e) => return Err(after_undo(format!("ao: {e}; what this install added was removed again"), &undo(io))),
    };
    for m in said {
        io.say(&format!("ao: {m}"));
    }
    if !b.repo {
        io.say(&format!("ao: installed {list} (not recorded: {ETC} is not a git repository on this system)"));
        return Ok(None);
    }
    let recorded = (|| -> Result<(Option<Recorded>, etcown::Sorted), NotRecorded> {
        let mut paths = BTreeSet::new();
        if !tried.is_empty() {
            // What the try itself changed in /etc was dirty before this operation; it
            // belongs to the package now being kept.
            let now = dirty_paths()?;
            let secret = crate::diff::never_commit(&now);
            for n in &tried {
                paths.extend(try_paths(n).into_iter().filter(|p| now.contains(p) && !secret.contains(p)));
            }
        }
        let after = read_world()?;
        let world = world_for_add(&b.head, &after, names);
        let (mut sorted, mut held) = r.paths(serviced)?;
        held.extend(hold_paths(&paths)?);
        let recorded = commit(&held, &world, &lock_text(&after, &world)?, &format!("add: {list}"))?;
        changed_later(&mut sorted, recorded.as_ref());
        Ok((recorded, sorted))
    })();
    match recorded {
        Ok((recorded, sorted)) => {
            forget(&tried, io);
            try_publish();
            say_left("ao", &sorted, io);
            match &recorded {
                Some(Recorded { sha, staged }) => {
                    io.say(&format!("ao: installed {list}; recorded in {ETC} as {sha} add: {list}"));
                    say_staged("ao", staged, io);
                }
                None => io.say(&format!("ao: {list}: already installed and recorded; nothing to do")),
            }
            Ok(recorded.map(|r| r.sha))
        }
        Err(e) => {
            // D05.1 step 4: the record never lists something that is not installed, and the
            // system never keeps something the record could not take.
            let mut left = e.left;
            left.extend(unrecord(b));
            left.extend(undo(io));
            Err(after_undo(format!("ao: could not record the change in {ETC}: {}; {list} was removed again", e.why), &left))
        }
    }
}

/// `ao rm <names>`: remove, then commit `rm: <names>`. Removing a package that was only
/// being tried changes nothing against the last commit, and so makes none.
fn do_rm(names: &[String], io: &mut Io) -> Result<Option<String>, String> {
    if let Some(p) = first_protected(names) {
        return Err(format!("ao rm: {p} is protected (the system needs it to boot, to log in, to install or to record changes); nothing was changed"));
    }
    desktop_free(names, Path::new("/proc"))?;
    let b = before_commit("ao", io)?;
    let listed = names_in(&b.world);
    if let Some(n) = names.iter().find(|n| !listed.contains(&n.as_str())) {
        return Err(format!("ao rm: {n} is not in {WORLD} (not installed by name); nothing was changed"));
    }
    world_is_whole(&b, names)?;
    begin(Verb::Rm, names, b, rm, io)
}

/// The removal of a request that has begun. A late one (`request::finish`) may find it done.
fn rm(r: &Begun, io: &mut Io) -> Result<Option<String>, String> {
    let (names, b) = (&r.names[..], &r.b);
    let world = if r.late { read_world().map_err(|e| format!("ao: {e}"))? } else { b.world.clone() };
    let there: Vec<String> = names.iter().filter(|n| names_in(&world).contains(&n.as_str())).cloned().collect();
    if !there.is_empty() && !apk(io, &["--no-progress", "del"], &there) {
        return Err(format!("ao: removing {} failed", names.join(" ")));
    }
    let list = names.join(" ");
    forget(names, io);
    try_publish();
    // F138: when the desktop goes, its services are disabled; an unrelated removal leaves
    // what a person set alone (only a dangling link is healed).
    let (serviced, said) = match r.serve() {
        Ok(done) => done,
        Err(e) => {
            let unrecorded = if b.repo { ", and the change is not recorded" } else { "" };
            return Err(format!("ao: {e}; {list} was removed, but the services of the desktop could not be put right{unrecorded}"));
        }
    };
    for m in said {
        io.say(&format!("ao: {m}"));
    }
    if !b.repo {
        io.say(&format!("ao: removed {list} (not recorded: {ETC} is not a git repository on this system)"));
        return Ok(None);
    }
    let recorded = (|| -> Result<Option<Recorded>, NotRecorded> {
        let (mut sorted, held) = r.paths(serviced)?;
        let after = read_world()?;
        let world = world_for_rm(&b.head, &after, names);
        let recorded = commit(&held, &world, &lock_text(&after, &world)?, &format!("rm: {list}"))?;
        changed_later(&mut sorted, recorded.as_ref());
        say_left("ao", &sorted, io);
        Ok(recorded)
    })();
    match recorded {
        Ok(Some(Recorded { sha, staged })) => {
            io.say(&format!("ao: removed {list}; recorded in {ETC} as {sha} rm: {list}"));
            say_staged("ao", &staged, io);
            Ok(Some(sha))
        }
        Ok(None) => {
            io.say(&format!("ao: removed {list} (it was never recorded in {ETC}; nothing to record)"));
            Ok(None)
        }
        Err(e) => {
            // The removal stands; what is taken back is the attempt to record it.
            let mut left = e.left;
            left.extend(unrecord(b));
            let also = if left.is_empty() { String::new() } else { format!("; and {}", left.join("; ")) };
            Err(format!("ao: {list} was removed, but the change could not be recorded in {ETC}: {} (git -C {ETC} status shows it){also}", e.why))
        }
    }
}

// ---------------------------------------------------------------------------
// apply: make the installed packages match the world file (T05.11, X22)
// ---------------------------------------------------------------------------

/// `ao-priv world-lock`: the lock file for the system as it is, on stdout. It reads and
/// writes nothing else, and takes no lock: the installer calls it inside the system it has
/// just built, right before that system's `/etc` becomes a repository.
fn print_lock(io: &mut Io) -> u8 {
    let text = read_world().and_then(|world| {
        let committed = if has_repo() { head_world()? } else { world.clone() };
        lock_text(&world, &committed)
    });
    match text {
        Ok(text) => {
            let _ = write!(io.out, "{text}");
            0
        }
        Err(e) => {
            io.fail(&format!("ao: {e}"));
            1
        }
    }
}

/// What an apply did.
#[derive(Default)]
struct Applied {
    installed: Vec<String>,
    removed: Vec<String>,
    commit: Option<String>,
    /// Paths of `/etc` that changed while it ran and are not in the commit.
    uncommitted: Vec<String>,
}

/// Carries `rang apply` out, as root, and prints the result. The lock is the one of every
/// package operation, held from here to the end.
fn apply_request(a: &ApplyArgs, io: &mut Io) -> u8 {
    let _lock = match lock_settled("rang apply", io) {
        Ok(l) => l,
        Err(msg) => {
            io.fail(&msg);
            return 1;
        }
    };
    let (image, was) = (boot::before(), installed_pkgs().unwrap_or_default());
    let result = do_apply(a.commit, io);
    let not_booted = boot_follows("rang apply", &image, result.is_ok(), true, io);
    match result {
        Ok(done) => {
            cache::keep("rang apply", &was, io);
            if a.json {
                let commit = done.commit.map_or("null".to_string(), |c| format!("\"{c}\""));
                let _ = writeln!(
                    io.out,
                    "{{\"ok\":true,\"verb\":\"apply\",\"installed\":{},\"removed\":{},\"commit\":{commit},\"uncommitted\":{}{}}}",
                    json_names(&done.installed),
                    json_names(&done.removed),
                    json_names(&done.uncommitted),
                    boot_json(not_booted)
                );
            }
            boot_status(not_booted)
        }
        Err(msg) => {
            io.fail(&msg);
            1
        }
    }
}

/// The changes of `/etc` a commit made by hand would take, less the secrets and less what is
/// only being tried. The world file and its lock file are not for it: `rang apply` commits them.
fn by_hand(b: &Before) -> Result<BTreeSet<Vec<u8>>, String> {
    let pending = pending_now(&status_entries()?, &try_records()?, &b.world, &b.head);
    if pending.iter().any(|p| [WORLD_REL.as_bytes(), LOCK_REL.as_bytes()].contains(&p.as_slice())) {
        return Err(format!("{WORLD_REL} or its lock file is changed: `rang apply --commit` makes the packages match and records them"));
    }
    let secret = crate::diff::never_commit(&pending);
    let paths: BTreeSet<Vec<u8>> = pending.into_iter().filter(|p| !secret.contains(p)).collect();
    if paths.is_empty() { Err(format!("nothing in {ETC} differs from its last commit")) } else { Ok(paths) }
}

/// What `etc-commit` would commit now, for the question of `rang priv` (`privd`). It only looks:
/// the lock is not held, and another operation may be at work.
pub(crate) fn to_commit() -> Result<Vec<String>, String> {
    rollback::under_way()?;
    settle::standing()?;
    update::under_way()?;
    request::under_way()?;
    Ok(by_hand(&look_commit()?)?.iter().map(|p| String::from_utf8_lossy(p).into_owned()).collect())
}

/// `ao-priv etc-commit -- <message>` (T06.2): one commit of what was changed in `/etc` by hand,
/// under the lock and by the rules of every other commit.
fn etc_commit(message: &str, io: &mut Io) -> Result<(), String> {
    let _lock = lock_settled("ao", io)?;
    let b = before_commit("etc-commit", io)?;
    let paths = by_hand(&b)?;
    let lock = b.lock.as_ref().map(|(bytes, _)| String::from_utf8_lossy(bytes).into_owned()).ok_or_else(|| format!("there is no {LOCK_FILE}"))?;
    let done = commit(&hold_paths(&paths)?, &b.head, &lock, message).map_err(|e| e.why)?;
    if let Some(Recorded { sha, staged }) = done {
        io.say(&format!("recorded in {ETC} as {sha} {message}"));
        say_staged("rang priv", &staged, io);
    }
    Ok(())
}

/// `n` names, the first ten of them spelled out.
fn count_and_names(names: &[String]) -> String {
    let shown = names.iter().take(10).cloned().collect::<Vec<_>>().join(" ");
    format!("{} ({shown}{})", names.len(), if names.len() > 10 { " ..." } else { "" })
}

/// After an apply that failed: puts the packages back as they were (`was`). apk is given,
/// for that, the world file the system was last resolved from (`base`), and then the world
/// file gets back the bytes the request found, so that `/etc` is as it was. Nothing is run
/// when apk had not changed anything. What could not be put back is returned, one line
/// each: a world file that could not be written (with the path), packages that are not the
/// ones of before. Empty when everything is as it was.
fn undo_apply(io: &Io, b: &Before, base: &str, was: &[Pkg]) -> Vec<String> {
    let mut left = Vec::new();
    let same = || installed_pkgs().is_ok_and(|now| worldlock::same_set(&now, was));
    if !same() {
        match write_file(WORLD, base.as_bytes()) {
            Ok(()) => {
                let _ = apk(io, &["--quiet", "add"], &[]);
            }
            Err(e) => left.push(format!("{e}, so apk was not asked to put the packages back")),
        }
    }
    if std::fs::read(WORLD).ok().as_deref() != Some(b.world.as_bytes()) {
        if let Err(e) = write_file(WORLD, b.world.as_bytes()) {
            left.push(format!("{WORLD} is not what it was ({e})"));
        }
    }
    if !same() {
        left.push("the installed packages are not the ones of before (apk info -v; rang apply again once the cause is gone)".to_string());
    }
    left
}

/// What a transaction of apk did, recorded: the commit (none when nothing differs), its message, the
/// packages installed, removed and replaced, and the paths of `/etc` as they were sorted.
struct Transaction {
    sha: Option<String>,
    staged: Vec<Vec<u8>>,
    message: String,
    delta: (Vec<String>, Vec<String>, Vec<String>),
    sorted: etcown::Sorted,
    /// What was done about the services of the desktop (F138).
    services: Vec<String>,
}

impl Transaction {
    /// The paths of `/etc` that changed while it ran and are not in the commit.
    fn uncommitted(&self) -> Vec<String> {
        self.sorted.conflicts.iter().chain(&self.sorted.left).chain(&self.staged).map(|p| String::from_utf8_lossy(p).into_owned()).collect()
    }
}

/// Records what a transaction of apk did since `b`, `taken` and the packages `was`, in one
/// commit, less what is only being tried (`extras`). `message` is given the world file of
/// the commit and how many packages were installed, removed and replaced.
fn record_transaction(b: &Before, taken: &Taken, was: &[Pkg], extras: &[String], message: &dyn Fn(&str, (usize, usize, usize)) -> String, services: Option<(&DesktopServices, &[String])>) -> Result<Transaction, NotRecorded> {
    // F138: when the desktop comes or goes, its services are enabled or disabled; otherwise
    // only a dangling link is healed. The links changed here are this transaction's, as the
    // package files that apk wrote are.
    let (serviced, said) = match services {
        Some((s, before)) => {
            let after = wanted_desktop_services(&product_id())?;
            let (changed, said) = s.apply(before, &after)?;
            (changed, said)
        }
        None => (BTreeSet::new(), Vec::new()),
    };
    // Only what is established as this transaction's (`etcown`). An edit somebody
    // made meanwhile is not this commit's, least of all one they staged.
    let (mut sorted, held) = transaction_paths(b, taken, &serviced)?;
    let after = read_world()?;
    let world = world_content(world_without(&after, extras), &after);
    let lock = lock_text(&after, &world)?;
    let delta = worldlock::delta(was, &installed_pkgs()?);
    let message = message(&world, (delta.0.len(), delta.1.len(), delta.2.len()));
    let recorded = commit(&held, &world, &lock, &message)?;
    changed_later(&mut sorted, recorded.as_ref());
    let (sha, staged) = recorded.map_or((None, Vec::new()), |r| (Some(r.sha), r.staged));
    Ok(Transaction { sha, staged, message, delta, sorted, services: said })
}

/// The root half of `rang apply`: makes the installed packages match the world file, then
/// commits the world file and the lock file, and with them what the packages apk installed,
/// removed or replaced doing so own or made under `/etc` (`transaction_paths`), nothing else:
/// what somebody edited or staged in `/etc` meanwhile stays as it is, uncommitted, and is
/// named. When the change cannot be made or recorded it is taken back, and whatever could
/// not be put back is said with its path (`after_undo`), never "as it was".
///
/// Nothing to do, found without running anything and without writing anything: nothing
/// stands uncommitted, and the lock file - which names the world file it was resolved from
/// and every package that came of it - names this world file and exactly the packages apk's
/// database lists. A system in that state is as apk left it. (While something is being
/// tried, one `apk del --simulate` tells its packages apart; it changes nothing either.)
///
/// Uncommitted changes in `/etc` are refused, tries apart. With `--commit`, an edit of the
/// world file (and of its lock file, which is rewritten anyway) is committed with the
/// result; any other uncommitted path is still refused, because a commit named after
/// packages must not carry it and leaving it behind is not what `--commit` says.
///
/// apk resolves the world file against the repositories as they are: it keeps what is
/// installed and takes, for a package it has to install, the version on offer now, which
/// the rewritten lock file then records. Going back to the versions an older lock file
/// names is `rang rollback` (module `rollback`).
fn do_apply(commit_pending: bool, io: &mut Io) -> Result<Applied, String> {
    const UNCHANGED: &str = "nothing was changed";
    if !has_repo() {
        return Err(format!("rang apply: {ETC} is not a git repository on this system, so there is no record to apply; {UNCHANGED}"));
    }
    let b = before_commit("rang apply", io).map_err(|e| e.replacen("ao: ", "rang apply: ", 1))?;
    let unchanged = |e: String| format!("rang apply: {e}; {UNCHANGED}");
    let records = try_records().map_err(unchanged)?;
    let extras = tried_extras(&records_of(&records, None), &b.world, &b.head);
    let lines = world_without(&b.world, &extras);
    let lock0 = b.lock.as_ref().map(|(_, lock)| lock);

    let mut asked: Vec<&str> = names_in(&b.head);
    asked.extend(lock0.iter().flat_map(|l| l.world.iter().map(|e| world_name(e))));
    if let Some(p) = dropped_protected(&asked, &lines) {
        return Err(format!(
            "rang apply: {WORLD} no longer lists {p}, which is protected (the system needs it to boot, to log in, to install or to record changes); {UNCHANGED}"
        ));
    }

    let pending = pending_paths(&b.dirty, &recorded_paths(&records), tries_only(&b.world, &b.head, &extras));
    if !pending.is_empty() {
        // What `rang diff` says of such a path, and nothing else: it is not to be committed.
        let secret = crate::diff::never_commit(&pending);
        if !secret.is_empty() {
            return Err(format!(
                "rang apply: {ETC} has uncommitted changes ({}), and what is secret among them must not be committed ({}): as root, name it in {ETC}/.gitignore (rang diff lists it); {UNCHANGED}",
                path_list(&pending),
                path_list(&secret)
            ));
        }
        if !commit_pending {
            return Err(format!(
                "rang apply: {ETC} has uncommitted changes ({}). rang apply --commit records {WORLD_REL} and its lock file, when they are the only ones. {}. Nothing was changed",
                path_list(&pending),
                settle(&pending, &head_paths().map_err(unchanged)?)
            ));
        }
        let others: Vec<Vec<u8>> = pending.iter().filter(|p| p.as_slice() != WORLD_REL.as_bytes() && p.as_slice() != LOCK_REL.as_bytes()).cloned().collect();
        if !others.is_empty() {
            return Err(format!(
                "rang apply --commit: {ETC} has uncommitted changes besides {WORLD_REL} ({}), and records that file and its lock file only. {}. Nothing was changed",
                path_list(&others),
                settle(&others, &head_paths().map_err(unchanged)?)
            ));
        }
    }

    let was_db = installed_db().map_err(unchanged)?;
    let was = pkgs_of(&was_db).map_err(unchanged)?;
    let tried = try_only(&extras).map_err(unchanged)?;
    let current: Vec<Pkg> = was.iter().filter(|p| !tried.contains(&p.name)).cloned().collect();
    let entries = worldlock::world_entries(&b.world, &extras, world_name);
    let id = product_id();
    let services = DesktopServices::snapshot(&id).map_err(unchanged)?;
    let wanted_before = wanted_desktop_services(&id).map_err(unchanged)?;
    let satisfied = lock0.is_some_and(|l| l.records(&entries, &current));
    if satisfied && pending.is_empty() && !services.would_change(&wanted_before, &wanted_before) {
        io.say(&format!("rang apply: nothing to do: the installed packages are the ones {WORLD} and {LOCK_FILE} record"));
        return Ok(Applied::default());
    }

    // The world file the system was last resolved from, with the tries: what apk is given
    // to go back to when this fails half-way.
    let mut base: Vec<&str> = match lock0 {
        Some(l) => l.world.iter().map(String::as_str).collect(),
        None => world_lines(&b.head),
    };
    base.extend(world_lines(&b.world).into_iter().filter(|l| extras.iter().any(|n| n == world_name(l))));
    let base: String = base.iter().map(|l| format!("{l}\n")).collect();
    // Said when everything was put back; `after_undo` replaces it by what was not.
    let back = format!("the packages are as they were and {ETC} is as it was");

    // What `transaction_paths` compares with afterwards: taken now, before apk runs.
    let taken = if satisfied { Taken::default() } else { Taken { texts: head_texts().map_err(unchanged)?, scripts: script_store(), db: was_db, pkgs: was.clone() } };
    if !satisfied {
        io.say(&format!("rang apply: making the installed packages match {WORLD}"));
        if !apk(io, &["--no-progress", "add"], &[]) {
            let left = undo_apply(io, &b, &base, &was);
            return Err(after_undo(format!("rang apply: apk could not make the installed packages match {WORLD} (its own messages are above); {back}"), &left));
        }
    }
    let recorded = record_transaction(&b, &taken, &was, &extras, &|world, counts| apply_message(&b.head, world, counts), Some((&services, &wanted_before)));
    match recorded {
        Ok(done) => {
            let uncommitted = done.uncommitted();
            let Transaction { sha, staged, message, delta: (installed, removed, changed), sorted, services: said } = done;
            let mut did = Vec::new();
            for (word, names) in [("installed", &installed), ("removed", &removed), ("replaced by another version", &changed)] {
                if !names.is_empty() {
                    did.push(format!("{word} {}", count_and_names(names)));
                }
            }
            let did = if did.is_empty() { "no package installed or removed".to_string() } else { did.join(", ") };
            match &sha {
                Some(sha) => io.say(&format!("rang apply: {did}; recorded in {ETC} as {sha} {message}")),
                None => io.say(&format!("rang apply: {did}; nothing to record: {ETC} already says so")),
            }
            for m in said {
                io.say(&format!("rang apply: {m}"));
            }
            say_left("rang apply", &sorted, io);
            say_staged("rang apply", &staged, io);
            Ok(Applied { installed, removed, commit: sha, uncommitted })
        }
        Err(e) => {
            let mut left = e.left;
            left.extend(unrecord(&b));
            if !satisfied {
                left.extend(undo_apply(io, &b, &base, &was));
            }
            if let Err(e) = services.restore() {
                left.push(format!("the service links of the desktop could not be put back: {e}"));
            }
            Err(after_undo(format!("rang apply: could not record the change in {ETC}: {}; {back}", e.why), &left))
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
pub(crate) fn try_records() -> Result<Vec<(String, TryRecord)>, String> {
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
    let b = before("ao", io)?;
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
    world_is_whole(&b, &new)?;
    for n in &new {
        if let Err(e) = try_record(n, owner.as_deref(), &BTreeSet::new()) {
            new.iter().for_each(|n| drop(try_forget(n)));
            return Err(e);
        }
    }
    if let Err(e) = begin(Verb::Try, &new, b, tried, io) {
        new.iter().for_each(|n| drop(try_forget(n)));
        return Err(e);
    }
    if let (Some((pid, start)), Some(_)) = (&session, &owner) {
        watch_session(pid, start);
    }
    let list = new.join(" ");
    io.say(&format!("ao: trying {list}: not recorded; removed when this session ends or at the next boot (keep it with: ao try --promote {list})"));
    Ok(None)
}

/// The install of a try that has begun and whose records are there. A late one
/// (`request::finish`) is not started again: what apk has done of it stays tried, or goes.
fn tried(r: &Begun, io: &mut Io) -> Result<Option<String>, String> {
    let (new, list) = (&r.names, r.names.join(" "));
    try_publish();
    let installed = if r.late { is_installed(new) } else { apk(io, &["--no-progress", "add"], new) };
    if !installed {
        let _ = undo_add(io, &r.b.world, new);
        new.iter().for_each(|n| drop(try_forget(n)));
        try_publish();
        return Err(if r.late {
            format!("ao: the try of {list} was cut off before it was done, and is taken back")
        } else {
            format!("ao: installing {list} failed (apk's own messages are above); nothing was changed")
        });
    }
    if r.b.repo {
        if let Ok((sorted, _)) = r.paths(BTreeSet::new()) {
            say_left("ao", &sorted, io);
            let paths = sorted.ours.iter().cloned().collect();
            for n in new {
                let owner = std::fs::read(try_dir().join(n)).ok().and_then(|record| decode_record(&record).owner);
                let _ = try_record(n, owner.as_deref(), &paths);
            }
        }
    }
    if r.late {
        io.say(&format!("ao: {list} is installed, and only tried: removed at the next boot at the latest (keep it with: ao try --promote {list})"));
    }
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
    // A request that was cut off is not finished here: at the start of the machine there may be no
    // network to do that with. It waits for the next operation.
    let collected = lock_for("ao", io).and_then(|lock| settle::settle("ao", io).map(|()| lock)).and_then(|_lock| {
        let (image, was) = (boot::before(), installed_pkgs());
        collect(owner, io)?;
        // What a try has put into the boot image goes with it. That is no failure of this.
        if installed_pkgs() != was {
            boot_follows("ao", &image, true, false, io);
        }
        Ok(())
    });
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
        cache::keep("ao", &installed_pkgs().unwrap_or_default(), io);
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

    /// What the commands do is in test/request_cut.rs, with a git.
    #[test]
    fn uncommitted_paths_are_settled_by_name() {
        let list = |l: &[&str]| l.iter().map(|p| p.as_bytes().to_vec()).collect::<Vec<_>>();
        let held: BTreeSet<Vec<u8>> = list(&["motd", "my file", "it's", "x*"]).into_iter().collect();
        let of = |l: &[&str]| settle(&list(l), &held);
        assert_eq!(of(&["motd"]), "To record them: doas git -C /etc add -- motd && doas git -C /etc commit. To take back what was changed or deleted: doas git -C /etc restore -- motd");
        assert_eq!(of(&["new/one"]), "To record them: doas git -C /etc add -- new/one && doas git -C /etc commit. New, so no commit has a copy: new/one");
        let both = of(&["it's", "my file", "new"]);
        assert!(both.contains(r"add -- 'it'\''s' 'my file' new && ") && both.contains(r"restore -- 'it'\''s' 'my file'. New, so no commit has a copy: new"), "{both}");
        assert!(of(&["x*"]).contains("doas git --literal-pathspecs -C /etc restore -- 'x*'"));
        for many in [of(&["1", "2", "3", "4", "5", "6", "7", "8", "9"]), of(&["a\nb"]), settle(&[vec![0xff]], &held)] {
            assert!(many.starts_with("doas git -C /etc status lists them. "), "{many}");
        }
    }

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_desktop_is_the_packages_it_is_made_of() {
        let names = |l: &[&str]| l.iter().map(|n| n.to_string()).collect::<Vec<String>>();
        let set = "sway\nfoot\n--root=/x\n";
        let of = |l: &[&str], world| with_desktop(names(l), "os-desktop", set, world);
        assert_eq!(of(&["os-desktop"], None), ["sway", "foot"]);
        assert_eq!(of(&["foot", "os-desktop", "htop"], None), ["foot", "sway", "htop"]);
        assert_eq!(of(&["htop"], None), ["htop"]);
        // What the root half gets has been through this before.
        assert_eq!(of(&["sway", "foot"], None), ["sway", "foot"]);
        assert_eq!(of(&["os-desktop"], Some("bash\nfoot>1\n")), ["foot"]);
        assert_eq!(of(&["os-desktop"], Some("bash\n")), ["os-desktop"]);
    }

    #[test]
    fn removing_the_desktop_takes_packages_asked_for_by_name_too_and_says_so() {
        // foot was there before the desktop: the world file has the same line for both.
        let typed = args(&["os-desktop"]);
        let mut req = parse(Verb::Rm, &typed).unwrap();
        req.names = with_desktop(req.names, "os-desktop", "sway\nfoot\n", Some("bash\nfoot\nsway\n"));
        assert_eq!(req.names, ["sway", "foot"]);
        assert!(desktop_note(&req, &typed, "os-desktop").unwrap().contains("installed by its own name"));
        // Named one by one there is nothing to say, nor when none is installed, nor at an install.
        assert_eq!(desktop_note(&req, &args(&["sway", "foot"]), "os-desktop"), None);
        assert_eq!(desktop_note(&parse(Verb::Rm, &typed).unwrap(), &typed, "os-desktop"), None);
        let add = Request { verb: Verb::Add, ..req };
        assert_eq!(desktop_note(&add, &typed, "os-desktop"), None);
    }

    #[test]
    fn a_running_desktop_keeps_its_packages() {
        let proc = std::env::temp_dir().join(format!("ao-desktop-{}", std::process::id()));
        std::fs::create_dir_all(proc.join("7")).unwrap();
        std::fs::write(proc.join("7/comm"), "swaybg\n").unwrap();
        let sway = ["foot".to_string(), "sway".to_string()];
        assert!(desktop_free(&sway, &proc).is_ok());
        std::fs::write(proc.join("7/comm"), "sway\n").unwrap();
        assert!(desktop_free(&sway, &proc).unwrap_err().contains("Ctrl+Alt+F2"));
        assert!(desktop_free(&sway[..1], &proc).is_ok());
        std::fs::remove_dir_all(&proc).unwrap();
    }

    #[test]
    fn the_services_of_the_desktop_follow_its_packages() {
        let set = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<BTreeSet<String>>();
        let services = vec!["bluetooth".to_string()];
        assert_eq!(wanted_services("sway\nfoot\n", &services, &set(&["sway", "foot"])), services);
        assert!(wanted_services("sway\nfoot\n", &services, &set(&["sway"])).is_empty());
        assert!(wanted_services("sway\nfoot\n", &services, &set(&[])).is_empty());
        assert!(wanted_services("", &services, &set(&["sway", "foot"])).is_empty());
    }

    #[test]
    fn service_links_follow_the_desktop_coming_and_going_only() {
        let dir = Scratch::new("services");
        let root = dir.0.join("etc");
        std::fs::create_dir_all(root.join("init.d")).unwrap();
        std::fs::write(root.join("init.d/bluetooth"), "#!/bin/sh\n").unwrap();
        let path = root.join("runlevels/default/bluetooth");
        let services = vec!["bluetooth".to_string()];
        let none: Vec<String> = Vec::new();
        let rel = BTreeSet::from([b"runlevels/default/bluetooth".to_vec()]);
        // The desktop comes: enabled, and from the next start.
        let missing = DesktopServices::of(&root, &services).unwrap();
        assert!(!missing.would_change(&none, &none));
        assert!(missing.would_change(&none, &services));
        let (changed, said) = missing.apply(&none, &services).unwrap();
        assert_eq!(changed, rel);
        assert_eq!(said, ["enabled service bluetooth from the next start"]);
        assert_eq!(std::fs::read_link(&path).unwrap(), PathBuf::from("/etc/init.d/bluetooth"));
        // An operation that is not about the desktop leaves a link that goes to a script alone.
        let there = DesktopServices::of(&root, &services).unwrap();
        assert!(!there.would_change(&services, &services));
        let (changed, said) = there.apply(&services, &services).unwrap();
        assert!(changed.is_empty() && said.is_empty());
        // The person turned the service off: an unrelated operation leaves it off.
        std::fs::remove_file(&path).unwrap();
        let off = DesktopServices::of(&root, &services).unwrap();
        assert!(!off.would_change(&services, &services));
        let (changed, said) = off.apply(&services, &services).unwrap();
        assert!(changed.is_empty() && said.is_empty());
        assert!(std::fs::symlink_metadata(&path).is_err());
        // On a system without the desktop, a link the person set to a service that exists stays.
        std::os::unix::fs::symlink("/etc/init.d/bluetooth", &path).unwrap();
        let person = DesktopServices::of(&root, &services).unwrap();
        assert!(!person.would_change(&none, &none));
        let (changed, said) = person.apply(&none, &none).unwrap();
        assert!(changed.is_empty() && said.is_empty());
        assert_eq!(std::fs::read_link(&path).unwrap(), PathBuf::from("/etc/init.d/bluetooth"));
        // A relative link that leads to the script is good too, and is left alone.
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("../../init.d/bluetooth", &path).unwrap();
        let relative = DesktopServices::of(&root, &services).unwrap();
        assert!(!relative.would_change(&none, &none));
        let (changed, said) = relative.apply(&none, &none).unwrap();
        assert!(changed.is_empty() && said.is_empty());
        assert_eq!(std::fs::read_link(&path).unwrap(), PathBuf::from("../../init.d/bluetooth"));
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/etc/init.d/bluetooth", &path).unwrap();
        // A link whose init script is gone is healed when nothing about the desktop changed.
        std::fs::remove_file(root.join("init.d/bluetooth")).unwrap();
        let dangling = DesktopServices::of(&root, &services).unwrap();
        assert!(dangling.would_change(&services, &services));
        let (changed, said) = dangling.apply(&services, &services).unwrap();
        assert_eq!(changed, rel);
        assert_eq!(said, ["disabled service bluetooth: its init script is not there"]);
        assert!(std::fs::symlink_metadata(&path).is_err());
        // It did not come or go, and the script is not there: nothing to enable.
        assert!(dangling.apply(&none, &services).unwrap_err().contains("no service bluetooth"));
        std::fs::write(root.join("init.d/bluetooth"), "#!/bin/sh\n").unwrap();
        // The desktop goes: disabled.
        std::os::unix::fs::symlink("/etc/init.d/bluetooth", &path).unwrap();
        let there = DesktopServices::of(&root, &services).unwrap();
        assert!(there.would_change(&services, &none));
        let (changed, said) = there.apply(&services, &none).unwrap();
        assert_eq!(changed, rel);
        assert_eq!(said, ["disabled service bluetooth"]);
        assert!(std::fs::symlink_metadata(&path).is_err());
        // A link somebody had elsewhere is put back as it was when an operation is taken back.
        std::os::unix::fs::symlink("/somewhere/else", &path).unwrap();
        let before = DesktopServices::of(&root, &services).unwrap();
        before.apply(&none, &services).unwrap();
        assert_eq!(std::fs::read_link(&path).unwrap(), PathBuf::from("/etc/init.d/bluetooth"));
        before.restore().unwrap();
        assert_eq!(std::fs::read_link(&path).unwrap(), PathBuf::from("/somewhere/else"));
        // A file in the place of the link is never removed for disabling, nor overwritten for enabling.
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, "x").unwrap();
        let other = DesktopServices::of(&root, &services).unwrap();
        let (changed, said) = other.apply(&services, &none).unwrap();
        assert!(changed.is_empty() && said.is_empty());
        assert!(other.apply(&none, &services).unwrap_err().contains("not a symbolic link"));
        other.restore().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x");
        // A service without its script is not enabled.
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(root.join("init.d/bluetooth")).unwrap();
        assert!(DesktopServices::of(&root, &services).unwrap().apply(&none, &services).unwrap_err().contains("no service bluetooth"));
    }

    #[test]
    fn the_installer_helper_enables_the_services_of_the_target() {
        let dir = Scratch::new("installer-services");
        let root = dir.0.join("target");
        std::fs::create_dir_all(root.join("etc/init.d")).unwrap();
        std::fs::create_dir_all(root.join("usr/share/testos")).unwrap();
        std::fs::write(root.join("etc/init.d/bluetooth"), "#!/bin/sh\n").unwrap();
        std::fs::write(root.join("usr/share/testos/desktop.services"), "# the desktop\nbluetooth\n").unwrap();
        assert_eq!(desktop_services_for_installer(&root, "testos").unwrap(), ["enabled service bluetooth from the next start"]);
        assert_eq!(std::fs::read_link(root.join("etc/runlevels/default/bluetooth")).unwrap(), PathBuf::from("/etc/init.d/bluetooth"));
        // A second call changes nothing.
        assert!(desktop_services_for_installer(&root, "testos").unwrap().is_empty());
        // Without the service script it refuses, and nothing is written.
        std::fs::remove_file(root.join("etc/init.d/bluetooth")).unwrap();
        std::fs::remove_file(root.join("etc/runlevels/default/bluetooth")).unwrap();
        assert!(desktop_services_for_installer(&root, "testos").unwrap_err().contains("no service bluetooth"));
        // No list on another product: nothing.
        assert!(desktop_services_for_installer(&root, "other").unwrap().is_empty());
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
    fn apply_takes_two_flags_and_no_other_word() {
        assert_eq!(parse_apply(&args(&[])).unwrap(), ApplyArgs { commit: false, json: false });
        assert_eq!(parse_apply(&args(&["--commit"])).unwrap(), ApplyArgs { commit: true, json: false });
        assert_eq!(parse_apply(&args(&["--json", "--commit", "--json"])).unwrap(), ApplyArgs { commit: true, json: true });
        for bad in ["--yes", "-y", "--", "--promote", "--root=/x", "--commit=1", "-c"] {
            assert!(parse_apply(&args(&["--commit", bad])).unwrap_err().starts_with("unknown flag"), "{bad}");
        }
        for bad in ["htop", "x;id", "/etc/apk/world", "", "a\nb"] {
            let e = parse_apply(&args(&[bad])).unwrap_err();
            assert!(e.starts_with("unexpected argument"), "{bad:?}");
            assert!(!e.contains('\n'), "{e:?}");
        }
    }

    #[test]
    fn a_tried_name_is_an_extra_until_a_commit_lists_it() {
        let tried = args(&["jq", "tree", "gone"]);
        let disk = "alpine-base\ngit\nhtop\njq\ntree\n";
        assert_eq!(tried_extras(&tried, disk, "alpine-base\ngit\nhtop\n"), ["jq", "tree"]);
        // tree is being kept by the commit in the making: only jq stays out
        assert_eq!(tried_extras(&tried, disk, "alpine-base\ngit\nhtop\ntree\n"), ["jq"]);
        // a name added by hand is not a try
        assert!(tried_extras(&args(&[]), disk, "alpine-base\ngit\n").is_empty());
        assert_eq!(world_without(disk, &args(&["jq", "tree"])), ["alpine-base", "git", "htop"]);
        assert_eq!(world_without("htop>3\njq@edge\n", &args(&["jq"])), ["htop>3"]);
    }

    #[test]
    fn world_lines_compare_as_sets() {
        assert!(same_lines(&["a", "b"], &["b", "a", "a"]));
        assert!(!same_lines(&["a", "b"], &["a"]));
        assert!(!same_lines(&["htop"], &["htop>3"]));
        assert!(same_lines(&[], &[]));
    }

    #[test]
    fn apply_never_drops_a_protected_package() {
        let was = ["alpine-base", "git", "htop", "doas"];
        assert_eq!(dropped_protected(&was, &["alpine-base", "htop", "doas"]), Some("git"));
        assert_eq!(dropped_protected(&was, &["git", "doas>1"]), Some("alpine-base"));
        assert_eq!(dropped_protected(&was, &["alpine-base", "git", "doas", "tree"]), None);
        // a protected package nobody asked for by name is not the world file's to drop
        assert_eq!(dropped_protected(&["htop"], &[]), None);
    }

    #[test]
    fn what_a_try_changed_is_not_pending() {
        let set = |v: &[&str]| v.iter().map(|p| p.as_bytes().to_vec()).collect::<BTreeSet<Vec<u8>>>();
        let dirty = set(&["apk/world", "chrony/chrony.conf", "hostname"]);
        let tries = set(&["chrony/chrony.conf"]);
        assert_eq!(pending_paths(&dirty, &tries, true), [b"hostname".to_vec()]);
        // the world file differs by more than the tried names: it is pending too
        assert_eq!(pending_paths(&dirty, &tries, false), [b"apk/world".to_vec(), b"hostname".to_vec()]);
        assert!(pending_paths(&set(&["apk/world"]), &set(&[]), true).is_empty());
        assert_eq!(pending_paths(&set(&["apk/world.lock"]), &set(&[]), true), [b"apk/world.lock".to_vec()]);
        assert!(pending_paths(&set(&[]), &tries, false).is_empty());
    }

    // A scratch directory of one test, removed when the test ends.
    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Scratch {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
            let dir = std::env::temp_dir().join(format!("ao-{name}-test-{}-{nanos}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // A path is read once, as what it is: the kind, the mode git keeps, the bytes.
    #[test]
    fn a_path_is_held_as_it_was_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Scratch::new("hold");
        let at = |name: &str| dir.0.join(name);
        std::fs::write(at("file"), b"content\n").unwrap();
        std::fs::set_permissions(at("file"), std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(at("script"), b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(at("script"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir(at("sub")).unwrap();
        std::os::unix::fs::symlink("/usr/share/x.crt", at("link")).unwrap();
        std::os::unix::fs::symlink("file", at("link-to-file")).unwrap();
        std::os::unix::fs::symlink("nowhere", at("dangling")).unwrap();
        assert_eq!(hold(&at("file")), Ok(Held::File { exec: false, bytes: b"content\n".to_vec() }));
        assert_eq!(hold(&at("script")), Ok(Held::File { exec: true, bytes: b"#!/bin/sh\n".to_vec() }));
        // a link is its target, never what it leads to
        assert_eq!(hold(&at("link")), Ok(Held::Link(b"/usr/share/x.crt".to_vec())));
        assert_eq!(hold(&at("link-to-file")), Ok(Held::Link(b"file".to_vec())));
        assert_eq!(hold(&at("dangling")), Ok(Held::Link(b"nowhere".to_vec())));
        // nothing there, a directory, a path below a file
        assert_eq!(hold(&at("missing")), Ok(Held::Gone));
        assert_eq!(hold(&at("sub")), Ok(Held::Gone));
        assert_eq!(hold(&at("file/below")), Ok(Held::Gone));
        // what was held does not change with the file
        let held = hold(&at("file")).unwrap();
        std::fs::write(at("file"), b"edited later\n").unwrap();
        assert_eq!(held, Held::File { exec: false, bytes: b"content\n".to_vec() });
        // what git does not track is refused
        if Command::new("mkfifo").arg(at("pipe")).status().is_ok_and(|s| s.success()) {
            assert!(hold(&at("pipe")).unwrap_err().contains("neither a file nor a symbolic link"));
        }
    }

    #[test]
    fn the_records_of_an_index_update() {
        assert_eq!(index_record("100644", "abc", b"shells"), b"100644 abc\tshells\0");
        assert_eq!(index_record("120000", "def", b"ssl/certs/a b.0"), b"120000 def\tssl/certs/a b.0\0");
        assert_eq!(index_record("0", "000", &[0xff, b'/', b'x']), [b"0 000\t".as_slice(), &[0xff, b'/', b'x', 0]].concat());
    }

    // A scratch repository that stands in for /etc in the test's thread: one commit with a
    // few files. These tests need git. Each says on stderr, past the capture of the test
    // harness, whether it ran or was skipped for want of git, so that a log shows which
    // (the build container has no git; test/apply.sh makes these checks on an installed disk).
    pub(super) struct Repo {
        dir: Scratch,
        root: PathBuf,
        test: &'static str,
    }
    fn tell(test: &str, what: &str) {
        let _ = writeln!(std::io::stderr(), "pkg test {test}: {what}");
    }
    impl Repo {
        pub(super) fn new(test: &'static str) -> Option<Repo> {
            let dir = Scratch::new(test);
            let root = dir.0.join("etc");
            std::fs::create_dir_all(root.join("apk")).unwrap();
            TEST_REPO.with(|r| *r.borrow_mut() = Some(root.clone()));
            let repo = Repo { dir, root, test };
            if git_out(&["init", "-q", "-b", "main"]).is_err() {
                crate::skipped(test, "no git to make a scratch repository with");
                return None;
            }
            git_out(&["config", "user.name", "test"]).unwrap();
            git_out(&["config", "user.email", "test.invalid"]).unwrap();
            repo.write("shells", b"/bin/sh\n");
            repo.write("old.conf", b"goes with the package\n");
            repo.write("motd", b"welcome\n");
            repo.write("apk/world", b"busybox\n");
            git_out(&["add", "-A"]).unwrap();
            git_out(&["commit", "-q", "-m", "install"]).unwrap();
            Some(repo)
        }
        pub(super) fn at(&self, name: &str) -> PathBuf {
            self.root.join(name)
        }
        pub(super) fn write(&self, name: &str, bytes: &[u8]) {
            std::fs::write(self.at(name), bytes).unwrap();
        }
        pub(super) fn text(&self, args: &[&str]) -> String {
            String::from_utf8(git_out(args).unwrap()).unwrap()
        }
        pub(super) fn head(&self) -> String {
            self.text(&["rev-parse", "HEAD"]).trim().to_string()
        }
        // The object git makes of `bytes`.
        fn oid(&self, bytes: &[u8]) -> String {
            String::from_utf8(git_io(&["hash-object", "--stdin"], bytes).unwrap()).unwrap().trim().to_string()
        }
        // The index entry of a path, as `git ls-files -s` shows it; empty when it has none.
        fn entry(&self, path: &str) -> String {
            self.text(&["ls-files", "-s", "--", path])
        }
        pub(super) fn index(&self) -> Vec<u8> {
            std::fs::read(self.at(".git/index")).unwrap()
        }
        pub(super) fn hold(&self, names: &[&str]) -> BTreeMap<Vec<u8>, Held> {
            names.iter().map(|p| (p.as_bytes().to_vec(), hold(&self.at(p)).unwrap())).collect()
        }
        // No lock and no index copy are left behind.
        pub(super) fn nothing_left(&self) {
            assert_eq!(self.index_files(), ["index"]);
        }
        pub(super) fn index_files(&self) -> Vec<String> {
            let names = std::fs::read_dir(self.at(".git")).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap());
            let mut names: Vec<String> = names.filter(|n| n.trim_start_matches('.').starts_with("index")).collect();
            names.sort();
            names
        }
        // What `record` does up to the commit, without the branch: the commit as built.
        pub(super) fn build(&self, held: &BTreeMap<Vec<u8>, Held>, world: &str, lock: &str, message: &str) -> (String, String, BTreeSet<Vec<u8>>) {
            let (old, new) = build_commit(&self.dir.0.join("index"), held, world, lock, message).unwrap().unwrap();
            let mut paths: BTreeSet<Vec<u8>> = held.keys().cloned().collect();
            paths.extend([WORLD_REL, LOCK_REL].map(|rel| rel.as_bytes().to_vec()));
            (old, new, paths)
        }
        pub(super) fn ran(self) {
            tell(self.test, "ran, in a scratch repository");
        }
    }
    impl Drop for Repo {
        fn drop(&mut self) {
            TEST_REPO.with(|r| *r.borrow_mut() = None);
        }
    }

    #[test]
    fn the_letters_of_git_status() {
        let entries = parse_status_entries(b"?? new\0 M edited\0M  staged\0A  added\0D  taken out\0 D gone\0AD added, gone\0 A meant\0UU both\0");
        let got: Vec<(&str, bool, bool, bool)> = entries.iter().map(|e| (e.word(), e.untracked(), e.staged(), e.puts_in())).collect();
        assert_eq!(
            got,
            [
                ("new", true, false, false),
                ("modified", false, false, false),
                ("modified", false, true, true),
                ("new", false, true, true),
                ("deleted", false, true, false),
                ("deleted", false, false, false),
                ("deleted", false, true, true),
                ("new", false, false, true),
                ("unmerged", false, true, true),
            ]
        );
        assert_eq!(entries[4].path, b"taken out");
    }

    // T05.13: `rang diff` sees what `git status` sees and writes nothing, not even the index
    // git status refreshes on its own account when a file's times are not the index's.
    #[test]
    fn a_look_at_the_repository_does_not_write_its_index() {
        let Some(repo) = Repo::new("a_look_at_the_repository") else { return };
        let later = std::time::SystemTime::now() + Duration::from_secs(100);
        std::fs::OpenOptions::new().write(true).open(repo.at("motd")).unwrap().set_modified(later).unwrap();
        let index = repo.index();
        assert_eq!(status_entries(), Ok(vec![]));
        assert_eq!(repo.index(), index);
        repo.write("shells", b"edited\n");
        repo.write("a b", b"new\n");
        git_out(&["add", "--", "a b"]).unwrap();
        let index = repo.index();
        let seen: Vec<(String, &str, bool)> = status_entries().unwrap().iter().map(|e| (String::from_utf8_lossy(&e.path).into_owned(), e.word(), e.staged())).collect();
        assert_eq!(seen, [("a b".to_string(), "new", true), ("shells".to_string(), "modified", false)]);
        assert_eq!(repo.index(), index);
        assert_eq!(head_paths().unwrap().len(), 4);
        // nor does the look of ao and rang apply (F94)
        dirty_paths().unwrap();
        assert_eq!(repo.index(), index);
        // the same look with git's optional lock does write it: the test above can fail
        assert!(git().env("GIT_OPTIONAL_LOCKS", "1").args(["status", "--porcelain"]).output().unwrap().status.success());
        assert_ne!(repo.index(), index);
        repo.ran();
    }

    // X22 (T05.13): no tree this program writes holds a password hash, a key or the machine
    // id, whether it is handed in or the last commit has it already: an error, no commit, and
    // not even an object of the file. What is looked at is the whole tree of a commit.
    #[test]
    fn no_commit_holds_a_secret_tracked_or_not() {
        let Some(repo) = Repo::new("no_commit_holds_a_secret") else { return };
        let tree = || repo.text(&["ls-tree", "-r", "--name-only", "HEAD"]);
        let commit = |names: &[&str]| record(&repo.dir.0.join("index"), &repo.hold(names), "busybox\n", "lock\n", "add: x", &mut |_| Ok(())).map(|r| r.is_some()).map_err(|e| e.why);
        let unwritten = |name: &str| git_out(&["cat-file", "-e", &repo.oid(&std::fs::read(repo.at(name)).unwrap())]).is_err();
        std::fs::create_dir_all(repo.at("ssh")).unwrap();
        repo.write("shadow", b"user:old-hash:1::::::\n");
        repo.write("machine-id", b"0123456789abcdef0123456789abcdef\n");
        repo.write("ssh/ssh_host_ed25519_key", b"a key\n");
        repo.write("passwd", b"user:x:1000:1000::/home/user:/bin/sh\n");
        let look = Before { repo: true, dirty: BTreeSet::new(), world: String::new(), head: String::new(), lock: None };
        assert_eq!(changed_since(&look).unwrap(), BTreeSet::from([b"passwd".to_vec()]));

        // handed in: refused by name, nothing written, whatever stands next to it
        let old = repo.head();
        for name in ["shadow", "machine-id", "ssh/ssh_host_ed25519_key"] {
            assert_eq!(commit(&["passwd", name]), Err(format!("the commit would hold what no commit may hold ({name}; rang diff says more)")));
            assert!(unwritten(name), "{name}");
        }
        assert!(unwritten("passwd") && repo.head() == old);

        // in the last commit, as an older installer left it: refused, although nobody asks
        // for the file, and the branch does not move
        git_out(&["add", "-A"]).unwrap();
        git_out(&["commit", "-q", "-m", "an older installer"]).unwrap();
        let old = repo.head();
        repo.write("passwd", b"user:x:1000:1000::/home/user:/bin/ash\n");
        let why = "the commit would hold what no commit may hold (machine-id, shadow, ssh/ssh_host_ed25519_key; rang diff says more)";
        assert_eq!(commit(&["passwd"]), Err(why.to_string()));
        assert!(unwritten("passwd") && repo.head() == old);
        repo.nothing_left();

        // taken out: the next commit is made, its whole tree is clean, and the older one is
        // what still holds them
        let places: Vec<String> = ["shadow", "gshadow", "machine-id", "ssh"].iter().map(|p| p.to_string()).collect();
        let held: BTreeSet<Vec<u8>> = ["machine-id", "shadow", "ssh/ssh_host_ed25519_key"].iter().map(|p| p.as_bytes().to_vec()).collect();
        git_out(&["rm", "-q", "--cached", "shadow", "machine-id", "ssh/ssh_host_ed25519_key"]).unwrap();
        git_out(&["commit", "-q", "-m", "taken out"]).unwrap();
        assert_eq!(commit(&["passwd"]), Ok(true));
        assert_eq!(tree(), "apk/world\napk/world.lock\nmotd\nold.conf\npasswd\nshells\n");
        assert_eq!(ever_committed(&places, &[]).unwrap(), held);
        assert!(repo.at("shadow").exists());

        // one that only another branch holds is seen too
        git_out(&["checkout", "-q", "-b", "side"]).unwrap();
        repo.write("gshadow", b"wheel:hash::\n");
        git_out(&["add", "gshadow"]).unwrap();
        git_out(&["commit", "-q", "-m", "side"]).unwrap();
        git_out(&["checkout", "-q", "main"]).unwrap();
        assert_eq!(ever_committed(&places, &[]).unwrap().len(), 4);
        repo.nothing_left();
        repo.ran();
    }

    // Finding of the fourth review of T05.11: the commit holds the bytes that were read and
    // judged, not what the file holds when the commit is built.
    #[test]
    fn the_commit_holds_what_was_read_and_a_later_edit_stays_in_the_file() {
        let Some(scratch) = Repo::new("the_commit_holds_what_was_read") else { return };
        let (dir, repo) = (&scratch.dir, scratch.root.clone());
        std::fs::create_dir_all(repo.join("bash")).unwrap();
        let at = |name: &str| repo.join(name);
        let show = |what: &str| git_out(&["show", what]).unwrap();
        let text = |args: &[&str]| String::from_utf8(git_out(args).unwrap()).unwrap();
        let first = text(&["rev-parse", "HEAD"]);

        // The transaction: a script adds a shell, a package brings a file, a script and a
        // link, and takes a file away.
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(at("shells"), b"/bin/sh\n/bin/bash\n").unwrap();
        std::fs::write(at("bash/bashrc"), b"# as the package ships it\n").unwrap();
        std::fs::write(at("bash/run"), b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(at("bash/run"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("/usr/share/x.crt", at("x.pem")).unwrap();
        std::fs::remove_file(at("old.conf")).unwrap();
        // Each path is read, once. This is what gets judged.
        let paths: BTreeSet<Vec<u8>> = ["shells", "bash/bashrc", "bash/run", "x.pem", "old.conf"].iter().map(|p| p.as_bytes().to_vec()).collect();
        let held: BTreeMap<Vec<u8>, Held> = paths.iter().map(|p| (p.clone(), hold(&at(std::str::from_utf8(p).unwrap())).unwrap())).collect();
        assert_eq!(held[b"shells".as_slice()], Held::File { exec: false, bytes: b"/bin/sh\n/bin/bash\n".to_vec() });
        assert_eq!(held[b"old.conf".as_slice()], Held::Gone);
        // After the read and before the commit, somebody edits two of those files, makes
        // the removed one again, and edits a file that is none of the commit's.
        std::fs::write(at("shells"), b"/bin/sh\n/bin/bash\n# edited after it was read\n").unwrap();
        std::fs::write(at("bash/bashrc"), b"# as the package ships it\n# edited after it was read\n").unwrap();
        std::fs::write(at("old.conf"), b"made again after it was read\n").unwrap();
        std::fs::write(at("motd"), b"welcome\nedited meanwhile\n").unwrap();

        // (apk has written the world file by now, and `commit` the lock file.)
        std::fs::write(at("apk/world"), b"bash\nbusybox\n").unwrap();
        std::fs::write(at("apk/world.lock"), b"# world: bash busybox\n").unwrap();

        let Recorded { sha, staged } = record(&dir.0.join("index"), &held, "bash\nbusybox\n", "# world: bash busybox\n", "apply: +bash", &mut |_| Ok(())).map_err(|e| e.why).unwrap().unwrap();
        assert!(staged.is_empty());
        scratch.nothing_left();
        // One commit on top of the first; it holds what was read, byte for byte.
        assert_eq!(text(&["rev-parse", "HEAD~1"]), first);
        assert!(text(&["rev-parse", "HEAD"]).starts_with(&sha));
        assert_eq!(text(&["log", "-1", "--format=%s"]), "apply: +bash\n");
        assert_eq!(show("HEAD:shells"), b"/bin/sh\n/bin/bash\n");
        assert_eq!(show("HEAD:bash/bashrc"), b"# as the package ships it\n");
        assert_eq!(show("HEAD:apk/world"), b"bash\nbusybox\n");
        assert_eq!(show("HEAD:apk/world.lock"), b"# world: bash busybox\n");
        let tree = text(&["ls-tree", "-r", "HEAD"]);
        let entry = |path: &str| tree.lines().find(|l| l.ends_with(&format!("\t{path}"))).map(|l| l[..6].to_string());
        assert_eq!(entry("bash/run").as_deref(), Some("100755"));
        assert_eq!(entry("bash/bashrc").as_deref(), Some("100644"));
        assert_eq!(entry("x.pem").as_deref(), Some("120000"));
        assert_eq!(show("HEAD:x.pem"), b"/usr/share/x.crt");
        assert_eq!(entry("old.conf"), None);
        assert_eq!(show("HEAD:motd"), b"welcome\n");
        assert_eq!(text(&["show", "--format=", "--name-only", "HEAD"]), "apk/world\napk/world.lock\nbash/bashrc\nbash/run\nold.conf\nshells\nx.pem\n");
        // The files keep the later edits ...
        assert_eq!(std::fs::read(at("shells")).unwrap(), b"/bin/sh\n/bin/bash\n# edited after it was read\n");
        assert_eq!(std::fs::read(at("bash/bashrc")).unwrap(), b"# as the package ships it\n# edited after it was read\n");
        // ... which show as edits that are not staged: the repository's index is what the
        // commit is, for the commit's paths, and nothing is staged.
        assert_eq!(text(&["diff", "--cached", "--name-only"]), "");
        assert_eq!(text(&["status", "--porcelain", "--untracked-files=all"]), " M bash/bashrc\n M motd\n M shells\n?? old.conf\n");

        // The same content again changes nothing: no commit.
        let again: BTreeMap<Vec<u8>, Held> = [(b"shells".to_vec(), Held::File { exec: false, bytes: b"/bin/sh\n/bin/bash\n".to_vec() })].into();
        assert!(matches!(record(&dir.0.join("index"), &again, "bash\nbusybox\n", "# world: bash busybox\n", "apply: nothing", &mut |_| Ok(())).map_err(|e| e.why), Ok(None)));
        assert!(text(&["rev-parse", "HEAD"]).starts_with(&sha));
        scratch.ran();
    }

    // The fifth review of T05.11: what somebody stages between the read and the commit is
    // never lost. `publish` decides entry by entry.
    #[test]
    fn an_index_entry_is_set_only_if_it_is_still_the_last_commits() {
        let e = |mode: &str, oid: &str| (mode.to_string(), oid.to_string());
        let (was, will, theirs) = (e("100644", "aaa"), e("100644", "bbb"), e("100644", "ccc"));
        // nobody staged the path: it takes what the commit has, or goes
        assert_eq!(step(Some(&was), Some(&was), Some(&will)), Step::Set(Some(will.clone())));
        assert_eq!(step(None, None, Some(&will)), Step::Set(Some(will.clone())));
        assert_eq!(step(Some(&was), Some(&was), None), Step::Set(None));
        // somebody staged another content, a new file, a removal, another mode
        assert_eq!(step(Some(&theirs), Some(&was), Some(&will)), Step::Staged);
        assert_eq!(step(Some(&theirs), None, Some(&will)), Step::Staged);
        assert_eq!(step(None, Some(&was), Some(&will)), Step::Staged);
        assert_eq!(step(Some(&e("100755", "aaa")), Some(&was), Some(&will)), Step::Staged);
        assert_eq!(step(Some(&theirs), Some(&was), None), Step::Staged);
        // the entry is the commit's already
        assert_eq!(step(Some(&will), Some(&was), Some(&will)), Step::Keep);
        assert_eq!(step(None, Some(&was), None), Step::Keep);
        // the listings these come from
        let tree = tree_entries(b"100644 blob aaa\tshells\x00120000 blob ddd\tssl/certs/a b.0\x00100755 blob eee\tbash/run\0");
        assert_eq!(tree.get(b"shells".as_slice()), Some(&was));
        assert_eq!(tree.get(b"ssl/certs/a b.0".as_slice()), Some(&e("120000", "ddd")));
        assert_eq!(tree.len(), 3);
        let index = index_entries(b"100644 aaa 0\tshells\x00100644 x1 1\tmotd\x00100644 x2 2\tmotd\x00100644 x3 3\tmotd\0");
        assert_eq!(index.get(b"shells".as_slice()), Some(&was));
        // an unfinished merge equals no entry of a tree
        assert_eq!(step(index.get(b"motd".as_slice()), Some(&e("100644", "x2")), Some(&will)), Step::Staged);
        // a file and a directory of one name
        let have: BTreeSet<Vec<u8>> = ["conf", "dir/a", "dir/sub/b", "dirx"].iter().map(|p| p.as_bytes().to_vec()).collect();
        assert_eq!(in_the_way(&have, b"conf/new"), Some(b"conf".as_slice()));
        assert_eq!(in_the_way(&have, b"conf/deep/new"), Some(b"conf".as_slice()));
        assert_eq!(in_the_way(&have, b"dir"), Some(b"dir/a".as_slice()));
        assert_eq!(in_the_way(&have, b"dir/sub"), Some(b"dir/sub/b".as_slice()));
        assert_eq!(in_the_way(&have, b"dir/a"), None);
        assert_eq!(in_the_way(&have, b"dir/c"), None);
        assert_eq!(in_the_way(&have, b"di"), None);
        assert_eq!(in_the_way(&have, b"conf.d/new"), None);
    }

    // Three versions of one file: the one that was read for the commit, one that somebody
    // staged after that, one they wrote after staging. The commit holds the first, the
    // index entry stays the second, the file stays the third, and the path is named.
    #[test]
    fn what_is_staged_after_the_read_stays_staged_and_is_named() {
        let Some(repo) = Repo::new("what_is_staged_after_the_read_stays_staged") else { return };
        let (read, staged, later) = (b"/bin/sh\n/bin/ksh\n".as_slice(), b"/bin/sh\n/bin/ksh\n# staged after the read\n".as_slice(), b"/bin/sh\n# written after staging\n".as_slice());
        repo.write("shells", read);
        repo.write("ksh.conf", b"# as the package ships it\n");
        std::fs::remove_file(repo.at("old.conf")).unwrap();
        repo.write("apk/world", b"busybox\nloksh\n");
        repo.write("apk/world.lock", b"# world: busybox loksh\n");
        let held = repo.hold(&["shells", "ksh.conf", "old.conf"]);
        let (old, new, paths) = repo.build(&held, "busybox\nloksh\n", "# world: busybox loksh\n", "apply: +loksh");
        // Somebody, meanwhile: stages their version of a file of the commit, writes on;
        // stages a file of their own; stages the removal of a file the commit removes too.
        repo.write("shells", staged);
        git_out(&["add", "shells"]).unwrap();
        repo.write("shells", later);
        repo.write("theirs.conf", b"their own\n");
        git_out(&["add", "theirs.conf"]).unwrap();
        git_out(&["rm", "-q", "--cached", "old.conf"]).unwrap();
        assert_eq!(repo.entry("shells"), format!("100644 {} 0\tshells\n", repo.oid(staged)));

        let left = publish(&old, &new, &paths, "apply: +loksh").map_err(|e| e.why).unwrap();
        assert_eq!(left, [b"shells".to_vec()]);
        repo.nothing_left();
        // the commit is made, on the last one, and holds what was read
        assert_eq!(repo.head(), new);
        assert_eq!(repo.text(&["rev-parse", "HEAD~1"]).trim(), old);
        assert_eq!(git_out(&["show", "HEAD:shells"]).unwrap(), read);
        assert_eq!(repo.text(&["show", "--format=", "--name-only", "HEAD"]), "apk/world\napk/world.lock\nksh.conf\nold.conf\nshells\n");
        // their staged blob is still the index entry, their file is the third version
        assert_eq!(repo.entry("shells"), format!("100644 {} 0\tshells\n", repo.oid(staged)));
        assert_eq!(std::fs::read(repo.at("shells")).unwrap(), later);
        assert_eq!(repo.entry("theirs.conf"), format!("100644 {} 0\ttheirs.conf\n", repo.oid(b"their own\n")));
        // the other paths of the commit are in the index as the commit has them
        assert_eq!(repo.entry("ksh.conf"), format!("100644 {} 0\tksh.conf\n", repo.oid(b"# as the package ships it\n")));
        assert_eq!(repo.entry("old.conf"), "");
        assert_eq!(repo.text(&["diff", "--cached", "--name-only"]), "shells\ntheirs.conf\n");
        assert_eq!(repo.text(&["status", "--porcelain", "--untracked-files=all"]), "MM shells\nA  theirs.conf\n");
        // what the person reads: the path, and nothing of the file
        let (mut out, mut err) = (Vec::new(), Vec::new());
        say_staged("rang apply", &left, &mut Io { out: &mut out, err: &mut err, json: false });
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "rang apply: left uncommitted, staged by somebody while this ran and left staged: shells: the commit holds each as it was read before that; what they staged is still staged, and their file was not touched. As root, commit it or unstage it (git -C /etc status): ao and rang apply refuse until then\n"
        );
        repo.ran();
    }

    // Somebody commits between the read and the commit: nothing is recorded, and the index
    // is byte for byte what it was, with what they staged since.
    #[test]
    fn when_the_branch_has_moved_the_index_is_not_touched() {
        let Some(repo) = Repo::new("when_the_branch_has_moved") else { return };
        repo.write("shells", b"/bin/sh\n/bin/ksh\n");
        let held = repo.hold(&["shells"]);
        let (old, new, paths) = repo.build(&held, "busybox\nloksh\n", "# world: busybox loksh\n", "apply: +loksh");
        // Somebody commits a file of their own, then stages a version of a file of ours.
        repo.write("motd", b"welcome\ntheirs\n");
        git_out(&["add", "motd"]).unwrap();
        git_out(&["commit", "-q", "-m", "theirs"]).unwrap();
        repo.write("shells", b"/bin/sh\n# staged by them\n");
        git_out(&["add", "shells"]).unwrap();
        repo.write("shells", b"/bin/sh\n# and written on\n");
        let (theirs, index) = (repo.head(), repo.index());
        assert_ne!(theirs, old);

        let Err(e) = publish(&old, &new, &paths, "apply: +loksh") else { panic!("recorded on top of a commit it was not built on") };
        assert!(e.why.starts_with("somebody else committed to /etc while this ran"), "{}", e.why);
        assert!(e.left.is_empty());
        assert_eq!(repo.head(), theirs);
        assert_eq!(repo.index(), index);
        repo.nothing_left();
        assert_eq!(std::fs::read(repo.at("shells")).unwrap(), b"/bin/sh\n# and written on\n");
        assert_eq!(repo.text(&["status", "--porcelain", "--untracked-files=all"]), "MM shells\n");
        repo.ran();
    }

    // Our lock on the index goes while git moves the branch, and another git has its own there
    // when the branch has moved: that is not taken for the index, and the branch goes back.
    #[test]
    fn a_lock_that_became_somebody_elses_does_not_become_the_index() {
        let Some(repo) = Repo::new("a_lock_that_became_somebody_elses") else { return };
        repo.write("shells", b"/bin/sh\n/bin/ksh\n");
        let (old, new, paths) = repo.build(&repo.hold(&["shells"]), "busybox\n", "# world: busybox\n", "add: ksh");
        let (lock, hook, index) = (repo.at(".git/index.lock"), repo.at(".git/hooks/reference-transaction"), repo.index());
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        for theirs in ["echo theirs > .git/index.lock", ""] {
            std::fs::write(&hook, format!("#!/bin/sh\ncd '{}' && [ \"$1\" = committed ] && rm -f .git/index.lock\n{theirs}\nexit 0\n", repo.root.display())).unwrap();
            std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            let Err(e) = publish(&old, &new, &paths, "add: ksh") else { panic!("the index lock of somebody else became the index") };
            assert!(e.why.contains("was removed by somebody while this ran") && e.left.is_empty(), "{} {:?}", e.why, e.left);
            assert_eq!((repo.head(), repo.index()), (old.clone(), index.clone()));
            assert_eq!(std::fs::read(&lock).ok().as_deref(), (!theirs.is_empty()).then_some(b"theirs\n".as_slice()));
            let _ = std::fs::remove_file(&lock);
            repo.nothing_left();
        }
        std::fs::remove_file(&hook).unwrap();
        assert_eq!(publish(&old, &new, &paths, "add: ksh").map_err(|e| e.why), Ok(Vec::new()));
        repo.ran();
    }

    // The index lock is somebody else's and stays: nothing is recorded, the line names the
    // lock, nothing changed, and the lock is left to its owner. A lock that goes away in
    // time is waited for.
    #[test]
    fn an_index_lock_somebody_else_holds_is_named_and_left_alone() {
        let Some(repo) = Repo::new("an_index_lock_somebody_else_holds") else { return };
        repo.write("shells", b"/bin/sh\n/bin/ksh\n");
        repo.write("apk/world", b"busybox\nloksh\n");
        repo.write("apk/world.lock", b"# world: busybox loksh\n");
        let held = repo.hold(&["shells"]);
        let (old, new, paths) = repo.build(&held, "busybox\nloksh\n", "# world: busybox loksh\n", "apply: +loksh");
        let lock = repo.at(".git/index.lock");
        std::fs::write(&lock, b"theirs").unwrap();
        let index = repo.index();
        // git itself stops at that file, with its own words
        let said = git_out(&["add", "shells"]).unwrap_err();
        assert!(said.contains("index.lock': File exists"), "{said}");
        assert_eq!(git_lock_in_the_way(), Some(git_lock_held(&lock)));

        let Err(e) = publish(&old, &new, &paths, "apply: +loksh") else { panic!("recorded past the index lock of somebody else") };
        assert_eq!(e.why, format!("{0} exists: another git command is using the repository of /etc, or one was stopped and left its lock behind (when no git command runs there any more, as root: rm {0})", lock.display()));
        assert!(e.left.is_empty());
        assert_eq!(repo.head(), old);
        assert_eq!(repo.index(), index);
        assert_eq!(std::fs::read(&lock).unwrap(), b"theirs");
        assert_eq!(repo.index_files(), ["index", "index.lock"]);

        // Their git command ends a moment later: the lock is waited for, the change recorded.
        let theirs = lock.clone();
        let done = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            std::fs::remove_file(theirs).unwrap();
        });
        assert_eq!(publish(&old, &new, &paths, "apply: +loksh").map_err(|e| e.why), Ok(Vec::new()));
        done.join().unwrap();
        assert_eq!(git_lock_in_the_way(), None);
        assert_eq!(repo.head(), new);
        repo.nothing_left();
        assert_eq!(repo.text(&["status", "--porcelain", "--untracked-files=all"]), "");
        repo.ran();
    }

    // Somebody stages a file where the commit has a directory of that name (or the
    // reverse): git would drop their entry to make room. Nothing is recorded instead.
    #[test]
    fn a_staged_file_where_the_commit_has_a_directory_stops_the_record() {
        let Some(repo) = Repo::new("a_staged_file_where_the_commit_has_a_directory") else { return };
        // the transaction makes old.conf a directory with a file in it
        std::fs::remove_file(repo.at("old.conf")).unwrap();
        std::fs::create_dir(repo.at("old.conf")).unwrap();
        repo.write("old.conf/part", b"# as the package ships it\n");
        repo.write("apk/world.lock", b"# world: busybox\n");
        let held = repo.hold(&["old.conf", "old.conf/part"]);
        let (old, new, paths) = repo.build(&held, "busybox\n", "# world: busybox\n", "apply: one file became a directory");
        // somebody stages their version of the file that was there
        let theirs = git_io(&["hash-object", "-w", "--stdin"], b"their version\n").map(|o| String::from_utf8(o).unwrap().trim().to_string()).unwrap();
        git_out(&["update-index", "--cacheinfo", &format!("100644,{theirs},old.conf")]).unwrap();
        let index = repo.index();

        let Err(e) = publish(&old, &new, &paths, "apply: one file became a directory") else { panic!("their staged entry was dropped") };
        assert_eq!(e.why, "somebody staged old.conf in /etc while this ran, where the change has old.conf/part: one name cannot be a file and a directory; what they staged is as it was");
        assert_eq!(repo.head(), old);
        assert_eq!(repo.index(), index);
        repo.nothing_left();
        // without their staging the same change is recorded, the directory in place of the file
        git_out(&["reset", "-q"]).unwrap();
        assert_eq!(publish(&old, &new, &paths, "apply: one file became a directory").map_err(|e| e.why), Ok(Vec::new()));
        assert_eq!(repo.text(&["status", "--porcelain", "--untracked-files=all"]), "");
        repo.ran();
    }

    // The index features git offers and no installed system of ours turns on: a split
    // index, index version 4, the untracked cache. The copy of the index is sound with
    // each: git reads and writes it by the same rules as the index itself.
    #[test]
    fn the_index_copy_is_sound_with_a_split_index_version_4_and_the_untracked_cache() {
        let Some(repo) = Repo::new("the_index_copy_is_sound_with_a_split_index") else { return };
        for (key, value) in [("core.splitIndex", "true"), ("core.untrackedCache", "true")] {
            git_out(&["config", key, value]).unwrap();
        }
        git_out(&["update-index", "--index-version", "4"]).unwrap();
        repo.write("motd", b"welcome\nagain\n");
        git_out(&["add", "motd"]).unwrap();
        git_out(&["commit", "-q", "-m", "theirs"]).unwrap();
        git_out(&["status"]).unwrap();
        assert_ne!(repo.text(&["rev-parse", "--shared-index-path"]), "", "the index of the scratch repository is not split");
        assert_eq!(repo.index()[4..8], [0, 0, 0, 4]);
        assert!(repo.index().windows(4).any(|w| w == b"UNTR"), "the index of the scratch repository has no untracked cache");

        repo.write("shells", b"/bin/sh\n/bin/ksh\n");
        repo.write("ksh.conf", b"# as the package ships it\n");
        std::fs::remove_file(repo.at("old.conf")).unwrap();
        repo.write("apk/world", b"busybox\nloksh\n");
        repo.write("apk/world.lock", b"# world: busybox loksh\n");
        let held = repo.hold(&["shells", "ksh.conf", "old.conf"]);
        let (old, new, paths) = repo.build(&held, "busybox\nloksh\n", "# world: busybox loksh\n", "apply: +loksh");
        repo.write("motd", b"staged by them\n");
        git_out(&["add", "motd"]).unwrap();
        assert_eq!(publish(&old, &new, &paths, "apply: +loksh").map_err(|e| e.why), Ok(Vec::new()));
        repo.nothing_left();
        assert_eq!(repo.head(), new);
        assert_eq!(repo.text(&["status", "--porcelain", "--untracked-files=all"]), "M  motd\n");
        assert_eq!(repo.entry("motd"), format!("100644 {} 0\tmotd\n", repo.oid(b"staged by them\n")));
        git_out(&["fsck", "--strict"]).unwrap();
        // git goes on with that index: a commit of theirs, and all is clean
        git_out(&["commit", "-q", "-m", "theirs again"]).unwrap();
        assert_eq!(repo.text(&["status", "--porcelain", "--untracked-files=all"]), "");
        repo.ran();
    }

    // What could not be put back is said, with the path, in place of "as it was".
    #[test]
    fn a_failed_restore_is_reported_in_place_of_as_it_was() {
        let msg = "rang apply: could not record the change in /etc: git commit-tree: refused; the packages are as they were and /etc is as it was".to_string();
        assert_eq!(after_undo(msg.clone(), &[]), msg);
        let left = ["/etc/apk/world.lock is not what it was (cannot write /etc/apk/world.lock: Is a directory (os error 21))".to_string()];
        let said = after_undo(msg, &left);
        assert_eq!(
            said,
            "rang apply: could not record the change in /etc: git commit-tree: refused; undoing it failed, the system was left changed: /etc/apk/world.lock is not what it was (cannot write /etc/apk/world.lock: Is a directory (os error 21))"
        );
        assert!(!said.contains("as it was") && !said.contains("as they were"));
    }

    #[test]
    fn a_path_list_is_short_and_printable() {
        let paths: Vec<Vec<u8>> = ["a", "b\n", "c", "d", "e"].iter().map(|p| p.as_bytes().to_vec()).collect();
        assert_eq!(path_list(&paths), "a, b\\n, c, and 2 more");
        assert_eq!(path_list(&paths[..1]), "a");
        assert!(!path_list(&[vec![0xff, b'\n', 0x1b]]).contains(['\n', '\x1b']));
    }

    #[test]
    fn the_apply_commit_is_named_after_the_world_change() {
        assert_eq!(apply_message("alpine-base\nhtop\n", "alpine-base\ntree\njq\n", (3, 4, 0)), "apply: +tree +jq -htop");
        assert_eq!(apply_message("alpine-base\nhtop\n", "htop\nalpine-base\n", (0, 0, 0)), "apply: world.lock");
        assert_eq!(apply_message("htop\n", "htop>3\n", (0, 0, 1)), "apply: 1 replaced");
        // the world file was committed by hand, or checked out: the packages are what changed
        assert_eq!(apply_message("htop\n", "htop\n", (4, 2, 0)), "apply: 4 installed, 2 removed");
        assert_eq!(apply_message("htop\n", "htop\n", (1, 0, 0)), "apply: 1 installed");
        let many: String = (0..13).map(|i| format!("p{i}\n")).collect();
        assert_eq!(apply_message("", &many, (13, 0, 0)), "apply: 13 changes to the world file");
    }

    #[test]
    fn names_become_a_json_array() {
        assert_eq!(json_names(&args(&[])), "[]");
        assert_eq!(json_names(&args(&["tree", "gtk+3.0"])), "[\"tree\",\"gtk+3.0\"]");
        assert_eq!(json_names(&args(&["a\"b"])), "[\"a\\\"b\"]");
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
