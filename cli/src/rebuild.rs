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
use std::collections::BTreeSet;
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

/// What a fresh installation has in the places where it is decided who is root and what root
/// runs. Only what is not here is shown. test/rebuild.sh fails when an installation has more.
const FRESH_DOAS: [&str; 3] = [
    "permit persist :wheel",
    "permit persist :wheel as root cmd /usr/libexec/os/ao-priv",
    "permit nopass nolog :wheel as root cmd /usr/libexec/os/power-priv",
];
const FRESH_SERVICES: &str = "sysinit/devfs sysinit/dmesg sysinit/udev sysinit/udev-trigger \
    boot/modules boot/sysctl boot/hostname boot/bootmisc boot/seedrng boot/hwclock boot/loadkmap boot/os-esp-check boot/os-agent-state boot/os-zram \
    default/syslog default/klogd default/dbus default/elogind default/iwd default/networkmanager default/chronyd default/crond default/local \
    default/os-privd default/os-netstate default/os-try-gc shutdown/killprocs shutdown/mount-ro shutdown/savecache";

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
system, no secret in any commit) and shown, with what a fresh installation does not have
where that is decided. The install goes on after a yes on the terminal, or with the id of that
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
/// line around.
fn shown(s: &str) -> String {
    let odd = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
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
/// laid: neither they nor a directory above them may be a link that leads elsewhere.
fn written(product: &str) -> Vec<String> {
    let fixed = ["hostname", "inittab", "timezone", "keymap/x", "fstab", "crypttab", "kernel/cmdline", "apk/world", "apk/world.lock", "conf.d/loadkmap", "runlevels/boot/x", "init.d/x"];
    let secret = ["shadow", "machine-id", "ssh/x", "iwd/x", "NetworkManager/system-connections/x"];
    fixed.iter().chain(&secret).map(|p| p.to_string()).chain([format!("{product}/secrets/x")]).collect()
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
        let mut above = Some(path.as_str());
        while let Some(p) = above {
            if links.contains(p) {
                no.push(format!("{p} is a link, where the installation writes"));
            }
            above = p.rsplit_once('/').map(|(dir, _)| dir);
        }
    }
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

/// `/etc/passwd`. A line that would let somebody in without a password, or that another program
/// could read otherwise, is an error.
fn accounts(passwd: &str) -> Result<Vec<Account>, String> {
    let mut all: Vec<Account> = Vec::new();
    for (n, line) in passwd.lines().enumerate() {
        let odd = |why: &str| format!("passwd, line {}: {why}", n + 1);
        let f: Vec<&str> = line.split(':').collect();
        let [name, password, uid, gid, _, home, shell] = f[..] else { return Err(odd("not seven fields")) };
        if name.is_empty() || name.starts_with('-') || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)) {
            return Err(odd("not a name for an account"));
        }
        if password != "x" {
            return Err(odd(&format!("the password of {name} is not in shadow, where it belongs")));
        }
        let (Ok(uid), Ok(gid)) = (uid.parse(), gid.parse()) else { return Err(odd("no number for the account or its group")) };
        if all.iter().any(|a| a.name == name) {
            return Err(odd(&format!("{name} is there twice")));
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
    let plain = account.home.strip_prefix("/home/").is_some_and(|h| !h.is_empty() && !h.starts_with('.') && h.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)));
    if plain { Ok(account) } else { Err(format!("the home of {} is not a directory of /home", account.name)) }
}

fn group_line<'a>(group: &'a str, name: &str) -> Option<(&'a str, Vec<&'a str>)> {
    group.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.len() == 4 && f[0] == name).map(|f| (f[2], f[3].split(',').filter(|m| !m.is_empty()).collect()))
}

/// An entry of the world file, as a word for apk: nothing a shell or apk's own options could
/// take for something else (a name with `.apk` in it is a file to apk).
fn world_word(w: &str) -> bool {
    !w.contains(".apk") && w.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '!' || c == '.' || c == '_') && w.bytes().all(|c| c.is_ascii_alphanumeric() || b"!._+-@=<>~:/".contains(&c))
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// What the medium knows of a fresh installation, for `unusual`.
struct Medium {
    repositories: String,
    policy: Vec<u8>,
    keys: Vec<Vec<u8>>,
}

/// Where this `/etc` says more than a fresh installation about who is root, what root runs and
/// where packages come from. `read` gives a file of the commit.
fn unusual(paths: &[&str], read: &dyn Fn(&str) -> Vec<u8>, all: &[Account], account: &Account, medium: &Medium, product: &str) -> Vec<String> {
    let of = |path: &str| text(read(path));
    let mut found = Vec::new();
    for a in all.iter().filter(|a| a.name != account.name && a.name != "root") {
        if a.uid == 0 {
            found.push(format!("the account {} is root (uid 0)", a.name));
        } else if a.uid >= 1000 && !["/sbin/nologin", "/bin/false"].contains(&a.shell.as_str()) && a.uid != NOBODY {
            found.push(format!("a second account that can log in: {} (it gets no password here)", a.name));
        }
    }
    let group = of("group");
    for (name, usual) in [("root", "root"), ("wheel", "root"), ("shadow", ""), ("disk", "root")] {
        for member in group_line(&group, name).map(|g| g.1).unwrap_or_default() {
            if member != usual && !(name == "wheel" && member == account.name) && !(name == "disk" && member == "adm") {
                found.push(format!("{} is in the group {name}", shown(member)));
            }
        }
    }
    for path in paths {
        let under = |dir: &str| path.strip_prefix(dir).filter(|rest| !rest.is_empty());
        if *path == "doas.conf" || under("doas.d/").is_some() {
            for rule in lines(&of(path)).filter(|r| !FRESH_DOAS.contains(r)) {
                found.push(format!("a rule in {path}: {}", shown(rule)));
            }
        } else if let Some(service) = under("runlevels/") {
            if !FRESH_SERVICES.split_whitespace().any(|s| s == service) {
                found.push(format!("a service that starts: {service}"));
            }
        } else if let Some(name) = under("apk/keys/") {
            let key = read(path);
            if !medium.keys.contains(&key) {
                let whose = if vendors_key(name, &key) { "pinned in rang" } else { "NOT a key of this medium" };
                found.push(format!("a key packages may be signed with: {name}, {whose} (sha256 {})", sha256::hex(&key)));
            }
        } else if *path == "apk/repositories" || under("apk/repositories.d/").is_some() {
            let here: Vec<&str> = lines(&medium.repositories).collect();
            for source in of(path).lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !here.contains(l)) {
                found.push(format!("a source of packages: {}", shown(source)));
            }
        } else if *path == "crontabs/root" {
            let fresh = |l: &str| l.ends_with("\t/usr/libexec/os/os-diskwatch") || l.split_once("run-parts /etc/periodic/").is_some_and(|(_, d)| ["15min", "hourly", "daily", "weekly", "monthly"].contains(&d));
            for line in of(path).lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !fresh(l)) {
                found.push(format!("root runs, by {path}: {}", shown(line)));
            }
        } else if *path == format!("{product}/priv.policy") {
            if read(path) != medium.policy {
                found.push(format!("{path}: what rang priv may do is not what this medium ships"));
            }
        } else if ["local.d/", "periodic/", "crontabs/", "apk/commit_hooks.d/", "sudoers.d/", "ld-musl-"].iter().any(|d| under(d).is_some()) && *path != "local.d/README" || ["sudoers", "apk/config"].contains(path) {
            found.push(format!("{path}: not in a fresh installation"));
        }
    }
    found
}

fn vendors_key(name: &str, key: &[u8]) -> bool {
    vendor::VENDORS.iter().any(|v| v.key_name == name && v.verify(key, name).is_ok())
}

/// `shadow` for the accounts of the repository: nobody has a password.
fn locked(all: &[Account], but: &str) -> String {
    all.iter().filter(|a| a.name != but).map(|a| format!("{}:!::0:::::\n", a.name)).collect()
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
    let read = |path: &str| pkg::git_out(&["cat-file", "blob", &format!("{TIP}:{path}")]).unwrap_or_default();
    let of = |path: &str| text(read(path));

    // Which files hold keys of disks is said by its own crypttab.
    write("/etc/crypttab", &read("crypttab"))?;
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
    let own = group.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.len() == 4 && f[2] == account.gid.to_string()).map(|f| f[0].to_string()).filter(|g| world_word(g)).ok_or("group: the account has no group")?;
    let shadow = group_line(&group, "shadow").and_then(|g| g.0.parse::<u32>().ok()).unwrap_or(0);

    let keys = |dir: &str| -> Vec<Vec<u8>> { std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| std::fs::read(f.path()).ok()).collect() };
    let medium = Medium {
        repositories: std::fs::read_to_string(format!("{MEDIUM}/repositories")).unwrap_or_default(),
        policy: include_bytes!("../data/priv/priv.policy").to_vec(),
        keys: keys(&format!("{MEDIUM}/keys")),
    };
    let paths: Vec<&str> = tree.iter().map(|e| e.path.as_str()).collect();
    // The vendors' keys are known by their sum; any other one is for the person to allow.
    for path in paths.iter().filter(|p| p.starts_with("apk/keys/")) {
        let (name, key) = (&path["apk/keys/".len()..], read(path));
        if !medium.keys.contains(&key) {
            let dir = if vendors_key(name, &key) { "keys" } else { "foreign" };
            write(&format!("{OUT}/{dir}/{}", name.replace('/', "_")), &key)?;
        }
    }
    let id = git(&["rev-parse", TIP])?;
    let but_the_account: String = passwd.lines().filter(|l| l.split(':').next() != Some(&account.name)).map(|l| format!("{l}\n")).collect();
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
    say(format!("    {}, one of {}", shown(git(&["log", "-1", "--format=%cd, \"%s\"", "--date=iso", TIP])?.trim()), git(&["rev-list", "--count", TIP])?.trim()))?;
    say(format!("  packages: {} in its world.lock; the account: {}", lock.pkgs.len(), account.name))?;
    say("  no file with a secret and no token was found in its history".into())?;
    let more = unusual(&paths, &read, &all, account, &medium, &product);
    if more.is_empty() {
        say("  who can be root, what starts and where packages come from: as in a fresh installation".into())?;
    } else {
        say("  NOT in a fresh installation, where it is decided who is root, what starts and where packages come from:".into())?;
        for line in more {
            say(format!("    {line}"))?;
        }
    }
    let first = git(&["rev-list", "--max-parents=0", TIP])?.lines().last().unwrap_or("").to_string();
    let changed = git(&["diff-tree", "-r", "-z", "--no-renames", "--name-only", &first, TIP])?;
    let changed: Vec<String> = changed.split('\0').filter(|p| !p.is_empty()).map(shown).collect();
    say(format!("  changed since its first commit, by its own word: {}", if changed.is_empty() { "nothing".into() } else { changed.join(" ") }))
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
    if !more.is_empty() {
        write("/etc/apk/world", world.as_bytes())?;
    }
    let mut say = |line: String| writeln!(out, "{line}").map_err(|e| e.to_string());
    say("/etc is that of the repository. Compared with a fresh installation of the same packages:".into())?;
    for (what, paths) in [("other content", &changed), ("only in the repository", &new), ("not in the repository, removed", &gone)] {
        if !paths.is_empty() {
            say(format!("  {what}: {}", paths.join(" ")))?;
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
            (("120000", 9, "hostname"), "hostname is a link"),
            (("120000", 9, "NetworkManager"), "NetworkManager is a link"),
            (("120000", 9, "prod/secrets"), "prod/secrets is a link"),
            (("120000", 9, "runlevels"), "runlevels is a link"),
        ] {
            let no = refusals(&tree(&[entry]), "prod");
            assert!(no.len() == 1 && no[0].contains(why), "{entry:?}: {no:?}");
            assert!(!no[0].contains('\u{1b}'));
        }
        let large: Vec<_> = ["a", "b", "c", "d", "e"].map(|p| ("100644", MAX_FILE, p)).to_vec();
        assert_eq!(refusals(&tree(&large), "prod"), ["it has 14 files with 80 MiB"]);
        // Another repository, and one whose accounts are a link.
        assert!(refusals(&[], "prod")[0].starts_with("it is not the /etc of an installed prod: no apk/world, "));
        let mut linked = tree(&[]);
        linked[3].mode = "120000".into();
        assert_eq!(refusals(&linked, "prod"), ["it is not the /etc of an installed prod: no passwd"]);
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

    #[test]
    fn what_a_fresh_installation_does_not_have_is_named() {
        let medium = Medium { repositories: "https://m/main\n".into(), policy: b"p".to_vec(), keys: vec![b"key".to_vec()] };
        let fresh = |path: &str| -> &str {
            match path {
                "group" => "root:x:0:root\nwheel:x:10:root,me\n",
                "doas.d/ao.conf" => "# words\npermit persist :wheel as root cmd /usr/libexec/os/ao-priv\n",
                "apk/repositories" => "https://m/main\n#https://m/edge\n",
                "apk/keys/a.pub" => "key",
                "prod/priv.policy" => "p",
                "crontabs/root" => "# do\n0\t2\t*\t*\t*\trun-parts /etc/periodic/daily\n@reboot\t/usr/libexec/os/os-diskwatch\n",
                _ => "",
            }
        };
        let mut paths = vec!["group", "doas.d/ao.conf", "apk/repositories", "apk/keys/a.pub", "prod/priv.policy", "crontabs/root", "runlevels/default/crond", "hosts"];
        let all = accounts(PASSWD).unwrap();
        let me = the_account(&all, "login_uid=1000").unwrap();
        assert_eq!(unusual(&paths, &|p| fresh(p).into(), &all, me, &medium, "prod"), Vec::<String>::new());

        paths.extend(["doas.conf", "local.d/x.start", "runlevels/default/evil", "sudoers", "apk/config", "apk/keys/b.pub"]);
        let changed = |path: &str| -> Vec<u8> {
            match path {
                "group" => "root:x:0:root\nwheel:x:10:root,me,toor\n",
                "doas.conf" => "permit nopass toor\u{1b}[1A\n",
                "apk/repositories" => "https://m/main\nhttps://evil/main\n",
                "crontabs/root" => "@reboot\t/x\n",
                "prod/priv.policy" => "q",
                "apk/keys/b.pub" => "other",
                _ => fresh(path),
            }
            .into()
        };
        let all = accounts(&format!("{PASSWD}toor:x:0:0::/root:/bin/sh\nyou:x:1001:1001::/home/you:/bin/sh\n")).unwrap();
        let said = unusual(&paths, &changed, &all, the_account(&all, "login_uid=1000").unwrap(), &medium, "prod").join("\n");
        for part in [
            "toor is root (uid 0)",
            "can log in: you",
            "toor is in the group wheel",
            "a source of packages: https://evil/main",
            "prod/priv.policy: ",
            "root runs, by crontabs/root: @reboot",
            "a rule in doas.conf: permit nopass toor?[1A",
            "local.d/x.start: not in",
            "a service that starts: default/evil",
            "sudoers: not in",
            "apk/config: not in",
            "b.pub, NOT a key of this medium",
        ] {
            assert!(said.contains(part), "{part}: {said}");
        }
        assert_eq!(said.lines().count(), 12, "{said}");
    }

    #[test]
    fn words_modes_and_the_files_of_one_machine() {
        assert!(["alpine-base", "foo@edge", "bar~=1.2", "!sudo", "a><Q1+/="].iter().all(|w| world_word(w)));
        assert!(!["--allow-untrusted", "a*", "$(x)", "a;b", "", "/x", "x.apk"].iter().any(|w| world_word(w)));
        assert_eq!((mode(0o640, false), mode(0o644, true), mode(0o755, false), mode(0o4755, true)), (0o640, 0o755, 0o644, 0o755));
        assert!(["hostname", "fstab", "crypttab", "kernel/cmdline", "machine-id", "ssh/ssh_host_rsa_key"].iter().all(|p| local(p)));
        assert!(!["hosts", "passwd", "ssh/sshd_config", "inittab", "apk/world"].iter().any(|p| local(p)));
        assert_eq!(shown("a\u{1b}\u{202e}b\n"), "a??b?");
    }
}
