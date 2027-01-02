//! `rang rebuild` (T11.19, D11.10): a machine installed from the `/etc` repository of another
//! one. The installer does it (`installer run --from`); what of it reads the repository and
//! writes `/etc` is here, as three commands that only the installer calls, each in a root
//! that is not the running system's:
//!
//! - `look <address>`: in a small root in memory, with a git of its own. The last commit is
//!   fetched as `nobody`, everything in it is checked, and what the person has to know before
//!   saying yes is printed. What the installer needs goes into `/out`. No disk is touched.
//! - `lay [<name>...]`: in the new system, once its packages are in: `/etc` becomes that
//!   commit, but for the files of this machine (`local`). The names are packages this machine
//!   needs on top.
//! - `record <version>`: `/etc/apk/world.lock` is written, and what is this machine's own is
//!   committed on top of the history that came with the repository.
//!
//! The repository is not trusted before the person has seen the review. Whoever can write to
//! it decides who is root on the new machine: that cannot be checked away, only shown.
use crate::{backup, diff, pkg, remote, sha256, tokens, vendor, worldlock};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::os::unix::fs::{lchown, MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// Made by the installer in the roots these commands may write to: nowhere else do they run.
const MARK: &str = "/.rebuild";
/// Where `look` leaves what the installer reads, and what it is given of the medium.
const OUT: &str = "/out";
const MEDIUM: &str = "/medium";
/// Fetched into this by `NOBODY`; only its objects are taken on.
const FETCHED: &str = "/fetched";
const NOBODY: u32 = 65534;
const TIP: &str = "refs/heads/main";

/// More than any `/etc` has, and little enough for the memory of the medium.
const MAX_FILE: u64 = 16 << 20;
const MAX_TREE: u64 = 64 << 20;
const MAX_FILES: usize = 20_000;

/// A fresh installation, without the desktop: every file of its `/etc` but the keys of apk, which
/// are compared with those of the medium (a link with ` -> ` and where it leads), and the lines of those that decide who is root and what root runs. Only what
/// is not here is shown. test/rebuild.sh fails when an installation has more.
const FRESH_FILES: &str = include_str!("../data/fresh/files");
const FRESH_PASSWD: &str = include_str!("../data/fresh/passwd");
const FRESH_GROUP: &str = include_str!("../data/fresh/group");
const FRESH_INITTAB: &str = include_str!("../data/fresh/inittab");
const FRESH_CRONTAB: &str = include_str!("../data/fresh/crontab");
const FRESH_DOAS: &str = "permit persist :wheel
permit persist :wheel as root cmd /usr/libexec/os/ao-priv
permit nopass nolog :wheel as root cmd /usr/libexec/os/power-priv
";

/// Directories that are not in `FRESH_FILES`, whose files are run by root or say who may
/// be root. With those it has, none of them may be a link: what is behind it is not looked at.
const RUN_FROM: [&str; 7] = ["apk/keys", "periodic", "sudoers.d", "apk/repositories.d", "apk/commit_hooks.d", "apk/protected_paths.d", "NetworkManager/dispatcher.d"];
/// A new file whose name starts like this is named one by one, as root runs it by itself.
const RUNS: [&str; 13] = ["local.d/", "periodic/", "crontabs/", "apk/commit_hooks.d/", "sudoers.d/", "sudoers", "ld-musl-", "apk/config", "NetworkManager/dispatcher.d/", "udev/rules.d/", "kernel-hooks.d/", "network/if-", "profile.d/"];
/// Files that are read for the review: one that is a link would show where it leads instead.
const READ: [&str; 11] = ["doas.conf", "doas.d/", "sudoers", "crontabs/", "apk/keys/", "apk/repositories", "inittab", "passwd", "group", "subuid", "subgid"];

/// For every file, over what a `.gitattributes` of the repository says: git writes the bytes
/// that were looked at, and no other ones.
const ATTRIBUTES: &str = "* -text !eol -ident -filter !working-tree-encoding\n";

pub(crate) const HELP: &str = "\
usage: rang rebuild --from <bundle | directory | https address> [installer options]

Installs a machine from the /etc repository of another one: the same packages, the same
/etc, but for the files that belong to one machine (its name, disks, keys). It erases a
disk, so it runs on the live medium only, where it is the same as `installer run --from`.
The repository is one that `rang remote push system` has sent, or a file made on the old
machine with
  doas /usr/libexec/os/ao-priv etc-bundle > etc.bundle
Files of the home are not in it: rang backup.
";

/// The section of rang(1); `HELP` is the short form.
pub(crate) const MAN: &str = "\
.SH REBUILD
.B rang rebuild \\-\\-from
\\fIbundle\\fR|\\fIdirectory\\fR|\\fIhttps-address\\fR [installer options]
.PP
Installs a machine from the /etc repository of another one (the one \\fBrang remote push
system\\fR sends, or a file made with \\(lqdoas /usr/libexec/os/ao-priv etc-bundle > etc.bundle\\(rq).
It erases a disk and runs on the live medium only, as \\fBinstaller run \\-\\-from\\fR; \\fBinstaller
help\\fR lists the options and the keys of the answers file. The new machine has the packages of
/etc/apk/world.lock and the /etc of the last commit, and its history.
.PP
Its own are the host name, which has to be given, /etc/fstab, /etc/crypttab, the kernel command
line, the machine id, the SSH host keys and the keys the boot image is signed with. No password is in
the repository: that of the account is given to the installer, every other account is locked. git
keeps no modes and owners, so a file no package brings can be read by every account; the
installer names those files. Files of the home and the vault are not in it.
.PP
Whoever can write to the repository decides who is root on the new machine. Before a disk is
touched the last commit is checked (kinds of files, names, sizes, that it is an /etc of this
system, no secret in any commit) and shown: which accounts, members of groups, rules of doas,
lines of inittab and of root's crontab, services, package sources and keys a fresh installation
does not have, and which files, by name. What is in scripts and settings is not compared; the files
that differ are named when the packages are in, before the first start. The install goes on after a yes on the terminal, or with the id of that
commit (\\-\\-from\\-commit). Packages are checked with the keys of the medium and those pinned in
\\fBrang\\fR; keys only the repository brings count with \\-\\-from\\-keys yes. When a version of
world.lock is gone from its source the install is refused; with \\-\\-from\\-packages newest it takes
the versions of today, and says that world.lock is another one.
";

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words[..] {
        ["--help"] => {
            let _ = write!(out, "{HELP}");
            return 0;
        }
        ["look", from] if Path::new(MARK).exists() => look(from, out),
        ["lay", ref more @ ..] if Path::new(MARK).exists() => lay(more, out),
        ["record", version] if Path::new(MARK).exists() => record(version, out),
        [] => {
            let _ = write!(err, "{HELP}");
            return 2;
        }
        _ if Path::new("/usr/sbin/installer").exists() => Err(format!("cannot start the installer: {}", Command::new("/usr/sbin/installer").arg("run").args(args).exec())),
        _ => Err("a machine is installed from the live medium: start it, then installer run --from <bundle | directory | https address>".into()),
    };
    done.map_or_else(
        |e| {
            let _ = writeln!(err, "rang rebuild: {e}");
            1
        },
        |()| 0,
    )
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).into_owned()
}

/// What git or a repository says, for a terminal: nothing in it moves the cursor or turns the
/// line around, and nothing is there unseen.
fn shown(s: &str) -> String {
    let unseen = |c| matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{e0000}'..='\u{e0fff}');
    let odd = |c: char| c.is_control() || unseen(c);
    s.chars().map(|c| if odd(c) { '?' } else { c }).collect()
}

fn write(path: &str, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("cannot write {path}: {e}"))
}

fn done(c: &mut Command, what: &str) -> Result<String, String> {
    let o = c.stdin(Stdio::null()).output().map_err(|e| format!("{what}: {e}"))?;
    if o.status.success() { Ok(text(o.stdout)) } else { Err(format!("{what}: {}", shown(&text(o.stderr).split_whitespace().collect::<Vec<_>>().join(" ")))) }
}

/// A file or a link of the commit.
#[derive(Debug, PartialEq)]
struct Entry {
    mode: String,
    size: u64,
    path: String,
}

/// `git ls-tree -r -l -z`: `<mode> <type> <id> <size>\t<path>`. What is not a file has `-` for a size.
fn entries(listing: &[u8]) -> Result<Vec<Entry>, String> {
    listing
        .split(|b| *b == 0)
        .filter(|l| !l.is_empty())
        .map(|line| {
            let line = std::str::from_utf8(line).map_err(|_| format!("a name in it is not UTF-8: {}", shown(&String::from_utf8_lossy(line))))?;
            let (head, path) = line.split_once('\t').ok_or("git ls-tree: no path")?;
            let mode = head.split(' ').next().unwrap_or("");
            let size = head.rsplit(' ').next().and_then(|s| s.parse().ok()).unwrap_or(0);
            Ok(Entry { mode: mode.into(), size, path: path.into() })
        })
        .collect()
}

/// The files of `/etc` that are written by this program or the installer after the tree is
/// laid: neither they nor a directory above them may be a link that leads elsewhere. An `x` at the
/// end stands for any file of that directory.
fn written(product: &str) -> Vec<String> {
    let fixed = ["hostname", "inittab", "timezone", "keymap/x", "fstab", "crypttab", "kernel/cmdline", "apk/world", "apk/world.lock", "conf.d/loadkmap", "runlevels/boot/x", "init.d/x"];
    let secret = ["shadow", "machine-id", "ssh/x", "iwd/x", "NetworkManager/system-connections/x"];
    fixed.iter().chain(&secret).map(|p| p.to_string()).chain([format!("{product}/secrets/x")]).collect()
}

/// The names of a fresh `/etc`, and where those lead that are links.
fn fresh_files(product: &str) -> BTreeMap<String, Option<String>> {
    let named = |l: &str| l.replace("@PRODUCT_ID@", product);
    FRESH_FILES.lines().map(|l| l.split_once(" -> ").map_or_else(|| (named(l), None), |(path, to)| (named(path), Some(named(to))))).collect()
}

/// The directories above a path, the nearest first.
fn above(path: &str) -> impl Iterator<Item = &str> {
    path.rmatch_indices('/').map(|(i, _)| &path[..i])
}

/// Why this tree is not laid over an `/etc`, whatever the person says. Empty: nothing against it.
fn refusals(tree: &[Entry], product: &str) -> Vec<String> {
    let mut no = Vec::new();
    for e in tree {
        let name = shown(&e.path);
        match e.mode.as_str() {
            "100644" | "100755" | "120000" => {}
            "160000" => no.push(format!("{name} is a repository of its own (a submodule)")),
            other => no.push(format!("{name} has the mode {}, which is no file and no link of git's", shown(other))),
        }
        let odd = |c: &str| c.is_empty() || c == "." || c == ".." || c.eq_ignore_ascii_case(".git") || c.len() > 255;
        if e.path.chars().any(char::is_control) || e.path.split('/').any(odd) {
            no.push(format!("{name}: not a name for a file of /etc"));
        }
        if e.size > MAX_FILE {
            no.push(format!("{name} has {} MiB", e.size >> 20));
        }
    }
    let total: u64 = tree.iter().map(|e| e.size).sum();
    if total > MAX_TREE || tree.len() > MAX_FILES {
        no.push(format!("it has {} files with {} MiB", tree.len(), total >> 20));
    }
    let links: BTreeSet<&str> = tree.iter().filter(|e| e.mode == "120000").map(|e| e.path.as_str()).collect();
    for path in written(product) {
        for p in std::iter::once(path.as_str()).chain(above(&path)).filter(|p| links.contains(p)) {
            no.push(format!("{p} is a link, where the installation writes"));
        }
    }
    let fresh = fresh_files(product);
    let dirs: BTreeSet<&str> = fresh.keys().flat_map(|p| above(p)).chain(RUN_FROM).chain(RUN_FROM.iter().flat_map(|p| above(p))).collect();
    for p in &links {
        if no.iter().any(|n| n.starts_with(&format!("{p} is a link"))) {
            continue;
        }
        if dirs.contains(p) {
            no.push(format!("{} is a link, where an /etc has a directory", shown(p)));
        } else if READ.iter().any(|r| p == r || r.ends_with('/') && p.starts_with(r) || *r == "apk/repositories" && p.starts_with("apk/repositories.d/")) {
            no.push(format!("{} is a link, where it is decided who is root", shown(p)));
        }
    }
    // A file in place of a directory, or the other way round: git would take away what is there, with
    // all that is below it (a directory `fstab`, and a file `ssh` over the host keys), when the disk
    // is erased already.
    let written = written(product);
    let has_dir = |p: &str| dirs.contains(p) || written.iter().any(|w| above(w).any(|d| d == p));
    let has_file = |p: &str| p == "localtime" || local(p) || written.iter().any(|w| w == p && !w.ends_with("/x"));
    for e in tree {
        if e.mode != "120000" && has_dir(&e.path) {
            no.push(format!("{} is a file, where an /etc has a directory", shown(&e.path)));
        }
        no.extend(above(&e.path).filter(|p| has_file(p)).last().map(|p| format!("{} is a directory, where an /etc has a file", shown(p))));
    }
    no.sort();
    no.dedup();
    let needed = ["apk/world", "apk/world.lock", "apk/repositories", "passwd", "group", "inittab", "conf.d/os-greetd", ".gitignore"];
    let policy = format!("{product}/priv.policy");
    let files: BTreeSet<&str> = tree.iter().filter(|e| e.mode != "120000").map(|e| e.path.as_str()).collect();
    let missing: Vec<&str> = needed.into_iter().chain([policy.as_str()]).filter(|p| !files.contains(p)).collect();
    if !missing.is_empty() {
        no.push(format!("it is not the /etc of an installed {product}: no {}", missing.join(", ")));
    }
    no
}

#[derive(Debug, PartialEq)]
struct Account {
    name: String,
    uid: u32,
    gid: u32,
    home: String,
    shell: String,
}

/// The lines of a file as the C library, doas, init, cron and apk see them: only a line feed
/// ends one.
fn rows(text: &str) -> impl Iterator<Item = &str> {
    text.strip_suffix('\n').unwrap_or(text).split('\n')
}

/// A number of an account or a group, written the one way every program reads alike.
fn number(s: &str) -> Option<u32> {
    let plain = !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) && (s == "0" || !s.starts_with('0'));
    s.parse().ok().filter(|n| plain && *n < 1 << 31)
}

fn plain_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && !s.starts_with(['-', '.']) && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

/// `/etc/passwd`. A line that would let somebody in without a password, or that another program
/// could read otherwise, is an error.
fn accounts(passwd: &str) -> Result<Vec<Account>, String> {
    let mut all: Vec<Account> = Vec::new();
    for (n, line) in rows(passwd).enumerate() {
        let odd = |why: &str| format!("passwd, line {}: {why}", n + 1);
        let f: Vec<&str> = line.split(':').collect();
        let [name, password, uid, gid, _, home, shell] = f[..] else { return Err(odd("not seven fields")) };
        if !plain_name(name) {
            return Err(odd("not a name for an account"));
        }
        if password != "x" {
            return Err(odd(&format!("the password of {name} is not in shadow, where it belongs")));
        }
        let (Some(uid), Some(gid)) = (number(uid), number(gid)) else { return Err(odd("no number for the account or its group")) };
        if all.iter().any(|a| a.name == name) {
            return Err(odd(&format!("{name} is there twice")));
        }
        // More than one root is shown, not refused; for any other number `adduser` would refuse the second.
        if let Some(a) = all.iter().find(|a| a.uid == uid && uid != 0) {
            return Err(odd(&format!("{name} has the number of {}", a.name)));
        }
        all.push(Account { name: name.into(), uid, gid, home: home.into(), shell: shell.into() });
    }
    if !all.iter().any(|a| a.name == "root" && a.uid == 0) {
        return Err("passwd has no root".into());
    }
    Ok(all)
}

/// The one account of the system (D11.1), by the uid the login on the first console is for.
fn the_account<'a>(all: &'a [Account], greetd: &str) -> Result<&'a Account, String> {
    let uid = greetd.lines().find_map(|l| l.strip_prefix("login_uid=")).and_then(|u| u.trim().parse::<u32>().ok());
    let account = all.iter().find(|a| Some(a.uid) == uid && a.uid >= 1000).ok_or("conf.d/os-greetd names no account of passwd for the login")?;
    let plain = account.home.strip_prefix("/home/").is_some_and(plain_name);
    if plain { Ok(account) } else { Err(format!("the home of {} is not a directory of /home", account.name)) }
}

#[derive(Debug)]
struct Group {
    name: String,
    gid: u32,
    members: Vec<String>,
}

/// `/etc/group`. Who is in a group goes by its number: a name or a number that is there twice
/// is an error, and so is another name for the group of root.
fn groups(group: &str) -> Result<Vec<Group>, String> {
    let mut all: Vec<Group> = Vec::new();
    for (n, line) in rows(group).enumerate() {
        let odd = |why: &str| format!("group, line {}: {why}", n + 1);
        let f: Vec<&str> = line.split(':').collect();
        let [name, _, gid, members] = f[..] else { return Err(odd("not four fields")) };
        let Some(gid) = number(gid).filter(|_| plain_name(name)) else { return Err(odd("not a name and a number for a group")) };
        if let Some(g) = all.iter().find(|g| g.name == name || g.gid == gid) {
            return Err(odd(&format!("{name} ({gid}) is there already, as {} ({})", g.name, g.gid)));
        }
        if (gid == 0) != (name == "root") {
            return Err(odd("the group with the number 0 is root, and no other one"));
        }
        all.push(Group { name: name.into(), gid, members: members.split(',').filter(|m| !m.is_empty()).map(String::from).collect() });
    }
    Ok(all)
}

/// Who is in which group, by the lines of `group` and by the group each account has in `passwd`.
fn members(all: &[Account], groups: &[Group]) -> BTreeSet<(String, String)> {
    let listed = groups.iter().flat_map(|g| g.members.iter().map(|m| (g.name.clone(), m.clone())));
    let own = all.iter().map(|a| (groups.iter().find(|g| g.gid == a.gid).map_or(a.gid.to_string(), |g| g.name.clone()), a.name.clone()));
    listed.chain(own).collect()
}

/// An entry of the world file, as a word for apk: nothing a shell or apk's own options could
/// take for something else (a name with `.apk` in it is a file to apk).
fn world_word(w: &str) -> bool {
    !w.contains(".apk") && w.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '!' || c == '.' || c == '_') && w.bytes().all(|c| c.is_ascii_alphanumeric() || b"!._+-@=<>~:/".contains(&c))
}

/// What the medium knows of a fresh installation, for `unusual`.
struct Medium {
    repositories: String,
    policy: Vec<u8>,
    keys: Vec<Vec<u8>>,
}

/// The files and links of the commit; a link with where it leads.
type Files<'a> = BTreeMap<&'a str, Option<String>>;

/// Where this `/etc` says more than a fresh installation about who is root, what root runs and
/// where packages come from. `read` gives a file of the commit. Whole lines are compared, as they
/// are: whatever is not a line of a fresh installation is shown. What scripts and settings say is
/// not compared, and `look` says so.
fn unusual(files: &Files, read: &dyn Fn(&str) -> Vec<u8>, all: &[Account], groups: &[Group], account: &Account, medium: &Medium, product: &str) -> Vec<String> {
    let mut found = Vec::new();
    // Lines of a file that are neither fresh nor, from their first character on, a comment.
    let more = |path: &str, fresh: &str| -> Vec<String> { rows(&text(read(path))).filter(|l| !l.is_empty() && !l.starts_with('#') && !fresh.lines().any(|f| f == *l)).map(shown).collect() };

    let fresh_all = accounts(FRESH_PASSWD).unwrap_or_default();
    for a in all {
        let usual = if a.name == account.name { a.shell == "/bin/bash" } else { fresh_all.iter().any(|f| f.name == a.name && f.shell == a.shell) };
        let no_login = ["/sbin/nologin", "/bin/false"].contains(&a.shell.as_str());
        if a.uid == 0 && a.name != "root" {
            found.push(format!("the account {} is root (uid 0)", a.name));
        } else if a.name == "root" && (!usual || a.home != "/root") {
            found.push(format!("root has the home {} and the shell {}", shown(&a.home), shown(&a.shell)));
        } else if a.name == account.name && !usual {
            found.push(format!("the shell of {} is {}", a.name, shown(&a.shell)));
        } else if !usual && !no_login {
            found.push(format!("a second account that can log in: {} (it gets no password here)", a.name));
        }
    }
    let fresh_groups = self::groups(FRESH_GROUP).unwrap_or_default();
    let usual = members(&fresh_all, &fresh_groups);
    for (group, member) in members(all, groups) {
        // An account in a group of its own name, made for it: what every package does.
        let own = group == member && !fresh_groups.iter().any(|g| g.name == group);
        if !own && !(group == "wheel" && member == account.name) && !usual.contains(&(group.clone(), member.clone())) {
            found.push(format!("{} is in the group {group}", shown(&member)));
        }
    }
    let fresh = fresh_files(product);
    for (path, to) in files {
        let under = |dir: &str| path.strip_prefix(dir).filter(|rest| !rest.is_empty());
        let as_fresh = fresh.get(*path) == Some(to);
        if *path == "doas.conf" || under("doas.d/").is_some() {
            found.extend(more(path, FRESH_DOAS).iter().map(|rule| format!("a rule in {}: {rule}", shown(path))));
        } else if let Some(service) = under("runlevels/") {
            if !as_fresh {
                let name = service.rsplit('/').next().unwrap_or(service);
                let odd = to.as_ref().filter(|to| **to != format!("/etc/init.d/{name}")).map(|to| format!(" (a link to {})", shown(to))).unwrap_or_default();
                found.push(format!("a service that starts: {}{odd}", shown(service)));
            }
        } else if let Some(name) = under("apk/keys/") {
            let key = read(path);
            if !medium.keys.contains(&key) {
                let whose = if vendors_key(name, &key) { "pinned in rang" } else { "NOT a key of this medium" };
                found.push(format!("a key packages may be signed with: {}, {whose} (sha256 {})", shown(name), sha256::hex(&key)));
            }
        } else if *path == "apk/repositories" || under("apk/repositories.d/").is_some() {
            found.extend(more(path, &medium.repositories).iter().map(|source| format!("a source of packages: {source}")));
        } else if *path == "crontabs/root" {
            found.extend(more(path, FRESH_CRONTAB).iter().map(|line| format!("root runs, by {path}: {line}")));
        } else if *path == "inittab" {
            found.extend(more(path, FRESH_INITTAB).iter().map(|line| format!("root runs, by {path}: {line}")));
        } else if *path == "subuid" || *path == "subgid" {
            // Numbers a container of an account may use: those of the system would make it root.
            for line in more(path, "") {
                let f: Vec<&str> = line.split(':').collect();
                if f.len() != 3 || number(f[1]).is_none_or(|first| first < 100_000) || number(f[2]).is_none_or(|count| count > 1 << 30) {
                    found.push(format!("numbers of the system for a container, in {path}: {line}"));
                }
            }
        } else if *path == format!("{product}/priv.policy") {
            if read(path) != medium.policy {
                found.push(format!("{path}: what rang priv may do is not what this medium ships"));
            }
        } else if !as_fresh && RUNS.iter().any(|r| path.starts_with(r)) {
            found.push(format!("{}: root runs or obeys it, and it is not in a fresh installation", leads(path, to)));
        }
    }
    found
}

/// A name, and for a link where it leads.
fn leads(path: &str, to: &Option<String>) -> String {
    to.as_ref().map_or_else(|| shown(path), |to| format!("{} -> {}", shown(path), shown(to)))
}

/// Every name a fresh installation does not have, but for keys (`unusual` has them): a directory it does not have as one word, with
/// the number of files in it.
fn new_names(files: &Files, product: &str) -> Vec<String> {
    let fresh = fresh_files(product);
    let dirs: BTreeSet<&str> = fresh.keys().flat_map(|p| above(p)).collect();
    let (mut names, mut new_dirs) = (Vec::new(), BTreeMap::<&str, usize>::new());
    for (path, to) in files.iter().filter(|(path, to)| fresh.get(**path) != Some(to) && !path.starts_with("apk/keys/")) {
        match above(path).filter(|d| !dirs.contains(d)).last() {
            Some(dir) => *new_dirs.entry(dir).or_default() += 1,
            None => names.push(leads(path, to)),
        }
    }
    names.extend(new_dirs.iter().map(|(dir, n)| format!("{}/ ({n})", shown(dir))));
    names.sort();
    names
}

fn vendors_key(name: &str, key: &[u8]) -> bool {
    vendor::VENDORS.iter().any(|v| v.key_name == name && v.verify(key, name).is_ok())
}

/// `shadow` for the accounts of the repository: nobody has a password.
fn locked(all: &[Account], but: &str) -> String {
    all.iter().filter(|a| a.name != but).map(|a| format!("{}:!::0:::::\n", a.name)).collect()
}

/// `.git` is copied to the new system with this in it.
fn attributes(etc: &str) -> Result<(), String> {
    let info = format!("{etc}/.git/info");
    std::fs::create_dir_all(&info).map_err(|e| format!("{info}: {e}")).and_then(|()| write(&format!("{info}/attributes"), ATTRIBUTES.as_bytes()))
}

/// Fetches the last commit into the repository of this root, as `nobody`.
fn fetch(from: &str) -> Result<(), String> {
    let here = match remote::address(from)? {
        remote::Address::Path => true,
        remote::Address::Https => false,
        remote::Address::Ssh { .. } => {
            return Err("there is no ssh on this medium: give the https address, or a bundle of the repository on a stick (git bundle create etc.bundle main)".into())
        }
    };
    let source = if here { "/from" } else { from };
    let git = || {
        let mut c = Command::new("git");
        c.uid(NOBODY).gid(NOBODY).current_dir("/").env_clear();
        c.envs([("PATH", "/usr/bin:/bin"), ("LC_ALL", "C"), ("HOME", "/nonexistent"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null")]);
        for name in ["https_proxy", "HTTPS_PROXY", "no_proxy", "NO_PROXY"] {
            c.envs(std::env::var_os(name).map(|v| (name, v)));
        }
        c
    };
    std::fs::create_dir(FETCHED).and_then(|()| lchown(FETCHED, Some(NOBODY), Some(NOBODY))).map_err(|e| format!("{FETCHED}: {e}"))?;
    done(git().args(["init", "-q", "--bare", FETCHED]), "git init")?;
    // A bundle that root of the old machine wrote has a HEAD and no branch.
    let tip = if here && !done(git().args(["ls-remote", source]), "it cannot be read")?.lines().any(|l| l.ends_with("\trefs/heads/main")) { "HEAD" } else { TIP };
    let mut c = git();
    c.args(["-C", FETCHED, "-c", "protocol.allow=never", "-c", "protocol.https.allow=always", "-c", "protocol.file.allow=always"]);
    c.args(["-c", "transfer.fsckObjects=true", "-c", "fetch.unpackLimit=1", "-c", "maintenance.auto=false"]);
    // The login is for this server and no other one it could send us to.
    c.args(["-c", "http.followRedirects=false", "-c", "http.lowSpeedLimit=100", "-c", "http.lowSpeedTime=60"]);
    if Path::new("/login").exists() {
        let host: String = from.split_inclusive('/').take(3).collect();
        // The login is in a file: not in the arguments, which every program can read.
        c.arg("-c").arg(format!("credential.{}.helper=!f() {{ busybox cat /login; }}; f", host.trim_end_matches('/'))).env("GIT_TERMINAL_PROMPT", "0");
    }
    c.args(["fetch", "-q", "--no-tags", "--no-write-fetch-head", source, &format!("+{tip}:{TIP}")]);
    done(&mut c, "it cannot be fetched")?;
    let id = done(git().args(["-C", FETCHED, "rev-parse", "--verify", &format!("{TIP}^{{commit}}")]), "git rev-parse")?;
    // From here on root reads: the objects are taken, and no setting of what nobody wrote.
    done(pkg::git().args(["init", "-q", "-b", "main", "--shared=0600"]), "git init")?;
    attributes("/etc")?;
    done(pkg::git().args(["config", "user.name", &format!("{} installer", pkg::product_id())]), "git config")?;
    done(pkg::git().args(["config", "user.email", &format!("installer@{}.invalid", pkg::product_id())]), "git config")?;
    let packs = "/etc/.git/objects/pack";
    for file in std::fs::read_dir(format!("{FETCHED}/objects/pack")).map_err(|e| format!("{FETCHED}: {e}"))?.flatten() {
        let to = format!("{packs}/{}", file.file_name().to_string_lossy());
        std::fs::rename(file.path(), &to).and_then(|()| lchown(&to, Some(0), Some(0))).map_err(|e| format!("{to}: {e}"))?;
    }
    done(pkg::git().args(["update-ref", TIP, id.trim()]), "git update-ref")?;
    std::fs::remove_dir_all(FETCHED).map_err(|e| format!("{FETCHED}: {e}"))
}

const COMPARED: &str = "accounts and their shells, members of groups, rules of doas, the lines of inittab and of root's crontab, services that start, sources of packages and their keys, numbers for containers, rang priv, and the names of files that root runs by themselves";
const NOT_COMPARED: &str = "what is IN scripts and settings (init.d, conf.d, profile, pam.d, udev, ssh and all others). Whoever wrote them can be root by them. Those that differ are named when the packages are in";

fn look(from: &str, out: &mut dyn Write) -> Result<(), String> {
    fetch(from)?;
    let product = pkg::product_id();
    let git = |args: &[&str]| pkg::git_out(args).map(text);
    // The history is read whole below: nothing in it may be larger than the memory.
    if git(&["cat-file", "--batch-all-objects", "--batch-check=%(objectsize)"])?.lines().any(|s| s.parse::<u64>().map_or(true, |s| s > MAX_FILE)) {
        return Err(format!("its history has a file of more than {} MiB", MAX_FILE >> 20));
    }
    let tree = entries(&pkg::git_out(&["ls-tree", "-r", "-l", "-z", "--full-tree", TIP])?)?;
    let no = refusals(&tree, &product);
    if !no.is_empty() {
        return Err(format!("nothing is installed from this repository:\n  {}", no.join("\n  ")));
    }
    // What git cannot show is not nothing: the review ends with it.
    let failed = RefCell::new(None);
    let read = |path: &str| {
        pkg::git_out(&["cat-file", "blob", &format!("{TIP}:{path}")]).unwrap_or_else(|e| {
            failed.replace(Some(format!("{}: {e}", shown(path))));
            Vec::new()
        })
    };
    let of = |path: &str| text(read(path));

    // Which files hold keys of disks is said by its own crypttab.
    write("/etc/crypttab", &if tree.iter().any(|e| e.path == "crypttab") { read("crypttab") } else { Vec::new() })?;
    let mut secret: Vec<String> = diff::ever_secret(TIP)?.into_iter().map(|(path, kind)| format!("{}: {kind}", shown(&path))).collect();
    secret.extend(tokens::in_history(&pkg::git, TIP)?);
    if !secret.is_empty() {
        return Err(format!("a commit of this repository has secrets, which are known to everybody who could read it:\n  {}\nmake its history anew on the old machine (rang remote says how), and change them", secret.join("\n  ")));
    }

    let lock = worldlock::parse(&of("apk/world.lock")).map_err(|e| format!("apk/world.lock: {e}"))?;
    let world = worldlock::world_entries(&of("apk/world"), &[], pkg::world_name);
    if lock.world != world {
        return Err("apk/world.lock is not of the apk/world beside it: on the old machine, rang apply puts that right".into());
    }
    if let Some(odd) = world.iter().find(|w| !world_word(w)).or(lock.pkgs.iter().map(|p| &p.name).find(|n| !world_word(n))) {
        return Err(format!("apk/world: not a package: {}", shown(odd)));
    }
    let passwd = of("passwd");
    let all = accounts(&passwd)?;
    let account = the_account(&all, &of("conf.d/os-greetd"))?;
    let group = of("group");
    let groups = groups(&group)?;
    let own = groups.iter().find(|g| g.gid == account.gid).map(|g| g.name.clone()).ok_or("group: the account has no group")?;
    let shadow = groups.iter().find(|g| g.name == "shadow").map_or(0, |g| g.gid);

    let keys = |dir: &str| -> Vec<Vec<u8>> { std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| std::fs::read(f.path()).ok()).collect() };
    let medium = Medium {
        repositories: std::fs::read_to_string(format!("{MEDIUM}/repositories")).unwrap_or_default(),
        policy: include_bytes!("../data/priv/priv.policy").to_vec(),
        keys: keys(&format!("{MEDIUM}/keys")),
    };
    let files: Files = tree.iter().map(|e| (e.path.as_str(), (e.mode == "120000").then(|| of(&e.path)))).collect();
    // The vendors' keys are known by their sum; any other one is for the person to allow.
    for path in files.keys().filter(|p| p.starts_with("apk/keys/")) {
        let (name, key) = (&path["apk/keys/".len()..], read(path));
        if !medium.keys.contains(&key) {
            let dir = if vendors_key(name, &key) { "keys" } else { "foreign" };
            write(&format!("{OUT}/{dir}/{}", name.replace('/', "_")), &key)?;
        }
    }
    let id = git(&["rev-parse", TIP])?;
    let but_the_account: String = rows(&passwd).filter(|l| l.split(':').next() != Some(&account.name)).map(|l| format!("{l}\n")).collect();
    write(&format!("{OUT}/commit"), id.as_bytes())?;
    write(&format!("{OUT}/account"), format!("{} {} {own} {}\n", account.name, account.uid, account.home).as_bytes())?;
    write(&format!("{OUT}/passwd"), but_the_account.as_bytes())?;
    write(&format!("{OUT}/group"), group.as_bytes())?;
    write(&format!("{OUT}/shadow"), locked(&all, &account.name).as_bytes())?;
    std::fs::set_permissions(format!("{OUT}/shadow"), std::fs::Permissions::from_mode(0o640)).and_then(|()| lchown(format!("{OUT}/shadow"), Some(0), Some(shadow))).map_err(|e| format!("{OUT}/shadow: {e}"))?;
    write(&format!("{OUT}/repositories"), &read("apk/repositories"))?;
    write(&format!("{OUT}/world"), world.iter().map(|w| format!("{w}\n")).collect::<String>().as_bytes())?;
    // The checksum says which build it is, not only which version; apk checks it like the signature.
    write(&format!("{OUT}/pins"), lock.pkgs.iter().map(|p| format!("{}><{}\n", p.name, p.checksum)).collect::<String>().as_bytes())?;
    write(&format!("{OUT}/locked"), lock.pkgs.iter().map(|p| format!("{} {}-{}\n", p.name, p.name, p.version)).collect::<String>().as_bytes())?;

    let mut say = |line: String| writeln!(out, "{line}").map_err(|e| e.to_string());
    say(format!("  repository: {}", shown(from)))?;
    say(format!("  its last commit: {}", id.trim()))?;
    // Cut, so that nobody writes further lines of this review into it with blanks.
    let subject: String = shown(git(&["log", "-1", "--format=%s", TIP])?.trim()).chars().take(72).collect();
    say(format!("    {}, one of {}: \"{subject}\"", git(&["log", "-1", "--format=%cd", "--date=iso", TIP])?.trim(), git(&["rev-list", "--count", TIP])?.trim()))?;
    say(format!("  packages: {} in its world.lock; the account: {}", lock.pkgs.len(), account.name))?;
    say(format!("  packages it asks for: {}", world.iter().map(String::as_str).collect::<Vec<_>>().join(" ")))?;
    say("  no file with a secret and no token was found in its history".into())?;
    let first = git(&["rev-list", "--max-parents=0", TIP])?.lines().last().unwrap_or("").to_string();
    let changed = git(&["diff-tree", "-r", "-z", "--no-renames", "--name-only", &first, TIP])?;
    let changed: Vec<String> = changed.split('\0').filter(|p| !p.is_empty()).map(shown).collect();
    let or_none = |names: Vec<String>| if names.is_empty() { "none".into() } else { names.join(" ") };
    say(format!("  files changed since its first commit, by its own word: {}", or_none(changed)))?;
    say(format!("  files that a fresh installation (without the desktop) does not have: {}", or_none(new_names(&files, &product))))?;
    let more = unusual(&files, &read, &all, &groups, account, &medium, &product);
    if let Some(e) = failed.take() {
        return Err(e);
    }
    // The last thing that is said, where a long list above does not push it off the screen.
    say(format!("  compared with a fresh installation: {COMPARED}"))?;
    say(if more.is_empty() { "  nothing there is new".into() } else { "  NEW there:".into() })?;
    for line in more {
        say(format!("    {line}"))?;
    }
    say(format!("  NOT compared: {NOT_COMPARED}"))
}

/// Whether a file of `/etc` (its path below it) belongs to one machine: what a restore of a
/// backup leaves alone, and the name, which is asked for.
fn local(path: &str) -> bool {
    path == "hostname" || backup::stays(&format!("/etc/{path}"))
}

/// The mode of a file that git has written anew: the one it had, with git's word on whether
/// it is a program.
fn mode(had: u32, program: bool) -> u32 {
    let had = had & 0o777;
    if program { had | (had >> 2 & 0o111) } else { had & !0o111 }
}

/// Every file on the disk has the bytes of its blob: what was looked at is what was written.
fn same_bytes(commit: &str) -> Result<(), String> {
    let listing = pkg::git_out(&["ls-tree", "-r", "-z", commit]).map(text)?;
    // `<mode> <type> <id>\t<path>`; the names have no line feed, or `look` had refused them.
    let files: Vec<(&str, &str)> = listing.split('\0').filter(|l| l.starts_with("100")).filter_map(|l| l.split_once('\t')).map(|(head, path)| (head.rsplit(' ').next().unwrap_or(""), path)).collect();
    let names: String = files.iter().map(|(_, path)| format!("./{path}\n")).collect();
    let ids = text(pkg::git_io(&["hash-object", "--no-filters", "--stdin-paths"], names.as_bytes())?);
    let ids: Vec<&str> = ids.lines().collect();
    if ids.len() != files.len() {
        return Err("git hash-object did not read every file of /etc".into());
    }
    let other: Vec<String> = files.iter().zip(&ids).filter(|((id, _), now)| id != *now).map(|((_, path), _)| shown(path)).collect();
    if other.is_empty() { Ok(()) } else { Err(format!("git wrote other bytes than the commit has: {}", other.join(" "))) }
}

fn lay(more: &[&str], out: &mut dyn Write) -> Result<(), String> {
    let etc = |path: &str| format!("/etc/{path}");
    // The world first, so that apk takes out what the installer needed and the other machine
    // did not have, before /etc is what it was there.
    let mut world = pkg::head_world()?;
    for name in more {
        world += &format!("{name}\n");
    }
    write("/etc/apk/world", world.as_bytes())?;
    done(Command::new("apk").args(["--no-network", "--repositories-file", "/dev/null", "add"]), "apk")?;

    pkg::git_out(&["reset", "-q", "--mixed", TIP])?;
    let differs = pkg::git_out(&["diff-files", "-z", "--no-renames", "--name-status"])?;
    let mut words = differs.split(|b| *b == 0).map(|w| String::from_utf8_lossy(w).into_owned());
    let (mut kept, mut modes, mut changed, mut new) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    while let (Some(how), Some(path)) = (words.next(), words.next()) {
        let had = std::fs::symlink_metadata(etc(&path)).ok().filter(|m| m.is_file());
        if local(&path) {
            let bytes = had.as_ref().and_then(|_| std::fs::read(etc(&path)).ok());
            kept.push((path, had, bytes));
            continue;
        }
        if let Some(had) = had {
            modes.push((path.clone(), had));
        }
        if how == "D" { new.push(path) } else { changed.push(path) }
    }
    pkg::git_out(&["reset", "-q", "--hard", TIP])?;
    same_bytes(TIP)?;
    for (path, had) in modes {
        let now = std::fs::symlink_metadata(etc(&path)).map_err(|e| format!("/etc/{path}: {e}"))?;
        if now.is_file() {
            lchown(etc(&path), Some(had.uid()), Some(had.gid()))
                .and_then(|()| std::fs::set_permissions(etc(&path), std::fs::Permissions::from_mode(mode(had.mode(), now.mode() & 0o100 != 0))))
                .map_err(|e| format!("/etc/{path}: {e}"))?;
        }
    }
    for (path, had, bytes) in &kept {
        let _ = std::fs::remove_file(etc(path));
        if let (Some(had), Some(bytes)) = (had, bytes) {
            write(&etc(path), bytes)?;
            std::fs::set_permissions(etc(path), std::fs::Permissions::from_mode(had.mode() & 0o777)).map_err(|e| format!("/etc/{path}: {e}"))?;
        }
    }
    let mut gone = Vec::new();
    let others: BTreeSet<Vec<u8>> = pkg::git_out(&["ls-files", "-z", "--others", "--exclude-standard"])?.split(|b| *b == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect();
    let secret = diff::never_commit(&others);
    for path in others.iter().filter(|p| !secret.contains(p)) {
        let path = String::from_utf8_lossy(path).into_owned();
        if !local(&path) {
            std::fs::remove_file(etc(&path)).map_err(|e| format!("/etc/{path}: {e}"))?;
            gone.push(path);
        }
    }
    // What its .gitignore names is not in any commit: nobody can say what the other machine had there.
    let ignored: BTreeSet<Vec<u8>> = pkg::git_out(&["ls-files", "-z", "--others", "--ignored", "--exclude-standard"])?.split(|b| *b == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect();
    let secret = diff::never_commit(&ignored);
    let ignored: Vec<String> = ignored.iter().filter(|p| !secret.contains(p)).map(|p| String::from_utf8_lossy(p).into_owned()).filter(|p| !local(p)).collect();
    if !more.is_empty() {
        write("/etc/apk/world", world.as_bytes())?;
    }
    let mut say = |line: String| writeln!(out, "{line}").map_err(|e| e.to_string());
    say("/etc is that of the repository. Compared with a fresh installation of the same packages:".into())?;
    for (what, paths) in [("other content", &changed), ("only in the repository", &new), ("not in the repository, removed", &gone), ("named by its .gitignore, as this installation has it", &ignored)] {
        if !paths.is_empty() {
            say(format!("  {what}: {}", shown(&paths.join(" "))))?;
        }
    }
    if !new.is_empty() {
        say("  git keeps no modes and owners: a file that is only in the repository can be read by every account here (chmod, if it should not)".into())?;
    }
    let ours: Vec<&str> = kept.iter().map(|(path, ..)| path.as_str()).collect();
    say(format!("  this machine's own: {}; what the other one had: git -C /etc show {}:<file>", ours.join(" "), &pkg::git_out(&["rev-parse", TIP]).map(text)?[..12]))
}

fn record(version: &str, out: &mut dyn Write) -> Result<(), String> {
    let old = pkg::git_out(&["cat-file", "blob", &format!("{TIP}:apk/world.lock")]).map(text)?;
    let world = pkg::read_world()?;
    let new = worldlock::render(&worldlock::world_entries(&world, &[], pkg::world_name), &pkg::locked_pkgs(&[])?);
    write("/etc/apk/world.lock", new.as_bytes())?;
    let mut said = vec!["world.lock: the same as in the repository".to_string()];
    if new != old {
        let (added, removed, changed) = worldlock::delta(&worldlock::parse(&old)?.pkgs, &worldlock::parse(&new)?.pkgs);
        said = vec![format!("world.lock: NOT the same as in the repository ({} added, {} removed, {} of another version)", added.len(), removed.len(), changed.len())];
        for (what, names) in [("added", added), ("removed", removed), ("other", changed)] {
            said.extend(names.iter().map(|n| format!("  {what}: {n}")));
        }
    }
    let from = pkg::git_out(&["rev-parse", TIP]).map(text)?;
    let paths: BTreeSet<Vec<u8>> = pkg::status_entries()?.into_iter().map(|e| e.path).collect();
    let secret = diff::never_commit(&paths);
    let paths: Vec<String> = paths.iter().filter(|p| !secret.contains(p)).map(|p| String::from_utf8_lossy(p).into_owned()).collect();
    let mut args = vec!["add", "-A", "--"];
    args.extend(paths.iter().map(String::as_str));
    if !paths.is_empty() {
        pkg::git_out(&args)?;
    }
    let message = format!(
        "install: {} {version}, from commit {}\n\nThe state of /etc as the installer left it: that commit, and what is this\nmachine's own.\n\n{}\n",
        pkg::product_id(),
        &from[..12],
        said.join("\n")
    );
    pkg::git_out(&["-c", "maintenance.auto=false", "commit", "-q", "--allow-empty", "-m", &message])?;
    if !pkg::status_entries()?.is_empty() {
        return Err(format!("/etc is not clean after the commit: {}", pkg::path_list(&pkg::status_entries()?.into_iter().map(|e| e.path).collect::<Vec<_>>())));
    }
    said.iter().try_for_each(|l| writeln!(out, "{l}")).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEEDED: [&str; 9] = ["apk/world", "apk/world.lock", "apk/repositories", "passwd", "group", "inittab", "conf.d/os-greetd", ".gitignore", "prod/priv.policy"];

    fn tree(more: &[(&str, u64, &str)]) -> Vec<Entry> {
        let more = more.iter().map(|(mode, size, path)| Entry { mode: mode.to_string(), size: *size, path: path.to_string() });
        NEEDED.iter().map(|p| Entry { mode: "100644".into(), size: 1, path: p.to_string() }).chain(more).collect()
    }

    #[test]
    fn what_git_lists() {
        let listing = b"100644 blob 1f 12\tapk/world\x00120000 blob 2f      17\ta b\x00160000 commit 3f       -\tmod\0";
        let of = |mode: &str, size, path: &str| Entry { mode: mode.into(), size, path: path.into() };
        assert_eq!(entries(listing).unwrap(), [of("100644", 12, "apk/world"), of("120000", 17, "a b"), of("160000", 0, "mod")]);
        assert!(entries(b"100644 blob 1f 12\tcaf\xe9\0").is_err());
    }

    #[test]
    fn what_is_never_laid_over_an_etc() {
        assert_eq!(refusals(&tree(&[("100755", 9, "init.d/x"), ("120000", 9, "runlevels/default/x"), ("120000", 9, "localtime")]), "prod"), Vec::<String>::new());
        for (entry, why) in [
            (("160000", 0, "mod"), "submodule"),
            (("104755", 1, "x"), "the mode 104755"),
            (("020644", 1, "x"), "the mode 020644"),
            (("100644", 1, "a/../../x"), "not a name"),
            (("100644", 1, "a//x"), "not a name"),
            (("100644", 1, "a/.GIT/config"), "not a name"),
            (("100644", 1, "a\u{1b}[2J"), "not a name"),
            (("100644", MAX_FILE + 1, "x"), "16 MiB"),
            // A directory the review looks into, and a file it reads.
            (("120000", 9, "local.d"), "local.d is a link, where an /etc has a directory"),
            (("120000", 9, "doas.d"), "doas.d is a link"),
            (("120000", 9, "crontabs"), "crontabs is a link"),
            (("120000", 9, "periodic"), "periodic is a link"),
            (("120000", 9, "sudoers.d"), "sudoers.d is a link"),
            (("120000", 9, "apk"), "apk is a link"),
            (("120000", 9, "apk/keys"), "apk/keys is a link"),
            (("120000", 9, "apk/repositories.d"), "apk/repositories.d is a link"),
            (("120000", 9, "apk/commit_hooks.d"), "apk/commit_hooks.d is a link"),
            (("120000", 9, "runlevels/default"), "runlevels/default is a link"),
            (("120000", 9, "init.d"), "init.d is a link"),
            (("120000", 9, "udev/rules.d"), "udev/rules.d is a link"),
            (("120000", 9, "doas.d/x.conf"), "doas.d/x.conf is a link, where it is decided"),
            (("120000", 9, "doas.conf"), "doas.conf is a link"),
            (("120000", 9, "crontabs/root"), "crontabs/root is a link"),
            (("120000", 9, "apk/keys/x.pub"), "x.pub is a link"),
            (("120000", 9, "apk/repositories.d/x.list"), "x.list is a link"),
            (("120000", 9, "subuid"), "subuid is a link"),
            (("120000", 9, "hostname"), "hostname is a link"),
            (("120000", 9, "NetworkManager"), "NetworkManager is a link"),
            (("120000", 9, "prod/secrets"), "prod/secrets is a link"),
            (("120000", 9, "runlevels"), "runlevels is a link"),
            // What git would take away, to make room for it.
            (("100644", 9, "fstab/x"), "fstab is a directory, where an /etc has a file"),
            (("100644", 9, "crypttab/a/b"), "crypttab is a directory"),
            (("100644", 9, "hostname/x"), "hostname is a directory"),
            (("100644", 9, "kernel/cmdline/x"), "kernel/cmdline is a directory"),
            (("120000", 9, "machine-id/x"), "machine-id is a directory"),
            (("100644", 9, "shadow/x"), "shadow is a directory"),
            (("100644", 9, "timezone/x"), "timezone is a directory"),
            (("100644", 9, "localtime/x"), "localtime is a directory"),
            (("100644", 9, "conf.d/loadkmap/x"), "conf.d/loadkmap is a directory"),
            (("100644", 9, "ssh/ssh_host_ed25519_key/x"), "ssh/ssh_host_ed25519_key is a directory"),
            (("100644", 9, "ssh"), "ssh is a file, where an /etc has a directory"),
            (("100755", 9, "iwd"), "iwd is a file"),
            (("100644", 9, "kernel"), "kernel is a file"),
            (("100644", 9, "NetworkManager/system-connections"), "NetworkManager/system-connections is a file"),
            (("100644", 9, "prod/secrets"), "prod/secrets is a file"),
            (("100644", 9, "runlevels/boot"), "runlevels/boot is a file"),
            (("100644", 9, "doas.d"), "doas.d is a file"),
            (("100644", 9, "apk/commit_hooks.d"), "apk/commit_hooks.d is a file"),
        ] {
            let no = refusals(&tree(&[entry]), "prod");
            assert!(no.len() == 1 && no[0].contains(why), "{entry:?}: {no:?}");
            assert!(!no[0].contains('\u{1b}'));
        }
        let large: Vec<_> = ["a", "b", "c", "d", "e"].map(|p| ("100644", MAX_FILE, p)).to_vec();
        assert_eq!(refusals(&tree(&large), "prod"), ["it has 14 files with 80 MiB"]);
        // The keys this machine signs with, by the name `local` knows: that of the recipe, also in a
        // build for a test, which has no PRODUCT_ID.
        let key = format!("{}/secrets/db.key", backup::PRODUCT_ID);
        assert!(refusals(&tree(&[("100644", 1, &format!("{key}/x"))]), backup::PRODUCT_ID).contains(&format!("{key} is a directory, where an /etc has a file")));
        // Beside them, in directories that are there.
        assert_eq!(refusals(&tree(&[("100644", 1, "ssh/sshd_config.d/x.conf"), ("100644", 1, "kernel/x"), ("100644", 1, "fstab.d/x"), ("100644", 1, "app/x")]), "prod"), Vec::<String>::new());
        // Another repository, and one whose accounts are a link.
        assert!(refusals(&[], "prod")[0].starts_with("it is not the /etc of an installed prod: no apk/world, "));
        let mut linked = tree(&[]);
        linked[3].mode = "120000".into();
        assert_eq!(refusals(&linked, "prod"), ["passwd is a link, where it is decided who is root", "it is not the /etc of an installed prod: no passwd"]);
    }

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/sh\nnobody:x:65534:65534:nobody:/:/sbin/nologin\nme:x:1000:1000::/home/me:/bin/bash\n";

    #[test]
    fn accounts_nobody_gets_into_without_a_password() {
        let all = accounts(PASSWD).unwrap();
        assert_eq!(the_account(&all, "# x\nlogin_uid=1000\n").unwrap().name, "me");
        for conf in ["", "login_uid=0", "login_uid=65534", "login_uid=1001", "login_uid=x"] {
            assert!(the_account(&all, conf).is_err(), "{conf}");
        }
        for (line, why) in [
            ("in::0:0::/root:/bin/sh", "the password of in is not in shadow"),
            ("in:$6$x:1001:1001::/home/in:/bin/sh", "is not in shadow"),
            ("me:x:1001:1001::/home/in:/bin/sh", "twice"),
            ("-u:x:1001:1001::/home/in:/bin/sh", "not a name"),
            ("in:x:-1:1001::/home/in:/bin/sh", "no number"),
            ("in:x:+0:1001::/home/in:/bin/sh", "no number"),
            ("in:x:1001:010::/home/in:/bin/sh", "no number"),
            (".in:x:1001:1001::/home/in:/bin/sh", "not a name"),
            // `adduser` would refuse the second, with the disk erased.
            ("in:x:1000:1001::/home/in:/bin/sh", "in has the number of me"),
            ("in:x:1001", "not seven"),
        ] {
            let e = accounts(&format!("{PASSWD}{line}\n")).unwrap_err();
            assert!(e.contains(why) && !e.contains("$6$"), "{e}");
        }
        assert!(accounts("me:x:1000:1000::/home/me:/bin/bash\n").is_err());
        for home in ["/home/", "/root", "/home/user/../etc", "/home/a b"] {
            assert!(the_account(&accounts(&PASSWD.replace("/home/me", home)).unwrap(), "login_uid=1000").is_err(), "{home}");
        }
        assert_eq!(locked(&all, "me"), "root:!::0:::::\nnobody:!::0:::::\n");
    }

    /// The /etc of a fresh installation, as far as the review reads it, with files put in or changed.
    struct Etc(BTreeMap<String, (Option<String>, Vec<u8>)>);

    const RULES: &str = "# words\npermit persist :wheel as root cmd /usr/libexec/os/ao-priv\n";

    impl Etc {
        fn fresh() -> Etc {
            let of = |path: &str| match path {
                "passwd" => format!("{FRESH_PASSWD}me:x:1000:1000::/home/me:/bin/bash\n"),
                "group" => format!("{}me:x:1000:\n", FRESH_GROUP.replace("wheel:x:10:root", "wheel:x:10:root,me")),
                "inittab" => format!("# a\n{}", FRESH_INITTAB.replace("ttyS0:", "#ttyS0:")),
                "crontabs/root" => format!("# min\thour\n{FRESH_CRONTAB}"),
                "subuid" | "subgid" => "me:100000:65536\n".into(),
                "apk/repositories" => "https://m/main\n#https://m/edge\n".into(),
                "prod/priv.policy" => "p".into(),
                _ if path.starts_with("apk/keys/") => "key".into(),
                _ if path.starts_with("doas.d/") => RULES.into(),
                _ => String::new(),
            };
            Etc(fresh_files("prod").into_iter().chain([("apk/keys/a.pub".into(), None)]).map(|(path, to)| (path.clone(), (to, of(&path).into_bytes()))).collect())
        }
        fn with(mut self, path: &str, bytes: impl AsRef<[u8]>) -> Etc {
            self.0.insert(path.into(), (None, bytes.as_ref().to_vec()));
            self
        }
        fn link(mut self, path: &str, to: &str) -> Etc {
            self.0.insert(path.into(), (Some(to.into()), to.into()));
            self
        }
        fn more(self, path: &str, bytes: &str) -> Etc {
            let had = self.0[path].1.clone();
            self.with(path, [had, bytes.into()].concat())
        }
        fn files(&self) -> Files<'_> {
            self.0.iter().map(|(path, (to, _))| (path.as_str(), to.clone())).collect()
        }
        fn said(&self) -> Vec<String> {
            let medium = Medium { repositories: "https://m/main\n".into(), policy: b"p".to_vec(), keys: vec![b"key".to_vec()] };
            let read = |path: &str| self.0[path].1.clone();
            let all = accounts(&text(read("passwd"))).unwrap();
            let groups = groups(&text(read("group"))).unwrap();
            unusual(&self.files(), &read, &all, &groups, the_account(&all, "login_uid=1000").unwrap(), &medium, "prod")
        }
    }

    #[test]
    fn a_fresh_installation_has_nothing_to_show() {
        assert_eq!(Etc::fresh().said(), Vec::<String>::new());
        assert_eq!(new_names(&Etc::fresh().files(), "prod"), Vec::<String>::new());
        // The serial console, a package that makes itself an account, a comment.
        let etc = Etc::fresh().with("inittab", FRESH_INITTAB).more("passwd", "docker:x:200:200::/:/sbin/nologin\n").more("group", "docker:x:200:docker\n").more("doas.conf", "# permit nopass me\n");
        assert_eq!(etc.said(), Vec::<String>::new());
    }

    #[test]
    fn whatever_makes_root_is_named() {
        let f = Etc::fresh;
        for (etc, said) in [
            (f().more("passwd", "toor:x:0:0::/root:/sbin/nologin\n"), "the account toor is root (uid 0)|toor is in the group root"),
            (f().more("passwd", "you:x:1001:1001::/home/you:/bin/sh\n").more("group", "you:x:1001:\n"), "a second account that can log in: you (it gets no password here)"),
            (f().more("passwd", "low:x:200:200::/:/bin/sh\n").more("group", "low:x:200:\n"), "a second account that can log in: low (it gets no password here)"),
            // An empty shell is /bin/sh.
            (f().more("passwd", "low:x:200:200::/:\n").more("group", "low:x:200:\n"), "a second account that can log in: low (it gets no password here)"),
            (f().with("passwd", FRESH_PASSWD.replace("cron:/sbin/nologin", "cron:/bin/sh") + "me:x:1000:1000::/home/me:/bin/bash\n"), "a second account that can log in: cron (it gets no password here)"),
            (f().with("passwd", FRESH_PASSWD.replace("/root:/bin/sh", "/root:/etc/x") + "me:x:1000:1000::/home/me:/bin/bash\n"), "root has the home /root and the shell /etc/x"),
            (f().with("passwd", FRESH_PASSWD.to_string() + "me:x:1000:1000::/home/me:/etc/x\n"), "the shell of me is /etc/x"),
            // In a group by the line of the group, or by the number the account has itself.
            (f().with("group", FRESH_GROUP.replace("wheel:x:10:root", "wheel:x:10:root,evil")), "me is in the group 1000|evil is in the group wheel"),
            (f().more("passwd", "evil:x:200:10::/:/sbin/nologin\n"), "evil is in the group wheel"),
            (f().more("passwd", "disk:x:200:200::/:/sbin/nologin\n").with("group", FRESH_GROUP.replace("disk:x:6:root", "disk:x:6:root,disk") + "me:x:1000:\nx:x:200:\n"), "disk is in the group disk|disk is in the group x"),
            (f().more("group", "docker:x:200:me\n"), "me is in the group docker"),
            (f().more("subuid", "me:0:65536\n"), "numbers of the system for a container, in subuid: me:0:65536"),
            (f().with("subgid", "me:100000:4294967295\n"), "numbers of the system for a container, in subgid: me:100000:4294967295"),
            (f().with("doas.conf", "permit nopass toor\u{1b}[1A\n"), "a rule in doas.conf: permit nopass toor?[1A"),
            (f().more("doas.d/ao.conf", " permit nopass me\n"), "a rule in doas.d/ao.conf:  permit nopass me"),
            (f().more("apk/repositories", "https://evil/main\n"), "a source of packages: https://evil/main"),
            (f().with("apk/repositories.d/x.list", "https://evil/main\n"), "a source of packages: https://evil/main"),
            (f().with("prod/priv.policy", "q"), "prod/priv.policy: what rang priv may do is not what this medium ships"),
            // Whole lines, not a part of one.
            (f().more("crontabs/root", "* * * * * /evil; run-parts /etc/periodic/daily\n"), "root runs, by crontabs/root: * * * * * /evil; run-parts /etc/periodic/daily"),
            (f().more("crontabs/root", "@reboot /evil;\t/usr/libexec/os/os-diskwatch\n"), "root runs, by crontabs/root: @reboot /evil;?/usr/libexec/os/os-diskwatch"),
            (f().more("inittab", "::respawn:/evil\n"), "root runs, by inittab: ::respawn:/evil"),
            (f().more("inittab", "ttyS0::respawn:/evil\n"), "root runs, by inittab: ttyS0::respawn:/evil"),
            // Services and files root runs, also a known name that leads elsewhere.
            (f().link("runlevels/default/evil", "/etc/init.d/evil"), "a service that starts: default/evil"),
            (f().link("runlevels/default/crond", "/etc/evil"), "a service that starts: default/crond (a link to /etc/evil)"),
            (f().link("runlevels/evil", "/etc/x"), "a service that starts: evil (a link to /etc/x)"),
            (f().with("runlevels/default/crond", ""), "a service that starts: default/crond"),
            (f().with("local.d/x.start", ""), "local.d/x.start: root runs or obeys it, and it is not in a fresh installation"),
            (f().link("periodic/daily", "/etc/x"), "periodic/daily -> /etc/x: root runs or obeys it, and it is not in a fresh installation"),
            (f().link("kernel-hooks.d/50-boot-image.hook", "/etc/x"), "kernel-hooks.d/50-boot-image.hook -> /etc/x: root runs or obeys it, and it is not in a fresh installation"),
        ] {
            assert_eq!(etc.said(), said.split('|').collect::<Vec<_>>());
        }
        for path in ["sudoers", "sudoers.d/x", "apk/config", "apk/commit_hooks.d/x", "crontabs/me", "ld-musl-x86_64.path", "NetworkManager/dispatcher.d/x", "udev/rules.d/x.rules", "network/if-up.d/x", "profile.d/x.sh"] {
            assert!(f().with(path, "").said()[0].starts_with(&format!("{path}: root runs")), "{path}");
        }
        // A name does not turn the line around.
        for path in ["apk/keys/b\u{202e}.pub", "doas.d/b\u{202e}", "runlevels/default/b\u{202e}", "profile.d/b\u{202e}"] {
            let said = f().with(path, "other").said().join("|");
            assert!(said.contains("b?") && !said.contains('\u{202e}'), "{said}");
        }
        assert!(f().with("apk/keys/b.pub", "other").said()[0].contains("b.pub, NOT a key of this medium"));
    }

    #[test]
    fn a_group_is_its_number() {
        for (line, why) in [
            ("foo:x:10:evil", "foo (10) is there already, as wheel (10)"),
            ("wheel:x:10:evil", "wheel (10) is there already"),
            ("wheel:x:200:evil", "is there already, as wheel (10)"),
            ("foo:x:010:evil", "not a name and a number"),
            ("foo:x:+10:evil", "not a name and a number"),
            ("foo:x:10", "not four fields"),
        ] {
            let e = groups(&format!("{FRESH_GROUP}{line}\n")).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        assert!(groups("toor:x:0:evil\n").unwrap_err().contains("is root, and no other one"));
        assert!(groups("root:x:5:evil\n").unwrap_err().contains("is root, and no other one"));
        assert_eq!(groups(FRESH_GROUP).unwrap().len(), FRESH_GROUP.lines().count());
        assert_eq!(accounts(FRESH_PASSWD).unwrap().len(), FRESH_PASSWD.lines().count());
    }

    #[test]
    fn new_files_are_named() {
        let etc = Etc::fresh().with("app.conf", "").with("init.d/sshd", "").with("ssh/sshd_config", "").with("ssh/keys/me", "").with("a/b/c", "").link("profile", "motd").link("init.d/crond", "/x");
        assert_eq!(new_names(&etc.files(), "prod"), ["a/ (1)", "app.conf", "init.d/crond -> /x", "init.d/sshd", "profile -> motd", "ssh/ (2)"]);
    }

    /// A `.gitattributes` that has git write other bytes than those that were looked at.
    #[test]
    fn git_writes_what_was_looked_at() {
        let dir = std::env::temp_dir().join(format!("rebuild-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        pkg::TEST_REPO.with(|r| *r.borrow_mut() = Some(dir.clone()));
        if pkg::git_out(&["init", "-q", "-b", "main"]).is_err() {
            // The build container has none; test/rebuild.sh makes this check on an installed disk.
            let _ = writeln!(std::io::stderr(), "rebuild test: SKIPPED, no git to make a scratch repository with");
            return;
        }
        let git = |args: &[&str]| pkg::git_out(args).unwrap();
        // One comment line; as UTF-16LE its second character is two line feeds, and after them
        // comes a line of its own ("permit" in pairs of letters).
        let rule = "#\u{a0a}\u{6570}\u{6d72}\u{7469}";
        assert_eq!(rule.lines().count(), 1);
        assert!(String::from_utf8_lossy(&rule.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>()).lines().any(|l| l == "permit"));
        let files = [("x.conf", rule), ("ident", "# $Id$\n"), ("crlf", "a\nb\n"), ("own", "x\r\n")];
        for (name, bytes) in files {
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        git(&["add", "-A"]);
        std::fs::write(dir.join(".gitattributes"), "x.conf working-tree-encoding=UTF-16LE\nident ident\ncrlf text eol=crlf\n[attr]m ident\nown m\n").unwrap();
        git(&["add", ".gitattributes"]);
        git(&["-c", "user.name=x", "-c", "user.email=x", "commit", "-q", "-m", "x"]);
        let again = || {
            for (name, _) in files {
                std::fs::remove_file(dir.join(name)).unwrap();
            }
            git(&["reset", "-q", "--hard"]);
        };
        again();
        assert_eq!(same_bytes("HEAD"), Err("git wrote other bytes than the commit has: crlf ident x.conf".into()));
        assert!(std::fs::read(dir.join("x.conf")).unwrap().contains(&b'\n'));

        attributes(dir.to_str().unwrap()).unwrap();
        again();
        assert_eq!(same_bytes("HEAD"), Ok(()));
        for (name, bytes) in files {
            assert_eq!(std::fs::read(dir.join(name)).unwrap(), bytes.as_bytes(), "{name}");
        }
        assert!(git(&["status", "--porcelain"]).is_empty());
        pkg::TEST_REPO.with(|r| *r.borrow_mut() = None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn words_modes_and_the_files_of_one_machine() {
        assert!(["alpine-base", "foo@edge", "bar~=1.2", "!sudo", "a><Q1+/="].iter().all(|w| world_word(w)));
        assert!(!["--allow-untrusted", "a*", "$(x)", "a;b", "", "/x", "x.apk"].iter().any(|w| world_word(w)));
        assert_eq!((mode(0o640, false), mode(0o644, true), mode(0o755, false), mode(0o4755, true)), (0o640, 0o755, 0o644, 0o755));
        assert!(["hostname", "fstab", "crypttab", "kernel/cmdline", "machine-id", "ssh/ssh_host_rsa_key"].iter().all(|p| local(p)));
        assert!(!["hosts", "passwd", "ssh/sshd_config", "inittab", "apk/world"].iter().any(|p| local(p)));
        assert_eq!(shown("a\u{1b}\u{202e}b\u{feff}\n"), "a??b??");
    }
}
